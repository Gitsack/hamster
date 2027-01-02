//! Searching a provider and adding one result to a file.
//!
//! Every member may search. Adding needs their own account at the provider,
//! uses its daily downloads, and what they add is theirs alone: nobody else
//! sees, plays or removes it. An administrator turns the provider on and can
//! limit it to administrators.
use super::{
    provider::{Account, Found, Quota, Refusal, Service, Wanted},
    *,
};
use axum::routing::put;
use std::{sync::LazyLock, time::Instant};

const SETTING: &str = "subtitleProvider";

#[derive(Deserialize, serde::Serialize)]
#[serde(default)]
struct Config {
    enabled: bool,
    /// Users without administrator rights may use it too.
    members: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            members: true,
        }
    }
}

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/subtitles/options", get(options))
        .route(
            "/subtitles/account",
            get(account).post(sign_in).delete(sign_out),
        )
        .route("/settings/subtitle-provider", put(save).get(read))
        .route(
            "/playback/{kind}/{id}/subtitles/search",
            get(search).post(add),
        )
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
    local: Local,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, StatusCode> {
    let config: Config = load(&pool, SETTING).await?;
    let writable: bool =
        sqlx::query_scalar("SELECT current_setting('transaction_read_only')='off'")
            .fetch_one(&pool)
            .await
            .map_err(db_error)?;
    let service = provider::service();
    let active = service.filter(|_| config.enabled);
    Ok(Json(json!({
        "preferred": preferred(&pool).await?,
        "languages": language::all(),
        "writable": writable,
        "provider": active.map(|s| json!({"name":s.name,"url":s.url})),
        "sharedDevice": local.is_some(),
        "canAdd": writable && active.is_some() && local.is_none() && (user.is_admin || config.members),
        "canSetUp": writable && service.is_some() && !config.enabled && user.is_admin,
    })))
}

fn describe(config: &Config) -> Value {
    json!({
        "service": provider::service().map(|s| json!({"name":s.name,"url":s.url})),
        "enabled": config.enabled,
        "members": config.members,
    })
}
async fn read(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    admin(user)?;
    Ok(Json(describe(&load(&pool, SETTING).await?)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    enabled: bool,
    members: bool,
}
async fn save(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(change): Json<Change>,
) -> Reply {
    admin(user)?;
    if change.enabled && provider::service().is_none() {
        return Err(INVALID);
    }
    let config = Config {
        enabled: change.enabled,
        members: change.members,
    };
    let _ = store(pool, SETTING, json!(config)).await?;
    Ok(Json(describe(&config)))
}

/// The provider, if this user may use it.
async fn allowed(pool: &PgPool, user: &User, local: &Local) -> Result<Service, Problem> {
    let config: Config = load(pool, SETTING).await.map_err(failed)?;
    let service = provider::service()
        .filter(|_| config.enabled)
        .ok_or_else(|| {
            problem(
                StatusCode::CONFLICT,
                "Finding subtitles is off. An administrator can turn it on in Settings → Playback.",
            )
        })?;
    if !user.is_admin && !config.members {
        return Err(problem(
            StatusCode::FORBIDDEN,
            "Only administrators can add subtitles on this server.",
        ));
    }
    // Whoever holds this device would use one person's account and downloads.
    if local.is_some() {
        return Err(problem(
            StatusCode::FORBIDDEN,
            "This device uses a shared Hamster account. Sign in to Hamster to add subtitles.",
        ));
    }
    Ok(service)
}

/// The member's account and what is left of its quota. Not signed in is no error.
async fn status(service: &Service, user: &User) -> Value {
    let mut quota = provider::last_quota(service.id, user.id);
    if quota.is_none()
        && provider::permitted(service.id).is_ok()
        && let Some(account) = provider::account(service.id, user.id)
    {
        let answer = service.source.quota(&account).await;
        provider::note_for(service.id, &account, &answer);
        quota = answer.ok().flatten();
        if let Some(quota) = &quota {
            provider::note_quota(service.id, user.id, quota);
        }
    }
    let account = provider::account(service.id, user.id);
    json!({"username": account.map(|a| a.session.username), "quota": quota})
}
async fn account(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, Problem> {
    let service = allowed(&pool, &user, &local).await?;
    Ok(Json(status(&service, &user).await))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignIn {
    username: String,
    password: String,
}
async fn sign_in(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
    Json(form): Json<SignIn>,
) -> Result<Json<Value>, Problem> {
    let service = allowed(&pool, &user, &local).await?;
    let username = form.username.trim();
    let wrong = |text: &str| text.is_empty() || text.len() > 255 || text.contains(char::is_control);
    if wrong(username) || wrong(&form.password) {
        return Err(problem(INVALID, "Enter your username and password."));
    }
    provider::permitted(service.id).map_err(|r| r.error(service.name))?;
    let answer = service.source.sign_in(username, &form.password).await;
    provider::note(service.id, &answer);
    let session = answer.map_err(|r| match r {
        Refusal::Credentials => problem(
            INVALID,
            &format!(
                "{} did not accept this username and password. Use the username, not the email address.",
                service.name
            ),
        ),
        other => other.error(service.name),
    })?;
    provider::signed_in(service.id, user.id, session);
    Ok(Json(status(&service, &user).await))
}
/// Works even when the provider is off or does not answer.
async fn sign_out(Extension(user): Extension<User>, local: Local) -> StatusCode {
    if local.is_none()
        && let Some(service) = provider::service()
        && let Some(account) = provider::account(service.id, user.id)
    {
        provider::signed_out(service.id, &account);
        if provider::permitted(service.id).is_ok() {
            provider::note(service.id, &service.source.sign_out(&account).await);
        }
    }
    StatusCode::NO_CONTENT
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
    local: Local,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, Problem> {
    let service = allowed(&pool, &user, &local).await?;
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
    provider::permitted(service.id).map_err(refused)?;
    wanted.hash = hash(&pool, &kind, id).await;
    let answer = service.source.search(&wanted).await;
    provider::note(service.id, &answer);
    let found = tidy(answer.map_err(refused)?, &wanted);
    let had: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT external_id,id FROM downloaded_subtitles
         WHERE file_id=$1 AND provider=$2 AND added_by=$3",
    )
    .bind(id)
    .bind(service.id)
    .bind(user.id)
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
    Ok(Json(json!({ "results": rows })))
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
    local: Local,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
    Json(body): Json<Add>,
) -> Result<Json<Value>, Problem> {
    let service = allowed(&pool, &user, &local).await?;
    let account = provider::account(service.id, user.id).ok_or_else(|| {
        problem(
            StatusCode::CONFLICT,
            &format!("Sign in to {} to add subtitles.", service.name),
        )
    })?;
    let (track, quota) = fetch(&pool, &service, &account, &kind, id, &body.id).await?;
    Ok(Json(
        json!({"track":format!("added:{track}"),"quota":quota}),
    ))
}

pub(super) async fn fetch(
    pool: &PgPool,
    service: &Service,
    account: &Account,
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
        "SELECT id FROM downloaded_subtitles
         WHERE file_id=$1 AND provider=$2 AND external_id=$3 AND added_by=$4",
    )
    .bind(file)
    .bind(service.id)
    .bind(external)
    .bind(account.user)
    .fetch_optional(pool)
    .await
    .map_err(broken)?;
    if let Some(known) = known {
        return Ok((known, provider::last_quota(service.id, account.user)));
    }
    let refused = |r: Refusal| r.error(service.name);
    provider::affordable(service.id, account.user).map_err(refused)?;
    let answer = service.source.download(account, external).await;
    provider::note_for(service.id, account, &answer);
    let (bytes, quota) = answer.map_err(refused)?;
    if let Some(quota) = &quota {
        provider::note_quota(service.id, account.user, quota);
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
    .bind(account.user)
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
