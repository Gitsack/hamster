use super::*;
use std::time::Duration;
use tokio::{
    sync::{Mutex, Semaphore},
    time::{Instant, sleep_until, timeout},
};

static SLOTS: Semaphore = Semaphore::const_new(4);
static MUSIC: Mutex<Option<Instant>> = Mutex::const_new(None);
static TMDB: Mutex<Option<Instant>> = Mutex::const_new(None);

fn upstream() -> Error {
    problem(
        StatusCode::BAD_GATEWAY,
        "Metadata provider unavailable. Try again or add manually.",
    )
}
fn client() -> Result<reqwest::Client, Error> {
    reqwest::Client::builder()
        .user_agent("Hamster/2.0 (https://github.com/Gitsack/hamster)")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| upstream())
}
async fn pace(lock: &Mutex<Option<Instant>>, ms: u64) {
    let mut next = lock.lock().await;
    if let Some(at) = *next {
        sleep_until(at).await
    }
    *next = Some(Instant::now() + Duration::from_millis(ms));
}

async fn get(req: reqwest::RequestBuilder) -> Result<Value, Error> {
    let mut res = req.send().await.map_err(|_| upstream())?;
    if !res.status().is_success() {
        return Err(upstream());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| upstream())? {
        if bytes.len() + chunk.len() > 2_097_152 {
            return Err(upstream());
        }
        bytes.extend(chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| upstream())
}

pub async fn tmdb_key(pool: &PgPool) -> Result<Option<String>, sqlx::Error> {
    if let Ok(key) = std::env::var("TMDB_API_KEY")
        && !key.trim().is_empty()
    {
        return Ok(Some(key.trim().to_owned()));
    }
    sqlx::query_scalar("SELECT value #>> '{}' FROM app_settings WHERE key='tmdbApiKey' AND jsonb_typeof(value)='string' AND length(trim(value #>> '{}'))>0")
        .fetch_optional(pool).await
}

async fn tmdb(
    pool: &PgPool,
    c: &reqwest::Client,
    path: &str,
    q: Option<&str>,
) -> Result<Value, Error> {
    let key = tmdb_key(pool)
        .await
        .map_err(db)?
        .ok_or_else(|| bad("Add a TMDB API key in Settings → Libraries or set TMDB_API_KEY."))?;
    let mut req = c
        .get(format!("https://api.themoviedb.org/3/{path}"))
        .query(&[("api_key", key)]);
    if let Some(query) = q {
        req = req.query(&[("query", query)])
    }
    pace(&TMDB, 275).await;
    get(req).await
}

fn text(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}
fn year(v: &Value) -> Option<i32> {
    v.as_str()?.get(..4)?.parse().ok()
}
fn parse(kind: Kind, v: &Value) -> Option<Metadata> {
    let mut d = Metadata::default();
    match kind {
        Movies | Tvshows => {
            d.title = text(&v["title"]).or_else(|| text(&v["name"]))?;
            d.year = year(&v["release_date"]).or_else(|| year(&v["first_air_date"]));
            d.provider_id = Some(v["id"].as_u64()?.to_string());
            d.image =
                text(&v["poster_path"]).map(|p| format!("https://image.tmdb.org/t/p/w500{p}"));
            d.overview = text(&v["overview"]);
        }
        Books | Authors => {
            if kind == Books {
                d.title = text(&v["title"])?;
                d.creator = text(&v["author_name"][0]);
                d.creator_id = text(&v["author_key"][0]).map(|id| format!("/authors/{id}"));
                d.year = v["first_publish_year"]
                    .as_i64()
                    .and_then(|y| i32::try_from(y).ok())
                    .filter(|y| (1000..=9999).contains(y));
                d.image = v["cover_i"]
                    .as_u64()
                    .map(|n| format!("https://covers.openlibrary.org/b/id/{n}-L.jpg"));
                d.provider_id = text(&v["key"]);
            } else {
                d.title = text(&v["name"])?;
                d.provider_id = text(&v["key"]).map(|id| format!("/authors/{id}"));
            }
        }
        Albums | Artists => {
            d.provider_id = text(&v["id"]);
            if kind == Albums {
                d.title = text(&v["title"])?;
                d.creator = text(&v["artist-credit"][0]["artist"]["name"]);
                d.creator_id = text(&v["artist-credit"][0]["artist"]["id"]);
                d.year = year(&v["first-release-date"]);
                d.image = d
                    .provider_id
                    .as_ref()
                    .map(|id| format!("https://coverartarchive.org/release-group/{id}/front-500"));
            } else {
                d.title = text(&v["name"])?
            }
        }
    }
    Some(d)
}
fn busy() -> Error {
    problem(
        StatusCode::TOO_MANY_REQUESTS,
        "Another lookup is in progress. Try again shortly.",
    )
}
pub async fn recording_search(q: &str, artist: &str) -> Result<Value, Error> {
    let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
    let query = if artist.is_empty() {
        q.to_owned()
    } else {
        format!("{q} AND artist:{artist}")
    };
    let c = client()?;
    pace(&MUSIC, 1100).await;
    let data = get(c.get("https://musicbrainz.org/ws/2/recording/").query(&[
        ("query", query.as_str()),
        ("limit", "25"),
        ("fmt", "json"),
    ]))
    .await?;
    if !data["recordings"].is_array() {
        return Err(upstream());
    }
    Ok(data)
}

pub async fn search(pool: &PgPool, kind: Kind, q: &str) -> Result<Vec<Metadata>, Error> {
    let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
    let c = client()?;
    let (data, key) = match kind {
        Movies | Tvshows => (
            tmdb(
                pool,
                &c,
                if kind == Movies {
                    "search/movie"
                } else {
                    "search/tv"
                },
                Some(q),
            )
            .await?,
            "results",
        ),
        Books | Authors => {
            let url = if kind == Books {
                "https://openlibrary.org/search.json"
            } else {
                "https://openlibrary.org/search/authors.json"
            };
            (
                get(c.get(url).query(&[("q", q), ("limit", "15")])).await?,
                "docs",
            )
        }
        Artists | Albums => {
            let (endpoint, key) = if kind == Albums {
                ("release-group", "release-groups")
            } else {
                ("artist", "artists")
            };
            pace(&MUSIC, 1100).await;
            (
                get(c
                    .get(format!("https://musicbrainz.org/ws/2/{endpoint}/"))
                    .query(&[("query", q), ("limit", "15"), ("fmt", "json")]))
                .await?,
                key,
            )
        }
    };
    Ok(data[key]
        .as_array()
        .ok_or_else(upstream)?
        .iter()
        .take(20)
        .filter_map(|v| parse(kind, v))
        .collect())
}

pub async fn seasons(pool: &PgPool, id: &str) -> Result<Vec<Group>, Error> {
    let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
    timeout(Duration::from_secs(55), async {
        let c = client()?;
        let data = tmdb(pool, &c, &format!("tv/{id}"), None).await?;
        let rows = data["seasons"].as_array().ok_or_else(upstream)?;
        if rows.len() > 80 {
            return Err(bad("Over 80 seasons. Add manually instead."));
        }
        let mut groups = Vec::new();
        let mut count = 0;
        for row in rows {
            let number = row["season_number"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(upstream)?;
            let season = tmdb(pool, &c, &format!("tv/{id}/season/{number}"), None).await?;
            let episodes = season["episodes"].as_array().ok_or_else(upstream)?;
            count += episodes.len();
            if count > 5000 {
                return Err(bad("Over 5,000 episodes. Add manually instead."));
            }
            let entries = episodes
                .iter()
                .map(|ep| {
                    let n = ep["episode_number"]
                        .as_i64()
                        .and_then(|v| i32::try_from(v).ok())
                        .ok_or_else(upstream)?;
                    Ok((
                        n,
                        text(&ep["name"]).unwrap_or_else(|| format!("Episode {n}")),
                    ))
                })
                .collect::<Result<Vec<_>, Error>>()?;
            groups.push(Group {
                number,
                title: text(&row["name"]).unwrap_or_else(|| format!("Season {number}")),
                entries,
            });
        }
        Ok(groups)
    })
    .await
    .map_err(|_| upstream())?
}

fn track_groups(data: &Value) -> Result<(Vec<Group>, Vec<Value>), Error> {
    // Prefer a complete official edition, keeping its disc and track positions.
    let releases = data["releases"].as_array().ok_or_else(upstream)?;
    for official in [true, false] {
        'edition: for release in releases.iter().take(5) {
            if (release["status"] == "Official") != official {
                continue;
            }
            let Some(discs) = release["media"].as_array() else {
                continue;
            };
            if discs.is_empty() || discs.len() > 50 {
                continue;
            }
            let mut groups = Vec::<Group>::new();
            let mut details = Vec::new();
            let mut total = 0;
            for (i, disc) in discs.iter().enumerate() {
                let Some(tracks) = disc["tracks"].as_array() else {
                    continue 'edition;
                };
                total += tracks.len();
                if tracks.is_empty()
                    || total > 500
                    || disc["track-count"]
                        .as_u64()
                        .is_some_and(|n| n != tracks.len() as u64)
                {
                    continue 'edition;
                }
                let number = position(disc, i);
                if groups.iter().any(|g| g.number == number) {
                    continue 'edition;
                }
                let mut entries = Vec::new();
                for (j, track) in tracks.iter().enumerate() {
                    let Some(title) =
                        text(&track["title"]).or_else(|| text(&track["recording"]["title"]))
                    else {
                        continue 'edition;
                    };
                    let n = position(track, j);
                    if entries.iter().any(|(pos, _)| *pos == n) {
                        continue 'edition;
                    }
                    details.push(json!({"musicbrainzId":track["id"],"title":title,"position":n,
                        "discNumber":number,"duration":track["length"].as_f64().map(|ms|(ms/1000.).round() as u64),
                        "artistName":track["artist-credit"][0]["name"]}));
                    entries.push((n, title.chars().take(500).collect()));
                }
                groups.push(Group {
                    number,
                    title: format!("Disc {number}"),
                    entries,
                });
            }
            return Ok((groups, details));
        }
    }
    Err(bad(
        "No complete MusicBrainz track list found. Untick automatic lookup to continue.",
    ))
}

fn position(row: &Value, index: usize) -> i32 {
    row["position"]
        .as_u64()
        .filter(|n| (1..=9999).contains(n))
        .map(|n| n as i32)
        .unwrap_or(index as i32 + 1)
}

pub async fn tracks(id: &str) -> Result<Vec<Group>, Error> {
    Ok(track_data(id).await?.0)
}
pub async fn track_data(id: &str) -> Result<(Vec<Group>, Vec<Value>), Error> {
    let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
    let c = client()?;
    pace(&MUSIC, 1100).await;
    let data = get(c.get("https://musicbrainz.org/ws/2/release").query(&[
        ("release-group", id),
        ("inc", "recordings media"),
        ("limit", "5"),
        ("fmt", "json"),
    ]))
    .await
    .map_err(|_| {
        problem(
            StatusCode::BAD_GATEWAY,
            "MusicBrainz unavailable. Untick automatic lookup to continue.",
        )
    })?;
    track_groups(&data)
}

pub async fn metadata(pool: &PgPool, kind: Kind, id: &str, related: bool) -> Result<Value, Error> {
    let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
    let c = client()?;
    match kind {
        Movies | Tvshows => {
            let category = if kind == Movies { "movie" } else { "tv" };
            tmdb(pool, &c, &format!("{category}/{id}"), None).await
        }
        Books | Authors => {
            let suffix = if related {
                "/works.json?limit=100"
            } else {
                ".json"
            };
            get(c.get(format!("https://openlibrary.org{id}{suffix}"))).await
        }
        Artists | Albums => {
            let endpoint = match (kind, related) {
                (Artists, true) => {
                    format!("release-group?artist={id}&inc=artist-credits&limit=100&fmt=json")
                }
                (Artists, false) => format!("artist/{id}?fmt=json"),
                _ => format!("release-group/{id}?inc=artist-credits&fmt=json"),
            };
            pace(&MUSIC, 1100).await;
            get(c.get(format!("https://musicbrainz.org/ws/2/{endpoint}"))).await
        }
    }
}

/// Bounded candidates for an explicit, authenticated refresh. Only a public
/// numeric TMDB identifier may be sent as a personalization signal.
pub async fn recommend(
    pool: &PgPool,
    kind: &str,
    mode: &str,
    seed: Option<u32>,
    year: i32,
) -> Result<Vec<Value>, Error> {
    let (rows, reason) = match kind {
        "movie" | "tv" => {
            let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
            let category = if kind == "movie" { Movies } else { Tvshows };
            let date = if category == Movies {
                "primary_release_date"
            } else {
                "first_air_date"
            };
            let cutoff = year - if category == Movies { 20 } else { 15 };
            let (endpoint, reason) = match (mode, seed) {
                ("for-you", Some(n)) => (
                    format!("{kind}/{n}/recommendations"),
                    "Based on a recent save or request",
                ),
                ("classics", _) => (
                    format!("discover/{kind}?{date}.lte={cutoff}-12-31&sort_by=popularity.desc"),
                    "Popular classic",
                ),
                ("new", _) => (
                    format!(
                        "discover/{kind}?{date}.gte={}-01-01&sort_by=popularity.desc",
                        year - 1
                    ),
                    "Recent release",
                ),
                ("top-rated", _) => (format!("{kind}/top_rated"), "Top rated on TMDB"),
                _ => (format!("{kind}/popular"), "Popular on TMDB"),
            };
            let data = tmdb(pool, &client()?, &endpoint, None).await?;
            return Ok(data["results"]
                .as_array()
                .ok_or_else(upstream)?
                .iter()
                .take(20)
                .filter_map(|row| {
                    let metadata = parse(category, row)?;
                    let is_new = metadata.year.is_some_and(|release| release >= year - 1);
                    let mut pick = card(kind, metadata, reason)?;
                    pick["rating"] = json!(row["vote_average"].as_f64());
                    pick["isNew"] = json!(is_new);
                    pick["backdropUrl"] = json!(
                        text(&row["backdrop_path"])
                            .map(|path| format!("https://image.tmdb.org/t/p/w780{path}"))
                    );
                    pick["genres"] = json!(
                        row["genre_ids"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(genre)
                            .collect::<Vec<_>>()
                    );
                    Some(pick)
                })
                .collect());
        }
        "album" => {
            let query = match mode {
                "new" => format!(
                    "primarytype:album AND firstreleasedate:[{} TO {year}]",
                    year - 1
                ),
                "classics" => format!(
                    "primarytype:album AND firstreleasedate:[1950 TO {}]",
                    year - 20
                ),
                "top-rated" => return Err(bad("MusicBrainz has no top-rated feed.")),
                _ => "primarytype:album AND tag:rock".to_owned(),
            };
            (search(pool, Albums, &query).await?, "MusicBrainz selection")
        }
        "book" => {
            let query = match mode {
                "new" => format!("first_publish_year:[{} TO {year}]", year - 1),
                "classics" => format!("first_publish_year:[1800 TO {}]", year - 25),
                "top-rated" => "ratings_average:[4 TO 5] AND ratings_count:[100 TO *]".to_owned(),
                _ => "subject:fiction".to_owned(),
            };
            (search(pool, Books, &query).await?, "Open Library selection")
        }
        _ => return Err(bad("Unknown recommendation type.")),
    };
    Ok(rows
        .into_iter()
        .filter_map(|d| card(kind, d, reason))
        .collect())
}

// TMDB movie and TV genre IDs, matching the labels used by 1.x feedback.
fn genre(id: &Value) -> Option<&'static str> {
    Some(match id.as_u64()? {
        28 | 10759 => "Action",
        12 => "Adventure",
        16 => "Animation",
        35 => "Comedy",
        80 => "Crime",
        99 => "Documentary",
        18 => "Drama",
        10751 => "Family",
        14 => "Fantasy",
        36 => "History",
        27 => "Horror",
        10402 => "Music",
        9648 => "Mystery",
        10749 => "Romance",
        878 | 10765 => "Sci-Fi",
        10770 => "TV Movie",
        53 => "Thriller",
        10752 => "War",
        37 => "Western",
        10762 => "Kids",
        10763 => "News",
        10764 => "Reality",
        10766 => "Soap",
        10767 => "Talk",
        10768 => "Politics",
        _ => return None,
    })
}

fn card(kind: &str, d: Metadata, reason: &str) -> Option<Value> {
    let id = d.provider_id?;
    if id.is_empty() || id.len() > 64 || d.title.chars().count() > 255 {
        return None;
    }
    let mut card = json!({"key":format!("{kind}:{id}"),"mediaType":kind,"externalId":id,"title":d.title,
        "year":d.year,"subtitle":d.creator,"posterUrl":d.image,"overview":d.overview.map(|s|s.chars().take(1200).collect::<String>()),
        "genres":[],"reason":reason,"score":0,"isNew":false,"rating":null,"backdropUrl":null});
    if kind == "book" {
        card["creatorId"] = json!(d.creator_id);
    }
    if kind == "album" {
        card["albumRef"] = json!({"artistMbid":d.creator_id?,"releaseGroupMbid":id});
    }
    Some(card)
}

/// Bounded TMDB lookups used by recommendation and streaming availability views.
/// Keep route construction here so callers cannot supply arbitrary URLs.
pub async fn video_lookup(
    pool: &PgPool,
    kind: &str,
    id: u32,
    operation: &str,
) -> Result<Value, Error> {
    if !matches!(kind, "movie" | "tv") {
        return Err(bad("Invalid media type"));
    }
    let path = match operation {
        "popular" | "top_rated" => format!("{kind}/{operation}"),
        "similar" | "recommendations" if id > 0 => format!("{kind}/{id}/{operation}"),
        "extras" if id > 0 => format!("{kind}/{id}?append_to_response=credits,videos"),
        "watch" if id > 0 => format!("{kind}/{id}/watch/providers"),
        region if region.len() == 2 && region.bytes().all(|c| c.is_ascii_uppercase()) => {
            format!("watch/providers/{kind}?watch_region={region}")
        }
        _ => return Err(bad("Invalid video lookup")),
    };
    let _slot = SLOTS.try_acquire().map_err(|_| busy())?;
    tmdb(pool, &client()?, &path, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefer_complete_official_track_lists() {
        let data = json!({"releases":[
            {"media":[{"tracks":[{"title":"demo"}]}]},
            {"status":"Official","media":[{"track-count":2,"tracks":[{"title":"missing"}]}]},
            {"status":"Official","media":[{"tracks":[{"position":2,"title":"Intro"}]},{"tracks":[{"recording":{"title":"Finale"}}]}]}
        ]});
        let (groups, details) = track_groups(&data).unwrap();
        assert_eq!(details[0]["position"], 2);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].entries[0], (2, "Intro".into()));
        assert_eq!(groups[1].entries[0], (1, "Finale".into()));
        assert!(track_groups(&json!({"releases":[]})).is_err());
    }
    #[test]
    fn converts_provider_payloads() {
        let show = parse(
            Tvshows,
            &json!({"id":4,"name":"Show","first_air_date":"2022-01-03","poster_path":"/a.jpg"}),
        )
        .unwrap();
        assert_eq!(show.year, Some(2022));
        assert_eq!(show.provider_id.as_deref(), Some("4"));
        let album = parse(
            Albums,
            &json!({"title":"Intro","artist-credit":[{"artist":{"name":"Nova"}}]}),
        )
        .unwrap();
        assert_eq!(album.creator.as_deref(), Some("Nova"));
        let book = parse(Books, &json!({"title":"Intro","author_key":["OL25A"]})).unwrap();
        assert_eq!(book.creator_id.as_deref(), Some("/authors/OL25A"));
    }
}
