//! Explicit refresh only. Never call metadata services from deck reads or feedback.
use super::*;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, time::timeout};

static RUNNING: Semaphore = Semaphore::const_new(2);
static RECENT: LazyLock<Mutex<HashMap<Uuid, Instant>>> = LazyLock::new(Default::default);

fn busy() -> Error {
    (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({"error":"Try refreshing again in a minute."})),
    )
}

pub(super) async fn refresh(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(query): Json<DeckQuery>,
) -> Reply {
    let _slot = RUNNING.try_acquire().map_err(|_| busy())?;
    if query
        .mode
        .as_ref()
        .is_some_and(|s| !MODES.contains(&s.as_str()))
    {
        return Err(bad());
    }
    {
        let mut recent = RECENT.lock().map_err(|_| busy())?;
        recent.retain(|_, at| at.elapsed() < Duration::from_secs(60));
        if recent.contains_key(&user.id) {
            return Err(busy());
        }
        recent.insert(user.id, Instant::now());
    }
    rebuild(&pool, user.id, query.mode, hamster_discovery::recommend).await
}

pub(super) async fn rebuild(
    pool: &PgPool,
    user: Uuid,
    mode: Option<String>,
    fetch: impl AsyncFn(&PgPool, &str, &str, Option<u32>, i32) -> Result<Vec<Value>, Error>,
) -> Reply {
    let (year, saved, choices) = sqlx::query_as::<_, (i32, Option<String>, Option<Vec<String>>)>(
        "SELECT extract(year FROM current_date)::integer,s.for_you_mode,s.for_you_types
         FROM (SELECT $1::uuid AS user_id) u LEFT JOIN user_settings s USING(user_id)",
    )
    .bind(user)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    let mode = mode
        .or(saved)
        .filter(|s| MODES.contains(&s.as_str()))
        .unwrap_or_else(|| "for-you".into());
    let mut issues = Vec::new();
    let mut updated = Vec::new();
    for kind in enabled_types(pool).await? {
        if choices
            .as_ref()
            .is_some_and(|list| !list.is_empty() && !list.iter().any(|t| t == kind))
        {
            continue;
        }
        let seed = if mode == "for-you" && matches!(kind, "movie" | "tv") {
            sqlx::query_scalar::<_, String>(
                "SELECT external_id FROM recommendation_feedback
                WHERE user_id=$1 AND media_type=$2 AND action IN ('requested','interested')
                AND external_id ~ '^[1-9][0-9]{0,8}$' ORDER BY created_at DESC LIMIT 1",
            )
            .bind(user)
            .bind(kind)
            .fetch_optional(pool)
            .await
            .map_err(db)?
            .and_then(|id| id.parse().ok())
        } else {
            None
        };
        let cards = match timeout(
            Duration::from_secs(12),
            fetch(pool, kind, &mode, seed, year),
        )
        .await
        {
            Ok(Ok(cards)) if !cards.is_empty() => cards,
            Ok(Err((_, Json(e)))) => {
                issues.push(format!(
                    "{kind}: {}",
                    e["error"].as_str().unwrap_or("Provider unavailable.")
                ));
                continue;
            }
            Ok(Ok(_)) => {
                issues.push(format!("{kind}: No results. Kept existing suggestions."));
                continue;
            }
            Err(_) => {
                issues.push(format!("{kind}: Refresh timed out."));
                continue;
            }
        };
        // Exclude owned titles without passing any library contents to providers.
        let table = match kind {
            "movie" => "movies WHERE tmdb_id",
            "tv" => "tv_shows WHERE tmdb_id",
            "album" => "albums WHERE musicbrainz_release_group_id::text",
            "book" => "books WHERE openlibrary_id",
            _ => return Err(bad()),
        };
        let sql = format!(
            "INSERT INTO for_you_pools(user_id,mode,media_type,cards,built_at)
            SELECT $1,$2,$3,coalesce(jsonb_agg(card ORDER BY pos),'[]'::jsonb),now()
            FROM jsonb_array_elements($4::jsonb) WITH ORDINALITY AS c(card,pos)
            WHERE NOT EXISTS(SELECT FROM {table}=card->>'externalId')
            ON CONFLICT(user_id,mode,media_type) DO UPDATE SET cards=excluded.cards,
                built_at=excluded.built_at,signals=NULL,stale=false"
        );
        sqlx::query(&sql)
            .bind(user)
            .bind(&mode)
            .bind(kind)
            .bind(Value::Array(cards))
            .execute(pool)
            .await
            .map_err(db)?;
        updated.push(kind);
    }
    if updated.is_empty() {
        let message = if issues.is_empty() {
            "No enabled media types match your preferences.".to_owned()
        } else {
            issues.join(" ")
        };
        return Err((StatusCode::BAD_GATEWAY, Json(json!({"error":message}))));
    }
    Ok(Json(json!({"updated":updated,"warnings":issues})))
}
