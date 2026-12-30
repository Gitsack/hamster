//! Taking a failed or stalled download out of play. The search crate decides what replaces it.
use crate::{
    Error,
    client::{Place, Remote},
    database, error,
    monitor::{BUSY, occupied},
    reason,
};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use std::time::Duration;
use uuid::Uuid;

pub const CONFIG: &str = "downloadRecovery";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Recovery {
    /// Minutes without progress before a transfer counts as stalled. 0 switches it off.
    pub stall_minutes: u32,
    pub auto_retry: bool,
    /// Automatic attempts per title in 30 days.
    pub max_attempts: u32,
    pub delay_minutes: u32,
    /// Who switched automatic retries on. They run on this administrator's behalf.
    pub owner: Option<Uuid>,
    /// When they were switched on, in epoch seconds. Older failures stay untouched.
    pub enabled_at: Option<f64>,
}
impl Default for Recovery {
    fn default() -> Self {
        Self {
            stall_minutes: 120,
            auto_retry: false,
            max_attempts: 3,
            delay_minutes: 30,
            owner: None,
            enabled_at: None,
        }
    }
}
impl Recovery {
    /// Unreadable settings fall back to the defaults, which never retry.
    pub async fn load(pool: &PgPool) -> Result<Self, sqlx::Error> {
        let raw = sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key=$1")
            .bind(CONFIG)
            .fetch_optional(pool)
            .await?;
        Ok(raw
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default())
    }
    pub(crate) fn stall_seconds(&self) -> Option<i64> {
        (self.stall_minutes > 0).then_some(i64::from(self.stall_minutes) * 60)
    }
}

/// Client messages about its own storage. They say nothing about the release, so it stays
/// usable. Only wording that names storage belongs here: anything vaguer could make
/// Hamster repeat a bad release.
pub const STORAGE: &str = "^(?!stalled).*(disk (is )?full|disk space|disk quota|no space left|out of space|write error|permission denied|read-only file ?system|input/output error|i/o error|stale (nfs )?file handle|transport endpoint is not connected|no such device|could not move the files|unable to locate download folder|drives are connected|files are missing from the client)";

/// A failed or stalled download held by one replacement attempt.
#[derive(Deserialize)]
pub struct Claim {
    pub id: Uuid,
    pub title: String,
    pub reason: Option<String>,
    pub stalled: bool,
    pub movie_id: Option<Uuid>,
    pub tv_show_id: Option<Uuid>,
    pub episode_id: Option<Uuid>,
    pub album_id: Option<Uuid>,
    pub book_id: Option<Uuid>,
    pub indexer: Option<String>,
    pub client: Option<String>,
    kind: Option<String>,
    enabled: Option<bool>,
    settings: Option<Value>,
    external_id: Option<String>,
    idle: Option<i64>,
}

/// What became of the job in the download client. Each one is safe to follow with
/// another release, because the first can no longer finish by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Removal {
    Removed,
    /// NZBGet jobs are never removed, because that can delete their files.
    Paused,
    /// Failed and still in the client's history.
    Kept,
    /// It was gone before this attempt.
    Missing,
    /// The client is no longer set up in Hamster, so nobody can ask it.
    Unchecked,
    /// Hamster never had a job there, or a finished download uses it.
    Nothing,
}

const OBJECT: &str =
    "(CASE WHEN jsonb_typeof(d.nzb_info)='object' THEN d.nzb_info ELSE '{}'::jsonb END)";

/// Reserves a failed or stalled download, so a second click or a scheduled retry
/// cannot replace it twice. An interrupted attempt gives way after ten minutes.
pub async fn claim(pool: &PgPool, id: Uuid) -> Result<Claim, Error> {
    let sql = format!(
        "WITH held AS (
        UPDATE downloads d SET nzb_info={OBJECT}||jsonb_build_object('replacing',extract(epoch FROM clock_timestamp()))
        WHERE id=$1 AND ((status='failed' AND NOT coalesce(nzb_info @> '{{\"archivedFailure\":true}}'::jsonb,false))
          OR (status='downloading' AND nzb_info @> '{{\"stalled\":true}}'::jsonb))
        AND coalesce((nzb_info->>'replacing')::float8,0) < extract(epoch FROM clock_timestamp())-600
        RETURNING d.*)
        SELECT to_jsonb(claim) FROM (SELECT d.id,d.title,d.status='downloading' AS stalled,
          CASE WHEN d.status='downloading' THEN d.nzb_info->>'hint' ELSE d.error_message END AS reason,
          d.movie_id,coalesce(d.tv_show_id,e.tv_show_id) AS tv_show_id,d.episode_id,d.album_id,d.book_id,
          i.name AS indexer,c.name AS client,c.type AS kind,c.enabled,c.settings,d.external_id,
          (d.nzb_info->'idle'->>'seconds')::bigint AS idle
        FROM held d LEFT JOIN episodes e ON e.id=d.episode_id LEFT JOIN indexers i ON i.id=d.indexer_id
        LEFT JOIN download_clients c ON c.id=d.download_client_id) claim"
    );
    let held: Option<Value> = sqlx::query_scalar(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(database)?;
    held.and_then(|row| serde_json::from_value(row).ok())
        .ok_or_else(|| {
            error(
                StatusCode::CONFLICT,
                "This download changed or is already being replaced. Check the refreshed list.",
            )
        })
}

pub async fn release(pool: &PgPool, id: Uuid) {
    let sql = "UPDATE downloads SET nzb_info=nzb_info-'replacing' WHERE id=$1 AND jsonb_typeof(nzb_info)='object'";
    if let Err(e) = sqlx::query(sql).bind(id).execute(pool).await {
        tracing::warn!(%e,%id,"Could not release a download");
    }
}

/// Makes sure the job can no longer finish, without deleting downloaded files. Anything
/// but a confirmation from the client is an error, and the caller must then start nothing.
/// A stalled download becomes a failed one.
pub async fn withdraw(pool: &PgPool, claim: &mut Claim, automatic: bool) -> Result<Removal, Error> {
    let _guard = tokio::time::timeout(Duration::from_secs(30), BUSY.lock())
        .await
        .map_err(|_| occupied())?;
    if !claim.stalled {
        let shared: Option<bool> = sqlx::query_scalar(
            "SELECT bool_or(o.status<>'completed') FROM downloads d JOIN downloads o ON o.download_client_id=d.download_client_id
             AND o.external_id=d.external_id AND o.id<>d.id AND o.status<>'failed' WHERE d.id=$1",
        )
        .bind(claim.id)
        .fetch_one(pool)
        .await
        .map_err(database)?;
        return match shared {
            Some(true) => Err(error(
                StatusCode::CONFLICT,
                "Another download is using the same job, so nothing was changed.",
            )),
            Some(false) => Ok(Removal::Nothing),
            None => discard(claim, automatic, Next::Block).await,
        };
    }
    // The monitor may have seen it move while this waited.
    let still: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM downloads WHERE id=$1 AND status='downloading' AND nzb_info @> '{\"stalled\":true}'::jsonb)",
    )
    .bind(claim.id)
    .fetch_one(pool)
    .await
    .map_err(database)?;
    if !still {
        return Err(error(
            StatusCode::CONFLICT,
            "This download is moving again, so nothing was changed.",
        ));
    }
    let removal = discard(claim, automatic, Next::Block).await?;
    let mut text = format!(
        "Stalled: no progress for {}.",
        reason::duration(claim.idle.unwrap_or_default())
    );
    if let Some(hint) = &claim.reason {
        text = format!("{text} {hint}");
    }
    let mut tx = pool.begin().await.map_err(database)?;
    sqlx::query(
        "UPDATE downloads SET status='failed',error_message=$2,completed_at=now(),updated_at=now(),eta_seconds=NULL,
         nzb_info=nzb_info-'idle'-'stalled'-'hint' WHERE id=$1",
    )
    .bind(claim.id)
    .bind(&text)
    .execute(&mut *tx)
    .await
    .map_err(database)?;
    sqlx::query("INSERT INTO history(event_type,source_title,download_id,movie_id,tv_show_id,episode_id,album_id,book_id,data,created_at)
         SELECT 'download_failed',title,id,movie_id,tv_show_id,episode_id,album_id,book_id,jsonb_build_object('error',$2::text),now() FROM downloads WHERE id=$1")
        .bind(claim.id).bind(&text).execute(&mut *tx).await.map_err(database)?;
    tx.commit().await.map_err(database)?;
    claim.reason = Some(text);
    Ok(removal)
}

/// What happens after a failed job was looked up in its client.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    /// The release is blocked and must not finish.
    Block,
    /// The same release is sent again.
    Repeat,
    /// Another release of the same title is sent. This job stays as it is.
    Other,
}

/// Before a title that failed is sent to the same client again: makes way if it is the
/// `same` release. An error means that nothing may be sent, because the client is working
/// on the old job, someone paused it or nobody can tell.
pub async fn make_way(pool: &PgPool, id: Uuid, same: bool) -> Result<(), Error> {
    let _guard = tokio::time::timeout(Duration::from_secs(30), BUSY.lock())
        .await
        .map_err(|_| occupied())?;
    let row: Option<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(job) FROM (SELECT d.id,d.title,false AS stalled,d.external_id,
           c.name AS client,c.type AS kind,c.enabled,c.settings
         FROM downloads d JOIN download_clients c ON c.id=d.download_client_id WHERE d.id=$1 AND d.status='failed') job",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(database)?;
    let job: Claim = row
        .and_then(|row| serde_json::from_value(row).ok())
        .ok_or_else(|| {
            error(
                StatusCode::CONFLICT,
                "The failed download changed, so nothing was sent.",
            )
        })?;
    let next = if same { Next::Repeat } else { Next::Other };
    discard(&job, true, next).await.map(|_| ())
}

/// Looks before and after, because clients accept commands that do nothing.
async fn discard(claim: &Claim, automatic: bool, next: Next) -> Result<Removal, Error> {
    let again = next != Next::Block;
    let Some(external) = &claim.external_id else {
        return Ok(Removal::Nothing);
    };
    let conflict = |text: String| error(StatusCode::CONFLICT, &text);
    let (Some(kind), Some(settings)) = (&claim.kind, &claim.settings) else {
        // It failed before the client was deleted. Only a person can know more.
        if claim.stalled || automatic {
            return Err(conflict(
                "Its download client is no longer set up, so nothing was changed.".into(),
            ));
        }
        return Ok(Removal::Unchecked);
    };
    let client = claim.client.as_deref().unwrap_or("The download client");
    if claim.enabled != Some(true) {
        return Err(conflict(format!(
            "{client} is switched off, so nobody can check this download. Nothing was changed."
        )));
    }
    let silent = |_| {
        error(
            StatusCode::BAD_GATEWAY,
            &format!(
                "{client} did not answer, so nothing was changed. Check that it is reachable and try again."
            ),
        )
    };
    let mut remote = Remote::new(kind, settings).map_err(silent)?;
    remote.login().await.map_err(silent)?;
    let place = remote
        .place(external, &claim.title, again)
        .await
        .map_err(silent)?;
    let moving = || {
        conflict(format!(
            "{client} is working on this release again or finished it, so nothing was changed."
        ))
    };
    let paused = || {
        conflict(format!(
            "{client} shows this release as paused, so nothing was changed. Resume it there to continue."
        ))
    };
    if again
        && (place == Place::Held
            || place == Place::Failed
                && remote.stopped(external).await.map_err(silent)? == Some(true))
    {
        return Err(paused());
    }
    match (place, claim.stalled) {
        (Place::Running, false) => return Err(moving()),
        (Place::Finished, false) if again => return Err(moving()),
        (Place::Missing | Place::Finished | Place::Failed, true) => {
            return Err(conflict(format!(
                "This download just ended or left {client}, so nothing was changed. Check the refreshed list."
            )));
        }
        (Place::Missing, false) => return Ok(Removal::Missing),
        (Place::Finished | Place::Failed, false) if remote.keeps_jobs() => {
            return Ok(Removal::Kept);
        }
        // Usenet clients take the same release twice. Torrent clients refuse a second copy,
        // but find the data again after the old job is gone.
        (Place::Failed, false) if next == Next::Other || again && kind == "sabnzbd" => {
            return Ok(Removal::Kept);
        }
        (Place::Held, _) if remote.keeps_jobs() => return Ok(Removal::Paused),
        _ => {}
    }
    // A failed command may still have worked, and a successful one may have done nothing.
    if remote
        .discard(external, matches!(place, Place::Finished | Place::Failed))
        .await
        .is_err()
    {
        tracing::warn!(id=%claim.id,"The download client rejected a removal");
    }
    for wait in [0, 500, 1500] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        match remote.place(external, &claim.title, again).await {
            Ok(Place::Missing) if !remote.keeps_jobs() => return Ok(Removal::Removed),
            Ok(Place::Held) if remote.keeps_jobs() => return Ok(Removal::Paused),
            _ => {}
        }
    }
    Err(error(
        StatusCode::BAD_GATEWAY,
        &format!(
            "{client} did not confirm that this download stopped, so no other release was started. Check it there."
        ),
    ))
}

/// Ends an attempt and notes its outcome on the row. A replaced failure is archived, which
/// can be undone from the Failed list.
pub async fn settle(
    pool: &PgPool,
    id: Uuid,
    outcome: Value,
    replaced: bool,
) -> Result<(), sqlx::Error> {
    let sql = format!(
        "UPDATE downloads d SET nzb_info={OBJECT}-'replacing'||jsonb_build_object('recovery',$2::jsonb)
         ||CASE WHEN $3 THEN '{{\"archivedFailure\":true}}'::jsonb ELSE '{{}}'::jsonb END WHERE id=$1"
    );
    sqlx::query(&sql)
        .bind(id)
        .bind(outcome)
        .bind(replaced)
        .execute(pool)
        .await?;
    Ok(())
}

/// Failures another release can fix. A full disk or an unreachable service would only
/// block good releases one after the other, so those wait for the operator.
const DUE: &str = concat!(
    include_str!("classified.sql"),
    "SELECT d.id FROM classified d
WHERE NOT d.archived AND NOT coalesce(d.nzb_info ? 'replacing',false)
  AND coalesce(d.nzb_info->'recovery'->>'outcome','')<>'unconfirmed'
  -- The client did not confirm the last attempt. Ask again, but not every minute.
  AND NOT (coalesce(d.nzb_info->'recovery'->>'outcome','')='kept'
    AND to_timestamp((d.nzb_info->'recovery'->>'at')::float8)>now()-make_interval(mins=>$2))
  AND num_nonnulls(d.movie_id,d.episode_id,d.album_id,d.book_id)=1
  AND (d.stalled OR (d.status='failed' AND d.severity<>'info'
    AND d.completed_at>=to_timestamp($1) AND d.completed_at<now()-make_interval(mins=>$2)
    AND d.error_message ~* '^stalled|crc|par2|repair|unpack|extract|damaged|corrupt|password|encrypt|not-complete|cannot be completed|incomplete|missing articles|not on your server|out of retention|no valid duration|no (video|audio|book) files'
    AND d.error_message !~* 'disk|space|write error|permission|denied|read-only|script|filesystem|could not move|timed out|timeout|connection|fetch'
    AND d.error_message !~* $4))
  AND NOT EXISTS (SELECT 1 FROM app_settings p WHERE p.key='retryPause:'||coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id))
  -- Upgrades have their own schedule, and a present file needs no rescue.
  AND NOT EXISTS (SELECT 1 FROM movie_files WHERE movie_id=d.movie_id)
  AND NOT EXISTS (SELECT 1 FROM episode_files WHERE episode_id=d.episode_id)
  AND NOT EXISTS (SELECT 1 FROM track_files WHERE album_id=d.album_id)
  AND NOT EXISTS (SELECT 1 FROM book_files WHERE book_id=d.book_id)
  AND NOT EXISTS (SELECT 1 FROM downloads o WHERE o.id<>d.id AND o.status IN ('queued','downloading','paused','importing')
    AND (o.movie_id=d.movie_id OR o.episode_id=d.episode_id OR o.album_id=d.album_id OR o.book_id=d.book_id))
  AND NOT EXISTS (SELECT 1 FROM history h WHERE h.data @> '{\"automatic\":true}'::jsonb
    AND h.created_at>now()-make_interval(mins=>$2)
    AND (h.movie_id=d.movie_id OR h.episode_id=d.episode_id OR h.album_id=d.album_id OR h.book_id=d.book_id))
  AND (SELECT count(*) FROM history h WHERE h.data @> '{\"automatic\":true}'::jsonb
    AND h.created_at>now()-interval '30 days'
    AND (h.movie_id=d.movie_id OR h.episode_id=d.episode_id OR h.album_id=d.album_id OR h.book_id=d.book_id)) < $3
ORDER BY coalesce(d.completed_at,d.updated_at),d.id LIMIT 1"
);

/// The next download an automatic retry may replace, if any.
pub async fn due(pool: &PgPool, config: &Recovery) -> Result<Option<Uuid>, sqlx::Error> {
    let (true, Some(since)) = (config.auto_retry, config.enabled_at) else {
        return Ok(None);
    };
    sqlx::query_scalar(DUE)
        .bind(since)
        .bind(config.delay_minutes as i32)
        .bind(i64::from(config.max_attempts))
        .bind(STORAGE)
        .fetch_optional(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, body::Bytes, http::Uri, routing::any};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// What a client lists, before and after it gets a command, and how it answers one.
    struct Case {
        kind: &'static str,
        stalled: bool,
        before: Value,
        answer: (u16, Value),
        after: Value,
        expected: Result<Removal, StatusCode>,
        commands: usize,
    }

    /// Runs one attempt against a client that behaves as described.
    async fn run(case: Case) {
        let sent = Arc::new(Mutex::new(Vec::<String>::new()));
        let (seen, answer) = (sent.clone(), case.answer.clone());
        let (before, after) = (case.before.clone(), case.after.clone());
        let mock = Router::new().fallback(any(move |uri: Uri, body: Bytes| {
            let request = format!("{uri} {}", String::from_utf8_lossy(&body));
            let list = if seen.lock().unwrap().is_empty() {
                &before
            } else {
                &after
            };
            let has = |text: &str| request.contains(text);
            let ok = |v: Value| (StatusCode::OK, [("set-cookie", "SID=1")], Json(v));
            let reply = if has("auth/login") {
                ok(json!("Ok."))
            } else if has("name=") || has("editqueue") || has("torrents/delete") {
                assert!(!has("del_files=1") && !has("deleteFiles=true") && !has("Delete\""));
                seen.lock().unwrap().push(request);
                let (status, value) = answer.clone();
                (
                    StatusCode::from_u16(status).unwrap(),
                    [("set-cookie", "SID=1")],
                    Json(value),
                )
            } else if has("mode=queue") {
                ok(json!({"queue":{"slots":list["queue"]}}))
            } else if has("mode=history") {
                ok(json!({"history":{"slots":list["history"]}}))
            } else if has("listgroups") {
                ok(json!({"result":list["queue"]}))
            } else if has("jsonrpc") {
                ok(json!({"result":list["history"]}))
            } else {
                ok(list["queue"].clone())
            };
            async move { reply }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let claim: Claim = serde_json::from_value(json!({
            "id":Uuid::nil(),"title":"River.2024: WEB-ONE","stalled":case.stalled,"external_id":"7",
            "client":"Attic","kind":case.kind,"enabled":true,
            "settings":{"host":"127.0.0.1","port":port,"apiKey":"k","username":"u","password":"p"}
        }))
        .unwrap();
        let result = discard(&claim, false, Next::Block).await;
        server.abort();
        let label = format!(
            "{} stalled={} {} -> {:?} {}",
            case.kind, case.stalled, case.before, case.answer, case.after
        );
        assert_eq!(result.map_err(|(code, _)| code), case.expected, "{label}");
        assert_eq!(sent.lock().unwrap().len(), case.commands, "{label}");
    }

    #[tokio::test]
    async fn only_a_fresh_listing_proves_that_a_job_stopped() {
        let none = json!({"queue":[],"history":[]});
        let sab = |id: &str, name: &str, status: &str| {
            let slot = json!([{"nzo_id":id,"filename":name,"name":name,"status":status}]);
            if ["Failed", "Completed", "Extracting"].contains(&status) {
                json!({"queue":[],"history":slot})
            } else {
                json!({"queue":slot,"history":[]})
            }
        };
        let loading = sab("7", "River.2024_ WEB-ONE", "Downloading");
        let broken = sab("7", "River.2024_ WEB-ONE", "Failed");
        // 46 articles, 6 done and `active` connections that hang.
        let group = |status: &str, paused: u64, active: u64| {
            json!({"history":[],"queue":[{"NZBID":7,"Status":status,"ActiveDownloads":active,
                "RemainingSizeHi":1,"RemainingSizeLo":4120000,"PausedSizeHi":paused,"PausedSizeLo":4120000,
                "TotalArticles":46,"SuccessArticles":6,"FailedArticles":0,"RemainingParCount":0}]})
        };
        let ended = |status: &str| json!({"queue":[],"history":[{"NZBID":7,"Status":status}]});
        let torrent = |state: &str| json!({"queue":[{"hash":"7","state":state,"progress":0.4}]});
        let yes = || (200, json!({"status":true}));
        let done = || (200, json!({"result":true}));
        let empty = || (200, json!(""));
        let unsure = Err(StatusCode::BAD_GATEWAY);
        let changed = Err(StatusCode::CONFLICT);
        let case =
            |kind, stalled, before: &Value, answer, after: &Value, expected, commands| Case {
                kind,
                stalled,
                before: before.clone(),
                answer,
                after: after.clone(),
                expected,
                commands,
            };
        let sabnzbd = |stalled, before, answer, after, expected, commands| {
            case(
                "sabnzbd", stalled, before, answer, after, expected, commands,
            )
        };
        let nzbget = |stalled, before, answer, after, expected, commands| {
            case("nzbget", stalled, before, answer, after, expected, commands)
        };
        let qbit = |stalled, before, answer, after, expected, commands| {
            case(
                "qbittorrent",
                stalled,
                before,
                answer,
                after,
                expected,
                commands,
            )
        };
        let refused = || (200, json!({"status":false,"error":"no"}));
        let removed = Ok(Removal::Removed);
        let cases = [
            sabnzbd(true, &loading, yes(), &none, removed, 1),
            sabnzbd(false, &broken, yes(), &none, removed, 1),
            // Accepted or refused with HTTP 200, but the job is still there.
            sabnzbd(true, &loading, yes(), &loading, unsure, 1),
            sabnzbd(true, &loading, refused(), &loading, unsure, 1),
            sabnzbd(false, &broken, yes(), &broken, unsure, 1),
            sabnzbd(false, &broken, refused(), &broken, unsure, 1),
            // An error after the command worked, as after a timeout.
            sabnzbd(true, &loading, (500, json!({})), &none, removed, 1),
            // It finished downloading in the meantime and is being unpacked.
            sabnzbd(
                true,
                &loading,
                refused(),
                &sab("7", "x", "Extracting"),
                unsure,
                1,
            ),
            sabnzbd(true, &broken, yes(), &none, changed, 0),
            sabnzbd(true, &none, yes(), &none, changed, 0),
            // Someone pressed Retry in SABnzbd, which gives the job a new ID.
            sabnzbd(
                false,
                &sab("8", "River.2024_ WEB-ONE", "Queued"),
                yes(),
                &none,
                changed,
                0,
            ),
            sabnzbd(
                false,
                &sab("8", "River.2024_ WEB-ONE", "Completed"),
                yes(),
                &none,
                changed,
                0,
            ),
            sabnzbd(
                false,
                &sab("8", "River.2024_ WEB-ONE", "Failed"),
                yes(),
                &none,
                Ok(Removal::Missing),
                0,
            ),
            sabnzbd(
                false,
                &sab("8", "Another.Film", "Queued"),
                yes(),
                &none,
                Ok(Removal::Missing),
                0,
            ),
            nzbget(
                true,
                &group("DOWNLOADING", 0, 4),
                done(),
                &group("PAUSED", 1, 0),
                Ok(Removal::Paused),
                1,
            ),
            nzbget(
                true,
                &group("DOWNLOADING", 0, 4),
                done(),
                &group("DOWNLOADING", 1, 4),
                Ok(Removal::Paused),
                1,
            ),
            // The open connections could still complete it.
            nzbget(
                true,
                &group("DOWNLOADING", 0, 40),
                done(),
                &group("DOWNLOADING", 1, 40),
                unsure,
                1,
            ),
            nzbget(
                true,
                &group("DOWNLOADING", 0, 4),
                done(),
                &group("DOWNLOADING", 0, 4),
                unsure,
                1,
            ),
            nzbget(
                true,
                &group("DOWNLOADING", 0, 4),
                (200, json!({"result":false})),
                &group("QUEUED", 0, 0),
                unsure,
                1,
            ),
            nzbget(
                true,
                &group("DOWNLOADING", 0, 4),
                done(),
                &ended("SUCCESS/ALL"),
                unsure,
                1,
            ),
            nzbget(
                false,
                &ended("FAILURE/PAR"),
                done(),
                &none,
                Ok(Removal::Kept),
                0,
            ),
            nzbget(false, &group("QUEUED", 0, 0), done(), &none, changed, 0),
            qbit(
                true,
                &torrent("stalledDL"),
                empty(),
                &json!({"queue":[]}),
                removed,
                1,
            ),
            qbit(
                false,
                &torrent("error"),
                empty(),
                &json!({"queue":[]}),
                removed,
                1,
            ),
            // qBittorrent answers 200 for torrents it does not know.
            qbit(
                true,
                &torrent("stalledDL"),
                empty(),
                &torrent("stalledDL"),
                unsure,
                1,
            ),
            qbit(
                true,
                &torrent("stalledDL"),
                (403, json!("")),
                &torrent("stalledDL"),
                unsure,
                1,
            ),
            qbit(
                false,
                &torrent("stalledDL"),
                empty(),
                &json!({"queue":[]}),
                changed,
                0,
            ),
        ];
        let runs: Vec<_> = cases.into_iter().map(|c| tokio::spawn(run(c))).collect();
        for run in runs {
            run.await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_retry_only_clears_failed_torrents() {
        let torrent = |state: &str, progress: f64| json!({"queue":[{"hash":"7","state":state,"progress":progress}]});
        for (state, progress) in [
            ("uploading", 1.),
            ("stoppedUP", 1.),
            ("stoppedDL", 0.4),
            ("pausedDL", 0.4),
            ("downloading", 0.4),
            ("checkingDL", 0.4),
            ("checkingResumeData", 0.),
            ("moving", 1.),
            ("unknown", 0.4),
        ] {
            let list = torrent(state, progress)["queue"].clone();
            let mock = Router::new().fallback(any(move |uri: Uri| {
                let list = list.clone();
                async move {
                    let path = uri.path().to_owned();
                    assert!(path.ends_with("login") || path.ends_with("info"), "{path}");
                    ([("set-cookie", "SID=1")], Json(list))
                }
            }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
            let claim: Claim = serde_json::from_value(json!({
                "id":Uuid::nil(),"title":"River","stalled":false,"external_id":"7","client":"Attic",
                "kind":"qbittorrent","enabled":true,"settings":{"host":"127.0.0.1","port":port}
            }))
            .unwrap();
            let result = discard(&claim, true, Next::Repeat)
                .await
                .map_err(|(code, _)| code);
            assert_eq!(result, Err(StatusCode::CONFLICT), "{state}");
            server.abort();
        }
    }

    #[tokio::test]
    async fn a_client_nobody_can_ask_is_never_assumed_to_have_stopped() {
        let ask = async |stalled, automatic, extra: Value| {
            let mut claim =
                json!({"id":Uuid::nil(),"title":"River","stalled":stalled,"external_id":"7"});
            claim
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let claim = serde_json::from_value(claim).unwrap();
            discard(&claim, automatic, Next::Block)
                .await
                .map_err(|(code, _)| code)
        };
        let off = json!({"kind":"sabnzbd","enabled":false,"settings":{}});
        let down =
            json!({"kind":"sabnzbd","enabled":true,"settings":{"host":"127.0.0.1","port":1}});
        for (stalled, automatic) in [(true, false), (true, true), (false, false), (false, true)] {
            assert_eq!(
                ask(stalled, automatic, off.clone()).await,
                Err(StatusCode::CONFLICT)
            );
            assert_eq!(
                ask(stalled, automatic, down.clone()).await,
                Err(StatusCode::BAD_GATEWAY)
            );
            let deleted = ask(stalled, automatic, json!({})).await;
            if stalled || automatic {
                assert_eq!(deleted, Err(StatusCode::CONFLICT));
            } else {
                assert_eq!(deleted, Ok(Removal::Unchecked));
            }
        }
    }
}
