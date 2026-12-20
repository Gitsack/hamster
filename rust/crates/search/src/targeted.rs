//! Searches against a library item. The ticket captures the actual target and
//! verdict. Never trust a client-supplied URL, title or acceptance decision.
use super::*;
pub(super) mod selection;
use axum::extract::Path;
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
    episode: Option<regex::Regex>,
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
            episode,
        })
    }
    pub(super) fn score(&mut self, hit: &provider::Hit) -> Value {
        let mut row = self.scorer.evaluate(
            &hit.title,
            self.scope.item.section.media_type(),
            hit.size.unwrap_or_default().max(0) as u64,
            &self.profile,
            &self.formats,
        );
        let name = normalize(&hit.title);
        let title_tokens = format!(" {name} ");
        let title = &self.title;
        let reason = if self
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
fn normalize(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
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
    let query = options.q.unwrap_or_else(|| ctx.query.clone());
    let Json(mut result) = run_search(user, pool, query, Some(ctx)).await?;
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
