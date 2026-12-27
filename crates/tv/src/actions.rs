use super::*;
use axum::routing::{delete, post, put};
use serde::Deserialize;

pub fn admin_router() -> Router<PgPool> {
    Router::new()
        .route(
            "/tvshows/{id}/future",
            get(super::follow::status).put(super::follow::change),
        )
        .route(
            "/tvshows/{id}/season/{number}/guide",
            post(super::follow::guide),
        )
        .route(
            "/tvshows/{id}/request-missing",
            post(super::follow::request_missing),
        )
        .route(
            "/tvshows/{id}/season/{number}/request",
            post(season_request),
        )
        .route(
            "/tvshows/{id}/episodes/{episode}/request",
            post(episode_request),
        )
        .route("/tvshows/{id}/series-type", put(series_type))
        .route("/tvshows/{id}/season/{number}/episodes", post(add))
        .route("/tvshows/{id}/episodes/{episodeId}", delete(remove))
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum SeriesType {
    Standard,
    Anime,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Numbering {
    series_type: SeriesType,
    /// Replaces the stored names when present.
    alternate_titles: Option<Vec<String>>,
}

/// Anime releases count episodes across seasons and use romanized titles.
async fn series_type(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(change): Json<Numbering>,
) -> Result<Json<Value>, ApiError> {
    if change.alternate_titles.as_ref().is_some_and(|titles| {
        titles.len() > 20
            || titles
                .iter()
                .any(|t| t.trim().is_empty() || t.chars().count() > 255)
    }) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Enter up to 20 titles with at most 255 characters each.",
        ));
    }
    let anime = change.series_type == SeriesType::Anime;
    let mut tx = editing(&pool, &user, id, false).await?;
    let (tmdb, known) = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT tmdb_id,alternate_titles::text FROM tv_shows WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    let empty = known.is_none_or(|t| t.trim_matches('"') == "[]");
    let titles = match change.alternate_titles {
        Some(titles) => Some(titles.iter().map(|t| t.trim().to_owned()).collect()),
        // The switch also works while TMDB is unavailable.
        None if anime && empty => match tmdb.and_then(|v| v.parse().ok()) {
            Some(tmdb) => hamster_discovery::video_lookup(&pool, "tv", tmdb, "titles")
                .await
                .ok()
                .map(|raw| hamster_discovery::alternate_titles(&raw)),
            None => None,
        },
        None => None,
    };
    let row = sqlx::query_scalar::<_, Value>(
        "UPDATE tv_shows SET series_type=$2,alternate_titles=coalesce($3::json,alternate_titles),updated_at=now()
         WHERE id=$1 RETURNING json_build_object('seriesType',series_type,'alternateTitles',alternate_titles)",
    )
    .bind(id)
    .bind(if anime { "anime" } else { "standard" })
    .bind(titles.map(|t: Vec<String>| json!(t)))
    .fetch_optional(&pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| missing("TV show not found"))?;
    Ok(Json(row))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    requested: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Add {
    first_episode: i32,
    titles: Vec<String>,
    #[serde(default)]
    requested: bool,
}

pub(super) fn error(code: StatusCode, message: &str) -> ApiError {
    (code, Json(json!({"error":message})))
}

// Serialize changes within one series, so a bulk request cannot race a manual
// addition or leave the season totals inconsistent with its episodes.
pub(super) async fn editing(
    pool: &PgPool,
    user: &User,
    id: Uuid,
    manual: bool,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, ApiError> {
    if !user.is_admin {
        return Err(error(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    let mut tx = pool.begin().await.map_err(database_error)?;
    let tmdb = sqlx::query_scalar::<_, Option<String>>(
        "SELECT tmdb_id FROM tv_shows WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| missing("TV show not found"))?;
    if manual && tmdb.is_some_and(|s| !s.trim().is_empty()) {
        return Err(error(
            StatusCode::CONFLICT,
            "Only manual shows allow changes to the episode list.",
        ));
    }
    Ok(tx)
}

async fn season_request(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((id, n)): Path<(Uuid, i32)>,
    Json(data): Json<Wanted>,
) -> Result<Json<Value>, ApiError> {
    let requested = data.requested.unwrap_or(true);
    let mut tx = editing(&pool, &user, id, false).await?;
    let season: Uuid = sqlx::query_scalar(
        "UPDATE seasons SET requested=$3,updated_at=now()
        WHERE tv_show_id=$1 AND season_number=$2 RETURNING id",
    )
    .bind(id)
    .bind(n)
    .bind(requested)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| missing("Season not found"))?;
    sqlx::query(
        "UPDATE episodes SET requested=$3,updated_at=now() WHERE tv_show_id=$1 AND season_id=$2",
    )
    .bind(id)
    .bind(season)
    .bind(requested)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({"seasonNumber":n,"requested":requested})))
}

async fn episode_request(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((id, episode)): Path<(Uuid, Uuid)>,
    Json(data): Json<Wanted>,
) -> Result<Json<Value>, ApiError> {
    let requested = data.requested.unwrap_or(true);
    let mut tx = editing(&pool, &user, id, false).await?;
    let season: Uuid = sqlx::query_scalar(
        "UPDATE episodes SET requested=$3,updated_at=now()
        WHERE tv_show_id=$1 AND id=$2 RETURNING season_id",
    )
    .bind(id)
    .bind(episode)
    .bind(requested)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| missing("Episode not found"))?;
    sqlx::query("UPDATE seasons SET requested=EXISTS(SELECT FROM episodes WHERE season_id=$1 AND tv_show_id=$2 AND requested),
        updated_at=now() WHERE id=$1 AND tv_show_id=$2").bind(season).bind(id)
        .execute(&mut *tx).await.map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({"id":episode,"requested":requested})))
}

fn validate(n: i32, data: &mut Add) -> Result<(), ApiError> {
    if !(0..=999).contains(&n)
        || !(1..=500).contains(&data.titles.len())
        || !(1..=9999).contains(&data.first_episode)
        || data.first_episode + data.titles.len() as i32 > 10000
    {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Use season 0–999 and up to 500 episodes numbered 1–9999.",
        ));
    }
    for title in &mut data.titles {
        *title = title.trim().to_owned();
        if title.is_empty() || title.chars().count() > 255 || title.chars().any(char::is_control) {
            return Err(error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Enter one title per line, up to 255 characters each.",
            ));
        }
    }
    Ok(())
}

async fn add(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((id, n)): Path<(Uuid, i32)>,
    Json(mut data): Json<Add>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    validate(n, &mut data)?;
    let mut tx = editing(&pool, &user, id, true).await?;
    let label = if n == 0 {
        "Specials".to_owned()
    } else {
        format!("Season {n}")
    };
    let season:Uuid=sqlx::query_scalar("INSERT INTO seasons(tv_show_id,season_number,title,created_at)
        VALUES($1,$2,$3,now()) ON CONFLICT(tv_show_id,season_number) DO UPDATE SET updated_at=now() RETURNING id")
        .bind(id).bind(n).bind(label).fetch_one(&mut *tx).await.map_err(database_error)?;
    let added=sqlx::query("INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,requested,created_at)
        SELECT $1,$2,$3,$4::integer+ord::integer-1,title,$5,now() FROM unnest($6::text[]) WITH ORDINALITY AS x(title,ord)
        ON CONFLICT(tv_show_id,season_number,episode_number) DO NOTHING")
        .bind(id).bind(season).bind(n).bind(data.first_episode).bind(data.requested).bind(&data.titles)
        .execute(&mut *tx).await.map_err(database_error)?.rows_affected();
    if added != data.titles.len() as u64 {
        return Err(error(
            StatusCode::CONFLICT,
            "An episode number already exists. Nothing was added.",
        ));
    }
    recount(&mut tx, id, season).await?;
    tx.commit().await.map_err(database_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"id":season,"seasonNumber":n,"added":added})),
    ))
}

pub(super) async fn recount(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
    season: Uuid,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE seasons SET episode_count=(SELECT count(*) FROM episodes WHERE season_id=$1),
        requested=EXISTS(SELECT FROM episodes WHERE season_id=$1 AND requested),updated_at=now() WHERE id=$1")
        .bind(season).execute(&mut **tx).await.map_err(database_error)?;
    sqlx::query("UPDATE tv_shows SET season_count=(SELECT count(*) FROM seasons WHERE tv_show_id=$1 AND season_number>0),
        episode_count=(SELECT count(*) FROM episodes WHERE tv_show_id=$1),updated_at=now() WHERE id=$1")
        .bind(id).execute(&mut **tx).await.map_err(database_error)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Removal {
    confirm: bool,
}

async fn remove(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((id, episode)): Path<(Uuid, Uuid)>,
    Json(data): Json<Removal>,
) -> Result<Json<Value>, ApiError> {
    if !data.confirm {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Confirm episode removal first.",
        ));
    }
    let mut tx = editing(&pool, &user, id, true).await?;
    // Take the row lock before checking dependencies. New FK references then wait,
    // and dependencies committed during the lock wait are visible to the DELETE.
    let (season, manual, requested): (Uuid, bool, bool) = sqlx::query_as(
        "SELECT s.id, e.tmdb_id IS NULL AND e.imdb_id IS NULL AND s.tmdb_id IS NULL
            AND t.imdb_id IS NULL AND t.tvdb_id IS NULL, e.requested IS TRUE
         FROM episodes e JOIN seasons s ON s.id=e.season_id AND s.tv_show_id=e.tv_show_id
         JOIN tv_shows t ON t.id=e.tv_show_id
         WHERE e.tv_show_id=$1 AND e.id=$2 FOR UPDATE OF s,e",
    )
    .bind(id)
    .bind(episode)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| missing("Episode not found"))?;
    if !manual {
        return Err(error(
            StatusCode::CONFLICT,
            "Only manual episodes can be removed.",
        ));
    }
    if requested {
        return Err(error(
            StatusCode::CONFLICT,
            "Cancel the episode request first.",
        ));
    }
    let deleted = sqlx::query(
        "DELETE FROM episodes WHERE id=$1 AND tv_show_id=$2
         AND has_file IS FALSE AND episode_file_id IS NULL
         AND NOT EXISTS(SELECT FROM episode_files WHERE episode_id=$1)
         AND NOT EXISTS(SELECT FROM downloads WHERE episode_id=$1)
         AND NOT EXISTS(SELECT FROM history WHERE episode_id=$1)
         AND NOT EXISTS(SELECT FROM media_versions WHERE episode_id=$1)
         AND NOT EXISTS(SELECT FROM blacklisted_releases WHERE episode_id=$1)",
    )
    .bind(episode)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?
    .rows_affected();
    if deleted != 1 {
        return Err(error(
            StatusCode::CONFLICT,
            "This episode has a file or related activity and cannot be removed.",
        ));
    }
    recount(&mut tx, id, season).await?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({"id":episode,"removed":true})))
}

#[cfg(test)]
mod tests;
