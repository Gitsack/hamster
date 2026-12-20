//! Local music catalog. Only explicit recording searches query MusicBrainz.
mod tracks;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/artists", get(artists))
        .route("/artists/{id}", get(artist))
        .route("/albums", get(albums))
        .route("/albums/{id}", get(album))
        .route("/albums/{id}/files", get(tracks::album_files))
        .route("/tracks/files", get(tracks::files))
        .route("/tracks/search", get(tracks::search))
}

type Error = (StatusCode, Json<Value>);
const ARTISTS: &str = include_str!("artists.sql");
const ALBUMS: &str = include_str!("albums.sql");

fn missing(kind: &str) -> Error {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": format!("{kind} not found")})),
    )
}

fn database(error: sqlx::Error) -> Error {
    tracing::error!(%error, "music query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Failed to load music"})),
    )
}

async fn artists(
    _: Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Vec<Value>>, Error> {
    sqlx::query_scalar(ARTISTS)
        .bind(None::<Uuid>)
        .fetch_all(&pool)
        .await
        .map(Json)
        .map_err(database)
}

async fn artist(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Error> {
    let id = Uuid::parse_str(&id).map_err(|_| missing("Artist"))?;
    let mut item: Value = sqlx::query_scalar(ARTISTS)
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(database)?
        .ok_or_else(|| missing("Artist"))?;
    let records = album_list(&pool, Some(id), true).await?;
    if item["imageUrl"].is_null() {
        item["imageUrl"] = records.iter().find_map(|r| r["imageUrl"].as_str()).into();
    }
    item["albums"] = Value::Array(records);
    Ok(Json(item))
}

#[derive(Deserialize)]
struct Filter {
    #[serde(rename = "artistId")]
    artist_id: Option<Uuid>,
}

async fn albums(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Query(filter): Query<Filter>,
) -> Result<Json<Vec<Value>>, Error> {
    album_list(&pool, filter.artist_id, false).await.map(Json)
}

async fn album_list(
    pool: &PgPool,
    artist: Option<Uuid>,
    discography: bool,
) -> Result<Vec<Value>, Error> {
    sqlx::query_scalar(ALBUMS)
        .bind(artist)
        .bind(None::<Uuid>)
        .bind(discography)
        .fetch_all(pool)
        .await
        .map_err(database)
}

async fn album(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, Error> {
    let id = Uuid::parse_str(&id).map_err(|_| missing("Album"))?;
    sqlx::query_scalar(ALBUMS)
        .bind(None::<Uuid>)
        .bind(id)
        .bind(false)
        .fetch_optional(&pool)
        .await
        .map_err(database)?
        .map(Json)
        .ok_or_else(|| missing("Album"))
}
