//! Cached activity plus explicitly enabled polling of configured download clients.
pub mod client;
mod maintenance;
mod monitor;
mod reason;
pub mod recovery;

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
    artist_id: Option<Uuid>,
    author_id: Option<Uuid>,
    season_number: Option<i32>,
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
 'unreachable',(SELECT coalesce(json_agg(json_build_object('id',id,'name',name,'type',type) ORDER BY priority,name),'[]'::json)
    FROM download_clients WHERE enabled AND id=ANY($1::uuid[])),
 'active',count(*) FILTER(WHERE status IN ('queued','downloading','paused')),
 'failed',count(*) FILTER(WHERE severity='error' AND NOT archived),
 'archived',count(*) FILTER(WHERE archived),
 'failedRoutine',count(*) FILTER(WHERE severity IN ('info','warning') AND NOT archived),
 'importing',count(*) FILTER(WHERE status='importing'),
 'stalled',count(*) FILTER(WHERE stalled),
 'stuckImporting',count(*) FILTER(WHERE stuck),
 'unmatchedPending',(SELECT count(*) FROM unmatched_files WHERE status='pending')
-- The fence classifies each download once instead of once per FILTER.
) FROM (SELECT status,severity,archived,stuck,stalled FROM classified OFFSET 0) c"
);
const SUMMARY: &str = "WITH recent AS (SELECT event_type,count(*) n FROM history
 WHERE created_at>=now()-make_interval(days=>$1)
 -- A fruitless search for a replacement is not another failed download.
 AND NOT (event_type='download_failed' AND coalesce(data @> '{\"retry\":true}'::jsonb,false)) GROUP BY event_type)
 SELECT coalesce(json_object_agg(event_type,n),'{}'::json) FROM recent";

/// Limits a query to the transfers of titles a member requested, without client
/// names or other internals. Bind the user ID at `position` for members only.
pub fn scoped(sql: &str, user: &User, position: u8) -> String {
    if user.is_admin {
        return sql.into();
    }
    let member = include_str!("member.sql").replace("$user", &format!("${position}"));
    // An error still decides a failure's severity, but members can neither read nor search it.
    sql.replacen("WITH ", &member, 1)
        .replace("d.error_message", "NULL::text")
}
/// The scoped query knows no clients. Drop the "Unknown" placeholder it falls back to and
/// what the client, the importer or a recovery attempt said.
fn for_member(mut rows: Value) -> Value {
    for row in rows.as_array_mut().into_iter().flatten() {
        if let Some(row) = row.as_object_mut() {
            for key in [
                "downloadClient",
                "stallHint",
                "recovery",
                "replacing",
                "import",
            ] {
                row.remove(key);
            }
        }
    }
    rows
}
async fn list(pool: &PgPool, user: &User, statuses: &[&str], filter: Option<&Filter>) -> Reply {
    let severity = match filter.and_then(|f| f.severity.as_deref()) {
        Some("archived") => "archived",
        Some("attention") => "attention",
        Some("routine") => "routine",
        _ => "all",
    };
    let sql = scoped(ROWS, user, 7);
    let mut query = sqlx::query_as::<_, (i64, Value)>(&sql)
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
        );
    if !user.is_admin {
        query = query.bind(user.id);
    }
    let (total, mut data) = query.fetch_one(pool).await.map_err(database)?;
    if !user.is_admin {
        data = for_member(data);
    }
    Ok(match filter {
        Some(f) => f.response(total, data),
        None => Json(data),
    })
}
async fn queue(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    list(&pool, &user, ACTIVE, None).await
}
async fn completed(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    list(&pool, &user, &["completed", "failed", "importing"], None).await
}
async fn failed(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    list(&pool, &user, &["failed"], None).await
}
async fn queue_history(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(f): Query<Filter>,
) -> Reply {
    let statuses: &[&str] = match f.status.as_deref() {
        Some("failed") => &["failed"],
        Some("completed") => &["completed"],
        Some("importing") => &["importing"],
        _ => &["completed", "failed"],
    };
    list(&pool, &user, statuses, Some(&f)).await
}
async fn counts(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    let sql = scoped(COUNTS, &user, 2);
    let mut query = sqlx::query_scalar(&sql).bind(monitor::unreachable().await);
    if !user.is_admin {
        query = query.bind(user.id);
    }
    query.fetch_one(&pool).await.map(Json).map_err(database)
}
async fn history(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(f): Query<Filter>,
) -> Reply {
    if f.season_number.is_some() && f.tv_show_id.is_none() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "seasonNumber requires tvShowId",
        ));
    }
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
    // $10 to $12 are the artist, author and season filters.
    let sql = scoped(include_str!("history.sql"), &user, 13);
    let mut query = sqlx::query_as::<_, (i64, Value)>(&sql)
        .bind(events)
        .bind(f.movie_id)
        .bind(f.tv_show_id)
        .bind(f.episode_id)
        .bind(f.album_id)
        .bind(f.book_id)
        .bind(f.limit())
        .bind(f.offset())
        .bind(f.q.as_deref().map(str::trim).unwrap_or(""))
        .bind(f.artist_id)
        .bind(f.author_id)
        .bind(f.season_number);
    if !user.is_admin {
        query = query.bind(user.id);
    }
    let (total, data) = query.fetch_one(&pool).await.map_err(database)?;
    Ok(f.response(total, data))
}
async fn summary(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(f): Query<Filter>,
) -> Reply {
    let days = f.days.unwrap_or(7).clamp(1, 36500);
    let sql = scoped(SUMMARY, &user, 2);
    let mut query = sqlx::query_scalar::<_, Value>(&sql).bind(days);
    if !user.is_admin {
        query = query.bind(user.id);
    }
    let summary = query.fetch_one(&pool).await.map_err(database)?;
    Ok(Json(json!({"days":days,"summary":summary})))
}
async fn refresh(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    admin(user.clone())?;
    monitor::refresh(&pool).await?;
    list(&pool, &user, ACTIVE, None).await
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
