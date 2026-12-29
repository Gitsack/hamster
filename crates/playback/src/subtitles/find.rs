//! Searching a provider and adding one result to a file.
//!
//! Every signed-in user may search and add, unless an administrator limits it
//! to administrators. Adding changes no media file and can be undone, but all
//! users share the provider account and its daily downloads.
use super::{
    provider::{Credentials, Found, Quota, Refusal, Service, Wanted},
    *,
};
use axum::routing::{post, put};
use std::{sync::LazyLock, time::Instant};

const SETTING: &str = "subtitleProvider";

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(default)]
struct Config {
    provider: Option<String>,
    credentials: Credentials,
    /// Users without administrator rights may add subtitles too.
    members: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            provider: None,
            credentials: Credentials::new(),
            members: true,
        }
    }
}
impl Config {
    fn service(&self) -> Option<Service> {
        provider::known()
            .into_iter()
            .find(|s| Some(s.id) == self.provider.as_deref())
    }
}

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/subtitles/options", get(options))
        .route(
            "/settings/subtitle-provider",
            put(save).get(read).delete(disconnect),
        )
        .route(
            "/playback/{kind}/{id}/subtitles/search",
            get(search).post(add),
        )
        .route("/settings/subtitle-provider/test", post(test))
}

fn problem(status: StatusCode, message: &str) -> Problem {
    (status, Json(json!({"error":message,"retryable":false})))
}
fn failed(status: StatusCode) -> Problem {
    problem(
        status,
        match status {
            StatusCode::NOT_FOUND => "This file is no longer in the library.",
            StatusCode::FORBIDDEN => "Only an administrator can do this.",
            _ => "Subtitles are not available right now.",
        },
    )
}
fn broken(error: sqlx::Error) -> Problem {
    failed(db_error(error))
}

/// What screens need to know without asking the provider.
async fn options(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, StatusCode> {
    let config: Config = load(&pool, SETTING).await?;
    let writable: bool =
        sqlx::query_scalar("SELECT current_setting('transaction_read_only')='off'")
            .fetch_one(&pool)
            .await
            .map_err(db_error)?;
    let service = config.service();
    Ok(Json(json!({
        "preferred": preferred(&pool).await?,
        "languages": language::all(),
        "writable": writable,
        "provider": service.as_ref().map(|s| s.name),
        "canAdd": writable && service.is_some() && (user.is_admin || config.members),
        "canSetUp": writable && service.is_none() && user.is_admin && !provider::known().is_empty(),
    })))
}

/// Credentials never leave the server. The form only learns which are set.
fn describe(config: &Config) -> Value {
    json!({
        "provider": config.service().map(|s| s.id),
        "members": config.members,
        "saved": config.credentials.keys().collect::<Vec<_>>(),
        "providers": provider::known().iter().map(|s| json!({"id":s.id,"name":s.name,"account":s.account,"fields":s.fields})).collect::<Vec<_>>(),
    })
}
async fn read(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    admin(user)?;
    Ok(Json(describe(&load(&pool, SETTING).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    provider: String,
    #[serde(default)]
    credentials: Credentials,
    members: bool,
}
async fn save(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(change): Json<Change>,
) -> Result<Json<Value>, Problem> {
    admin(user).map_err(failed)?;
    let service = provider::known()
        .into_iter()
        .find(|s| s.id == change.provider)
        .ok_or_else(|| problem(INVALID, "Choose a subtitle provider."))?;
    let old: Config = load(&pool, SETTING).await.map_err(failed)?;
    let same = old.provider.as_deref() == Some(service.id);
    let mut credentials = Credentials::new();
    for field in service.fields {
        let entered = change
            .credentials
            .get(field.name)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty());
        // A blank field keeps what is stored, as for the metadata API keys.
        let kept = old.credentials.get(field.name).filter(|_| same);
        let value = entered
            .or(kept.map(String::as_str))
            .filter(|v| v.len() <= 255 && !v.chars().any(char::is_control))
            .ok_or_else(|| problem(INVALID, &format!("Enter the {}.", field.label)))?;
        credentials.insert(field.name.to_owned(), value.to_owned());
    }
    let config = Config {
        provider: Some(service.id.to_owned()),
        credentials,
        members: change.members,
    };
    let _ = store(pool, SETTING, json!(config)).await.map_err(failed)?;
    provider::forget(service.id);
    Ok(Json(describe(&config)))
}
async fn disconnect(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    admin(user)?;
    sqlx::query("DELETE FROM app_settings WHERE key=$1")
        .bind(SETTING)
        .execute(&pool)
        .await
        .map_err(db_error)?;
    Ok(Json(describe(&Config::default())))
}
async fn test(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, Problem> {
    admin(user.clone()).map_err(failed)?;
    let (service, config) = allowed(&pool, &user).await?;
    let quota = quota(&service, &config, true)
        .await
        .map_err(|r| r.error(service.name))?;
    Ok(Json(json!({ "quota": quota })))
}

/// The configured provider, if this user may use it.
async fn allowed(pool: &PgPool, user: &User) -> Result<(Service, Config), Problem> {
    let config: Config = load(pool, SETTING).await.map_err(failed)?;
    let service = config.service().ok_or_else(|| {
        problem(
            StatusCode::CONFLICT,
            "No subtitle provider is set up. An administrator can add one in Settings → Playback.",
        )
    })?;
    if !user.is_admin && !config.members {
        return Err(problem(
            StatusCode::FORBIDDEN,
            "Only administrators can add subtitles on this server.",
        ));
    }
    Ok((service, config))
}

async fn quota(service: &Service, config: &Config, fresh: bool) -> Result<Option<Quota>, Refusal> {
    if !fresh && let Some(known) = provider::last_quota(service.id) {
        return Ok(Some(known));
    }
    provider::permitted(service.id, false)?;
    let answer = (service.open)(&config.credentials).quota().await;
    provider::note(service.id, &answer);
    if let Ok(Some(quota)) = &answer {
        provider::note_quota(service.id, quota);
    }
    answer
}

async fn wanted(
    pool: &PgPool,
    kind: &str,
    id: Uuid,
    languages: Vec<String>,
) -> Result<Wanted, StatusCode> {
    let sql = match Kind::video(kind)? {
        Kind::Movie => {
            "SELECT m.title,m.year,m.tmdb_id,m.imdb_id,NULL::int,NULL::int,f.relative_path
             FROM movie_files f JOIN movies m ON m.id=f.movie_id WHERE f.id=$1"
        }
        _ => {
            "SELECT t.title,t.year,t.tmdb_id,t.imdb_id,e.season_number,e.episode_number,f.relative_path
             FROM episode_files f JOIN tv_shows t ON t.id=f.tv_show_id
             JOIN episodes e ON e.id=f.episode_id WHERE f.id=$1"
        }
    };
    type Row = (
        String,
        Option<i32>,
        Option<String>,
        Option<String>,
        Option<i32>,
        Option<i32>,
        String,
    );
    let (title, year, tmdb_id, imdb_id, season, episode, path) = sqlx::query_as::<_, Row>(sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Wanted {
        title,
        year,
        tmdb_id,
        imdb_id,
        episode: season.zip(episode),
        file_name: path.rsplit('/').next().unwrap_or_default().to_owned(),
        languages,
        hash: None,
    })
}

/// Lets the provider find subtitles for exactly this file. Optional.
async fn hash(pool: &PgPool, kind: &str, id: Uuid) -> Option<String> {
    let read = async {
        let (media, _) = Kind::video(kind).ok()?.lookup(pool, id).await.ok()?;
        provider::fingerprint(media).await.ok()?
    };
    timeout(Duration::from_secs(5), read).await.ok()?
}

fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}
/// Cuts of the same source run in step. Others often start at another time.
fn origin(words: &[String]) -> Option<&'static str> {
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let pair = |a: &str, b: &str| words.windows(2).any(|w| w[0] == a && w[1] == b);
    if has(&["bluray", "bdrip", "brrip", "bdremux", "bd"]) || pair("blu", "ray") {
        Some("bluray")
    } else if has(&["web", "webdl", "webrip"]) {
        Some("web")
    } else if has(&["hdtv", "pdtv", "tvrip"]) {
        Some("tv")
    } else if has(&["dvd", "dvdrip"]) {
        Some("dvd")
    } else {
        None
    }
}
/// How likely the subtitles are in sync: `file`, `release`, `source` or `title`.
fn quality(found: &Found, file_name: &str) -> &'static str {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let (file, release) = (words(stem), words(&found.release));
    if found.same_file {
        "file"
    } else if !file.is_empty() && file == release {
        "release"
    } else if origin(&file).is_some_and(|o| origin(&release) == Some(o)) {
        "source"
    } else {
        "title"
    }
}
fn quality_rank(quality: &str) -> usize {
    ["file", "release", "source", "title"]
        .iter()
        .position(|q| *q == quality)
        .unwrap_or(4)
}

/// Results a provider returned recently. Only these can be added, so a client
/// cannot spend downloads on arbitrary IDs or invent a language for them.
type Results = HashMap<(Uuid, String), (Instant, Found)>;
static RESULTS: LazyLock<Mutex<Results>> = LazyLock::new(Default::default);
const RESULT_LIFE: Duration = Duration::from_secs(3600);
const MAX_RESULTS: usize = 100;

fn results<T>(run: impl FnOnce(&mut Results) -> T) -> T {
    run(&mut RESULTS.lock().unwrap_or_else(|e| e.into_inner()))
}

#[derive(Deserialize)]
struct Filter {
    language: Option<String>,
}
async fn search(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, Problem> {
    let (service, config) = allowed(&pool, &user).await?;
    let preferred = preferred(&pool).await.map_err(failed)?;
    let languages = match &filter.language {
        Some(one) => {
            vec![language::known(one).ok_or_else(|| problem(INVALID, "Choose a language."))?]
        }
        None if preferred.is_empty() => return Err(problem(INVALID, "Choose a language.")),
        None => preferred.clone(),
    };
    let mut wanted = wanted(&pool, &kind, id, languages).await.map_err(failed)?;
    let refused = |r: Refusal| r.error(service.name);
    provider::permitted(service.id, false).map_err(refused)?;
    wanted.hash = hash(&pool, &kind, id).await;
    let answer = (service.open)(&config.credentials).search(&wanted).await;
    provider::note(service.id, &answer);
    let found = tidy(answer.map_err(refused)?, &wanted);
    let had: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT external_id,id FROM downloaded_subtitles WHERE file_id=$1 AND provider=$2",
    )
    .bind(id)
    .bind(service.id)
    .fetch_all(&pool)
    .await
    .map_err(broken)?;
    let had: HashMap<_, _> = had.into_iter().collect();
    results(|all| {
        all.retain(|_, (at, _)| at.elapsed() < RESULT_LIFE);
        if all.len() > 5000 {
            all.clear();
        }
        for (item, _) in &found {
            all.insert((id, item.id.clone()), (Instant::now(), item.clone()));
        }
    });
    let rows: Vec<_> = found
        .iter()
        .map(|(f, quality)| {
            json!({"id":f.id,"language":f.language,"release":f.release,"match":quality,
                "hearingImpaired":f.hearing_impaired,"forced":f.forced,"translated":f.translated,
                "track":had.get(&f.id).map(|id| format!("added:{id}"))})
        })
        .collect();
    // The search itself worked, so a missing quota is no reason to fail.
    let quota = quota(&service, &config, false).await.unwrap_or(None);
    Ok(Json(json!({"results":rows,"quota":quota})))
}

/// Bring results into shape and order: language, then match, then full
/// subtitles without descriptions of sounds.
fn tidy(found: Vec<Found>, wanted: &Wanted) -> Vec<(Found, &'static str)> {
    let mut rows: Vec<_> = found
        .into_iter()
        .filter(|f| !f.id.is_empty() && f.id.len() <= 200)
        .map(|mut f| {
            f.language = language::code(&f.language);
            f.release = f
                .release
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            let quality = quality(&f, &wanted.file_name);
            (f, quality)
        })
        .collect();
    rows.sort_by_key(|(f, quality)| {
        (
            language::rank(&wanted.languages, &f.language),
            f.forced,
            quality_rank(quality),
            f.translated,
            f.hearing_impaired,
        )
    });
    rows.truncate(MAX_RESULTS);
    rows
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    id: String,
}
/// One download at a time: a second tap finds the first one's result instead
/// of spending the quota twice.
static DOWNLOAD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn add(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
    Json(body): Json<Add>,
) -> Result<Json<Value>, Problem> {
    let (service, config) = allowed(&pool, &user).await?;
    let source = (service.open)(&config.credentials);
    let (track, quota) =
        fetch(&pool, &service, source.as_ref(), &user, &kind, id, &body.id).await?;
    Ok(Json(
        json!({"track":format!("added:{track}"),"quota":quota}),
    ))
}

pub(super) async fn fetch(
    pool: &PgPool,
    service: &Service,
    source: &dyn provider::Provider,
    user: &User,
    kind: &str,
    file: Uuid,
    external: &str,
) -> Result<(Uuid, Option<Quota>), Problem> {
    // Also confirms that the file exists before anything is spent.
    wanted(pool, kind, file, Vec::new()).await.map_err(failed)?;
    let found = results(|all| {
        all.get(&(file, external.to_owned()))
            .filter(|(at, _)| at.elapsed() < RESULT_LIFE)
            .map(|(_, found)| found.clone())
    })
    .ok_or_else(|| {
        problem(
            StatusCode::CONFLICT,
            "This search is out of date. Search again.",
        )
    })?;
    let _one = DOWNLOAD.lock().await;
    let known = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM downloaded_subtitles WHERE file_id=$1 AND provider=$2 AND external_id=$3",
    )
    .bind(file)
    .bind(service.id)
    .bind(external)
    .fetch_optional(pool)
    .await
    .map_err(broken)?;
    if let Some(known) = known {
        return Ok((known, provider::last_quota(service.id)));
    }
    let refused = |r: Refusal| r.error(service.name);
    provider::permitted(service.id, true).map_err(refused)?;
    let answer = source.download(external).await;
    provider::note(service.id, &answer);
    let (bytes, quota) = answer.map_err(refused)?;
    if let Some(quota) = &quota {
        provider::note_quota(service.id, quota);
    }
    let content = text::webvtt(&bytes, &found.language).map_err(|problem_found| {
        problem(
            INVALID,
            match problem_found {
                text::Problem::TooLarge => "The downloaded file is too large to be subtitles.",
                text::Problem::NotSubtitles => {
                    "The downloaded file has no readable subtitles. Choose others."
                }
            },
        )
    })?;
    let track = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO downloaded_subtitles(kind,file_id,provider,external_id,language,release,hearing_impaired,forced,content,added_by)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING id",
    )
    .bind(kind)
    .bind(file)
    .bind(service.id)
    .bind(external)
    .bind(&found.language)
    .bind(&found.release)
    .bind(found.hearing_impaired)
    .bind(found.forced)
    .bind(content)
    .bind(user.id)
    .fetch_one(pool)
    .await
    .map_err(broken)?;
    Ok((track, quota))
}

#[cfg(test)]
pub(super) fn remember(file: Uuid, found: Found) {
    results(|all| all.insert((file, found.id.clone()), (Instant::now(), found)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_match_in_the_first_language_leads() {
        let found = |id: &str, language: &str, release: &str| Found {
            id: id.into(),
            language: language.into(),
            release: release.into(),
            ..Found::default()
        };
        let wanted = Wanted {
            file_name: "Silver.River.2022.1080p.WEB-DL.x264-ABC.mkv".into(),
            languages: vec!["de".into(), "en".into()],
            ..Wanted::default()
        };
        let mut heard = found("hi", "eng", "Silver River 2022 1080p WEB-DL x264-ABC");
        heard.hearing_impaired = true;
        let mut exact = found("file", "en", "anything");
        exact.same_file = true;
        let mut forced = found("forced", "ger", "Silver.River.2022.1080p.WEB-DL.x264-ABC");
        forced.forced = true;
        let rows = tidy(
            vec![
                found("disc", "en", "Silver.River.2022.BluRay"),
                heard,
                found("same", "en", "Silver.River.2022.1080p.WEB-DL.x264-ABC"),
                exact,
                forced,
                found("web", "ger", "Silver.River.2022.WEBRip"),
                found("", "en", "no id"),
            ],
            &wanted,
        );
        let order: Vec<_> = rows.iter().map(|(f, q)| (f.id.as_str(), *q)).collect();
        assert_eq!(
            order,
            [
                ("web", "source"),
                ("forced", "release"),
                ("file", "file"),
                ("same", "release"),
                ("hi", "release"),
                ("disc", "title"),
            ]
        );
    }
}
