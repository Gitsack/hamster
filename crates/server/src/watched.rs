//! What each user has finished. Playback marks titles by file, people by title.
use crate::personal::{GONE, Refused, problem};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::collections::HashSet;
use uuid::Uuid;

/// Credits count as watched, as in Plex and Jellyfin.
const FINISHED: f64 = 0.9;
const LIMIT: usize = 5000;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/user/watched", get(library).put(change))
        .route("/user/watched/{show}", get(show))
}

pub async fn has_table(conn: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT to_regclass('public.user_watched') IS NOT NULL")
        .fetch_one(conn)
        .await
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Movie,
    Episode,
}

pub fn finished(kind: &str, start: f64, duration: Option<f64>) -> bool {
    matches!(kind, "movie" | "episode") && duration.is_some_and(|d| d > 0. && start >= d * FINISHED)
}

/// Mark the titles in one played file. Playing again moves the date. The player
/// reports every few seconds through the credits, which is still the same viewing.
pub async fn record(
    conn: &mut PgConnection,
    user: Uuid,
    kind: &str,
    file: Uuid,
) -> Result<(), sqlx::Error> {
    // A double episode is one file that several episodes can point to.
    let items = if kind == "movie" {
        "SELECT movie_id FROM movie_files WHERE id=$3"
    } else {
        "SELECT e.id FROM episode_files f JOIN episodes e ON e.tv_show_id=f.tv_show_id
            AND (e.id=f.episode_id OR e.episode_file_id=f.id) WHERE f.id=$3"
    };
    sqlx::query(&format!(
        "INSERT INTO user_watched(user_id,kind,item_id,watched_at) SELECT $1,$2,item,now() FROM ({items}) i(item)
         ON CONFLICT (user_id,kind,item_id) DO UPDATE SET watched_at=excluded.watched_at
         WHERE user_watched.watched_at<now()-interval '15 minutes'"
    ))
    .bind(user)
    .bind(kind)
    .bind(file)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    #[serde(rename = "userId")]
    user_id: Uuid,
    kind: Kind,
    ids: Vec<Uuid>,
    watched: bool,
}

// A manual change keeps the date of anything already watched, and drops the
// resume position either way.
async fn change(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(change): Json<Change>,
) -> Result<StatusCode, Refused> {
    if change.user_id != user.id {
        return Err(StatusCode::FORBIDDEN.into());
    }
    if change.ids.is_empty() || change.ids.len() > LIMIT {
        return Err(StatusCode::BAD_REQUEST.into());
    }
    let (kind, table, files) = match change.kind {
        Kind::Movie => (
            "movie",
            "movies",
            "SELECT id FROM movie_files WHERE movie_id=ANY($2)",
        ),
        Kind::Episode => (
            "episode",
            "episodes",
            "SELECT id FROM episode_files WHERE episode_id=ANY($2)
             UNION SELECT episode_file_id FROM episodes WHERE id=ANY($2)",
        ),
    };
    let mut tx = pool.begin().await?;
    let titles: Vec<Uuid> = match change.kind {
        Kind::Movie => change.ids.clone(),
        Kind::Episode => {
            sqlx::query_scalar("SELECT DISTINCT tv_show_id FROM episodes WHERE id=ANY($1)")
                .bind(&change.ids)
                .fetch_all(&mut *tx)
                .await?
        }
    };
    hamster_playback::turns::save(&mut tx, &titles).await?;
    let known: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE id=ANY($1)"))
        .bind(&change.ids)
        .fetch_one(&mut *tx)
        .await?;
    if known == 0 {
        return Err(GONE);
    }
    // Part of a selection must not be dropped without a word.
    if change.watched && known < change.ids.iter().collect::<HashSet<_>>().len() as i64 {
        return Err(Refused(
            StatusCode::NOT_FOUND,
            "Some of these titles are no longer in the library. Nothing was saved. Reload the page and try again.",
        ));
    }
    let sql = if change.watched {
        format!(
            "INSERT INTO user_watched(user_id,kind,item_id,watched_at)
             SELECT $1,$2,id,now() FROM {table} WHERE id=ANY($3) ON CONFLICT DO NOTHING"
        )
    } else {
        "DELETE FROM user_watched WHERE user_id=$1 AND kind=$2 AND item_id=ANY($3)".to_owned()
    };
    sqlx::query(&sql)
        .bind(user.id)
        .bind(kind)
        .bind(&change.ids)
        .execute(&mut *tx)
        .await?;
    sqlx::query(&format!(
        "UPDATE users SET preferences=jsonb_set(preferences,'{{resume}}',coalesce((
            SELECT jsonb_agg(x ORDER BY n) FROM jsonb_array_elements(preferences->'resume') WITH ORDINALITY r(x,n)
            WHERE NOT EXISTS (SELECT FROM ({files}) f(id) WHERE f.id::text=x->>'id')
         ),'[]')) WHERE id=$1 AND jsonb_typeof(preferences->'resume')='array'"
    ))
    .bind(user.id)
    .bind(&change.ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// A read-only preview can run against a database that predates the table.
pub(crate) fn missing_table(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|e| e.code().as_deref() == Some("42P01"))
}

pub(crate) fn or_empty(
    result: Result<Value, sqlx::Error>,
    empty: Value,
) -> Result<Json<Value>, StatusCode> {
    match result {
        Err(e) if missing_table(&e) => Ok(Json(empty)),
        other => other.map(Json).map_err(problem),
    }
}

async fn library(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
) -> Result<Json<Value>, StatusCode> {
    or_empty(
        sqlx::query_scalar(include_str!("watched-library.sql"))
            .bind(user.id)
            .fetch_one(&pool)
            .await,
        json!({"movies": [], "shows": []}),
    )
}

async fn show(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, StatusCode> {
    or_empty(
        sqlx::query_scalar(
            "SELECT coalesce(json_agg(json_build_object('id',e.id,'watchedAt',w.watched_at)),'[]')
             FROM episodes e JOIN user_watched w ON w.kind='episode' AND w.item_id=e.id
             WHERE e.tv_show_id=$1 AND w.user_id=$2",
        )
        .bind(id)
        .bind(user.id)
        .fetch_one(&pool)
        .await,
        json!([]),
    )
}

#[cfg(test)]
#[path = "watched_tests.rs"]
mod tests;
