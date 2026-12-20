//! User-scoped projections over recommendation_feedback. Shared library flags
//! remain under admin control. A personal request never triggers a download.
mod missing;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use hamster_auth::User;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

type Reply = Result<Json<Value>, StatusCode>;
fn db(err: sqlx::Error) -> StatusCode {
    tracing::error!(%err,"watchlist query failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

pub fn router() -> Router<PgPool> {
    missing::router()
        .route("/me/library/{section}/{id}", get(state))
        .route("/me/requests", get(requests))
        .route("/me/watchlist", get(saved))
        .route(
            "/me/requests/{kind}/{external}",
            put(request).delete(cancel),
        )
        .route("/requests/pending", get(pending))
}

async fn state(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((section, id)): Path<(String, Uuid)>,
) -> Reply {
    sqlx::query_scalar(concat!(
        include_str!("catalog.sql"),
        include_str!("state.sql")
    ))
    .bind(user.id)
    .bind(section)
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(db)?
    .map(Json)
    .ok_or(StatusCode::NOT_FOUND)
}

async fn list(pool: PgPool, user: Uuid, action: &str, review: bool) -> Reply {
    let items = sqlx::query_scalar::<_, Value>(concat!(
        include_str!("catalog.sql"),
        include_str!("list.sql")
    ))
    .bind(user)
    .bind(action)
    .bind(review)
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    Ok(Json(json!({"items":items})))
}
async fn requests(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    list(pool, user.id, "requested", false).await
}
async fn saved(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    list(pool, user.id, "interested", false).await
}
async fn pending(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    list(pool, user.id, "requested", true).await
}

async fn move_item(
    pool: PgPool,
    user: Uuid,
    kind: String,
    id: String,
    from: &str,
    to: &str,
) -> Result<StatusCode, StatusCode> {
    // Compare-and-swap prevents a stale page from overwriting newer feedback.
    let moved=sqlx::query_scalar::<_,bool>("WITH changed AS (
        UPDATE recommendation_feedback SET action=$5,created_at=now()
        WHERE user_id=$1 AND media_type=$2 AND external_id=$3 AND action=$4 RETURNING 1
    ), marked AS (
        UPDATE for_you_pools SET stale=true WHERE user_id=$1 AND media_type=$2 AND EXISTS(SELECT FROM changed)
    ) SELECT EXISTS(SELECT FROM changed)")
        .bind(user).bind(kind).bind(id).bind(from).bind(to).fetch_one(&pool).await.map_err(db)?;
    if moved {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

async fn request(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<StatusCode, StatusCode> {
    move_item(pool, user.id, kind, id, "interested", "requested").await
}
async fn cancel(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<StatusCode, StatusCode> {
    move_item(pool, user.id, kind, id, "requested", "interested").await
}

#[cfg(test)]
mod tests;
