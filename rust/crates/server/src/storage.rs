//! Administrative, read-only accounting. Never probe arbitrary client paths.
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    os::unix::fs::MetadataExt,
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::sync::Semaphore;

static PROBES: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(1)));

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/storage", get(summary))
        .route("/storage/artwork", get(artwork))
}

async fn summary(State(pool): State<PgPool>) -> Result<Json<Value>, StatusCode> {
    let mut report: Value = sqlx::query_scalar(include_str!("storage.sql"))
        .fetch_one(&pool)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let paths: Vec<_> = report["folders"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .map(|f| f.as_object_mut().unwrap().remove("path").unwrap())
        .collect();
    // A disconnected network volume can block in the kernel. Return the
    // catalog even then, and hold the permit until the worker really exits.
    if let Ok(permit) = PROBES.clone().try_acquire_owned() {
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            paths.iter().take(64).map(volume).collect::<Vec<_>>()
        });
        if let Ok(Ok(sizes)) = tokio::time::timeout(Duration::from_secs(3), task).await {
            for (f, size) in report["folders"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .zip(sizes)
            {
                f["volume"] = json!(size);
            }
        }
    }
    Ok(Json(report))
}

// Group library folders on the same device so each estimate includes
// growth from sibling folders. The device identifier is opaque to the UI.
fn volume(value: &Value) -> Option<Value> {
    let path = value.as_str()?;
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_dir() {
        return None;
    }
    let fs = rustix::fs::statvfs(path).ok()?;
    Some(json!({
        "device": metadata.dev().to_string(),
        "total": fs.f_blocks.saturating_mul(fs.f_frsize),
        "free": fs.f_bavail.saturating_mul(fs.f_frsize)
    }))
}

#[derive(serde::Deserialize)]
struct Cursor {
    after: Option<uuid::Uuid>,
    section: Option<String>,
    #[serde(default)]
    missing: bool,
}

// Page metadata only. Never fetch, resolve or follow an artwork URL on the server.
async fn artwork(
    State(pool): State<PgPool>,
    Query(cursor): Query<Cursor>,
) -> Result<Json<Value>, StatusCode> {
    let mut titles = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(t) FROM (
            SELECT 'movies' AS section,id,title,poster_url AS art FROM movies
            UNION ALL SELECT 'tvshows',id,title,poster_url FROM tv_shows
            UNION ALL SELECT 'books',id,title,cover_url FROM books
            UNION ALL SELECT 'albums',id,title,image_url FROM albums
         ) t WHERE (coalesce(trim(art),'')='')=$1
           AND ($2::uuid IS NULL OR (id,section)>($2,$3))
         ORDER BY id,section LIMIT 33",
    )
    .bind(cursor.missing)
    .bind(cursor.after)
    .bind(cursor.section.unwrap_or_default())
    .fetch_all(&pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let more = titles.len() > 32;
    titles.truncate(32);
    Ok(Json(json!({"items":titles,"more":more})))
}
