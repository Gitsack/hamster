//! Read-only movie discovery. Mount both routes behind an administrator guard.
mod discovery;
mod tmdb;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::{path::Path, time::Duration};
use tokio::sync::Semaphore;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/scan-roots", get(roots))
        .route("/scan-preview", post(preview))
}

#[derive(Serialize)]
struct Root {
    id: Uuid,
    name: String,
}

async fn roots(State(pool): State<PgPool>) -> Result<Json<Vec<Root>>, StatusCode> {
    let folders = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, name FROM root_folders WHERE media_type = 'movies' ORDER BY name, id",
    )
    .fetch_all(&pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        folders
            .into_iter()
            .map(|(id, name)| Root { id, name })
            .collect(),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Scan {
    root_folder_id: Uuid,
    #[serde(default)]
    lookup: bool,
}

#[derive(Serialize, Default)]
struct Preview {
    files: Vec<MovieFile>,
    truncated: bool,
    skipped: usize,
    lookups: usize,
    failures: usize,
}

#[derive(Serialize)]
struct MovieFile {
    path: String,
    title: String,
    year: Option<u16>,
    tmdb: Option<tmdb::Suggestion>,
}

async fn preview(
    State(pool): State<PgPool>,
    Json(scan): Json<Scan>,
) -> Result<Json<Preview>, StatusCode> {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let permit = SLOT
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let root = sqlx::query_scalar::<_, String>(
        "SELECT path FROM root_folders WHERE id = $1 AND media_type = 'movies'",
    )
    .bind(scan.root_folder_id)
    .fetch_optional(&pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    // A stalled NAS syscall cannot be cancelled. Keep the permit in that task
    // even if the request times out, so we can't exhaust the blocking pool.
    let task = tokio::task::spawn_blocking(move || (discovery::scan(Path::new(&root)), permit));
    let (result, _permit) = tokio::time::timeout(Duration::from_secs(6), task)
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut report = result.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if scan.lookup
        && let Some(key) = hamster_discovery::tmdb_key(&pool)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        tmdb::suggest(&mut report, key.trim()).await;
    }
    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_registered_id_is_accepted_and_lookup_is_opt_in() {
        let id = Uuid::nil();
        let scan: Scan = serde_json::from_value(json!({"rootFolderId": id})).unwrap();
        assert!(!scan.lookup);
        assert!(serde_json::from_value::<Scan>(json!({"rootFolderId": id, "path":"/"})).is_err());
    }
}
