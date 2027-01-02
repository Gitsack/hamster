//! Following is an explicit choice, independent of monitoring for upgrades.
//! Fetch metadata before locking the series. Only request episodes that have
//! aired since the last successful run. Never re-request a cancelled season.
use super::actions::{editing, error, recount};
use super::*;
use hamster_discovery::video_lookup;
use sqlx::{Postgres, Transaction};
use std::time::Duration;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    pub enabled: bool,
}

fn key(id: Uuid) -> String {
    format!("futureEpisodes:{id}")
}
fn invalid() -> ApiError {
    error(
        StatusCode::UNPROCESSABLE_ENTITY,
        "This show needs a TMDB ID to load its guide.",
    )
}
fn provider() -> ApiError {
    error(
        StatusCode::BAD_GATEWAY,
        "No valid episode guide returned. Try again later.",
    )
}
async fn source(pool: &PgPool, user: &User, id: Uuid) -> Result<u32, ApiError> {
    if !user.is_admin {
        return Err(error(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    sqlx::query_scalar::<_, Option<String>>("SELECT tmdb_id FROM tv_shows WHERE id=$1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?
        .flatten()
        .and_then(|v| v.parse().ok())
        .filter(|n| *n > 0)
        .ok_or_else(invalid)
}

pub(super) async fn status(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    source(&pool, &user, id).await?;
    let value = sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key=$1")
        .bind(key(id))
        .fetch_optional(&pool)
        .await
        .map_err(database_error)?;
    Ok(Json(
        json!({"enabled":value.is_some(),"failed":value.as_ref().is_some_and(|v|v["failed"]==true)}),
    ))
}
pub(super) async fn change(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(choice): Json<Choice>,
) -> Result<Json<Value>, ApiError> {
    source(&pool, &user, id).await?;
    let mut tx = editing(&pool, &user, id, false).await?;
    if choice.enabled {
        sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES($1,jsonb_build_object('since',current_date),now())
            ON CONFLICT(key) DO NOTHING").bind(key(id)).execute(&mut *tx).await.map_err(database_error)?;
    } else {
        sqlx::query("DELETE FROM app_settings WHERE key=$1")
            .bind(key(id))
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({"enabled":choice.enabled})))
}

pub(super) async fn request_missing(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = editing(&pool, &user, id, false).await?;
    let count=sqlx::query("UPDATE episodes e SET requested=true,updated_at=now() WHERE tv_show_id=$1
        AND NOT requested AND NOT has_file AND season_number>0 AND (air_date IS NULL OR air_date<=current_date)
        AND NOT EXISTS(SELECT FROM downloads WHERE episode_id=e.id AND status IN ('queued','downloading','paused','importing'))")
        .bind(id).execute(&mut *tx).await.map_err(database_error)?.rows_affected();
    if count > 0 {
        sqlx::query("UPDATE seasons s SET requested=true,updated_at=now() WHERE tv_show_id=$1 AND NOT requested
            AND season_number>0 AND EXISTS(SELECT FROM episodes WHERE season_id=s.id AND requested)")
            .bind(id).execute(&mut *tx).await.map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({"count":count})))
}

pub(super) async fn guide(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((id, n)): Path<(Uuid, i32)>,
) -> Result<Json<Value>, ApiError> {
    let tmdb = source(&pool, &user, id).await?;
    let raw = video_lookup(&pool, "tv", tmdb, &format!("season/{n}")).await?;
    let mut tx = editing(&pool, &user, id, false).await?;
    check_source(&mut tx, id, tmdb).await?;
    sync(&mut tx, id, n, &raw, None).await?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({"updated":true})))
}

async fn check_source(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    tmdb: u32,
) -> Result<(), ApiError> {
    sqlx::query("SELECT FROM tv_shows WHERE id=$1 AND tmdb_id=$2 FOR UPDATE")
        .bind(id)
        .bind(tmdb.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(database_error)?
        .ok_or_else(invalid)?;
    Ok(())
}

pub(super) async fn sync(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    n: i32,
    raw: &Value,
    over: Option<bool>,
) -> Result<(), ApiError> {
    let episodes = raw["episodes"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 1000)
        .ok_or_else(provider)?;
    if raw["season_number"] != n
        || episodes.iter().any(|e| {
            e["season_number"] != n
                || e["episode_number"]
                    .as_i64()
                    .is_none_or(|v| !(1..=99999).contains(&v))
        })
    {
        return Err(provider());
    }
    let season = sqlx::query_scalar::<_, Uuid>(include_str!("season-guide.sql"))
        .bind(id)
        .bind(n)
        .bind(raw)
        .bind(over)
        .fetch_one(&mut **tx)
        .await
        .map_err(database_error)?;
    sqlx::query(include_str!("episode-guide.sql"))
        .bind(id)
        .bind(season)
        .bind(n)
        .bind(&raw["episodes"])
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    recount(tx, id, season).await
}

pub(super) async fn claim(pool: &PgPool) -> Result<Option<(Uuid, Uuid, String)>, ApiError> {
    sqlx::query_as("WITH lease AS (SELECT s.id,t.id AS show,t.tmdb_id FROM app_settings s
        JOIN tv_shows t ON s.key='futureEpisodes:'||t.id::text
        WHERE t.tmdb_id IS NOT NULL AND (s.updated_at IS NULL OR s.updated_at<now()-interval '12 hours')
        ORDER BY s.updated_at NULLS FIRST, s.id LIMIT 1 FOR UPDATE OF s SKIP LOCKED)
        UPDATE app_settings s SET updated_at=now() FROM lease l WHERE l.id=s.id RETURNING s.id,l.show,l.tmdb_id")
        .fetch_optional(pool).await.map_err(database_error)
}

/// Whether the provider's own data rules out more episodes of a season. A full list or a
/// long silence does not.
pub(super) fn over(series: &Value, n: i32) -> bool {
    let today = chrono::Utc::now().date_naive().to_string();
    matches!(series["status"].as_str(), Some("Ended" | "Canceled"))
        || series["seasons"].as_array().is_some_and(|seasons| {
            seasons.iter().any(|s| {
                s["season_number"].as_i64().is_some_and(|v| v > n.into())
                    && s["air_date"]
                        .as_str()
                        .is_some_and(|d| !d.is_empty() && d <= today.as_str())
            })
        })
}

/// A requested season with every listed episode on disk whose guide does not prove an end.
/// Read it again soon after a new file, otherwise twice a day.
pub(super) async fn unproven(pool: &PgPool) -> Result<Option<(Uuid, String, i32)>, ApiError> {
    sqlx::query_as(include_str!("unproven.sql"))
        .fetch_optional(pool)
        .await
        .map_err(database_error)
}

async fn prove(pool: &PgPool, id: Uuid, source: &str, n: i32) -> Result<(), ApiError> {
    let tmdb = source.parse().map_err(|_| invalid())?;
    let series = video_lookup(pool, "tv", tmdb, "extras").await?;
    let raw = video_lookup(pool, "tv", tmdb, &format!("season/{n}")).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    check_source(&mut tx, id, tmdb).await?;
    sync(&mut tx, id, n, &raw, Some(over(&series, n))).await?;
    tx.commit().await.map_err(database_error)
}

async fn refresh(pool: &PgPool, token: Uuid, id: Uuid, source: &str) -> Result<(), ApiError> {
    let tmdb = source.parse().map_err(|_| invalid())?;
    let series = video_lookup(pool, "tv", tmdb, "extras").await?;
    let mut numbers: Vec<i32> = series["seasons"]
        .as_array()
        .ok_or_else(provider)?
        .iter()
        .filter_map(|s| s["season_number"].as_i64())
        .filter(|n| (1..=999).contains(n))
        .map(|n| n as i32)
        .collect();
    numbers.sort_unstable();
    let mut guides = Vec::new();
    for n in numbers.into_iter().rev().take(2) {
        let raw = video_lookup(pool, "tv", tmdb, &format!("season/{n}")).await?;
        if raw["episodes"].as_array().is_some_and(|v| v.is_empty()) {
            continue;
        }
        guides.push((n, raw));
    }
    if guides.is_empty() {
        return Err(provider());
    }
    let mut tx = pool.begin().await.map_err(database_error)?;
    check_source(&mut tx, id, tmdb).await?;
    // A disable/re-enable creates a new token. In-flight work then has no effect.
    if sqlx::query("SELECT FROM app_settings WHERE id=$1 AND key=$2 FOR UPDATE")
        .bind(token)
        .bind(key(id))
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .is_none()
    {
        return Ok(());
    }
    for (n, raw) in guides {
        sync(&mut tx, id, n, &raw, Some(over(&series, n))).await?
    }
    advance(&mut tx, token, id).await?;
    tx.commit().await.map_err(database_error)?;
    Ok(())
}
pub(super) async fn advance(
    tx: &mut Transaction<'_, Postgres>,
    token: Uuid,
    id: Uuid,
) -> Result<(), ApiError> {
    sqlx::query("WITH wanted AS (
        UPDATE episodes SET requested=true,updated_at=now() WHERE tv_show_id=$1 AND season_number>0
        AND NOT requested AND NOT has_file AND air_date BETWEEN
         (SELECT (value->>'since')::date FROM app_settings WHERE id=$2) AND current_date RETURNING season_id)
        UPDATE seasons SET requested=true,updated_at=now() WHERE id IN (SELECT season_id FROM wanted)")
        .bind(id).bind(token).execute(&mut **tx).await.map_err(database_error)?;
    sqlx::query(
        "UPDATE app_settings SET value=jsonb_build_object('since',current_date+1) WHERE id=$1",
    )
    .bind(token)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub async fn follow(pool: PgPool) {
    loop {
        let mut seconds = 60;
        if let Ok(Some((token, id, source))) = claim(&pool).await {
            seconds = 5;
            if let Err((status, _)) = refresh(&pool, token, id, &source).await {
                tracing::warn!(%id,%status,"Could not refresh followed series");
                let _=sqlx::query("UPDATE app_settings SET value=value||jsonb_build_object('failed',true) WHERE id=$1").bind(token).execute(&pool).await;
            }
        }
        if let Ok(Some((id, source, n))) = unproven(&pool).await {
            seconds = 5;
            if let Err((status, _)) = prove(&pool, id, &source, n).await {
                tracing::warn!(%id,season=n,%status,"Could not check whether a requested season is over");
                // Try again in ten minutes.
                let _=sqlx::query("UPDATE seasons SET guide_checked_at=now()-interval '11 hours 50 minutes' WHERE tv_show_id=$1 AND season_number=$2").bind(id).bind(n).execute(&pool).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    }
}
