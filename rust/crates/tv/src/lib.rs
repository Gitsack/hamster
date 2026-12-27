//! TV library. Mount admin_router behind the admin and write gates.
mod follow;
pub use follow::follow;
mod actions;
pub use actions::admin_router;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use hamster_auth::User;
use hamster_catalog::{decode_legacy, media, normalize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/tvshows", get(index))
        .route("/tvshows/{id}", get(show))
        .route("/tvshows/{id}/season/{number}", get(season))
}

type ApiError = (StatusCode, Json<Value>);
fn database_error(error: sqlx::Error) -> ApiError {
    tracing::error!(%error, "TV library query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Failed to load TV shows"})),
    )
}

fn missing(message: &str) -> ApiError {
    (StatusCode::NOT_FOUND, Json(json!({"error":message})))
}

async fn index(
    _: Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let mut shows = sqlx::query_scalar::<_, Value>(include_str!("index.sql"))
        .fetch_all(&pool)
        .await
        .map_err(database_error)?;
    for item in &mut shows {
        normalize(item, &["qualityProfile", "rootFolder"]);
    }
    Ok(Json(shows))
}

async fn show(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = Uuid::parse_str(&id).map_err(|_| missing("TV show not found"))?;
    let mut item = sqlx::query_scalar::<_, Value>(include_str!("show.sql"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(database_error)?
        .ok_or_else(|| missing("TV show not found"))?;
    decode_legacy(&mut item["alternateTitles"]);
    normalize(&mut item, &["firstAired", "addedAt"]);
    if item["qualityProfile"].is_object() {
        for field in ["items", "requirements"] {
            decode_legacy(&mut item["qualityProfile"][field]);
        }
    }
    // Preserve Adonis fallback values without calling external services.
    item["trailerUrl"] = Value::Null;
    for key in ["cast", "streamingOffers", "backdropImages"] {
        item[key] = json!([]);
    }
    item["seasons"] = Value::Array(seasons(&pool, id, None).await?);
    Ok(Json(item))
}

async fn season(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((id, number)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let id = Uuid::parse_str(&id).map_err(|_| missing("Season not found"))?;
    let number = number
        .parse::<i32>()
        .map_err(|_| missing("Season not found"))?;
    seasons(&pool, id, Some(number))
        .await?
        .pop()
        .map(Json)
        .ok_or_else(|| missing("Season not found"))
}

async fn seasons(pool: &PgPool, id: Uuid, number: Option<i32>) -> Result<Vec<Value>, ApiError> {
    let mut rows = sqlx::query_scalar::<_, Value>(include_str!("seasons.sql"))
        .bind(id)
        .bind(number)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
    for row in &mut rows {
        format_season(row, number.is_some());
    }
    Ok(rows)
}

fn omit_missing_date(item: &mut Value) {
    if let Some(fields) = item.as_object_mut() {
        fields.retain(|key, value| key != "airDate" || !value.is_null());
    }
}

fn format_season(row: &mut Value, include_files: bool) {
    omit_missing_date(row);
    if let Some(episodes) = row["episodes"].as_array_mut() {
        for episode in episodes {
            omit_missing_date(episode);
            if !include_files {
                if let Some(fields) = episode.as_object_mut() {
                    fields.remove("episodeFile");
                    fields.remove("qualityAssessment");
                }
            } else if episode["episodeFile"].is_object() {
                let file = &mut episode["episodeFile"];
                decode_legacy(&mut file["mediaInfo"]);
                media::describe(file);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overview_omits_file_metadata_and_unknown_dates() {
        let mut season = json!({"airDate":null,"episodes":[{"episodeFile":null,"airDate":null,"hasFile":true,"qualityAssessment":null}]});
        format_season(&mut season, false);
        assert_eq!(season, json!({"episodes":[{"hasFile":true}]}));
    }

    #[test]
    fn detail_describes_stored_probe_data() {
        let mut season = json!({"episodes":[{"airDate":"2001-01-01","episodeFile":{"mediaInfo":"{\"height\":720}"}}]});
        format_season(&mut season, true);
        let episode = &season["episodes"][0];
        assert_eq!(episode["episodeFile"]["summary"], "720p");
        assert_eq!(episode["airDate"], "2001-01-01");
    }
}
