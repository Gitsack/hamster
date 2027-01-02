//! Account-scoped feedback and previously generated recommendation pools.
mod external;
mod justwatch;
mod refresh;
mod streaming;
mod video;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
type Write = Result<StatusCode, Error>;
const TYPES: [&str; 4] = ["movie", "tv", "album", "book"];
const MODES: [&str; 4] = ["for-you", "new", "classics", "top-rated"];

fn bad() -> Error {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error":"Invalid recommendation data."})),
    )
}
fn db(err: sqlx::Error) -> Error {
    tracing::error!(%err,"recommendation query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Could not access your recommendations."})),
    )
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .merge(video::router())
        .merge(justwatch::router())
        .merge(streaming::router())
        .route("/for-you", get(deck))
        .route("/for-you/refresh", post(refresh::refresh))
        .route("/for-you/preferences", put(preferences))
        .route("/for-you/request", post(request_card))
        .route("/for-you/feedback", post(feedback))
        .route("/for-you/feedback/{kind}/{id}", delete(undo))
        .route("/for-you/lists/skipped", get(skipped).delete(clear))
        .route("/watchlist", get(watchlist))
        .route(
            "/watchlist/{kind}/{id}",
            get(saved).put(save).delete(remove),
        )
}

#[derive(Deserialize)]
struct DeckQuery {
    mode: Option<String>,
}
async fn deck(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Query(q): Query<DeckQuery>,
) -> Reply {
    let types = enabled_types(&pool).await?;
    sqlx::query_scalar(include_str!("deck.sql"))
        .bind(user.id)
        .bind(q.mode.filter(|m| MODES.contains(&m.as_str())))
        .bind(types)
        .fetch_one(&pool)
        .await
        .map(Json)
        .map_err(db)
}

async fn preferences(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(data): Json<Value>,
) -> Write {
    let mode = data
        .get("mode")
        .map(|m| m.as_str().filter(|s| MODES.contains(s)).ok_or_else(bad))
        .transpose()?;
    let mut types: Vec<String> = match data.get("types") {
        None | Some(Value::Null) => vec![],
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| bad())?,
    };
    if types.len() > 4 || types.iter().any(|k| !TYPES.contains(&k.as_str())) {
        return Err(bad());
    }
    types.sort();
    types.dedup();
    let chosen = (!types.is_empty() && types.len() < 4).then_some(types);
    sqlx::query("INSERT INTO user_settings(user_id,for_you_types,for_you_mode,created_at)
        VALUES($1,$2,nullif($3,'for-you'),now()) ON CONFLICT(user_id) DO UPDATE SET
        for_you_types=CASE WHEN $4 THEN excluded.for_you_types ELSE user_settings.for_you_types END,
        for_you_mode=CASE WHEN $3 IS NOT NULL THEN excluded.for_you_mode ELSE user_settings.for_you_mode END,updated_at=now()")
        .bind(user.id).bind(chosen).bind(mode).bind(data.get("types").is_some()).execute(&pool).await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(pool: &PgPool, user: Uuid, action: &str) -> Reply {
    let items=sqlx::query_scalar::<_,Value>("SELECT json_build_object(
        'key',media_type||':'||external_id,'mediaType',media_type,'externalId',external_id,
        'title',title,'year',year,'genres',genres,'posterUrl',poster_url,'createdAt',created_at)
        FROM recommendation_feedback WHERE user_id=$1 AND action=$2 ORDER BY created_at DESC,id LIMIT 1000")
        .bind(user).bind(action).fetch_all(pool).await.map_err(db)?;
    Ok(Json(json!({"items":items})))
}
async fn watchlist(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    list(&pool, user.id, "interested").await
}
async fn skipped(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    list(&pool, user.id, "skipped").await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    #[serde(alias = "kind")]
    media_type: String,
    #[serde(alias = "id")]
    external_id: String,
}
impl Target {
    fn validate(&self) -> Result<(), Error> {
        if !TYPES.contains(&self.media_type.as_str())
            || self.external_id.trim().is_empty()
            || self.external_id.chars().count() > 64
            || self.external_id.chars().any(char::is_control)
        {
            return Err(bad());
        }
        Ok(())
    }
}
async fn saved(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(t): Path<Target>,
) -> Reply {
    t.validate()?;
    let yes = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM recommendation_feedback WHERE user_id=$1
        AND media_type=$2 AND external_id=$3 AND action='interested')",
    )
    .bind(user.id)
    .bind(t.media_type)
    .bind(t.external_id)
    .fetch_one(&pool)
    .await
    .map_err(db)?;
    Ok(Json(json!({"saved":yes})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    title: Option<String>,
    year: Option<i32>,
    poster_url: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
}
#[derive(Deserialize)]
struct Feedback {
    #[serde(flatten)]
    target: Target,
    action: String,
    #[serde(flatten)]
    details: Details,
}

#[derive(Deserialize)]
struct Pick {
    #[serde(flatten)]
    target: Target,
    mode: String,
}

async fn request_card(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(pick): Json<Pick>,
) -> Reply {
    pick.target.validate()?;
    if !MODES.contains(&pick.mode.as_str()) {
        return Err(bad());
    }
    // Never trust a browser-supplied profile, title or provider reference.
    let Json(data) = deck(
        Extension(user.clone()),
        State(pool.clone()),
        Query(DeckQuery {
            mode: Some(pick.mode),
        }),
    )
    .await?;
    let kind = &pick.target.media_type;
    let card = data["cards"]
        .as_array()
        .and_then(|cards| {
            cards
                .iter()
                .find(|c| c["mediaType"] == *kind && c["externalId"] == pick.target.external_id)
        })
        .ok_or_else(|| {
            (
                StatusCode::CONFLICT,
                Json(json!({"error":"This card has changed. Reload your suggestions."})),
            )
        })?;
    let mut details: Details = serde_json::from_value(card.clone()).map_err(|_| bad())?;
    details.genres.truncate(20);
    let plan = if user.is_admin {
        Some(
            hamster_discovery::DeckRequest::prepare(&pool, card, &data["requestDefaults"][kind])
                .await?,
        )
    } else {
        None
    };
    let mut tx = pool.begin().await.map_err(db)?;
    // Before the title itself is locked.
    hamster_storage::turns::wish(&mut tx, kind, &pick.target.external_id)
        .await
        .map_err(db)?;
    let id = match plan {
        Some(plan) => Some(plan.apply(&mut tx).await?),
        None => None,
    };
    store_feedback(&mut tx, user.id, pick.target, "requested", details).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":id})))
}

async fn record(pool: &PgPool, user: Uuid, t: Target, action: &str, d: Details) -> Write {
    let mut tx = pool.begin().await.map_err(db)?;
    store_feedback(&mut tx, user, t, action, d).await?;
    tx.commit().await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn store_feedback(
    tx: &mut sqlx::PgConnection,
    user: Uuid,
    t: Target,
    action: &str,
    d: Details,
) -> Result<(), Error> {
    t.validate()?;
    let title = d.title.as_deref().map(str::trim);
    if !matches!(action, "skipped" | "interested" | "requested")
        || title.is_some_and(|s| s.chars().count() > 255)
        || d.genres.len() > 20
        || d.genres.iter().any(|s| s.chars().count() > 64)
        || d.poster_url
            .as_ref()
            .is_some_and(|s| s.chars().count() > 512)
    {
        return Err(bad());
    }
    // An undo that is taking this title out of the library goes first or waits.
    hamster_storage::turns::wish(tx, &t.media_type, &t.external_id)
        .await
        .map_err(db)?;
    // A quick save from stale discovery results must not cancel a newer request.
    // Moving a request back to Saved is explicit in the watchlist.
    let changed = sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,year,poster_url,genres,created_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,now()) ON CONFLICT(user_id,media_type,external_id) DO UPDATE SET
        action=excluded.action,title=excluded.title,year=excluded.year,poster_url=excluded.poster_url,
        genres=excluded.genres,created_at=excluded.created_at
        WHERE excluded.action <> 'interested' OR recommendation_feedback.action <> 'requested'")
        .bind(user).bind(&t.media_type).bind(t.external_id).bind(action).bind(title)
        .bind(d.year).bind(d.poster_url).bind(d.genres).execute(&mut *tx).await.map_err(db)?;
    if changed.rows_affected() == 0 {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"error":"Already requested. Manage your request in Requests."})),
        ));
    }
    sqlx::query("UPDATE for_you_pools SET stale=true WHERE user_id=$1 AND media_type=$2")
        .bind(user)
        .bind(t.media_type)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    Ok(())
}

async fn feedback(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(f): Json<Feedback>,
) -> Write {
    record(&pool, user.id, f.target, &f.action, f.details).await
}
async fn save(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(t): Path<Target>,
    Json(d): Json<Details>,
) -> Write {
    if d.title.as_ref().is_none_or(|s| s.trim().is_empty()) {
        return Err(bad());
    }
    record(&pool, user.id, t, "interested", d).await
}
async fn forget(pool: &PgPool, user: Uuid, target: Option<Target>, actions: &[&str]) -> Write {
    if let Some(t) = &target {
        t.validate()?
    }
    sqlx::query("WITH removed AS (
        DELETE FROM recommendation_feedback WHERE user_id=$1 AND action=ANY($2::text[])
          AND ($3::text IS NULL OR (media_type=$3 AND external_id=$4)) RETURNING media_type
        ) UPDATE for_you_pools SET stale=true WHERE user_id=$1 AND media_type IN (SELECT media_type FROM removed)")
        .bind(user).bind(actions).bind(target.as_ref().map(|t|&t.media_type)).bind(target.as_ref().map(|t|&t.external_id))
        .execute(pool).await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn undo(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(t): Path<Target>,
) -> Write {
    forget(&pool, user.id, Some(t), &["skipped", "interested"]).await
}
async fn remove(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(t): Path<Target>,
) -> Write {
    forget(&pool, user.id, Some(t), &["interested"]).await
}
async fn clear(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Write {
    forget(&pool, user.id, None, &["skipped"]).await
}

#[cfg(test)]
mod tests;

async fn enabled_types(pool: &PgPool) -> Result<Vec<&'static str>, Error> {
    let mut enabled = sqlx::query_scalar::<_, Value>(
        "SELECT value FROM app_settings WHERE key='enabledMediaTypes'",
    )
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .unwrap_or(json!(["movies", "tv", "music", "books"]));
    if let Some(raw) = enabled.as_str() {
        enabled = serde_json::from_str(raw).unwrap_or(json!(["movies"]))
    }
    let types: Vec<_> = ["movies", "tv", "music", "books"]
        .into_iter()
        .zip(TYPES)
        .filter_map(|(name, kind)| {
            enabled
                .as_array()?
                .iter()
                .any(|v| v == name)
                .then_some(kind)
        })
        .collect();
    Ok(types)
}
