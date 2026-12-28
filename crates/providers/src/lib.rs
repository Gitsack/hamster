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
    time::{Instant, sleep, sleep_until, timeout},
};

pub type Error = (StatusCode, Json<Value>);

/// MusicBrainz asks for an application name, a version and a contact.
const USER_AGENT: &str = "Hamster/2.0 ( https://github.com/Gitsack/hamster )";
/// Longest `Retry-After` honoured before giving the user an answer.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(5);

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
    /// Attempts for answers that may succeed later (429, 502-504, timeouts).
    pub attempts: u32,
    /// Delay before the first retry without `Retry-After`. Doubles each time.
    pub backoff: Duration,
    /// Longest wait for a free connection slot.
    pub queue: Duration,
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
            Self::MusicBrainz => (1100, 10),
            // TMDB allows about 50 requests per second.
            Self::Tmdb => (100, 8),
            Self::OpenLibrary => (350, 10),
            Self::MangaDex => (250, 12),
            // ComicVine allows 200 requests per hour and resource.
            Self::ComicVine => (1100, 12),
            Self::Audible => (0, 12),
        };
        Policy {
            interval: Duration::from_millis(interval),
            timeout: Duration::from_secs(timeout),
            attempts: 3,
            backoff: Duration::from_millis(800),
            queue: Duration::from_secs(20),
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
    send(provider, &provider.policy(), req, limit).await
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
    Some(Duration::from_secs(seconds).min(MAX_RETRY_AFTER))
}

async fn pace(next: &Mutex<Option<Instant>>, gap: Duration) {
    let mut next = next.lock().await;
    if let Some(at) = *next {
        sleep_until(at).await
    }
    *next = Some(Instant::now() + gap);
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
    let state = &LIMITS[provider as usize];
    let Ok(Ok(_slot)) = timeout(policy.queue, state.slots.acquire()).await else {
        tracing::warn!(
            provider = name,
            path,
            waited_ms = started.elapsed().as_millis() as u64,
            "metadata provider queue full"
        );
        return Err(Failure::Queue.error(provider));
    };
    let mut tries = 1;
    loop {
        pace(&state.next, policy.interval).await;
        let Some(request) = req.try_clone() else {
            return Err(Failure::Body.error(provider));
        };
        let sent = Instant::now();
        let failure = match timeout(policy.timeout, attempt(request, limit)).await {
            Ok(Ok(body)) => return Ok(body),
            Ok(Err(failure)) => failure,
            Err(_) => Failure::Timeout,
        };
        let retrying = failure.transient() && tries < policy.attempts;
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
        let delay = match failure {
            Failure::Status(_, Some(wait)) => wait,
            _ => policy.backoff * 2u32.pow(tries - 1),
        };
        sleep(delay).await;
        tries += 1;
    }
}

#[cfg(test)]
mod tests;
