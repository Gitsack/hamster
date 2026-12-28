use super::{db_error, file};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use hamster_auth::User;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

/// Album covers served from beside the tracks, in order of preference.
pub const COVERS: [&str; 5] = [
    "folder.jpg",
    "cover.jpg",
    "folder.png",
    "cover.png",
    "cover.webp",
];

const TRACKS: &str = include_str!("tracks.sql");

pub async fn track(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, StatusCode> {
    sqlx::query_scalar(TRACKS)
        .bind(id)
        .bind(None::<Uuid>)
        .fetch_optional(&pool)
        .await
        .map_err(db_error)?
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

pub async fn playlist(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let tracks = sqlx::query_scalar(TRACKS)
        .bind(None::<Uuid>)
        .bind(id)
        .fetch_all(&pool)
        .await
        .map_err(db_error)?;
    if tracks.is_empty()
        && !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM albums WHERE id=$1)")
            .bind(id)
            .fetch_one(&pool)
            .await
            .map_err(db_error)?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(tracks))
}

pub async fn artwork(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let (url,root,relative,group) = sqlx::query_as::<_,(Option<String>,Option<String>,String,Option<String>)>(
        "SELECT a.image_url, r.path,
            COALESCE((SELECT relative_path FROM track_files WHERE album_id = a.id ORDER BY relative_path LIMIT 1),
                ar.name || '/' || a.title || '/track'),
            a.musicbrainz_release_group_id::text
         FROM albums a JOIN artists ar ON a.artist_id = ar.id
         LEFT JOIN root_folders r ON r.id=ar.root_folder_id WHERE a.id=$1")
        .bind(id).fetch_optional(&pool).await.map_err(db_error)?.ok_or(StatusCode::NOT_FOUND)?;
    // Online artwork comes through the server's cache. Other hosts are never
    // sent to the browser.
    if let Some(location) = url
        .as_deref()
        .and_then(|url| hamster_artwork::proxy(url, hamster_artwork::Size::Poster))
    {
        return Ok(Redirect::temporary(&location).into_response());
    }
    if let Some(root) = root
        && let Some(parent) = std::path::Path::new(&relative).parent()
    {
        for name in COVERS {
            if let Ok(cover) =
                file::open(root.clone(), parent.join(name).display().to_string()).await
            {
                return cover.serve(headers, method == Method::HEAD, false).await;
            }
        }
    }
    if let Some(id) = group.and_then(|s| Uuid::parse_str(&s).ok()) {
        let url = format!("https://coverartarchive.org/release-group/{id}/front-500");
        if let Some(location) = hamster_artwork::proxy(&url, hamster_artwork::Size::Poster) {
            return Ok(Redirect::temporary(&location).into_response());
        }
    }
    Err(StatusCode::NOT_FOUND)
}
