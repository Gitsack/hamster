use super::*;
use axum::{
    Router,
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// A provider that answers each route with a scripted status sequence.
#[derive(Clone, Default)]
struct Mock {
    calls: Arc<AtomicU32>,
}

fn status(code: u16, retry: Option<&'static str>) -> Response {
    let mut res = (
        StatusCode::from_u16(code).unwrap(),
        Json(json!({"error":"scripted"})),
    )
        .into_response();
    if let Some(wait) = retry {
        res.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static(wait));
    }
    res
}

async fn serve() -> (String, Mock) {
    let mock = Mock::default();
    let app = Router::new()
        // MusicBrainz' global limiter: busy twice, then the answer.
        .route(
            "/flaky",
            get(|State(m): State<Mock>| async move {
                match m.calls.fetch_add(1, Ordering::SeqCst) {
                    0 | 1 => status(503, Some("0")),
                    _ => Json(json!({"ok":true})).into_response(),
                }
            }),
        )
        .route(
            "/limited",
            get(|State(m): State<Mock>| async move {
                m.calls.fetch_add(1, Ordering::SeqCst);
                status(429, Some("0"))
            }),
        )
        .route(
            "/wait",
            get(|State(m): State<Mock>| async move {
                match m.calls.fetch_add(1, Ordering::SeqCst) {
                    0 => status(503, Some("1")),
                    _ => Json(json!({"ok":true})).into_response(),
                }
            }),
        )
        .route(
            "/slow",
            get(|State(m): State<Mock>| async move {
                m.calls.fetch_add(1, Ordering::SeqCst);
                sleep(Duration::from_secs(5)).await;
                Json(json!({"ok":true}))
            }),
        )
        .route(
            "/steady",
            get(|State(m): State<Mock>| async move {
                m.calls.fetch_add(1, Ordering::SeqCst);
                sleep(Duration::from_millis(100)).await;
                Json(json!({"ok":true}))
            }),
        )
        .route(
            "/later",
            get(|State(m): State<Mock>| async move {
                m.calls.fetch_add(1, Ordering::SeqCst);
                status(429, Some("60"))
            }),
        )
        .route(
            "/pause",
            get(|State(m): State<Mock>| async move {
                match m.calls.fetch_add(1, Ordering::SeqCst) {
                    0 => status(503, Some("1")),
                    _ => Json(json!({"ok":true})).into_response(),
                }
            }),
        )
        .route(
            "/key",
            get(|State(m): State<Mock>| async move {
                m.calls.fetch_add(1, Ordering::SeqCst);
                status(401, None)
            }),
        )
        .route(
            "/missing",
            get(|State(m): State<Mock>| async move {
                m.calls.fetch_add(1, Ordering::SeqCst);
                status(404, None)
            }),
        )
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, mock)
}

fn fast() -> Policy {
    Policy {
        interval: Duration::ZERO,
        timeout: Duration::from_millis(300),
        attempts: 3,
        backoff: Duration::from_millis(10),
        deadline: Duration::from_secs(5),
        max_retry_after: Duration::from_secs(5),
    }
}

/// Limits of their own, so tests never share a pause or a slot.
fn fresh(slots: usize) -> &'static Limit {
    Box::leak(Box::new(limit(slots)))
}

async fn call(provider: Provider, url: String) -> Result<Value, Error> {
    call_with(fresh(3), fast(), provider, url).await
}

async fn call_with(
    state: &'static Limit,
    policy: Policy,
    provider: Provider,
    url: String,
) -> Result<Value, Error> {
    let body = send(provider, &policy, state, client().get(&url), 1024).await?;
    Ok(serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn retries_busy_answers_until_the_provider_responds() {
    let (url, mock) = serve().await;
    let data = call(Provider::MusicBrainz, format!("{url}/flaky"))
        .await
        .unwrap();
    assert_eq!(data, json!({"ok":true}));
    assert_eq!(mock.calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn honours_retry_after() {
    let (url, _) = serve().await;
    let started = Instant::now();
    call(Provider::OpenLibrary, format!("{url}/wait"))
        .await
        .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(950));
}

#[tokio::test]
async fn names_the_busy_provider_after_the_last_attempt() {
    let (url, mock) = serve().await;
    let (code, Json(body)) = call(Provider::MusicBrainz, format!("{url}/limited"))
        .await
        .unwrap_err();
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["provider"], "MusicBrainz");
    assert_eq!(body["retryable"], true);
    assert_eq!(
        body["error"],
        "MusicBrainz is busy right now. Try again in a moment."
    );
    assert_eq!(mock.calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn retries_a_timeout_once() {
    let (url, mock) = serve().await;
    let started = Instant::now();
    let (code, Json(body)) = call(Provider::Audible, format!("{url}/slow"))
        .await
        .unwrap_err();
    assert_eq!(code, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(body["retryable"], true);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
    assert!(started.elapsed() < Duration::from_secs(2));
}

/// A provider that accepts connections and never answers, like a stalled
/// TMDB. Returns its address and the number of requests that reached it.
async fn silent() -> (String, Arc<AtomicU32>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let accepted = Arc::new(AtomicU32::new(0));
    let count = accepted.clone();
    tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            open.push(socket);
        }
    });
    (url, accepted)
}

#[tokio::test]
async fn a_stalled_provider_answers_every_caller_within_one_deadline() {
    // Eight lookups through TMDB's four slots with the production policy.
    // Before: the first four failed after ~26.5 s (three attempts plus backoff
    // while holding their slots); the rest gave up queueing after 20 s.
    let (url, accepted) = silent().await;
    let policy = Provider::Tmdb.policy();
    let state = fresh(4);
    let started = Instant::now();
    let calls = (0..8).map(|i| {
        let url = format!("{url}/3/movie/{i}?api_key=x");
        async move {
            let result = call_with(state, policy, Provider::Tmdb, url).await;
            (result, started.elapsed())
        }
    });
    let results = futures_join(calls).await;
    let slowest = results.iter().map(|(_, took)| *took).max().unwrap();
    eprintln!("stalled TMDB: slowest of 8 answered after {slowest:?}");
    assert!(
        slowest <= policy.deadline + Duration::from_millis(500),
        "{slowest:?}"
    );
    for (result, _) in results {
        let (code, Json(body)) = result.unwrap_err();
        assert_eq!(code, StatusCode::GATEWAY_TIMEOUT, "{body}");
        assert_eq!(body["provider"], "TMDB");
    }
    // Each lookup was sent at most twice: a timeout is retried only once.
    let sent = accepted.load(Ordering::SeqCst);
    assert!((8..=16).contains(&sent), "{sent}");
}

#[tokio::test]
async fn a_long_retry_after_is_busy_at_once_for_every_request() {
    let (url, mock) = serve().await;
    let state = fresh(3);
    let started = Instant::now();
    let (code, Json(body)) =
        call_with(state, fast(), Provider::MusicBrainz, format!("{url}/later"))
            .await
            .unwrap_err();
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["retryable"], true);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    // The provider asked for a minute; nothing else is sent meanwhile.
    let (code, _) = call_with(
        state,
        fast(),
        Provider::MusicBrainz,
        format!("{url}/steady"),
    )
    .await
    .unwrap_err();
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn a_short_retry_after_pauses_every_request() {
    let (url, _) = serve().await;
    let state = fresh(3);
    let first = tokio::spawn(call_with(
        state,
        fast(),
        Provider::MusicBrainz,
        format!("{url}/pause"),
    ));
    sleep(Duration::from_millis(100)).await;
    let started = Instant::now();
    // Another slot is free, but the provider said "not before one second".
    call_with(
        state,
        fast(),
        Provider::MusicBrainz,
        format!("{url}/steady"),
    )
    .await
    .unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "{:?}",
        started.elapsed()
    );
    first.await.unwrap().unwrap();
}

#[derive(Clone, Default)]
struct Logs(Arc<std::sync::Mutex<Vec<u8>>>);
impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn logs_name_the_failure_but_never_the_api_key() {
    // A process-wide subscriber: a scoped one misses callsites that other
    // test threads already cached as uninteresting. Their lines land here too.
    let logs = Logs::default();
    let writer = logs.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish(),
    )
    .expect("only this test installs a subscriber");
    let (url, _) = serve().await;
    for path in ["limited", "slow", "key"] {
        let _ = call(Provider::Tmdb, format!("{url}/{path}?api_key=SECRET")).await;
    }
    let _ = call(
        Provider::Tmdb,
        "http://127.0.0.1:9/3/movie/1?api_key=SECRET".into(),
    )
    .await;
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    for expected in [
        "provider=\"TMDB\"",
        "path=\"/limited\"",
        "status=429",
        "status=timeout",
        "status=401",
        "status=network",
        "latency_ms=",
    ] {
        assert!(text.contains(expected), "{expected} missing from:\n{text}");
    }
    assert!(!text.contains("SECRET"), "{text}");
    assert!(!text.contains("api_key"), "{text}");
}

#[tokio::test]
async fn reports_an_invalid_tmdb_key_without_retrying() {
    let (url, mock) = serve().await;
    let (code, Json(body)) = call(Provider::Tmdb, format!("{url}/key"))
        .await
        .unwrap_err();
    // Never 401: the web client treats that as an expired session.
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    assert_eq!(
        body["error"],
        "TMDB rejected the API key. Check it in Settings → Media → Libraries."
    );
    assert_eq!(body["retryable"], false);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);

    let (code, _) = call(Provider::Tmdb, format!("{url}/missing"))
        .await
        .unwrap_err();
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn unreachable_providers_are_named() {
    // Nothing listens on the discard port.
    let (code, Json(body)) = call(Provider::ComicVine, "http://127.0.0.1:9/".into())
        .await
        .unwrap_err();
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    assert_eq!(
        body["error"],
        "Could not reach ComicVine. Check the server's internet connection."
    );
}

#[tokio::test]
async fn bursts_queue_instead_of_failing() {
    // A details page starts more lookups at once than there are slots.
    let (url, mock) = serve().await;
    let url = format!("{url}/steady");
    let state = fresh(3);
    let calls = (0..12).map(|_| call_with(state, fast(), Provider::MangaDex, url.clone()));
    for result in futures_join(calls).await {
        assert_eq!(result.unwrap(), json!({"ok":true}));
    }
    assert_eq!(mock.calls.load(Ordering::SeqCst), 12);
}

#[tokio::test]
async fn oversized_bodies_are_rejected() {
    let (url, _) = serve().await;
    let err = send(
        Provider::Tmdb,
        &fast(),
        fresh(3),
        client().get(format!("{url}/flaky")),
        4,
    )
    .await;
    // The first two answers are retried 503s, the third is too large.
    let (code, Json(body)) = err.unwrap_err();
    assert_eq!(code, StatusCode::BAD_GATEWAY);
    assert_eq!(body["retryable"], false);
}

async fn futures_join<F: std::future::Future + Send + 'static>(
    items: impl Iterator<Item = F>,
) -> Vec<F::Output>
where
    F::Output: Send + 'static,
{
    let handles = items.map(tokio::spawn).collect::<Vec<_>>();
    let mut out = Vec::new();
    for handle in handles {
        out.push(handle.await.unwrap());
    }
    out
}
