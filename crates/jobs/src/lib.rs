//! Cached activity plus explicitly enabled polling of configured download clients.
pub mod client;
mod maintenance;
mod monitor;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use hamster_auth::User;
pub use monitor::{monitor_status, pause_monitor, refresh_now, run};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/queue", get(queue))
        .route("/queue/debug", get(maintenance::debug))
        .route("/queue/clear-failed", post(maintenance::archive))
        .route("/queue/archive-failures", post(maintenance::archive_all))
        .route("/queue/deduplicate", post(maintenance::deduplicate))
        .route("/queue/completed", get(completed))
        .route("/queue/failed", get(failed))
        .route("/queue/history", get(queue_history))
        .route("/activity/counts", get(counts))
        .route("/history", get(history))
        .route("/history/summary", get(summary))
        .route("/queue/refresh", post(refresh))
        .route("/queue/{id}/pause", post(pause))
        .route("/queue/{id}/resume", post(resume))
        .route("/queue/{id}", delete(cancel))
}
type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn error(status: StatusCode, message: &str) -> Error {
    (status, Json(json!({"error":message})))
}
fn database(e: sqlx::Error) -> Error {
    tracing::error!(%e,"activity query failed");
    error(StatusCode::INTERNAL_SERVER_ERROR, "Activity unavailable")
}
fn admin(user: User) -> Result<(), Error> {
    if user.is_admin {
        Ok(())
    } else {
        Err(error(
            StatusCode::FORBIDDEN,
            "Administrator access required",
        ))
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filter {
    page: Option<i32>,
    limit: Option<i32>,
    status: Option<String>,
    severity: Option<String>,
    q: Option<String>,
    event_type: Option<String>,
    days: Option<i32>,
    movie_id: Option<Uuid>,
    tv_show_id: Option<Uuid>,
    episode_id: Option<Uuid>,
    album_id: Option<Uuid>,
    book_id: Option<Uuid>,
}
impl Filter {
    fn limit(&self) -> i64 {
        self.limit.unwrap_or(50).clamp(1, 200).into()
    }
    fn page(&self) -> i64 {
        self.page.unwrap_or(1).max(1).into()
    }
    fn offset(&self) -> i64 {
        (self.page() - 1) * self.limit()
    }
    fn response(&self, total: i64, data: Value) -> Json<Value> {
        Json(
            json!({"data":data,"meta":{"total":total,"perPage":self.limit(),"currentPage":self.page(),"lastPage":((total+self.limit()-1)/self.limit()).max(1)}}),
        )
    }
}
const ACTIVE: &[&str] = &["queued", "downloading", "paused"];
const ROWS: &str = concat!(
    include_str!("classified.sql"),
    include_str!("filtered.sql"),
    include_str!("queue.sql")
);
const COUNTS: &str = concat!(
    include_str!("classified.sql"),
    "
SELECT json_build_object(
 'unreachable',(SELECT coalesce(json_agg(json_build_object('name',name,'type',type) ORDER BY priority,name),'[]'::json)
    FROM download_clients WHERE enabled AND id=ANY($1::uuid[])),
 'active',count(*) FILTER(WHERE status IN ('queued','downloading','paused')),
 'failed',count(*) FILTER(WHERE severity='error' AND NOT archived),
 'archived',count(*) FILTER(WHERE archived),
 'failedRoutine',count(*) FILTER(WHERE severity IN ('info','warning') AND NOT archived),
 'importing',count(*) FILTER(WHERE status='importing'),
 'stuckImporting',count(*) FILTER(WHERE stuck),
 'unmatchedPending',(SELECT count(*) FROM unmatched_files WHERE status='pending')
-- The fence classifies each download once instead of once per FILTER.
) FROM (SELECT status,severity,archived,stuck FROM classified OFFSET 0) c"
);
async fn list(pool: &PgPool, statuses: &[&str], filter: Option<&Filter>) -> Reply {
    let severity = match filter.and_then(|f| f.severity.as_deref()) {
        Some("archived") => "archived",
        Some("attention") => "attention",
        Some("routine") => "routine",
        _ => "all",
    };
    let (total, data): (i64, Value) = sqlx::query_as(ROWS)
        .bind(statuses)
        .bind(severity)
        .bind(statuses == ACTIVE)
        .bind(filter.map(Filter::limit))
        .bind(filter.map(Filter::offset))
        .bind(
            filter
                .and_then(|f| f.q.as_deref())
                .map(str::trim)
                .unwrap_or(""),
        )
        .fetch_one(pool)
        .await
        .map_err(database)?;
    Ok(match filter {
        Some(f) => f.response(total, data),
        None => Json(data),
    })
}
async fn queue(State(pool): State<PgPool>) -> Reply {
    list(&pool, ACTIVE, None).await
}
async fn completed(State(pool): State<PgPool>) -> Reply {
    list(&pool, &["completed", "failed", "importing"], None).await
}
async fn failed(State(pool): State<PgPool>) -> Reply {
    list(&pool, &["failed"], None).await
}
async fn queue_history(State(pool): State<PgPool>, Query(f): Query<Filter>) -> Reply {
    let statuses: &[&str] = match f.status.as_deref() {
        Some("failed") => &["failed"],
        Some("completed") => &["completed"],
        Some("importing") => &["importing"],
        _ => &["completed", "failed"],
    };
    list(&pool, statuses, Some(&f)).await
}
async fn counts(State(pool): State<PgPool>) -> Reply {
    sqlx::query_scalar(COUNTS)
        .bind(monitor::unreachable().await)
        .fetch_one(&pool)
        .await
        .map(Json)
        .map_err(database)
}
async fn history(State(pool): State<PgPool>, Query(f): Query<Filter>) -> Reply {
    let events = f
        .event_type
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| {
            matches!(
                *s,
                "grabbed"
                    | "download_completed"
                    | "download_failed"
                    | "import_completed"
                    | "import_failed"
                    | "deleted"
                    | "renamed"
            )
        })
        .collect::<Vec<_>>();
    let (total, data) = sqlx::query_as(include_str!("history.sql"))
        .bind(events)
        .bind(f.movie_id)
        .bind(f.tv_show_id)
        .bind(f.episode_id)
        .bind(f.album_id)
        .bind(f.book_id)
        .bind(f.limit())
        .bind(f.offset())
        .bind(f.q.as_deref().map(str::trim).unwrap_or(""))
        .fetch_one(&pool)
        .await
        .map_err(database)?;
    Ok(f.response(total, data))
}
async fn summary(State(pool): State<PgPool>, Query(f): Query<Filter>) -> Reply {
    let days = f.days.unwrap_or(7).clamp(1, 36500);
    let summary:Value=sqlx::query_scalar("SELECT coalesce(json_object_agg(event_type,n),'{}'::json) FROM (SELECT event_type,count(*) n FROM history WHERE created_at>=now()-make_interval(days=>$1) GROUP BY event_type) h")
        .bind(days).fetch_one(&pool).await.map_err(database)?;
    Ok(Json(json!({"days":days,"summary":summary})))
}
async fn refresh(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    admin(user)?;
    monitor::refresh(&pool).await?;
    list(&pool, ACTIVE, None).await
}
async fn pause(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    admin(user)?;
    monitor::change(&pool, id, client::Action::Pause).await
}
async fn resume(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    admin(user)?;
    monitor::change(&pool, id, client::Action::Resume).await
}
async fn cancel(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    admin(user)?;
    monitor::change(&pool, id, client::Action::Cancel).await
}
#[cfg(test)]
mod tests;
