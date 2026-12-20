//! Books and bibliographies from the existing PostgreSQL library.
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
        .route("/books", get(books))
        .route("/books/{id}", get(book))
        .route("/authors", get(authors))
        .route("/authors/{id}", get(author))
}

type ApiError = (StatusCode, Json<Value>);
fn db_error(error: sqlx::Error) -> ApiError {
    tracing::error!(%error, "books query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Failed to load books"})),
    )
}
fn missing(kind: &str) -> ApiError {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error":format!("{kind} not found")})),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filter {
    author_id: Option<Uuid>,
    library: Option<String>,
}

impl Filter {
    fn library_only(&self) -> bool {
        matches!(self.library.as_deref(), Some("1" | "true"))
    }
}

async fn books(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Query(filter): Query<Filter>,
) -> Result<Json<Vec<Value>>, ApiError> {
    sqlx::query_scalar(include_str!("books.sql"))
        .bind(None::<Uuid>)
        .bind(filter.author_id)
        .bind(filter.library_only())
        .fetch_all(&pool)
        .await
        .map(Json)
        .map_err(db_error)
}

async fn book(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = Uuid::parse_str(&id).map_err(|_| missing("Book"))?;
    let mut row = sqlx::query_scalar::<_, Value>(include_str!("books.sql"))
        .bind(id)
        .bind(None::<Uuid>)
        .bind(false)
        .fetch_optional(&pool)
        .await
        .map_err(db_error)?
        .ok_or_else(|| missing("Book"))?;
    hamster_catalog::normalize(&mut row, &[]);
    Ok(Json(row))
}

async fn authors(
    _: Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Vec<Value>>, ApiError> {
    sqlx::query_scalar(include_str!("authors.sql"))
        .fetch_all(&pool)
        .await
        .map(Json)
        .map_err(db_error)
}

async fn author(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = Uuid::parse_str(&id).map_err(|_| missing("Author"))?;
    sqlx::query_scalar(include_str!("author.sql"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(db_error)?
        .map(Json)
        .ok_or_else(|| missing("Author"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_flag_matches_controller() {
        for value in ["1", "true", "0", "false", ""] {
            let f = Filter {
                author_id: None,
                library: Some(value.into()),
            };
            assert_eq!(f.library_only(), value == "1" || value == "true");
        }
    }
}
