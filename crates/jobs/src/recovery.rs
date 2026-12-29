//! Taking a failed or stalled download out of play. The search crate decides what replaces it.
use crate::{
    Error,
    client::Remote,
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
    settings: Option<Value>,
    external_id: Option<String>,
    idle: Option<i64>,
}

/// What became of the job in the download client.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Removal {
    Removed,
    /// Stopped, but the client offers no way to remove it from here.
    Paused,
    Unsupported,
    Failed,
    /// Hamster never had a job there, or another download uses it.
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
          i.name AS indexer,c.name AS client,c.type AS kind,c.settings,d.external_id,
          (d.nzb_info->'idle'->>'seconds')::bigint AS idle
        FROM held d LEFT JOIN episodes e ON e.id=d.episode_id LEFT JOIN indexers i ON i.id=d.indexer_id
        LEFT JOIN download_clients c ON c.id=d.download_client_id AND c.enabled) claim"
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

/// Removes the job from its client and keeps every file. A stalled download becomes a
/// failed one, but only once the client confirmed: otherwise it could still finish.
pub async fn withdraw(pool: &PgPool, claim: &mut Claim) -> Result<Removal, Error> {
    let guard = tokio::time::timeout(Duration::from_secs(30), BUSY.lock()).await;
    if !claim.stalled {
        if guard.is_err() {
            return Ok(Removal::Failed);
        }
        let shared: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM downloads d JOIN downloads o ON o.download_client_id=d.download_client_id
             AND o.external_id=d.external_id AND o.id<>d.id AND o.status<>'failed' WHERE d.id=$1)",
        )
        .bind(claim.id)
        .fetch_one(pool)
        .await
        .map_err(database)?;
        return Ok(if shared {
            Removal::Nothing
        } else {
            discard(claim).await.unwrap_or(Removal::Failed)
        });
    }
    let _guard = guard.map_err(|_| occupied())?;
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
    let removal = discard(claim).await.map_err(|()| {
        error(
            StatusCode::BAD_GATEWAY,
            "The download client did not remove the stalled download, so nothing was changed. Check that it is reachable and try again.",
        )
    })?;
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

async fn discard(claim: &Claim) -> Result<Removal, ()> {
    let (Some(kind), Some(settings), Some(external)) =
        (&claim.kind, &claim.settings, &claim.external_id)
    else {
        return Ok(Removal::Nothing);
    };
    let mut remote = Remote::new(kind, settings).map_err(|_| ())?;
    remote.login().await.map_err(|_| ())?;
    let removed = remote
        .discard(external, !claim.stalled)
        .await
        .map_err(|_| ())?;
    Ok(if removed {
        Removal::Removed
    } else if claim.stalled {
        Removal::Paused
    } else {
        Removal::Unsupported
    })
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
  AND num_nonnulls(d.movie_id,d.episode_id,d.album_id,d.book_id)=1
  AND (d.stalled OR (d.status='failed' AND d.severity<>'info'
    AND d.completed_at>=to_timestamp($1) AND d.completed_at<now()-make_interval(mins=>$2)
    AND d.error_message ~* '^stalled|crc|par2|repair|unpack|extract|damaged|corrupt|password|encrypt|not-complete|cannot be completed|incomplete|missing articles|not on your server|out of retention|no valid duration|no (video|audio|book) files'
    AND d.error_message !~* 'disk|space|write error|permission|denied|read-only|script|filesystem|could not move|timed out|timeout|connection|fetch'))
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
        .fetch_optional(pool)
        .await
}
