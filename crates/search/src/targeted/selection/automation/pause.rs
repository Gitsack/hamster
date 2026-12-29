//! Stops automatic downloads of one missing title, whatever the release, indexer or client.
//! Nothing in a download client changes, and choosing a release by hand still works.
use super::*;
use axum::{extract::Path, routing::put};

pub(super) const SKIPPED: &str = "Skipped, its automatic retries are paused.";

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/automation/pauses", get(list))
        .route("/automation/pauses/{id}", put(pause).delete(resume))
}
fn key(id: Uuid) -> String {
    format!("retryPause:{id}")
}

/// Titles without a file. A pause of any other title is over.
const MISSING: &str = "(SELECT 'movies' AS section,m.id AS parent,m.id,m.title FROM movies m
      WHERE NOT coalesce(m.has_file,false) AND NOT EXISTS(SELECT FROM movie_files WHERE movie_id=m.id)
    UNION ALL SELECT 'tvshows',s.id,e.id,concat(s.title,' · S',lpad(e.season_number::text,2,'0'),'E',lpad(e.episode_number::text,2,'0'),' · '||nullif(e.title,''))
      FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id
      WHERE NOT coalesce(e.has_file,false) AND NOT EXISTS(SELECT FROM episode_files WHERE episode_id=e.id)
    UNION ALL SELECT 'books',b.id,b.id,b.title FROM books b
      WHERE NOT coalesce(b.has_file,false) AND NOT EXISTS(SELECT FROM book_files WHERE book_id=b.id)
    UNION ALL SELECT 'albums',a.id,a.id,a.title FROM albums a
      WHERE NOT EXISTS(SELECT FROM track_files WHERE album_id=a.id))";

pub(crate) async fn active(pool: &PgPool, id: Uuid) -> Result<bool, Error> {
    sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT FROM app_settings WHERE key=$1) AND EXISTS(SELECT FROM {MISSING} t WHERE t.id=$2)"
    ))
    .bind(key(id))
    .bind(id)
    .fetch_one(pool)
    .await
    .map_err(db)
}

/// Whether a bulk search has nothing left to look for in this show or season, because every
/// episode it could pick is paused.
pub(crate) async fn only_paused(
    pool: &PgPool,
    show: Uuid,
    season: Option<i32>,
) -> Result<bool, Error> {
    sqlx::query_scalar(
        "SELECT coalesce(bool_and(EXISTS(SELECT FROM app_settings p WHERE p.key='retryPause:'||e.id)),false)
         FROM episodes e WHERE e.tv_show_id=$1 AND ($2::integer IS NULL OR e.season_number=$2)
         AND e.requested AND NOT e.has_file
         AND NOT EXISTS(SELECT FROM downloads d WHERE d.episode_id=e.id AND d.status IN ('queued','downloading','paused','importing'))",
    )
    .bind(show)
    .bind(season)
    .fetch_one(pool)
    .await
    .map_err(db)
}
/// The answer to a bulk search that leaves a title out.
pub(crate) fn skipped() -> (StatusCode, Json<Value>) {
    (
        StatusCode::OK,
        Json(json!({"found":false,"grabbed":false,"paused":true,"message":SKIPPED})),
    )
}

async fn pause(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Path(id): Path<Uuid>,
) -> Response {
    let by = user
        .full_name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(user.email);
    // Pausing twice keeps the first name and time.
    let stored = sqlx::query(&format!(
        "INSERT INTO app_settings(key,value,created_at,updated_at)
         SELECT $1,$2,now(),now() FROM {MISSING} t WHERE t.id=$3
         ON CONFLICT(key) DO UPDATE SET updated_at=now()"
    ))
    .bind(key(id))
    .bind(json!({"by":by}))
    .bind(id)
    .execute(&pool)
    .await
    .map_err(db)?;
    if stored.rows_affected() == 0 {
        return Err(error(
            StatusCode::CONFLICT,
            "This title is no longer missing, so nothing was paused.",
        ));
    }
    // The pause is stored. A sender announces itself before it looks for a pause, so
    // whatever is not announced by now stays unsent.
    let (sending, client): (bool, Option<String>) = sqlx::query_as(
        "SELECT EXISTS(SELECT FROM app_settings WHERE key='searchAttempt:'||$1 AND value->>'phase'='sending')
             OR EXISTS(SELECT FROM downloads d WHERE coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=$1
                AND (d.nzb_info->>'replacing')::float8>extract(epoch FROM clock_timestamp())-600),
           (SELECT coalesce(c.name,'the download client') FROM downloads d LEFT JOIN download_clients c ON c.id=d.download_client_id
             WHERE coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=$1
             AND d.status IN ('queued','downloading','paused','importing') ORDER BY d.created_at DESC LIMIT 1)",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .map_err(db)?;
    Ok(Json(
        json!({"paused":true,"sending":sending,"running":client}),
    ))
}

/// Resuming twice is fine. The normal waiting times apply again.
async fn resume(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Response {
    sqlx::query("DELETE FROM app_settings WHERE key=$1")
        .bind(key(id))
        .execute(&pool)
        .await
        .map_err(db)?;
    Ok(Json(json!({"paused":false})))
}

/// Every paused title, also those whose failure is archived.
pub(super) async fn list(State(pool): State<PgPool>) -> Response {
    sqlx::query_scalar(&format!(
        "SELECT coalesce(jsonb_agg(jsonb_build_object('itemId',t.id,'section',t.section,'parentId',t.parent,'title',t.title,
             'at',p.created_at,'by',p.value->>'by') ORDER BY p.created_at DESC,t.id),'[]')
         FROM app_settings p JOIN {MISSING} t ON p.key='retryPause:'||t.id"
    ))
    .fetch_one(&pool)
    .await
    .map(Json)
    .map_err(db)
}

/// A title that arrived or was deleted needs no pause, and must not find an old one later.
pub(super) async fn sweep(pool: &PgPool) -> Result<u64, sqlx::Error> {
    sqlx::query(&format!(
        "DELETE FROM app_settings p WHERE p.key LIKE 'retryPause:%' AND NOT EXISTS(SELECT FROM {MISSING} t WHERE p.key='retryPause:'||t.id)"
    ))
    .execute(pool)
    .await
    .map(|r| r.rows_affected())
}
