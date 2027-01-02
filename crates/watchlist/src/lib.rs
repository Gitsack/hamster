//! User-scoped projections over recommendation_feedback. Shared library flags
//! remain under admin control. A personal request never triggers a download.
mod approval;
mod missing;
mod status;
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
        .route("/me/library/status", get(status::lookup))
        .route("/me/library/{section}/{id}", get(state))
        .route("/me/requests", get(requests))
        .route("/me/watchlist", get(saved))
        .route(
            "/me/requests/{kind}/{external}",
            put(request).delete(cancel),
        )
        .route("/requests/pending", get(pending))
        .route("/requests/approve", axum::routing::post(approval::approve))
        .route("/requests/decline", axum::routing::post(decline))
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

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    season: Option<i32>,
    #[serde(default)]
    share: bool,
}

async fn move_item(
    pool: PgPool,
    user: Uuid,
    kind: String,
    id: String,
    request: Option<Options>,
) -> Result<StatusCode, StatusCode> {
    let (from, to) = if request.is_some() {
        ("interested", "requested")
    } else {
        ("requested", "interested")
    };
    let options = request.unwrap_or_default();
    if options
        .season
        .is_some_and(|s| kind != "tv" || !(-1..=999).contains(&s))
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let (key,stamp):(String,String)=sqlx::query_as("UPDATE recommendation_feedback SET action=$5,created_at=now()
        WHERE user_id=$1 AND media_type=$2 AND external_id=$3 AND action=$4 RETURNING id::text,extract(epoch from created_at)::text")
        .bind(user).bind(&kind).bind(&id).bind(from).bind(to).fetch_optional(&mut *tx).await.map_err(db)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let note = json!({"stamp":stamp,"season":options.season,"share":options.share});
    sqlx::query(
        "UPDATE users SET preferences=jsonb_set(coalesce(preferences,'{}'),'{requestNotes}',
        (coalesce(preferences->'requestNotes','{}') - $2::text) ||
        CASE WHEN $3 THEN jsonb_build_object($2::text,$4::jsonb) ELSE '{}'::jsonb END)
        WHERE id=$1",
    )
    .bind(user)
    .bind(key)
    .bind(options.share || options.season.is_some())
    .bind(note)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if to == "requested" {
        hamster_notices::asked(&mut tx, user, &kind, &id)
            .await
            .map_err(db)?;
    }
    sqlx::query("UPDATE for_you_pools SET stale=true WHERE user_id=$1 AND media_type=$2")
        .bind(user)
        .bind(kind)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn request(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, String)>,
    options: Option<Json<Options>>,
) -> Result<StatusCode, StatusCode> {
    move_item(
        pool,
        user.id,
        kind,
        id,
        Some(options.map(|Json(o)| o).unwrap_or_default()),
    )
    .await
}
async fn cancel(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<StatusCode, StatusCode> {
    move_item(pool, user.id, kind, id, None).await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Decline {
    media_type: String,
    external_id: String,
    season: Option<i32>,
    /// Shown to everyone who asked for it.
    reason: Option<String>,
}
/// The answer lives in the requester's own note. Its stamp ties it to this request,
/// so asking again is pending again. The shared library never changes.
async fn decline(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(input): Json<Decline>,
) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    if !user.is_admin {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Administrator access required."})),
        ));
    }
    let reason = input.reason.as_deref().map(str::trim).unwrap_or_default();
    if reason.chars().count() > 500 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error":"Use up to 500 characters for the reason."})),
        ));
    }
    let changed = async {
        let mut tx = pool.begin().await?;
        hamster_notices::adopt_title(&mut tx, &input.media_type, &input.external_id).await?;
        let changed = sqlx::query_scalar::<_, i64>(include_str!("decline.sql"))
            .bind(&input.media_type)
            .bind(&input.external_id)
            .bind(input.season)
            .bind(reason)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(changed)
    }
    .await
    .map_err(|e: sqlx::Error| {
        (
            db(e),
            Json(json!({"error":"Could not decline this request."})),
        )
    })?;
    if changed == 0 {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"error":"This request changed. Refresh and try again."})),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
