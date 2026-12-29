use crate::{
    Error,
    client::{Action, PROCESSING, Remote, Update},
    database, error,
    recovery::Recovery,
};
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use sqlx::PgPool;
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static STARTED: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static LAST_TIME: AtomicU64 = AtomicU64::new(0);
static LAST_SUCCESS: AtomicBool = AtomicBool::new(false);

pub fn monitor_status() -> Value {
    let last = LAST_TIME.load(Ordering::Acquire);
    let status = if LAST_SUCCESS.load(Ordering::Relaxed) {
        "success"
    } else {
        "failed"
    };
    json!({
        "id":"download-monitor","name":"Download monitor","type":"download_monitor",
        "intervalSeconds":30,"enabled":STARTED.load(Ordering::Relaxed),"paused":PAUSED.load(Ordering::Relaxed),
        "isRunning":BUSY.try_lock().is_err(),
        "lastFinishedMs":(last>0).then_some(last),"lastDurationMs":(last>0).then(||LAST_MS.load(Ordering::Relaxed)),
        "lastStatus":(last>0).then_some(status)
    })
}
pub fn pause_monitor(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed)
}
pub async fn refresh_now(pool: &PgPool) -> Result<(), StatusCode> {
    refresh(pool).await.map_err(|(code, _)| code)
}

use tokio::sync::Mutex;
use uuid::Uuid;

// Serialize polling and user-initiated changes in this worker. Never hold a
// database connection across a remote call.
// Only publish client identifiers from a completed poll. Never expose remote responses.
static UNREACHABLE: Mutex<Vec<Uuid>> = Mutex::const_new(Vec::new());
pub(super) async fn unreachable() -> Vec<Uuid> {
    UNREACHABLE.lock().await.clone()
}

pub(super) static BUSY: Mutex<()> = Mutex::const_new(());
pub(super) fn occupied() -> Error {
    error(
        StatusCode::CONFLICT,
        "A download client update is in progress",
    )
}
fn inaccessible() -> Error {
    error(
        StatusCode::BAD_GATEWAY,
        "Download client unavailable or action rejected",
    )
}

pub async fn run(pool: PgPool) {
    STARTED.store(true, Ordering::Relaxed);
    loop {
        let paused = PAUSED.load(Ordering::Relaxed);
        tokio::select! {
            _ = pool.close_event()=>break,
            result = refresh(&pool), if !paused=>if let Err((status,_))=result{
                tracing::warn!(%status,"Download status refresh did not finish")
            },
            _ = tokio::time::sleep(Duration::from_secs(30)), if paused => continue
        }
        tokio::select! {
            _ = pool.close_event()=>break,
            _ = tokio::time::sleep(Duration::from_secs(30))=>()
        }
    }
    STARTED.store(false, Ordering::Relaxed);
}

pub(super) async fn refresh(pool: &PgPool) -> Result<(), Error> {
    let _guard = BUSY.try_lock().map_err(|_| occupied())?;
    let started = Instant::now();
    let result = refresh_clients(pool).await;
    LAST_MS.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
    LAST_SUCCESS.store(result.is_ok(), Ordering::Relaxed);
    LAST_TIME.store(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        Ordering::Release,
    );
    result
}

async fn refresh_clients(pool: &PgPool) -> Result<(), Error> {
    let clients:Vec<(Uuid,String,Value)>=sqlx::query_as("SELECT id,type,settings FROM download_clients c
            WHERE enabled AND EXISTS(SELECT 1 FROM downloads WHERE download_client_id=c.id AND external_id IS NOT NULL AND status IN ('queued','paused','downloading')) ORDER BY priority")
        .fetch_all(pool).await.map_err(database)?;
    // Nobody watches a disabled client, so its last verdict no longer holds.
    sqlx::query("UPDATE downloads d SET nzb_info=nzb_info-'stalled' WHERE nzb_info @> '{\"stalled\":true}'::jsonb
            AND status IN ('queued','paused','downloading')
            AND NOT EXISTS(SELECT 1 FROM download_clients c WHERE c.id=d.download_client_id AND c.enabled)")
        .execute(pool).await.map_err(database)?;
    let limit = Recovery::load(pool)
        .await
        .map_err(database)?
        .stall_seconds();
    let mut failed = false;
    let mut outages = Vec::new();
    for (id, kind, settings) in clients {
        if let Err((status, _)) = poll(pool, id, &kind, &settings, limit).await {
            tracing::warn!(%status,%id,"Download client refresh failed");
            if status == StatusCode::BAD_GATEWAY {
                outages.push(id);
                // An unreachable client says nothing about its transfers.
                sqlx::query("UPDATE downloads SET nzb_info=nzb_info-'stalled' WHERE download_client_id=$1 AND nzb_info @> '{\"stalled\":true}'::jsonb")
                    .bind(id).execute(pool).await.map_err(database)?;
            }
            failed = true;
        }
    }
    *UNREACHABLE.lock().await = outages;
    if failed {
        return Err(inaccessible());
    }
    Ok(())
}

/// A tracked job as last stored: ID, client ID, version, progress, bytes left, idle time and
/// whether it was paused.
type Tracked = (
    Uuid,
    String,
    Option<String>,
    Option<f64>,
    Option<i64>,
    Option<Value>,
    bool,
);

async fn poll(
    pool: &PgPool,
    id: Uuid,
    kind: &str,
    settings: &Value,
    limit: Option<i64>,
) -> Result<(), Error> {
    // Poll only jobs we already own and never adopt unrelated remote downloads.
    let tracked:Vec<Tracked>=sqlx::query_as("SELECT id,external_id,updated_at::text,progress::float8,remaining_bytes,nzb_info->'idle',status='paused' FROM downloads WHERE download_client_id=$1 AND external_id IS NOT NULL AND status IN ('queued','paused','downloading')")
        .bind(id).fetch_all(pool).await.map_err(database)?;
    let mut remote = Remote::new(kind, settings).map_err(|_| inaccessible())?;
    remote.login().await.map_err(|_| inaccessible())?;
    let mut updates = remote.updates().await.map_err(|_| inaccessible())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    for (job, external, version, progress, remaining, idle, paused) in tracked {
        if let Some(update) = updates
            .iter_mut()
            .find(|u| u.id == external && !external.is_empty() && u.status != PROCESSING)
        {
            let failed = update.status == "failed";
            if failed && remote.torrents() {
                // A failure does not undo a pause. As a failed download it would be retried.
                let stopped = remote.stopped(&external).await.ok().flatten();
                if stopped.unwrap_or(paused) {
                    update.status = "paused";
                } else if let Some(text) = remote.file_error(&external, now).await {
                    update.reason = Some(text);
                }
            }
            let still = progress.is_some_and(|p| (p - update.progress).abs() < 0.006)
                && remaining == update.remaining;
            let state = idle_state(update, still, idle.as_ref(), now, limit);
            persist(pool, job, id, version, update, failed, state).await?;
        } else {
            // Neither queued nor finished: the client is still post-processing it.
            sqlx::query("UPDATE downloads SET nzb_info=nzb_info-'idle'-'stalled'-'hint' WHERE id=$1 AND jsonb_typeof(nzb_info)='object' AND nzb_info ? 'idle'")
                .bind(job).execute(pool).await.map_err(database)?;
        }
    }
    Ok(())
}

/// Longest gap between two polls that still counts as watching a transfer.
const GAP: i64 = 90;

/// Adds up the time a transfer was seen downloading without receiving anything.
/// Time nobody watched, such as an outage or a restart, never counts.
fn idle_state(
    update: &Update,
    still: bool,
    before: Option<&Value>,
    now: i64,
    limit: Option<i64>,
) -> Value {
    if !update.moving {
        return json!({});
    }
    let number = |key: &str| before.and_then(|v| v[key].as_i64());
    let seconds = match (still, number("seconds"), number("at")) {
        (true, Some(seconds), Some(at)) => seconds + (now - at).clamp(0, GAP),
        _ => 0,
    };
    let mut state = json!({"idle":{"seconds":seconds,"at":now}});
    if limit.is_some_and(|limit| seconds >= limit) {
        state["stalled"] = json!(true);
        if let Some(hint) = &update.reason {
            state["hint"] = json!(hint);
        }
    }
    state
}

async fn persist(
    pool: &PgPool,
    job: Uuid,
    client: Uuid,
    version: Option<String>,
    update: &Update,
    failed: bool,
    state: Value,
) -> Result<(), Error> {
    let mut tx = pool.begin().await.map_err(database)?;
    let changed=sqlx::query_as::<_,(String,Option<String>)>("UPDATE downloads SET status=$1,
            progress=CASE WHEN $1='importing' THEN 100 ELSE $2::float8::numeric END,
            remaining_bytes=CASE WHEN $1='importing' THEN 0 ELSE $3 END,
            eta_seconds=$4,updated_at=now(),
            completed_at=CASE WHEN $1 IN ('importing','failed') THEN now() ELSE completed_at END,
            output_path=CASE WHEN $1='importing' THEN coalesce($5,output_path) ELSE output_path END,
            error_message=CASE WHEN $12 THEN $10 END,
            nzb_info=(CASE WHEN jsonb_typeof(nzb_info)='object' THEN nzb_info ELSE '{}'::jsonb END)-'idle'-'stalled'-'hint'
              -(CASE WHEN $11::jsonb ? 'stalled' THEN 'idle' ELSE 'recovery' END)||$11
          WHERE id=$6 AND download_client_id=$7 AND external_id=$8 AND updated_at::text IS NOT DISTINCT FROM $9
            AND status IN ('queued','paused','downloading') RETURNING title,media_type")
        .bind(update.status).bind(update.progress).bind(update.remaining).bind(update.eta)
        .bind(&update.output).bind(job).bind(client).bind(&update.id).bind(version)
        .bind(&update.reason).bind(state).bind(failed)
        .fetch_optional(&mut *tx).await.map_err(database)?;
    if changed.is_some() && matches!(update.status, "importing" | "failed") {
        sqlx::query("INSERT INTO history(event_type,source_title,download_id,movie_id,tv_show_id,episode_id,album_id,book_id,data,created_at)
           SELECT $1,title,id,movie_id,tv_show_id,episode_id,album_id,book_id,'{}',now() FROM downloads WHERE id=$2")
            .bind(if update.status=="failed"{"download_failed"}else{"download_completed"})
            .bind(job).execute(&mut *tx).await.map_err(database)?;
    }
    tx.commit().await.map_err(database)?;
    if let Some((title, media_type)) = changed
        && update.status == "importing"
    {
        let notifications = pool.clone();
        let data = json!({"id":job,"title":title,"mediaType":media_type});
        tokio::spawn(async move {
            hamster_integrations::emit(&notifications, "download.completed", data).await;
        });
    }
    Ok(())
}

pub(super) async fn change(pool: &PgPool, id: Uuid, action: Action) -> Result<StatusCode, Error> {
    let _guard = BUSY.try_lock().map_err(|_| occupied())?;
    let (kind,settings,external,status,client):(String,Value,String,String,Uuid)=
        sqlx::query_as("SELECT c.type,c.settings,d.external_id,d.status,c.id FROM downloads d JOIN download_clients c ON c.id=d.download_client_id
            WHERE d.id=$1 AND c.enabled AND d.external_id IS NOT NULL AND d.status IN ('queued','paused','downloading')")
        .bind(id).fetch_optional(pool).await.map_err(database)?
        .ok_or_else(||error(StatusCode::NOT_FOUND,"Active download not found"))?;
    if (action == Action::Resume && status != "paused")
        || (action == Action::Pause && status == "paused")
        || (action == Action::Cancel && kind == "nzbget")
    {
        return Err(error(
            StatusCode::CONFLICT,
            "This action is unavailable for this download",
        ));
    }
    let mut remote = Remote::new(&kind, &settings).map_err(|_| inaccessible())?;
    remote.login().await.map_err(|_| inaccessible())?;
    remote
        .change(&external, action)
        .await
        .map_err(|_| inaccessible())?;
    let sql = match action {
        Action::Pause => "UPDATE downloads SET status='paused',updated_at=now()",
        Action::Resume => "UPDATE downloads SET status='queued',updated_at=now()",
        Action::Cancel => "DELETE FROM downloads",
    };
    let changed = sqlx::query(&format!(
        "{sql} WHERE id=$1 AND external_id=$2 AND download_client_id=$3 AND status=$4"
    ))
    .bind(id)
    .bind(external)
    .bind(client)
    .bind(status)
    .execute(pool)
    .await
    .map_err(database)?;
    if changed.rows_affected() != 1 {
        return Err(error(
            StatusCode::CONFLICT,
            "Queue changed. Refresh to see the current state.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_watched_time_without_progress_counts_as_a_stall() {
        let mut update = Update::new("a", "downloading", 40.);
        update.moving = true;
        update.reason = Some("No peer is sending data.".into());
        let state = |update: &Update, still, before: &Value, now| {
            idle_state(update, still, before.get("idle"), now, Some(120))
        };
        let first = state(&update, true, &json!({}), 1000);
        assert_eq!(first["idle"]["seconds"], 0);
        let second = state(&update, true, &first, 1030);
        assert_eq!(second["idle"]["seconds"], 30);
        // Three hours offline add one poll gap, not three hours.
        let third = state(&update, true, &second, 1030 + 10800);
        assert_eq!(third["idle"]["seconds"], 120);
        assert_eq!(third["stalled"], true);
        assert_eq!(third["hint"], "No peer is sending data.");
        let moved = state(&update, false, &third, 12000);
        assert_eq!(
            (&moved["idle"]["seconds"], &moved["stalled"]),
            (&json!(0), &Value::Null)
        );
        // Detection can be switched off.
        let off = idle_state(&update, true, third.get("idle"), 12000, None);
        assert_eq!(off["stalled"], Value::Null);
        update.moving = false;
        assert_eq!(state(&update, true, &third, 12000), json!({}));
    }
}
