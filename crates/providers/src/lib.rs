//! One shared, rate-limited HTTP client per metadata provider.
//!
//! Providers throttle by IP address. MusicBrainz answers `503` with
//! `Retry-After: 1` whenever its global limiter is full, even for a client
//! that keeps to one request per second. Requests therefore wait for their
//! turn here instead of failing, retry transient answers with backoff, and
//! turn the final failure into a logged, provider-specific message.

use axum::{Json, http::StatusCode};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};
use tokio::{
    sync::{Mutex, Semaphore},
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};

pub type Error = (StatusCode, Json<Value>);

/// MusicBrainz asks for an application name, a version and a contact.
const USER_AGENT: &str = "Hamster/2.0 ( https://github.com/Gitsack/hamster )";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    MusicBrainz,
    Tmdb,
    OpenLibrary,
    MangaDex,
    ComicVine,
    Audible,
}

/// Request limits for one provider.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// Minimum gap between two requests.
    pub interval: Duration,
    /// Time allowed for each attempt, including the body.
    pub timeout: Duration,
    /// Attempts for answers that may succeed later (429, 502-504, network
    /// errors). A timeout is retried at most once.
    pub attempts: u32,
    /// Delay before the first retry without `Retry-After`. Doubles each time.
    pub backoff: Duration,
    /// One budget for queueing, pacing, every attempt and every backoff, so the
    /// caller gets an answer before its own limits (12 s and more) cut in.
    pub deadline: Duration,
    /// A longer `Retry-After` is answered with "busy" straight away.
    pub max_retry_after: Duration,
}

struct Limit {
    slots: Semaphore,
    next: Mutex<Option<Instant>>,
}
const fn limit(slots: usize) -> Limit {
    Limit {
        slots: Semaphore::const_new(slots),
        next: Mutex::const_new(None),
    }
}
// Indexed by `Provider as usize`.
static LIMITS: [Limit; 6] = [limit(2), limit(4), limit(2), limit(3), limit(1), limit(2)];

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::MusicBrainz => "MusicBrainz",
            Self::Tmdb => "TMDB",
            Self::OpenLibrary => "Open Library",
            Self::MangaDex => "MangaDex",
            Self::ComicVine => "ComicVine",
            Self::Audible => "Audible",
        }
    }

    pub fn policy(self) -> Policy {
        let (interval, timeout) = match self {
            // https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting
            Self::MusicBrainz => (1100, 8),
            // TMDB allows about 50 requests per second.
            Self::Tmdb => (100, 6),
            Self::OpenLibrary => (350, 8),
            Self::MangaDex => (250, 8),
            // ComicVine allows 200 requests per hour and resource.
            Self::ComicVine => (1100, 8),
            Self::Audible => (0, 8),
        };
        Policy {
            interval: Duration::from_millis(interval),
            timeout: Duration::from_secs(timeout),
            attempts: 3,
            backoff: Duration::from_millis(500),
            deadline: Duration::from_secs(10),
            max_retry_after: Duration::from_secs(5),
        }
    }

    /// API root without a trailing slash. Debug builds accept an override
    /// such as `HAMSTER_TMDB_URL` so end-to-end tests can use a local mock.
    pub fn base(self) -> String {
        // Compiled out of release builds, which always use the real service.
        #[cfg(debug_assertions)]
        if let Some(custom) = self.mock_base() {
            return custom;
        }
        match self {
            Self::MusicBrainz => "https://musicbrainz.org/ws/2",
            Self::Tmdb => "https://api.themoviedb.org/3",
            Self::OpenLibrary => "https://openlibrary.org",
            Self::MangaDex => "https://api.mangadex.org",
            Self::ComicVine => "https://comicvine.gamespot.com/api",
            Self::Audible => "",
        }
        .to_owned()
    }

    #[cfg(debug_assertions)]
    fn mock_base(self) -> Option<String> {
        let variable = match self {
            Self::MusicBrainz => "HAMSTER_MUSICBRAINZ_URL",
            Self::Tmdb => "HAMSTER_TMDB_URL",
            Self::OpenLibrary => "HAMSTER_OPENLIBRARY_URL",
            Self::MangaDex => "HAMSTER_MANGADEX_URL",
            Self::ComicVine => "HAMSTER_COMICVINE_URL",
            Self::Audible => return None,
        };
        let custom = std::env::var(variable).ok()?;
        let custom = custom.trim().trim_end_matches('/');
        (!custom.is_empty()).then(|| custom.to_owned())
    }

    /// The provider answered, but not with the data the caller expected.
    pub fn unexpected(self) -> Error {
        Failure::Body.error(self)
    }
}

/// Shared connection pool. Redirects stay off so a provider cannot send
/// requests, or API keys in query strings, elsewhere.
pub fn client() -> reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("static HTTP client configuration")
    });
    CLIENT.clone()
}

pub async fn json(
    provider: Provider,
    req: reqwest::RequestBuilder,
    limit: usize,
) -> Result<Value, Error> {
    let body = bytes(provider, req, limit).await?;
    serde_json::from_slice(&body).map_err(|_| {
        tracing::warn!(
            provider = provider.name(),
            "metadata provider sent invalid JSON"
        );
        provider.unexpected()
    })
}

pub async fn bytes(
    provider: Provider,
    req: reqwest::RequestBuilder,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    send(
        provider,
        &provider.policy(),
        &LIMITS[provider as usize],
        req,
        limit,
    )
    .await
}

#[derive(Debug)]
enum Failure {
    Status(StatusCode, Option<Duration>),
    Timeout,
    Network,
    Body,
    Queue,
}

impl Failure {
    fn transient(&self) -> bool {
        match self {
            Self::Status(code, _) => matches!(code.as_u16(), 429 | 502 | 503 | 504),
            Self::Timeout | Self::Network => true,
            Self::Body | Self::Queue => false,
        }
    }
    fn label(&self) -> String {
        match self {
            Self::Status(code, _) => code.as_u16().to_string(),
            Self::Timeout => "timeout".into(),
            Self::Network => "network".into(),
            Self::Body => "invalid response".into(),
            Self::Queue => "queue full".into(),
        }
    }
    fn error(&self, provider: Provider) -> Error {
        let name = provider.name();
        let busy = || {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                format!("{name} is busy right now. Try again in a moment."),
                true,
            )
        };
        let (status, message, retryable) = match self {
            Self::Queue => busy(),
            Self::Status(code, _) if matches!(code.as_u16(), 429 | 503) => busy(),
            Self::Status(code, _) if matches!(code.as_u16(), 401 | 403) => (
                StatusCode::BAD_GATEWAY,
                if matches!(provider, Provider::Tmdb | Provider::ComicVine) {
                    format!(
                        "{name} rejected the API key. Check it in Settings → Media → Libraries."
                    )
                } else {
                    format!("{name} refused the request (HTTP {}).", code.as_u16())
                },
                false,
            ),
            Self::Status(code, _) if code.as_u16() == 404 => (
                StatusCode::NOT_FOUND,
                format!("{name} has no entry for this ID."),
                false,
            ),
            Self::Status(code, _) => (
                StatusCode::BAD_GATEWAY,
                format!("{name} returned an error (HTTP {}).", code.as_u16()),
                code.is_server_error(),
            ),
            Self::Timeout => (
                StatusCode::GATEWAY_TIMEOUT,
                format!("{name} did not answer in time. Try again in a moment."),
                true,
            ),
            Self::Network => (
                StatusCode::BAD_GATEWAY,
                format!("Could not reach {name}. Check the server's internet connection."),
                true,
            ),
            Self::Body => (
                StatusCode::BAD_GATEWAY,
                format!("{name} sent an unexpected response. Try again or add manually."),
                false,
            ),
        };
        (
            status,
            Json(json!({"error":message,"provider":name,"retryable":retryable})),
        )
    }
}

fn classify(error: reqwest::Error) -> Failure {
    if error.is_timeout() {
        Failure::Timeout
    } else {
        Failure::Network
    }
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds))
}

/// Reserve the next send time for this provider. Fails when that time falls
/// after the deadline, for example while the provider asked everyone to wait.
async fn pace(state: &Limit, gap: Duration, deadline: Instant) -> Result<(), ()> {
    let at = {
        let mut next = state.next.lock().await;
        let at = next.map_or_else(Instant::now, |at| at.max(Instant::now()));
        if at > deadline {
            return Err(());
        }
        *next = Some(at + gap);
        at
    };
    sleep_until(at).await;
    Ok(())
}

/// The provider said "not before": hold back every request to it.
async fn pause(state: &Limit, wait: Duration) {
    let until = Instant::now() + wait;
    let mut next = state.next.lock().await;
    *next = Some(next.map_or(until, |at| at.max(until)));
}

async fn attempt(req: reqwest::RequestBuilder, limit: usize) -> Result<Vec<u8>, Failure> {
    let mut res = req.send().await.map_err(classify)?;
    let status = res.status();
    if !status.is_success() {
        return Err(Failure::Status(status, retry_after(res.headers())));
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(classify)? {
        if body.len() + chunk.len() > limit {
            return Err(Failure::Body);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn send(
    provider: Provider,
    policy: &Policy,
    state: &Limit,
    req: reqwest::RequestBuilder,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let name = provider.name();
    // Never log the query: TMDB and ComicVine keys travel in it.
    let path = req
        .try_clone()
        .and_then(|r| r.build().ok())
        .map(|r| r.url().path().to_owned())
        .unwrap_or_default();
    let started = Instant::now();
    let deadline = started + policy.deadline;
    let mut last = None;
    let (mut tries, mut timeouts) = (0, 0);
    loop {
        // Wait for a slot and a send time within the one deadline. Giving up
        // here reports the previous failure, or "busy" when nothing was sent.
        let slot = match timeout_at(deadline, state.slots.acquire()).await {
            Ok(Ok(slot)) => Some(slot),
            _ => None,
        };
        if slot.is_none() || pace(state, policy.interval, deadline).await.is_err() {
            tracing::warn!(
                provider = name,
                path,
                waited_ms = started.elapsed().as_millis() as u64,
                attempt = tries,
                "metadata provider request not sent before its deadline"
            );
            return Err(last.unwrap_or(Failure::Queue).error(provider));
        }
        let Some(request) = req.try_clone() else {
            return Err(Failure::Body.error(provider));
        };
        tries += 1;
        let sent = Instant::now();
        let budget = policy.timeout.min(deadline.saturating_duration_since(sent));
        let result = timeout(budget, attempt(request, limit)).await;
        // Never hold a slot while waiting to retry.
        drop(slot);
        let failure = match result {
            Ok(Ok(body)) => return Ok(body),
            Ok(Err(failure)) => failure,
            Err(_) => Failure::Timeout,
        };
        let wait = match failure {
            Failure::Status(code, Some(wait)) => {
                if matches!(code.as_u16(), 429 | 503) {
                    pause(state, wait).await;
                }
                wait
            }
            _ => policy.backoff * 2u32.pow(tries - 1),
        };
        if matches!(failure, Failure::Timeout) {
            timeouts += 1;
        }
        let retrying = failure.transient()
            && tries < policy.attempts
            && timeouts < 2
            && wait <= policy.max_retry_after
            && Instant::now() + wait < deadline;
        tracing::warn!(
            provider = name,
            path,
            status = %failure.label(),
            latency_ms = sent.elapsed().as_millis() as u64,
            total_ms = started.elapsed().as_millis() as u64,
            attempt = tries,
            retrying,
            "metadata provider request failed"
        );
        if !retrying {
            return Err(failure.error(provider));
        }
        last = Some(failure);
        sleep(wait).await;
    }
}

#[cfg(test)]
mod tests;
