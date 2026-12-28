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
        queue: Duration::from_secs(5),
    }
}

async fn call(provider: Provider, url: String) -> Result<Value, Error> {
    let body = send(provider, &fast(), client().get(&url), 1024).await?;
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
async fn times_out_each_attempt() {
    let (url, mock) = serve().await;
    let started = Instant::now();
    let (code, Json(body)) = call(Provider::Audible, format!("{url}/slow"))
        .await
        .unwrap_err();
    assert_eq!(code, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(body["retryable"], true);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 3);
    assert!(started.elapsed() < Duration::from_secs(3));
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
    let calls = (0..12).map(|_| call(Provider::MangaDex, url.clone()));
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
