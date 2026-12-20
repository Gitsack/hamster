//! Read-only movie library against Hamster's existing, migrated PostgreSQL database.
//! Mount behind the API auth middleware. Any authenticated user can read movies.
use hamster_catalog::{decode_legacy, media, normalize};

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use hamster_auth::User;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/movies", get(index))
        .route("/movies/{id}", get(show))
}

type ApiError = (StatusCode, Json<Value>);

fn database_error(error: sqlx::Error) -> ApiError {
    tracing::error!(%error, "movie query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Failed to load movies"})),
    )
}

fn missing() -> ApiError {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error":"Movie not found"})),
    )
}

async fn index(
    _: Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let mut movies = sqlx::query_scalar::<_, Value>(include_str!("index.sql"))
        .fetch_all(&pool)
        .await
        .map_err(database_error)?;
    for movie in &mut movies {
        normalize(movie, &["qualityProfile", "rootFolder"]);
    }
    Ok(Json(movies))
}

async fn show(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = Uuid::parse_str(&id).map_err(|_| missing())?;
    let mut movie = sqlx::query_scalar::<_, Value>(include_str!("show.sql"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(database_error)?
        .ok_or_else(missing)?;
    normalize(&mut movie, &["releaseDate", "addedAt"]);
    if movie["qualityProfile"].is_object() {
        for field in ["items", "requirements"] {
            decode_legacy(&mut movie["qualityProfile"][field]);
        }
    }
    if movie["movieFile"].is_object() {
        let file = &mut movie["movieFile"];
        decode_legacy(&mut file["mediaInfo"]);
        media::describe(file);
    }

    // Same empty values as the Adonis controller when enrichment is unavailable.
    // No upstream lookups, file probes or quality evaluation in this read-only slice.
    movie["trailerUrl"] = Value::Null;
    movie["qualityAssessment"] = Value::Null;
    for key in ["backdropImages", "cast", "streamingOffers"] {
        movie[key] = json!([]);
    }
    Ok(Json(movie))
}
