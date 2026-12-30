//! Searches against a library item. The ticket captures the actual target and
//! verdict. Never trust a client-supplied URL, title or acceptance decision.
use super::*;
pub(super) mod selection;
use axum::extract::Path;
use hamster_formats::bitrate::{self, Footage};
use hamster_titles::{Identity, Series, normalize};
use provider::Categories;
use std::cmp::Reverse;

pub(super) fn router() -> Router<PgPool> {
    let mut app = Router::new()
        .route("/queue/requested-status", get(selection::requested_status))
        .route("/queue/search-requested", post(selection::search_requested));
    for (prefix, section) in [
        ("/movies/{id}", Section::Movies),
        ("/albums/{id}", Section::Albums),
        ("/books/{id}", Section::Books),
        ("/tvshows/{id}", Section::Tvshows),
        ("/tvshows/{id}/episodes/{episode}", Section::Tvshows),
    ] {
        app = app.merge(
            Router::new()
                .route(&format!("{prefix}/releases"), get(releases))
                .route(&format!("{prefix}/download"), post(download))
                .route(&format!("{prefix}/search"), post(selection::search))
                .route(&format!("{prefix}/redownload"), post(selection::redownload))
                .layer(Extension(section)),
        );
    }
    app.merge(
        Router::new()
            .route(
                "/tvshows/{id}/season/{number}/redownload",
                post(selection::redownload),
            )
            .layer(Extension(Section::Tvshows)),
    )
}

#[derive(Deserialize)]
pub(super) struct Ids {
    pub id: Uuid,
    pub episode: Option<Uuid>,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Scope {
    pub item: Target,
    pub episode: Option<Uuid>,
}
impl Scope {
    fn new(section: Section, path: Ids) -> Self {
        Self {
            item: Target {
                section,
                id: path.id,
            },
            episode: path.episode,
        }
    }
    // Serialize dispatches for a concrete file. A show may have several separate
    // season packs, so whole-show tickets still use the release-title lock alone.
    pub(super) async fn lock_target(
        self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<(), Error> {
        let (field, id) = match (self.item.section, self.episode) {
            (Section::Tvshows, Some(id)) => {
                let exists = sqlx::query_scalar::<_, bool>(
                    "SELECT true FROM episodes WHERE id=$1 AND tv_show_id=$2 FOR SHARE",
                )
                .bind(id)
                .bind(self.item.id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
                if exists.is_none() {
                    return Err(missing());
                }
                ("episode_id", id)
            }
            (Section::Tvshows, None) => return Ok(()),
            (Section::Movies, _) => ("movie_id", self.item.id),
            (Section::Albums, _) => ("album_id", self.item.id),
            (Section::Books, _) => ("book_id", self.item.id),
        };
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 1))")
            .bind(id.to_string())
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        let active=sqlx::query_scalar::<_,bool>(&format!("SELECT EXISTS(SELECT FROM downloads WHERE {field}=$1 AND status IN ('queued','downloading','paused','importing'))")).bind(id).fetch_one(&mut **tx).await.map_err(db)?;
        if active {
            return Err(error(
                StatusCode::CONFLICT,
                "This item is already in the queue",
            ));
        }
        Ok(())
    }
}
fn missing() -> Error {
    error(StatusCode::NOT_FOUND, "Library item or episode not found")
}
pub(super) struct Context {
    pub scope: Scope,
    pub profile: Value,
    profile_id: Option<Uuid>,
    formats: Vec<Value>,
    scorer: hamster_formats::ReleaseScorer,
    title: String,
    query: String,
    /// Other names for the same item, such as an absolute episode number.
    aliases: Vec<String>,
    identity: Option<Identity>,
    pub(super) categories: Categories,
    episode: Option<regex::Regex>,
    footage: Footage,
}
impl Context {
    async fn load(
        pool: &PgPool,
        scope: Scope,
        profile_override: Option<Uuid>,
    ) -> Result<Self, Error> {
        let sql = match scope.item.section {
            Section::Movies => {
                "SELECT title,concat_ws(' ',title,year),quality_profile_id,original_language FROM movies WHERE id=$1"
            }
            Section::Tvshows => {
                "SELECT title,title,quality_profile_id,original_language FROM tv_shows WHERE id=$1"
            }
            Section::Albums => {
                "SELECT b.title,concat_ws(' ',a.name,b.title),a.quality_profile_id,NULL::text FROM albums b JOIN artists a ON b.artist_id=a.id WHERE b.id=$1"
            }
            Section::Books => {
                "SELECT b.title,concat_ws(' ',a.name,b.title),a.quality_profile_id,NULL::text FROM books b JOIN authors a ON b.author_id=a.id WHERE b.id=$1"
            }
        };
        let (title, mut query, id, original) =
            sqlx::query_as::<_, (String, String, Option<Uuid>, Option<String>)>(sql)
                .bind(scope.item.id)
                .fetch_optional(pool)
                .await
                .map_err(db)?
                .ok_or_else(missing)?;
        let episode = if let Some(id) = scope.episode {
            let (season, num) = sqlx::query_as::<_, (i32, i32)>(
                "SELECT season_number,episode_number FROM episodes WHERE id=$1 AND tv_show_id=$2",
            )
            .bind(id)
            .bind(scope.item.id)
            .fetch_optional(pool)
            .await
            .map_err(db)?
            .ok_or_else(missing)?;
            query.push_str(&format!(" S{season:02}E{num:02}"));
            Some(
                regex::Regex::new(&format!(
                    r"(?i)(?:^|[^a-z0-9])(?:s0*{season}[ ._-]*e|0*{season}x)0*{num}(?:[^0-9]|$)"
                ))
                .map_err(|_| missing())?,
            )
        } else {
            None
        };
        let identity = {
            let mut conn = pool.acquire().await.map_err(db)?;
            let item = scope.episode.unwrap_or(scope.item.id);
            hamster_titles::identity(&mut conn, scope.item.section.media_type(), item)
                .await
                .map_err(db)?
        };
        let (aliases, categories) = match &identity {
            Some(Identity::Anime(e)) => {
                let mut names = Vec::new();
                if let Some(n) = e.absolute {
                    // Release names use the Latin alphabet.
                    for title in e.titles.iter().filter(|t| t.is_ascii()) {
                        let name = format!("{title} {n:02}");
                        if !names.contains(&name) {
                            names.push(name)
                        }
                    }
                }
                names.truncate(3);
                (names, Categories::Also(5070))
            }
            Some(Identity::Issue { series, title }) => {
                let mut names = series.queries(title);
                query = names.remove(0);
                (
                    names,
                    issues::category(series_kind(pool, scope.item.id).await?),
                )
            }
            Some(Identity::Audiobook { .. }) => (vec![], Categories::Only(3030)),
            Some(Identity::MusicVideo { title }) => {
                query = title.clone();
                (vec![], Categories::Only(3020))
            }
            // Whole-show searches for a series pack.
            None if scope.item.section == Section::Tvshows
                && scope.episode.is_none()
                && is_anime(pool, scope.item.id).await? =>
            {
                (vec![], Categories::Also(5070))
            }
            None => (vec![], Categories::Configured),
        };
        let profile_id = profile_override.or(id);
        let (mut profile, formats) = if let Some(id) = profile_id {
            hamster_formats::profile_context(pool, id)
                .await
                .map_err(db)?
                .ok_or_else(missing)?
        } else {
            let items: Vec<_> = (1..=9).map(|id| json!({"id":id,"allowed":true})).collect();
            (
                json!({"items":items,"requirements":{"blockUnknownQuality":false},"name":null}),
                vec![],
            )
        };
        match &identity {
            Some(Identity::Audiobook { .. }) => allow_audio(&mut profile),
            Some(Identity::Issue { .. }) => allow_unnamed(&mut profile),
            _ => (),
        }
        if let Some(language) = original.filter(|s| !s.is_empty()) {
            let language = language
                .split(['-', '_'])
                .next()
                .unwrap_or_default()
                .to_lowercase();
            for field in [
                "requiredAudioLanguages",
                "preferredAudioLanguages",
                "blockedAudioLanguages",
            ] {
                if let Some(tags) = profile
                    .get_mut("requirements")
                    .and_then(|r| r.get_mut(field))
                    .and_then(Value::as_array_mut)
                    && tags.iter().any(|tag| tag == "original")
                {
                    tags.retain(|tag| tag != "original");
                    if !tags.iter().any(|tag| tag == &language) {
                        tags.push(json!(language))
                    }
                }
            }
        }
        Ok(Self {
            scope,
            profile,
            profile_id,
            formats,
            scorer: Default::default(),
            title: normalize(&title),
            query,
            aliases,
            identity,
            categories,
            episode,
            footage: footage(pool, scope).await?,
        })
    }
    fn queries(&self) -> Vec<String> {
        std::iter::once(&self.query)
            .chain(&self.aliases)
            .cloned()
            .collect()
    }
    pub(super) fn score(&mut self, hit: &provider::Hit) -> Value {
        let mut row = self.scorer.evaluate(
            &hit.title,
            self.scope.item.section.media_type(),
            hit.size.unwrap_or_default().max(0) as u64,
            &self.profile,
            &self.formats,
        );
        if matches!(self.scope.item.section, Section::Movies | Section::Tvshows)
            && !several_episodes(&hit.title)
        {
            let bytes = hit.size.unwrap_or_default().max(0) as u64;
            // A whole show offers packs. Their size says nothing about one episode.
            if self.scope.item.section == Section::Movies || self.scope.episode.is_some() {
                bitrate::judge(&mut row, bytes, self.footage)
            }
        }
        let name = normalize(&hit.title);
        let title_tokens = format!(" {name} ");
        let title = &self.title;
        let named = self
            .identity
            .as_ref()
            .is_some_and(|item| item.matches(&hit.title));
        let books = self.scope.item.section == Section::Books;
        let reason = if matches!(self.identity, Some(Identity::Issue { .. })) {
            (!named).then_some("Different series, issue or a pack")
        } else if named {
            None
        } else if matches!(self.identity, Some(Identity::Audiobook { .. }))
            && hamster_titles::is_text(&hit.title)
        {
            Some("Not an audiobook")
        } else if (books && self.identity.is_none() && hamster_titles::is_audio(&hit.title))
            || (self.scope.item.section == Section::Albums
                && hamster_titles::is_audiobook(&hit.title))
        {
            Some("Possible audiobook")
        } else if self
            .episode
            .as_ref()
            .is_some_and(|pattern| !pattern.is_match(&hit.title))
        {
            Some("Expected episode number missing")
        } else if !title.is_empty() && !title_tokens.contains(&format!(" {title} ")) {
            Some("Check the title against the library item")
        } else if self.scope.item.section == Section::Movies
            && movie_conflict(&self.query, title, &name)
        {
            Some("Different release year or episode marker")
        } else if ["sample", "trailer"]
            .iter()
            .any(|tag| title_tokens.contains(&format!(" {tag} ")) && !title.contains(tag))
        {
            Some("Possible sample or trailer")
        } else if matches!(self.scope.item.section, Section::Books | Section::Albums)
            && ["discography", "collection", "box set", "boxset", "omnibus"]
                .iter()
                .any(|s| title_tokens.contains(&format!(" {s} ")) && !title.contains(s))
        {
            Some("Possible collection or box set")
        } else {
            None
        };
        if let Some(reason) = reason {
            row["accepted"] = json!(false);
            if let Some(errors) = row["rejections"].as_array_mut() {
                errors.insert(0, json!(reason))
            }
        }
        row
    }
}
/// The runtime of a film or episode and whether it is animated. An episode without its own
/// runtime uses the usual one of its show.
async fn footage(pool: &PgPool, scope: Scope) -> Result<Footage, Error> {
    const ANIMATED: &str = "EXISTS(SELECT FROM json_array_elements_text(CASE json_typeof(t.genres) WHEN 'array' THEN t.genres ELSE '[]' END) genre WHERE lower(genre)='animation')";
    let (sql, id) = match (scope.item.section, scope.episode) {
        (Section::Movies, _) => (
            format!("SELECT t.runtime,{ANIMATED} FROM movies t WHERE t.id=$1"),
            scope.item.id,
        ),
        (Section::Tvshows, Some(episode)) => (
            format!(
                "SELECT coalesce(nullif(e.runtime,0),t.runtime),coalesce(t.series_type='anime',false) OR {ANIMATED} FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id WHERE e.id=$1"
            ),
            episode,
        ),
        _ => return Ok(Footage::default()),
    };
    let (minutes, animated) = sqlx::query_as(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .unwrap_or_default();
    Ok(Footage { minutes, animated })
}
/// `S01E01E02`, `S01E01-E03` and `S01E01-03` hold more than one runtime.
fn several_episodes(name: &str) -> bool {
    static RANGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\bs\d{1,3}[ ._-]?e\d{1,4}(?:[ ._-]*e\d{1,4}|-\d{1,3})\b").unwrap()
    });
    RANGE.is_match(name)
}
#[cfg(test)]
#[test]
fn recognizes_files_with_several_episodes() {
    for name in [
        "North.S01E01E02.1080p",
        "North S01E01-E03 1080p",
        "North.S01E01-03.1080p",
    ] {
        assert!(several_episodes(name), "{name}");
    }
    for name in [
        "North.S01E01.1080p",
        "North.2026.1080p.WEB-DL",
        "North.S01E01-1080p",
    ] {
        assert!(!several_episodes(name), "{name}");
    }
}
fn movie_conflict(query: &str, title: &str, name: &str) -> bool {
    static EPISODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\b(s\d{1,3} *e\d{1,4}|\d{1,2}x\d{1,3})\b").unwrap()
    });
    if EPISODE.is_match(name) {
        return true;
    }
    let year = |s: &str| s.parse::<u16>().ok().filter(|n| (1900..=2100).contains(n));
    // The default movie query appends the stored year after the title. Avoid
    // treating a year in the title itself as release metadata.
    if normalize(query) == title {
        return false;
    }
    let Some(expected) = query.split_whitespace().next_back().and_then(year) else {
        return false;
    };
    name.split_once(title)
        .and_then(|(_, tail)| tail.split_whitespace().next())
        .and_then(year)
        .is_some_and(|actual| actual != expected)
}
#[cfg(test)]
#[test]
fn distinguishes_episode_and_remake_from_movie() {
    assert!(movie_conflict("North 2026", "north", "north s01e02 1080p"));
    assert!(movie_conflict("North 2026", "north", "north 1997 2160p"));
    assert!(!movie_conflict("1917 2019", "1917", "1917 2019 1080p"));
    assert!(!movie_conflict("North 2026", "north", "north web 1080p"));
}
async fn series_kind(pool: &PgPool, book: Uuid) -> Result<Series, Error> {
    let kind = sqlx::query_scalar::<_, String>("SELECT kind FROM books WHERE id=$1")
        .bind(book)
        .fetch_optional(pool)
        .await
        .map_err(db)?;
    kind.and_then(|k| Series::parse(&k)).ok_or_else(missing)
}
async fn is_anime(pool: &PgPool, show: Uuid) -> Result<bool, Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT FROM tv_shows WHERE id=$1 AND series_type='anime')")
        .bind(show)
        .fetch_one(pool)
        .await
        .map_err(db)
}
/// Releases of issues and audiobooks often leave out the file format.
fn allow_unnamed(profile: &mut Value) {
    if !profile["requirements"].is_object() {
        profile["requirements"] = json!({});
    }
    profile["requirements"]["blockUnknownQuality"] = json!(false);
}
/// A profile made for ebooks lists no audio formats and sets small size limits.
fn allow_audio(profile: &mut Value) {
    allow_unnamed(profile);
    let mut items = profile["items"].as_array().cloned().unwrap_or_default();
    let audio = |v: &Value| v["id"].as_u64().is_some_and(|id| (7..=9).contains(&id));
    if items.iter().any(|v| audio(v) && v["allowed"] == true) {
        return;
    }
    items.retain(|v| !audio(v));
    items.extend((7..=9).map(|id| json!({"id":id,"allowed":true})));
    profile["items"] = json!(items);
    profile["minSizeMb"] = Value::Null;
    profile["maxSizeMb"] = Value::Null;
}
pub(super) fn rank(results: &mut [Value]) {
    results.sort_by_key(|r| {
        (
            r["accepted"] != true,
            Reverse(r["score"].as_i64().unwrap_or_default()),
        )
    })
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Options {
    pub q: Option<String>,
    #[serde(default)]
    pub include_clients: bool,
}

pub(super) async fn releases(
    Extension(section): Extension<Section>,
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(ids): Path<Ids>,
    Query(options): Query<Options>,
) -> Result<Json<Value>, Error> {
    let ctx = Context::load(&pool, Scope::new(section, ids), None).await?;
    let queries = options.q.map_or_else(|| ctx.queries(), |q| vec![q]);
    let Json(mut result) = run_search(user, pool, queries, Some(ctx)).await?;
    Ok(Json(if options.include_clients {
        result
    } else {
        result["results"].take()
    }))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Download {
    pub token: Uuid,
    pub download_client_id: Uuid,
    #[serde(default)]
    pub override_profile: bool,
}
pub(super) async fn download(
    Extension(section): Extension<Section>,
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(ids): Path<Ids>,
    Json(req): Json<Download>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let scope = Scope::new(section, ids);
    dispatch(
        user,
        pool,
        Grab {
            token: req.token,
            download_client_id: req.download_client_id,
            target: Some(scope.item),
        },
        Some(scope),
        req.override_profile,
    )
    .await
}
