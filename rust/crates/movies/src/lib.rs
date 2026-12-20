//! Read-only movie library against Hamster's existing, migrated PostgreSQL database.
//! Mount behind the API auth middleware. Any authenticated user can read movies.
mod media;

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

// Some older imports stored serialized JSON inside a JSON string.
fn decode_legacy(value: &mut Value) {
    if let Some(text) = value.as_str() {
        *value = serde_json::from_str(text).unwrap_or_default();
    }
}

fn normalize(movie: &mut Value, omit_if_null: &[&str]) {
    if let Some(object) = movie.as_object_mut() {
        object.retain(|key, value| !value.is_null() || !omit_if_null.contains(&key.as_str()));
    }
    let genres = &mut movie["genres"];
    match genres {
        Value::Array(_) => (),
        Value::String(raw) if !raw.is_empty() => {
            *genres = match serde_json::from_str(raw) {
                Ok(list @ Value::Array(_)) => list,
                Ok(_) => json!([raw]),
                Err(_) => json!(raw.split(',').map(str::trim).collect::<Vec<_>>()),
            };
        }
        _ => *genres = json!([]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_legacy_genres_without_dropping_nullable_fields() {
        for raw in [
            json!(["Drama", "Sci-Fi"]),
            json!("[\"Drama\",\"Sci-Fi\"]"),
            json!("Drama, Sci-Fi"),
        ] {
            let mut item = json!({"genres": raw, "qualityProfile": null, "year": null});
            normalize(&mut item, &["qualityProfile"]);
            assert_eq!(item, json!({"genres":["Drama","Sci-Fi"], "year":null}));
        }
        let mut item = json!({"genres":null});
        normalize(&mut item, &[]);
        assert_eq!(item["genres"], json!([]));
    }

    #[test]
    fn metadata_accepts_both_pg_json_and_double_encoded_values() {
        let expected = json!({"width":1920});
        for mut info in [expected.clone(), json!(expected.to_string())] {
            decode_legacy(&mut info);
            assert_eq!(info, expected);
        }
        let mut invalid = json!("legacy incomplete JSON");
        decode_legacy(&mut invalid);
        assert!(invalid.is_null());
    }
}
