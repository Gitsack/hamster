//! Optional public recommendation feeds. Library and feedback state is added per request.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, OnceCell};

// Coalesce simultaneous opens of the same public feed. Never cache account data or credentials.
type Feeds = HashMap<String, (Instant, Arc<OnceCell<Arc<Value>>>)>;
static FEEDS: LazyLock<Mutex<Feeds>> = LazyLock::new(Default::default);

async fn cached(key: String, fetch: impl Future<Output = Option<Value>>) -> Option<Arc<Value>> {
    let slot = {
        let mut feeds = FEEDS.lock().await;
        feeds.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(900));
        if feeds.len() >= 12
            && !feeds.contains_key(&key)
            && let Some(oldest) = feeds
                .iter()
                .min_by_key(|(_, entry)| entry.0)
                .map(|(key, _)| key.clone())
        {
            feeds.remove(&oldest);
        }
        feeds
            .entry(key)
            .or_insert_with(|| (Instant::now(), Arc::default()))
            .1
            .clone()
    };
    slot.get_or_try_init(|| async { fetch.await.map(Arc::new).ok_or(()) })
        .await
        .ok()
        .cloned()
}

const POPULAR: &str = r#"query GetPopularTitles($country:Country!, $language:Language!, $filter:TitleFilter) {
    popularTitles(country:$country, language:$language, first:20, filter:$filter, sortBy:POPULAR, sortRandomSeed:0) {
      edges { node { content(country:$country, language:$language) {
        title originalReleaseYear posterUrl externalIds { tmdbId }
      }}}
    }
}"#;

async fn simkl(kind: &str, window: &str, client_id: &str) -> Option<Value> {
    let category = if kind == "movie" { "movies" } else { "tv" };
    let version = env!("CARGO_PKG_VERSION");
    let client = reqwest::Client::builder()
        .user_agent(format!("hamster/{version}"))
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let mut request = client
        .get(format!(
            "https://data.simkl.in/discover/trending/{category}/{window}_100.json"
        ))
        .query(&[("app-name", "hamster"), ("app-version", version)]);
    if !client_id.is_empty() {
        request = request.query(&[("client_id", client_id)]);
    }
    let data = justwatch::read_json(request.send().await.ok()?.error_for_status().ok()?).await?;
    data.is_array().then_some(data)
}

fn poster(raw: &Value, simkl: bool) -> Option<String> {
    let value = raw.as_str()?.trim();
    if value.is_empty() || value.len() > 400 {
        return None;
    }
    if simkl {
        // The CDN serves both flat keys and sharded paths like 19/19202717887ea1f3a9.
        let key = if let Some((folder, key)) = value.split_once('/') {
            if folder.is_empty() || !folder.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            key
        } else {
            value
        };
        return (!key.is_empty()
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
        .then(|| format!("https://simkl.in/posters/{value}_m.jpg"));
    }
    let path = value
        .strip_prefix("https://images.justwatch.com/")
        .unwrap_or(value)
        .trim_start_matches('/')
        .replace("{profile}", "s332")
        .replace("{format}", "webp");
    (!path.is_empty()
        && !path.contains("..")
        && path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/-_.".contains(&c)))
    .then(|| format!("https://images.justwatch.com/{path}"))
}

fn normalize(data: &Value, is_simkl: bool, seen: &mut HashSet<u32>) -> Vec<Value> {
    let rows = if is_simkl {
        data
    } else {
        &data["data"]["popularTitles"]["edges"]
    };
    rows.as_array()
        .into_iter()
        .flatten()
        .take(50)
        .filter_map(|row| {
            let (entry, id, year, image) = if is_simkl {
                (row, &row["ids"]["tmdb"], &row["year"], &row["poster"])
            } else {
                let item = &row["node"]["content"];
                (
                    item,
                    &item["externalIds"]["tmdbId"],
                    &item["originalReleaseYear"],
                    &item["posterUrl"],
                )
            };
            let id = id
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .or_else(|| id.as_str()?.parse().ok())?;
            let title = entry["title"].as_str()?.trim();
            if id == 0
                || title.is_empty()
                || title.len() > 500
                || entry["adult"] == true
                || !seen.insert(id)
            {
                return None;
            }
            let year = year
                .as_str()
                .map(str::to_owned)
                .or_else(|| year.as_u64().map(|n| n.to_string()))
                .or_else(|| {
                    let date = entry["release_date"].as_str()?;
                    let year = date.rsplit('/').next()?;
                    (year.len() == 4 && year.bytes().all(|c| c.is_ascii_digit()))
                        .then(|| year.to_owned())
                });
            Some(json!({
                "id": id, "title": title, "release_date": year,
                "overview": entry["overview"].as_str().unwrap_or_default(),
                "vote_average": entry["ratings"]["simkl"]["rating"].as_f64(),
                "poster": poster(image, is_simkl)
            }))
        })
        .take(20)
        .collect()
}

pub(super) async fn lanes(pool: &PgPool, user: Uuid, kind: &str, source: &str) -> Reply {
    let (settings, client_id, enabled) =
        sqlx::query_as::<_, (Option<Value>, Option<String>, Option<bool>)>(
            "SELECT (SELECT value FROM app_settings WHERE key='recommendationSettings'),
        (SELECT value#>>'{}' FROM app_settings WHERE key='simklClientId' AND jsonb_typeof(value)='string'),
        (SELECT value='true'::jsonb FROM app_settings WHERE key='justwatchEnabled')",
        )
        .fetch_one(pool)
        .await
        .map_err(db)?;
    let settings = settings.unwrap_or_default();
    let client_id = client_id.as_deref().unwrap_or_default().trim();
    let movies = kind == "movie";
    let suffix = if movies { "movies" } else { "shows" };
    let feeds = match source {
        "simkl"
            if settings["simklEnabled"]
                .as_bool()
                .unwrap_or(!client_id.is_empty()) =>
        {
            let (week, month) = tokio::join!(
                cached(format!("simkl-{kind}-week"), simkl(kind, "week", client_id)),
                cached(
                    format!("simkl-{kind}-month"),
                    simkl(kind, "month", client_id)
                )
            );
            vec![
                ("week", "Trending on Simkl", week),
                ("month", "Popular this month", month),
            ]
        }
        "justwatch"
            if enabled != Some(false)
                && settings["justwatchEnabled"].as_bool().or(enabled) == Some(true) =>
        {
            let region = streaming::selection(pool, user).await?.region;
            let payload = json!({
                "query": POPULAR,
                "variables": {
                    "country": region, "language": "en",
                    "filter": {
                        "objectTypes": [if movies { "MOVIE" } else { "SHOW" }],
                        "monetizationTypes": ["FLATRATE"]
                    }
                }
            });
            let response = cached(format!("justwatch-{region}-{kind}"), async {
                let data = justwatch::graph(payload).await?;
                data["data"]["popularTitles"]["edges"]
                    .is_array()
                    .then_some(data)
            })
            .await;
            vec![(
                "popular",
                if movies {
                    "Popular Streaming Movies"
                } else {
                    "Popular Streaming Shows"
                },
                response,
            )]
        }
        _ => vec![],
    };
    let mut seen = HashSet::new();
    let mut lanes = Vec::new();
    for (period, label, data) in feeds {
        let Some(data) = data else { continue };
        let rows = normalize(&data, source == "simkl", &mut seen);
        if rows.is_empty() {
            continue;
        }
        let mut items =
            video::enrich(pool, user, kind, json!({"results":rows}), label, false).await?;
        for item in &mut items {
            if let Some(row) = rows.iter().find(|row| row["id"] == item["tmdbId"]) {
                item["posterUrl"] = row["poster"].clone();
            }
        }
        if !items.is_empty() {
            lanes.push(json!({"key":format!("{source}-{period}-{suffix}"),"label":label,"source":source,"items":items}));
        }
    }
    Ok(Json(json!({"lanes":lanes})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simkl_preserves_order_and_deduplicates_between_lanes() {
        let weekly = json!([
            {"ids":{"tmdb":"19"},"title":"First","poster":"4_21","year":2024},
            {"ids":{"tmdb":19},"title":"Duplicate"},
            {"ids":{"tmdb":21},"title":"Adult","adult":true},
            {"ids":{"tmdb":0},"title":"Missing"}
        ]);
        let monthly = json!([
            {"ids":{"tmdb":19},"title":"Repeated"},
            {"ids":{"tmdb":23},"title":"Next","poster":"../bad"}
        ]);
        let mut seen = HashSet::new();
        let rows = normalize(&weekly, true, &mut seen);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], 19);
        assert_eq!(rows[0]["release_date"], "2024");
        assert_eq!(rows[0]["poster"], "https://simkl.in/posters/4_21_m.jpg");
        let rows = normalize(&monthly, true, &mut seen);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], 23);
        assert!(rows[0]["poster"].is_null());
    }

    #[test]
    fn simkl_cdn_paths_and_release_dates() {
        let data = json!([{"ids":{"tmdb":"19"},"title":"Film","poster":"19/19202717887ea1f3a9",
            "release_date":"12/15/2026","overview":"A journey"}]);
        let rows = normalize(&data, true, &mut HashSet::new());
        assert_eq!(
            rows[0]["poster"],
            "https://simkl.in/posters/19/19202717887ea1f3a9_m.jpg"
        );
        assert_eq!(rows[0]["release_date"], "2026");
        assert_eq!(rows[0]["overview"], "A journey");
        for bad in [
            "../key",
            "/key",
            "1/",
            "1/../key",
            "1/key?query",
            "1/key/2",
            "https://example.com/img",
        ] {
            assert!(poster(&json!(bad), true).is_none());
        }
    }

    #[test]
    fn justwatch_uses_external_ids_and_poster_templates() {
        let response = json!({"data":{"popularTitles":{"edges":[
            {"node":{"content":{"title":"First","externalIds":{"tmdbId":"32"},"originalReleaseYear":2010,
            "posterUrl":"/poster/4/{profile}/art.{format}"}}},
            {"node":{"content":{"title":"Missing ID"}}}
        ]}}});
        let rows = normalize(&response, false, &mut HashSet::new());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], 32);
        assert_eq!(
            rows[0]["poster"],
            "https://images.justwatch.com/poster/4/s332/art.webp"
        );
        assert!(poster(&json!("https://example.org/a.jpg"), false).is_none());
    }
}
