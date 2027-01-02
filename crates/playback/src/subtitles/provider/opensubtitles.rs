//! OpenSubtitles.com, REST API v1.
//!
//! Follows what OpenSubtitles publishes in its own clients, most of all
//! <https://github.com/opensubtitles/mcp.opensubtitles.com>:
//!
//! - Every request carries the `Api-Key` of Hamster and a `User-Agent` with its
//!   name and version. The key identifies the application, not a person. People
//!   must not be asked for keys of their own.
//! - Searching is free. Query keys are sorted and values lowercase, other
//!   forms are answered with a redirect.
//! - `POST /login` returns a token and the host for this account. Downloads and
//!   account details need it, and count for this account. Logging in is limited
//!   to once per second, everything else to five requests per second.
//! - `POST /download` costs one download and returns a temporary link. It
//!   answers 406 when the quota is used up or the file ID is unknown.
use super::*;
use reqwest::{Method, Url, header, redirect::Policy};
use std::{
    collections::BTreeMap,
    hash::{BuildHasher, RandomState},
    time::{Duration, Instant},
};
use tokio::sync::Mutex as Turn;

const ID: &str = "opensubtitles";
const BASE: &str = "https://api.opensubtitles.com/api/v1";
const VERSION: &str = include_str!("../../../../../version.txt");
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// Links are valid for a few hours.
const LINK_LIFE: Duration = Duration::from_secs(3600);

pub const SERVICE: Service = Service {
    id: ID,
    name: "OpenSubtitles.com",
    url: "https://www.opensubtitles.com",
    source: &OpenSubtitles,
};

/// Hamster's own key, set when the program is built. Not a setting: every
/// installation of a release uses the same one.
static KEY: LazyLock<String> = LazyLock::new(|| {
    #[cfg(debug_assertions)]
    if let Ok(key) = std::env::var("HAMSTER_OPENSUBTITLES_KEY") {
        return key;
    }
    option_env!("HAMSTER_OPENSUBTITLES_KEY")
        .unwrap_or_default()
        .trim()
        .to_owned()
});
pub fn available() -> bool {
    !KEY.is_empty()
}

/// Debug builds accept a mock, like the metadata providers.
#[cfg(debug_assertions)]
fn mock() -> Option<String> {
    std::env::var("HAMSTER_OPENSUBTITLES_URL")
        .ok()
        .filter(|v| !v.is_empty())
}
#[cfg(not(debug_assertions))]
fn mock() -> Option<String> {
    None
}
fn base() -> String {
    mock().unwrap_or_else(|| BASE.to_owned())
}

struct OpenSubtitles;

/// When someone last logged in, and logins rejected within the last minute.
/// Repeating those only brings the account closer to a ban.
#[derive(Default)]
struct Logins {
    last: Option<Instant>,
    rejected: HashMap<u64, Instant>,
}
static LOGINS: LazyLock<Turn<Logins>> = LazyLock::new(Default::default);
/// Random for each run, so the numbers say nothing about a password.
static MARKS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
static NEXT: Turn<Option<Instant>> = Turn::const_new(None);

/// Paid links whose file did not arrive, so that trying again is free for the
/// member who paid.
type Links = HashMap<(Uuid, u64), (Instant, String, Quota)>;
static LINKS: LazyLock<Mutex<Links>> = LazyLock::new(Default::default);
fn links<T>(run: impl FnOnce(&mut Links) -> T) -> T {
    run(&mut LINKS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The API key goes to the host it was meant for and nowhere else.
static API: LazyLock<reqwest::Client> = LazyLock::new(|| {
    client(Policy::custom(|attempt| {
        let same = attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() == attempt.url().origin());
        if same && attempt.previous().len() < 3 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    }))
});
/// Fetches files without any credentials.
static FILES: LazyLock<reqwest::Client> = LazyLock::new(|| {
    client(Policy::custom(|attempt| {
        if attempt.previous().len() < 4 && public(attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    }))
});
fn client(redirects: Policy) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(format!("Hamster v{}", VERSION.trim()))
        .redirect(redirects)
        .connect_timeout(Duration::from_secs(5))
        .timeout(TIMEOUT)
        .build()
        .expect("static HTTP client configuration")
}

/// An encrypted address with a host name. Never one inside the local network.
fn public(url: &Url) -> bool {
    if mock().is_some_and(|m| Url::parse(&m).is_ok_and(|m| m.origin() == url.origin())) {
        return true;
    }
    url.scheme() == "https"
        && url.port().is_none()
        && url
            .domain()
            .is_some_and(|d| d.contains('.') && !d.ends_with(".local") && !d.ends_with(".internal"))
}

/// The host of this account. Credentials only go to OpenSubtitles.
fn assigned(host: &str) -> Option<String> {
    let url = Url::parse(&format!("https://{host}")).ok()?;
    let known = url
        .domain()
        .is_some_and(|d| d == "opensubtitles.com" || d.ends_with(".opensubtitles.com"));
    (known && url.port().is_none() && url.path() == "/")
        .then(|| format!("https://{}/api/v1", url.domain().unwrap_or_default()))
}

async fn body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, Refusal> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Refusal::Offline)? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > limit {
            break;
        }
    }
    Ok(bytes)
}

/// Some numbers arrive as text.
fn number(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}
fn count(value: &Value) -> Option<u32> {
    number(value).map(|n| n.clamp(0, u32::MAX.into()) as u32)
}

struct Reply {
    status: u16,
    json: Value,
}
impl Reply {
    fn message(&self) -> &str {
        self.json["message"].as_str().unwrap_or_default()
    }
    /// What any endpoint may answer.
    fn check(self) -> Result<Value, Refusal> {
        match self.status {
            200..=299 => Ok(self.json),
            401 => Err(Refusal::Credentials),
            403 => Err(Refusal::Application),
            500..=599 => Err(Refusal::Down),
            _ => Err(Refusal::Invalid),
        }
    }
}

/// Used and remaining downloads, from an answer to `/download`.
fn spent(json: &Value) -> Quota {
    let remaining = count(&json["remaining"]);
    Quota {
        remaining,
        total: count(&json["requests"])
            .zip(remaining)
            .map(|(used, left)| used.saturating_add(left)),
        resets_at: json["reset_time_utc"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .and_then(|t| t.timestamp().try_into().ok()),
    }
}

/// The link, or why there is none.
fn link(reply: Reply) -> Result<(String, Quota), Refusal> {
    let unknown = reply.message().to_lowercase().contains("file_id");
    let quota = spent(&reply.json);
    match reply.status {
        200 | 406 if unknown => Err(Refusal::Gone),
        406 => Err(Refusal::Quota(quota.resets_at)),
        _ => {
            let json = reply.check()?;
            let link = json["link"].as_str().ok_or(Refusal::Invalid)?;
            Ok((link.to_owned(), quota))
        }
    }
}

/// `pt` and `zh` only exist with a region there, others only without.
fn languages(wanted: &[String]) -> String {
    let mut codes: Vec<&str> = Vec::new();
    for language in wanted {
        let these: &[&str] = match language.as_str() {
            "pt" => &["pt-pt", "pt-br"],
            "zh" => &["zh-cn", "zh-tw"],
            code @ ("pt-pt" | "pt-br" | "zh-cn" | "zh-tw" | "zh-ca") => &[code],
            code => &[code.split('-').next().unwrap_or(code)],
        };
        for code in these {
            if !codes.contains(code) {
                codes.push(code);
            }
        }
    }
    codes.join(",")
}

/// Searches to try until one has results: by ID, or by title without one.
fn queries(wanted: &Wanted) -> Vec<BTreeMap<&'static str, String>> {
    let id = |text: &Option<String>| {
        text.as_deref()?
            .trim_start_matches("tt")
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
    };
    let episodic = wanted.episode.is_some();
    let mut searches = Vec::new();
    let (tmdb, imdb) = if episodic {
        ("parent_tmdb_id", "parent_imdb_id")
    } else {
        ("tmdb_id", "imdb_id")
    };
    for (key, value) in [(tmdb, id(&wanted.tmdb_id)), (imdb, id(&wanted.imdb_id))] {
        if let Some(value) = value {
            searches.push(BTreeMap::from([(key, value)]));
        }
    }
    if searches.is_empty() {
        let mut query = BTreeMap::from([
            ("query", wanted.title.to_lowercase()),
            (
                "type",
                if episodic { "episode" } else { "movie" }.to_owned(),
            ),
        ]);
        if let Some(year) = wanted.year.filter(|_| !episodic) {
            query.insert("year", year.to_string());
        }
        searches.push(query);
    }
    for query in &mut searches {
        if let Some((season, episode)) = wanted.episode {
            query.insert("season_number", season.to_string());
            query.insert("episode_number", episode.to_string());
        }
        if let Some(hash) = &wanted.hash {
            query.insert("moviehash", hash.clone());
        }
        query.insert("languages", languages(&wanted.languages));
        query.insert("order_by", "download_count".to_owned());
        query.insert("order_direction", "desc".to_owned());
    }
    searches
}

fn result(item: &Value) -> Option<Found> {
    let a = &item["attributes"];
    let flag = |name: &str| a[name].as_bool().unwrap_or(false);
    // One part of a subtitle in several files would end in the middle.
    let [file] = a["files"].as_array()?.as_slice() else {
        return None;
    };
    let text = |v: &Value| v.as_str().map(str::trim).unwrap_or_default().to_owned();
    let release = Some(text(&a["release"]))
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| text(&file["file_name"]));
    Some(Found {
        id: number(&file["file_id"]).filter(|n| *n > 0)?.to_string(),
        language: text(&a["language"]),
        release,
        hearing_impaired: flag("hearing_impaired"),
        forced: flag("foreign_parts_only"),
        translated: flag("ai_translated") || flag("machine_translated"),
        same_file: flag("moviehash_match"),
    })
}

impl OpenSubtitles {
    async fn send(
        &self,
        method: Method,
        url: Url,
        json: Option<Value>,
        token: Option<&str>,
    ) -> Result<Reply, Refusal> {
        for attempt in 0.. {
            {
                let mut next = NEXT.lock().await;
                if let Some(at) = *next {
                    tokio::time::sleep_until(at.into()).await;
                }
                *next = Some(Instant::now() + Duration::from_millis(220));
            }
            let mut key = header::HeaderValue::from_str(&KEY).map_err(|_| Refusal::Application)?;
            key.set_sensitive(true);
            let mut request = API
                .request(method.clone(), url.clone())
                .header("Api-Key", key)
                .header(header::ACCEPT, "application/json");
            if let Some(json) = &json {
                request = request.json(json);
            }
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            let response = request.send().await.map_err(|error| {
                // Without the address, which can hold a title.
                tracing::warn!(error = %error.without_url(), "OpenSubtitles did not answer");
                Refusal::Offline
            })?;
            let status = response.status().as_u16();
            if status == 429 {
                let seconds = ["retry-after", "ratelimit-reset"]
                    .iter()
                    .find_map(|h| response.headers().get(*h)?.to_str().ok()?.parse().ok())
                    .unwrap_or(60);
                // The limit per second passes by itself. A longer one is reported.
                if attempt == 0 && seconds <= 2 {
                    tokio::time::sleep(Duration::from_secs(seconds.max(1))).await;
                    continue;
                }
                return Err(Refusal::Busy(seconds.max(1)));
            }
            let bytes = body(response, MAX_ANSWER).await?;
            if status >= 400 {
                tracing::warn!(status, path = url.path(), "OpenSubtitles refused a request");
            }
            return Ok(Reply {
                status,
                json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            });
        }
        unreachable!("the second attempt returns")
    }

    /// A request for one account.
    async fn account(
        &self,
        session: &Session,
        method: Method,
        path: &str,
        json: Option<Value>,
    ) -> Result<Reply, Refusal> {
        let url = Url::parse(&format!("{}{path}", session.base)).map_err(|_| Refusal::Invalid)?;
        self.send(method, url, json, Some(&session.token)).await
    }

    async fn file(&self, link: &str) -> Result<Vec<u8>, Refusal> {
        let url = Url::parse(link)
            .ok()
            .filter(public)
            .ok_or(Refusal::Invalid)?;
        let response = FILES.get(url).send().await.map_err(|error| {
            tracing::warn!(error = %error.without_url(), "Subtitle file did not arrive");
            Refusal::Offline
        })?;
        match response.status().as_u16() {
            200 => body(response, text::MAX_BYTES).await,
            404 | 410 => Err(Refusal::Gone),
            500..=599 => Err(Refusal::Down),
            _ => Err(Refusal::Invalid),
        }
    }
}

impl Provider for OpenSubtitles {
    fn search<'a>(&'a self, wanted: &'a Wanted) -> Answer<'a, Vec<Found>> {
        Box::pin(async move {
            for query in queries(wanted) {
                let mut url =
                    Url::parse(&format!("{}/subtitles", base())).map_err(|_| Refusal::Invalid)?;
                url.query_pairs_mut().extend_pairs(&query);
                let plain = url.query().unwrap_or_default().replace("%2C", ",");
                url.set_query(Some(&plain));
                let answer = self.send(Method::GET, url, None, None).await?.check();
                // Nobody is signed in here, so only the key can be wrong.
                let json = answer.map_err(|r| match r {
                    Refusal::Credentials => Refusal::Application,
                    other => other,
                })?;
                let rows = json["data"].as_array().ok_or(Refusal::Invalid)?;
                let found: Vec<_> = rows.iter().filter_map(result).collect();
                if !found.is_empty() {
                    return Ok(found);
                }
            }
            Ok(Vec::new())
        })
    }

    fn sign_in<'a>(&'a self, username: &'a str, password: &'a str) -> Answer<'a, Session> {
        Box::pin(async move {
            let mark = MARKS.hash_one((username, password));
            let mut logins = LOGINS.lock().await;
            logins
                .rejected
                .retain(|_, at| at.elapsed() < Duration::from_secs(60));
            if logins.rejected.contains_key(&mark) {
                return Err(Refusal::Credentials);
            }
            if let Some(last) = logins.last {
                tokio::time::sleep_until((last + Duration::from_millis(1100)).into()).await;
            }
            let url = Url::parse(&format!("{}/login", base())).map_err(|_| Refusal::Invalid)?;
            let user = json!({"username": username, "password": password});
            let reply = self.send(Method::POST, url, Some(user), None).await;
            logins.last = Some(Instant::now());
            let mut reply = reply?;
            // This is also the answer to an email address instead of a username.
            if reply.status == 400 {
                reply.status = 401;
            }
            let json = reply.check().inspect_err(|r| {
                if *r == Refusal::Credentials {
                    logins.rejected.insert(mark, Instant::now());
                }
            })?;
            let token = json["token"].as_str().ok_or(Refusal::Invalid)?;
            let own = json["base_url"]
                .as_str()
                .filter(|_| mock().is_none())
                .and_then(assigned);
            Ok(Session {
                username: username.to_owned(),
                token: token.to_owned(),
                base: own.unwrap_or_else(base),
            })
        })
    }

    fn sign_out<'a>(&'a self, account: &'a Account) -> Answer<'a, ()> {
        Box::pin(async move {
            self.account(&account.session, Method::DELETE, "/logout", None)
                .await?
                .check()?;
            Ok(())
        })
    }

    fn download<'a>(
        &'a self,
        account: &'a Account,
        id: &'a str,
    ) -> Answer<'a, (Vec<u8>, Option<Quota>)> {
        Box::pin(async move {
            let id: u64 = id.parse().map_err(|_| Refusal::Invalid)?;
            let own = (account.user, id);
            let paid = links(|all| {
                all.retain(|_, (at, ..)| at.elapsed() < LINK_LIFE);
                all.get(&own).cloned()
            });
            let (link, quota) = match paid {
                Some((_, link, quota)) => (link, quota),
                None => {
                    let request = json!({"file_id": id, "sub_format": "srt"});
                    let reply = self
                        .account(&account.session, Method::POST, "/download", Some(request))
                        .await?;
                    let (link, quota) = link(reply)?;
                    // From here on the download counts, whatever happens to the file.
                    note_quota(ID, account.user, &quota);
                    links(|all| all.insert(own, (Instant::now(), link.clone(), quota.clone())));
                    (link, quota)
                }
            };
            let file = self.file(&link).await;
            if !matches!(file, Err(Refusal::Offline | Refusal::Down)) {
                links(|all| all.remove(&own));
            }
            Ok((file?, Some(quota)))
        })
    }

    fn quota<'a>(&'a self, account: &'a Account) -> Answer<'a, Option<Quota>> {
        Box::pin(async move {
            let json = self
                .account(&account.session, Method::GET, "/infos/user", None)
                .await?
                .check()?;
            let user = &json["data"];
            Ok(count(&user["remaining_downloads"]).map(|remaining| Quota {
                remaining: Some(remaining),
                total: count(&user["allowed_downloads"]),
                resets_at: None,
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted() -> Wanted {
        Wanted {
            title: "Silver River".into(),
            year: Some(2022),
            languages: vec!["de".into(), "pt".into(), "es-mx".into()],
            ..Wanted::default()
        }
    }

    #[test]
    fn searches_by_id_and_only_then_by_title() {
        let by_title = queries(&wanted());
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0]["query"], "silver river");
        assert_eq!(by_title[0]["year"], "2022");
        assert_eq!(by_title[0]["languages"], "de,pt-pt,pt-br,es");
        let movie = queries(&Wanted {
            tmdb_id: Some("77".into()),
            imdb_id: Some("tt0012345".into()),
            hash: Some("8e245d9679d31e12".into()),
            ..wanted()
        });
        assert_eq!(movie[0]["tmdb_id"], "77");
        assert_eq!(movie[1]["imdb_id"], "12345");
        assert_eq!(movie[1]["moviehash"], "8e245d9679d31e12");
        assert!(!movie[0].contains_key("query"));
        let episode = queries(&Wanted {
            tmdb_id: Some("77".into()),
            episode: Some((0, 5)),
            ..wanted()
        });
        assert_eq!(episode[0]["parent_tmdb_id"], "77");
        assert_eq!(episode[0]["season_number"], "0");
        assert_eq!(episode[0]["episode_number"], "5");
    }

    #[test]
    fn reads_results_and_skips_split_ones() {
        let item = |files: Value| {
            json!({"id":"1","attributes":{"language":"pt-BR","release":" ","hearing_impaired":true,
                "foreign_parts_only":false,"ai_translated":true,"moviehash_match":true,"files":files}})
        };
        let one = result(&item(json!([{"file_id":7,"file_name":"River.WEB"}]))).unwrap();
        assert_eq!(
            one,
            Found {
                id: "7".into(),
                language: "pt-BR".into(),
                release: "River.WEB".into(),
                hearing_impaired: true,
                forced: false,
                translated: true,
                same_file: true,
            }
        );
        assert!(result(&item(json!([{"file_id":7},{"file_id":8}]))).is_none());
        assert!(result(&item(json!([]))).is_none());
        assert!(result(&json!({"id":"1"})).is_none());
    }

    #[test]
    fn tells_a_used_up_quota_from_an_unknown_file() {
        let reply = |status, json| Reply { status, json };
        let reset = "2026-11-20T00:00:00.000Z";
        assert_eq!(
            link(reply(
                406,
                json!({"requests":20,"remaining":-1,"message":"You have downloaded your allowed 20 subtitles for 24h.","reset_time_utc":reset})
            )),
            Err(Refusal::Quota(Some(1_795_132_800)))
        );
        for status in [200, 406] {
            let answer = link(reply(status, json!({"message":"Invalid file_id"})));
            assert_eq!(answer, Err(Refusal::Gone));
        }
        let (address, quota) = link(reply(
            200,
            json!({"link":"https://www.opensubtitles.com/download/x","requests":3,"remaining":17}),
        ))
        .unwrap();
        assert!(address.ends_with("/x"));
        assert_eq!((quota.remaining, quota.total), (Some(17), Some(20)));
        assert_eq!(link(reply(200, Value::Null)), Err(Refusal::Invalid));
        assert_eq!(link(reply(503, Value::Null)), Err(Refusal::Down));
    }

    #[test]
    fn credentials_and_downloads_stay_on_public_hosts() {
        assert_eq!(
            assigned("vip-api.opensubtitles.com").unwrap(),
            "https://vip-api.opensubtitles.com/api/v1"
        );
        for host in [
            "evil.example",
            "opensubtitles.com.evil.example",
            "notopensubtitles.com",
            "api.opensubtitles.com:8080",
            "api.opensubtitles.com/elsewhere",
            "",
        ] {
            assert_eq!(assigned(host), None, "{host}");
        }
        let allowed = |url: &str| public(&Url::parse(url).unwrap());
        assert!(allowed("https://www.opensubtitles.com/download/a.srt"));
        for url in [
            "http://www.opensubtitles.com/a",
            "https://127.0.0.1/a",
            "https://[::1]/a",
            "https://localhost/a",
            "https://nas.local/a",
            "https://www.opensubtitles.com:8443/a",
            "file:///etc/passwd",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }
}
