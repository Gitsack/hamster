use super::*;
use hamster_providers::{Provider, client};
use std::time::Duration;
use tokio::time::timeout;

async fn get(provider: Provider, req: reqwest::RequestBuilder) -> Result<Value, Error> {
    hamster_providers::json(provider, req, 2_097_152).await
}
fn source(kind: Kind) -> Provider {
    match kind {
        Movies | Tvshows => Provider::Tmdb,
        Books | Authors => Provider::OpenLibrary,
        Albums | Artists => Provider::MusicBrainz,
    }
}
fn musicbrainz(path: &str) -> String {
    format!("{}/{path}", Provider::MusicBrainz.base())
}
fn openlibrary(path: &str) -> String {
    format!("{}{path}", Provider::OpenLibrary.base())
}

pub async fn tmdb_key(pool: impl sqlx::PgExecutor<'_>) -> Result<Option<String>, sqlx::Error> {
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
    let key = tmdb_key(pool).await.map_err(db)?.ok_or_else(|| {
        bad("Add a TMDB API key in Settings → Media → Libraries or set TMDB_API_KEY.")
    })?;
    let mut req = c
        .get(format!("{}/{path}", Provider::Tmdb.base()))
        .query(&[("api_key", key)]);
    if let Some(query) = q {
        req = req.query(&[("query", query)])
    }
    get(Provider::Tmdb, req).await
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
pub async fn recording_search(q: &str, artist: &str) -> Result<Value, Error> {
    let query = if artist.is_empty() {
        q.to_owned()
    } else {
        format!("{q} AND artist:{artist}")
    };
    let data = get(
        Provider::MusicBrainz,
        client().get(musicbrainz("recording/")).query(&[
            ("query", query.as_str()),
            ("limit", "25"),
            ("fmt", "json"),
        ]),
    )
    .await?;
    if !data["recordings"].is_array() {
        return Err(Provider::MusicBrainz.unexpected());
    }
    Ok(data)
}

pub async fn search(pool: &PgPool, kind: Kind, q: &str) -> Result<Vec<Metadata>, Error> {
    let c = client();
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
            let url = openlibrary(if kind == Books {
                "/search.json"
            } else {
                "/search/authors.json"
            });
            (
                get(
                    Provider::OpenLibrary,
                    c.get(url).query(&[("q", q), ("limit", "15")]),
                )
                .await?,
                "docs",
            )
        }
        Artists | Albums => {
            let (endpoint, key) = if kind == Albums {
                ("release-group", "release-groups")
            } else {
                ("artist", "artists")
            };
            (
                get(
                    Provider::MusicBrainz,
                    c.get(musicbrainz(&format!("{endpoint}/"))).query(&[
                        ("query", q),
                        ("limit", "15"),
                        ("fmt", "json"),
                    ]),
                )
                .await?,
                key,
            )
        }
    };
    Ok(data[key]
        .as_array()
        .ok_or_else(|| source(kind).unexpected())?
        .iter()
        .take(20)
        .filter_map(|v| parse(kind, v))
        .collect())
}

pub(super) async fn search_year(
    pool: &PgPool,
    kind: Kind,
    q: &str,
    year: Option<i32>,
) -> Result<Vec<Metadata>, Error> {
    let (path, key) = if kind == Movies {
        ("search/movie", "year")
    } else {
        ("search/tv", "first_air_date_year")
    };
    let path = year.map_or_else(|| path.to_owned(), |year| format!("{path}?{key}={year}"));
    Ok(tmdb(pool, &client(), &path, Some(q)).await?["results"]
        .as_array()
        .ok_or_else(tmdb_unexpected)?
        .iter()
        .filter_map(|v| parse(kind, v))
        .collect())
}

pub(super) async fn title(pool: &PgPool, kind: Kind, id: u32) -> Result<Option<Metadata>, Error> {
    let section = if kind == Movies { "movie" } else { "tv" };
    let raw = tmdb(pool, &client(), &format!("{section}/{id}"), None).await?;
    Ok(parse(kind, &raw))
}

/// Anime releases use romanized titles, listed as alternatives on TMDB.
fn show(id: &str) -> String {
    format!("tv/{id}?append_to_response=alternative_titles")
}

pub async fn seasons(pool: &PgPool, id: &str) -> Result<(Vec<Group>, Value), Error> {
    timeout(Duration::from_secs(55), async {
        let c = client();
        let data = tmdb(pool, &c, &show(id), None).await?;
        let rows = data["seasons"].as_array().ok_or_else(tmdb_unexpected)?;
        if rows.len() > 80 {
            return Err(bad("Over 80 seasons. Add manually instead."));
        }
        let mut groups = Vec::new();
        let mut count = 0;
        for row in rows {
            let number = row["season_number"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(tmdb_unexpected)?;
            let season = tmdb(pool, &c, &format!("tv/{id}/season/{number}"), None).await?;
            let episodes = season["episodes"].as_array().ok_or_else(tmdb_unexpected)?;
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
                        .ok_or_else(tmdb_unexpected)?;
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
        Ok((groups, data))
    })
    .await
    .map_err(|_| {
        tracing::warn!(
            provider = "TMDB",
            show = id,
            "season lookup exceeded 55 seconds"
        );
        problem(
            StatusCode::GATEWAY_TIMEOUT,
            "TMDB took too long to list every season. Try again or add manually.",
        )
    })?
}
fn tmdb_unexpected() -> Error {
    Provider::Tmdb.unexpected()
}

fn track_groups(data: &Value) -> Result<(Vec<Group>, Vec<Value>), Error> {
    // Prefer a complete official edition, keeping its disc and track positions.
    let releases = data["releases"]
        .as_array()
        .ok_or_else(|| Provider::MusicBrainz.unexpected())?;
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
    let data = get(
        Provider::MusicBrainz,
        client().get(musicbrainz("release")).query(&[
            ("release-group", id),
            ("inc", "recordings media"),
            ("limit", "5"),
            ("fmt", "json"),
        ]),
    )
    .await
    .map_err(|(code, Json(mut body))| {
        let reason = body["error"].as_str().unwrap_or_default();
        body["error"] = json!(format!("{reason} Untick automatic lookup to continue."));
        (code, Json(body))
    })?;
    track_groups(&data)
}

pub async fn metadata(pool: &PgPool, kind: Kind, id: &str, related: bool) -> Result<Value, Error> {
    let c = client();
    match kind {
        Movies | Tvshows => {
            let path = if kind == Movies {
                format!("movie/{id}")
            } else {
                show(id)
            };
            tmdb(pool, &c, &path, None).await
        }
        Books | Authors => {
            let suffix = if related {
                "/works.json?limit=100"
            } else {
                ".json"
            };
            get(
                Provider::OpenLibrary,
                c.get(openlibrary(&format!("{id}{suffix}"))),
            )
            .await
        }
        Artists | Albums => {
            let endpoint = match (kind, related) {
                (Artists, true) => {
                    format!("release-group?artist={id}&inc=artist-credits&limit=100&fmt=json")
                }
                (Artists, false) => format!("artist/{id}?fmt=json"),
                _ => format!("release-group/{id}?inc=artist-credits&fmt=json"),
            };
            get(Provider::MusicBrainz, c.get(musicbrainz(&endpoint))).await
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
            let data = tmdb(pool, &client(), &endpoint, None).await?;
            return Ok(data["results"]
                .as_array()
                .ok_or_else(tmdb_unexpected)?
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
                    pick["genres"] = json!(video_genres(row));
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

pub fn video_genres(row: &Value) -> Vec<&'static str> {
    row["genre_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(genre)
        .collect()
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

/// A request card for one album or book, built from the provider's own record so
/// an approval never trusts the title, cover or creator a member saved.
pub async fn library_card(pool: &PgPool, kind: &str, external: &str) -> Result<Value, Error> {
    let category = match kind {
        "album" => Albums,
        "book" => Books,
        _ => return Err(bad("Invalid media type")),
    };
    let id = enrich::canonical(category, external)?;
    let raw = metadata(pool, category, &id, false).await?;
    let found = if category == Albums {
        parse(Albums, &raw)
    } else {
        work(&raw)
    };
    found
        .and_then(|d| card(kind, d, "Requested"))
        .ok_or_else(|| source(category).unexpected())
}

/// An Open Library work record. Search rows and work records name fields differently.
fn work(v: &Value) -> Option<Metadata> {
    Some(Metadata {
        title: text(&v["title"])?,
        provider_id: text(&v["key"]),
        creator_id: text(&v["authors"][0]["author"]["key"]),
        year: v["first_publish_date"].as_str().and_then(|s| {
            s.split(|c: char| !c.is_ascii_digit())
                .find(|part| part.len() == 4)?
                .parse()
                .ok()
        }),
        image: v["covers"][0]
            .as_u64()
            .map(|n| format!("https://covers.openlibrary.org/b/id/{n}-L.jpg")),
        overview: match &v["description"] {
            Value::String(s) => Some(s.clone()),
            other => text(&other["value"]),
        },
        ..Default::default()
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Explore {
    category: Option<String>,
    page: Option<u16>,
    genre_id: Option<u32>,
    sort_by: Option<String>,
    year: Option<u16>,
    min_rating: Option<f32>,
    language: Option<String>,
    max_runtime: Option<u16>,
    region: Option<String>,
    provider_id: Option<u32>,
}

impl Explore {
    pub fn personal(&self) -> bool {
        self.category.as_deref() == Some("recommendations")
    }

    fn path(&self, kind: &str, seed: Option<u32>) -> Result<Option<String>, Error> {
        let category = self.category.as_deref().unwrap_or("popular");
        let page = self.page.unwrap_or(1);
        let invalid = || bad("Invalid discovery category, page or filter.");
        if !matches!(kind, "movie" | "tv")
            || !(1..=500).contains(&page)
            || (!matches!(category, "genre" | "filtered")
                && (self.genre_id.is_some()
                    || self.sort_by.is_some()
                    || self.year.is_some()
                    || self.min_rating.is_some()
                    || self.language.is_some()
                    || self.max_runtime.is_some()
                    || self.region.is_some()
                    || self.provider_id.is_some()))
        {
            return Err(invalid());
        }
        let path = match (kind, category) {
            (_, "popular" | "top_rated") | ("movie", "now_playing") | ("tv", "on_the_air") => {
                format!("{kind}/{category}?page={page}")
            }
            (_, "trending") => format!("trending/{kind}/week?page={page}"),
            (_, "recommendations") => {
                let Some(id) = seed.filter(|id| *id != 0) else {
                    return Ok(None);
                };
                format!("{kind}/{id}/recommendations?page={page}")
            }
            (_, "genre" | "filtered") => {
                let sort = self.sort_by.as_deref().unwrap_or("popularity.desc");
                let known = self.genre_id.map_or(category == "filtered", |id| {
                    matches!(id, 16 | 35 | 80 | 99 | 18 | 10751 | 9648 | 37)
                        || match kind {
                            "movie" => matches!(
                                id,
                                28 | 12 | 14 | 36 | 27 | 10402 | 10749 | 878 | 10770 | 53 | 10752
                            ),
                            _ => matches!(id, 10759 | 10762..=10768),
                        }
                });
                if !known
                    || !matches!(
                        (kind, sort),
                        (_, "popularity.desc" | "vote_average.desc")
                            | ("movie", "primary_release_date.desc" | "revenue.desc")
                            | ("tv", "first_air_date.desc")
                    )
                {
                    return Err(invalid());
                }
                let mut args = Vec::new();
                if let Some(id) = self.genre_id {
                    args.push(format!("with_genres={id}"));
                }
                args.push(format!("sort_by={sort}&page={page}"));
                if let Some(year) = self.year {
                    if !(1870..=2100).contains(&year) {
                        return Err(invalid());
                    }
                    let field = if kind == "movie" {
                        "primary_release_year"
                    } else {
                        "first_air_date_year"
                    };
                    args.push(format!("{field}={year}"));
                }
                if let Some(rating) = self.min_rating {
                    if !(0.0..=10.0).contains(&rating) {
                        return Err(invalid());
                    }
                    args.push(format!("vote_average.gte={rating}"));
                }
                if let Some(code) = &self.language {
                    if code.len() != 2 || !code.bytes().all(|c| c.is_ascii_lowercase()) {
                        return Err(invalid());
                    }
                    args.push(format!("with_original_language={code}"));
                }
                if let Some(runtime) = self.max_runtime {
                    if !(1..=1440).contains(&runtime) {
                        return Err(invalid());
                    }
                    args.push(format!("with_runtime.gte=1&with_runtime.lte={runtime}"));
                }
                if let Some(region) = &self.region {
                    if region.len() != 2 || !region.bytes().all(|c| c.is_ascii_uppercase()) {
                        return Err(invalid());
                    }
                    args.push(format!("watch_region={region}"));
                    match self.provider_id {
                        Some(0 | 1_000_000..) => return Err(invalid()),
                        Some(id) => args.push(format!("with_watch_providers={id}")),
                        // TMDB only applies watch_region alongside an offer type or service.
                        None => args.push(
                            "with_watch_monetization_types=flatrate%7Cfree%7Cads%7Crent%7Cbuy"
                                .into(),
                        ),
                    }
                } else if self.provider_id.is_some() {
                    return Err(invalid());
                }
                format!("discover/{kind}?{}", args.join("&"))
            }
            _ => return Err(invalid()),
        };
        Ok(Some(path))
    }

    /// Validate before touching TMDB. Missing configuration and upstream
    /// failures leave the client free to show local suggestions instead.
    pub async fn fetch(
        &self,
        pool: &PgPool,
        kind: &str,
        seed: Option<u32>,
    ) -> Result<Option<Value>, Error> {
        let Some(path) = self.path(kind, seed)? else {
            return Ok(None);
        };
        // A browse page starts several lanes together. The provider client
        // queues them, and a failure is already logged there.
        Ok(tmdb(pool, &client(), &path, None).await.ok())
    }
}

/// The TMDB ID of a movie, or None if TMDB does not know its IMDb ID.
pub async fn movie_by_imdb(pool: &PgPool, imdb: &str) -> Result<Option<String>, Error> {
    if !imdb
        .strip_prefix("tt")
        .is_some_and(|n| !n.is_empty() && n.len() <= 20 && n.bytes().all(|c| c.is_ascii_digit()))
    {
        return Ok(None);
    }
    let path = format!("find/{imdb}?external_source=imdb_id");
    let found = tmdb(pool, &client(), &path, None).await?;
    let movies = found["movie_results"]
        .as_array()
        .ok_or_else(|| Provider::Tmdb.unexpected())?;
    Ok(match movies.as_slice() {
        [movie] => movie["id"].as_u64().map(|id| id.to_string()),
        _ => None,
    })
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
        "collection" if kind == "movie" && id > 0 => format!("collection/{id}"),
        "person" if id > 0 => format!("person/{id}?append_to_response={kind}_credits"),
        "extras" if id > 0 => format!("{kind}/{id}?append_to_response=credits,videos"),
        "titles" if kind == "tv" && id > 0 => show(&id.to_string()),
        "watch" if id > 0 => format!("{kind}/{id}/watch/providers"),
        op if id > 0
            && kind == "tv"
            && op
                .strip_prefix("season/")
                .and_then(|n| n.parse::<u16>().ok())
                .is_some_and(|n| n <= 999) =>
        {
            format!("tv/{id}/{op}")
        }
        region if region.len() == 2 && region.bytes().all(|c| c.is_ascii_uppercase()) => {
            format!("watch/providers/{kind}?watch_region={region}")
        }
        _ => return Err(bad("Invalid video lookup")),
    };
    tmdb(pool, &client(), &path, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn work_records_become_request_cards() {
        let raw = json!({"key":"/works/OL5W","title":"Dune","first_publish_date":"August 1, 1965",
            "authors":[{"author":{"key":"/authors/OL7A"}}],"covers":[42],"description":{"value":"Arrakis"}});
        let card = card("book", work(&raw).unwrap(), "Requested").unwrap();
        assert_eq!(card["externalId"], "/works/OL5W");
        assert_eq!(card["year"], 1965);
        assert_eq!(card["creatorId"], "/authors/OL7A");
        assert_eq!(card["overview"], "Arrakis");
        assert_eq!(
            card["posterUrl"],
            "https://covers.openlibrary.org/b/id/42-L.jpg"
        );
        let bare = work(&json!({"key":"/works/OL6W","title":"Untitled draft"})).unwrap();
        assert_eq!((bare.year, bare.image, bare.creator_id), (None, None, None));
        assert!(work(&json!({"key":"/works/OL7W"})).is_none());
    }

    #[test]
    fn explore_routes_are_bounded_and_media_specific() {
        let path = |kind, params: Value, seed| {
            serde_json::from_value::<Explore>(params)
                .unwrap()
                .path(kind, seed)
        };
        for (kind, params, expected) in [
            ("movie", json!({}), "movie/popular?page=1"),
            (
                "movie",
                json!({"category":"trending","page":500}),
                "trending/movie/week?page=500",
            ),
            (
                "tv",
                json!({"category":"on_the_air"}),
                "tv/on_the_air?page=1",
            ),
            (
                "tv",
                json!({"category":"recommendations"}),
                "tv/123/recommendations?page=1",
            ),
            (
                "movie",
                json!({"category":"genre","genreId":28,"sortBy":"revenue.desc"}),
                "discover/movie?with_genres=28&sort_by=revenue.desc&page=1",
            ),
            (
                "tv",
                json!({"category":"genre","genreId":10765,"sortBy":"first_air_date.desc"}),
                "discover/tv?with_genres=10765&sort_by=first_air_date.desc&page=1",
            ),
        ] {
            assert_eq!(
                path(kind, params, Some(123)).unwrap().as_deref(),
                Some(expected)
            );
        }
        assert!(
            path("movie", json!({"category":"recommendations"}), None)
                .unwrap()
                .is_none()
        );
        for params in [
            json!({"category":"now_playing"}),
            json!({"category":"../movie"}),
            json!({"category":"genre"}),
            json!({"category":"genre","genreId":28}),
            json!({"category":"genre","genreId":16,"sortBy":"revenue.desc"}),
            json!({"category":"genre","genreId":16,"sortBy":"popularity.desc&x=1"}),
            json!({"page":0}),
            json!({"page":501}),
            json!({"genreId":16}),
        ] {
            assert!(path("tv", params, None).is_err());
        }
        assert!(serde_json::from_value::<Explore>(json!({"extra":"foo"})).is_err());

        let combined = json!({"category":"filtered","genreId":18,"year":2024,
            "region":"AT","providerId":8,"minRating":7.5,"maxRuntime":95,"language":"de","page":2});
        for (kind, field) in [
            ("movie", "primary_release_year"),
            ("tv", "first_air_date_year"),
        ] {
            assert_eq!(
                path(kind, combined.clone(), None).unwrap().unwrap(),
                format!(
                    "discover/{kind}?with_genres=18&sort_by=popularity.desc&page=2&{field}=2024&vote_average.gte=7.5&with_original_language=de&with_runtime.gte=1&with_runtime.lte=95&watch_region=AT&with_watch_providers=8"
                )
            );
            let regional = path(kind, json!({"category":"filtered","region":"US"}), None)
                .unwrap()
                .unwrap();
            assert!(regional.contains("watch_region=US&with_watch_monetization_types="));
            for params in [
                json!({"category":"trending","year":2000}),
                json!({"category":"filtered","year":9999}),
                json!({"category":"filtered","maxRuntime":0}),
                json!({"category":"filtered","minRating":11}),
                json!({"category":"filtered","region":"de"}),
                json!({"category":"filtered","providerId":1}),
                json!({"category":"filtered","region":"AT","providerId":0}),
                json!({"category":"filtered","language":"en&x=1"}),
            ] {
                assert!(path(kind, params, None).is_err());
            }
        }
    }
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
