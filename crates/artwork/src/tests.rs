use super::*;
use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::Request as HttpRequest,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::AsyncWriteExt;
use tower::ServiceExt;

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4];

fn jpeg(tag: &str, len: usize) -> Vec<u8> {
    let mut data = JPEG.to_vec();
    data.extend(tag.bytes());
    data.resize(len.max(data.len()), 0);
    data
}

#[derive(Clone, Default)]
struct Upstream {
    hits: Arc<Mutex<Vec<String>>>,
}

impl Upstream {
    fn hits(&self) -> Vec<String> {
        self.hits.lock().unwrap().clone()
    }
}

/// Answers for every upstream host at /<host>/<path>.
async fn upstream(State(up): State<Upstream>, request: Request) -> Response {
    let path = request.uri().path().to_owned();
    up.hits.lock().unwrap().push(path.clone());
    let to = |location: &str| {
        (
            StatusCode::FOUND,
            [(header::LOCATION, location.to_owned())],
            "",
        )
            .into_response()
    };
    match path.as_str() {
        "/coverartarchive.org/release-group/1/front-500" => {
            to("https://coverartarchive.org/release/2/front-500")
        }
        "/coverartarchive.org/release/2/front-500" => {
            to("https://archive.org/download/mbid-2/front-500.jpg")
        }
        "/archive.org/download/mbid-2/front-500.jpg" => {
            to("https://ia800.us.archive.org/download/mbid-2/front-500.jpg")
        }
        "/coverartarchive.org/release/3/front-500" => to("https://evil.example/x.jpg"),
        "/coverartarchive.org/release/4/front-500" => to("http://archive.org/x.jpg"),
        "/coverartarchive.org/release/5/front-500" => to("https://archive.org:8443/x.jpg"),
        "/coverartarchive.org/release/6/front-500" => to("https://user@archive.org/x.jpg"),
        "/coverartarchive.org/release/7/front-500" => to("https://127.0.0.1/x.jpg"),
        "/coverartarchive.org/release/8/front-500" => to("/release/8/front-500"),
        "/image.tmdb.org/t/p/w342/redirect.jpg" => to("https://archive.org/x.jpg"),
        "/image.tmdb.org/t/p/w342/fail.jpg" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        "/image.tmdb.org/t/p/w342/html.jpg" => {
            ([(header::CONTENT_TYPE, "image/jpeg")], "<html>nope</html>").into_response()
        }
        "/image.tmdb.org/t/p/w342/svg.jpg" => (
            [(header::CONTENT_TYPE, "image/svg+xml")],
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
        )
            .into_response(),
        "/image.tmdb.org/t/p/w342/large.jpg" => jpeg("large", MAX_BODY + 1).into_response(),
        "/image.tmdb.org/t/p/w342/slow.jpg" => {
            tokio::time::sleep(Duration::from_secs(5)).await;
            jpeg("slow", 10).into_response()
        }
        "/image.tmdb.org/t/p/w342/png.png" => {
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            png.extend([0; 8]);
            png.into_response()
        }
        _ if path.contains("/missing") => StatusCode::NOT_FOUND.into_response(),
        // Every other path is a small image naming its own path.
        _ => ([(header::CONTENT_TYPE, "text/plain")], jpeg(&path, 0)).into_response(),
    }
}

async fn serve(app: Router) -> (Url, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, task)
}

async fn mock() -> (Upstream, Url, tokio::task::JoinHandle<()>) {
    let up = Upstream::default();
    let app = Router::new().fallback(upstream).with_state(up.clone());
    let (base, task) = serve(app).await;
    (up, base, task)
}

fn cache(dir: &std::path::Path, origin: &Url, max: u64) -> Arc<Cache> {
    let mut cache = Cache::with_timeout(dir.to_owned(), max, Duration::from_secs(1));
    cache.origin = Some(origin.clone());
    Arc::new(cache)
}

fn app(cache: Arc<Cache>) -> Router {
    routes(cache).layer(Extension(User {
        id: uuid::Uuid::nil(),
        full_name: None,
        email: "test@example.org".into(),
        is_admin: false,
    }))
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

async fn call(app: &Router, url: &str, size: Option<&str>, tag: Option<&str>) -> Reply {
    let mut uri = format!(
        "/artwork?url={}",
        utf8_percent_encode(url, NON_ALPHANUMERIC)
    );
    if let Some(size) = size {
        uri.push_str("&size=");
        uri.push_str(size);
    }
    let mut request = HttpRequest::get(uri);
    if let Some(tag) = tag {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    Reply {
        status,
        headers,
        body,
    }
}

fn placeholder(reply: &Reply) -> bool {
    reply.status == StatusCode::OK
        && reply.headers["x-artwork"] == "placeholder"
        && reply.headers[header::CONTENT_TYPE] == "image/svg+xml"
        && reply.headers[header::CACHE_CONTROL] == FALLBACK
        && reply.body.starts_with(b"<svg")
}

fn files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0)
}

#[test]
fn only_allowed_https_hosts_by_name() {
    for good in [
        "https://image.tmdb.org/t/p/w500/a.jpg",
        "https://coverartarchive.org/release-group/1/front-500",
        "https://covers.openlibrary.org/b/id/1-L.jpg",
        "https://IMAGE.TMDB.ORG/t/p/w500/a.jpg",
        "https://simkl.in/posters/4_21_m.jpg",
        "https://images.justwatch.com/poster/4/s332/art.webp",
        "https://comicvine.gamespot.com/a/uploads/scale_large/1/2.jpg",
        "https://m.media-amazon.com/images/I/51abc.jpg",
        "https://images-na.ssl-images-amazon.com/images/I/51abc.jpg",
    ] {
        assert!(allowed(good).is_some(), "{good}");
    }
    for bad in [
        "http://image.tmdb.org/t/p/w500/a.jpg",
        "https://image.tmdb.org:8443/t/p/w500/a.jpg",
        "https://user@image.tmdb.org/t/p/w500/a.jpg",
        "https://user:pass@image.tmdb.org/t/p/w500/a.jpg",
        "https://evil.example/t/p/w500/a.jpg",
        "https://image.tmdb.org.evil.example/a.jpg",
        "https://evil.image.tmdb.org/a.jpg",
        "https://image.tmdb.org./a.jpg",
        "https://archive.org/download/x.jpg",
        // Hosts that also serve pages are limited to their image paths.
        "https://simkl.in/tv/123",
        "https://comicvine.gamespot.com/api/issues/",
        "https://comicvine.gamespot.com/a/uploads/../api/x",
        "https://m.media-amazon.com/other/x.jpg",
        "https://127.0.0.1/a.jpg",
        "https://[::1]/a.jpg",
        "https://169.254.169.254/latest/meta-data",
        "file:///etc/passwd",
        "ftp://image.tmdb.org/a.jpg",
        "/api/v1/playback/artwork/1",
        "",
    ] {
        assert!(allowed(bad).is_none(), "{bad}");
    }
}

#[tokio::test]
async fn refused_urls_are_bad_requests_without_a_fetch() {
    let (up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let app = app(cache(dir.path(), &base, 1 << 20));
    for bad in [
        "http://image.tmdb.org/t/p/w500/a.jpg",
        "https://image.tmdb.org:8443/t/p/w500/a.jpg",
        "https://user@image.tmdb.org/t/p/w500/a.jpg",
        "https://evil.example/a.jpg",
        "https://127.0.0.1/a.jpg",
    ] {
        assert_eq!(call(&app, bad, None, None).await.status, 400, "{bad}");
    }
    let reply = call(
        &app,
        "https://image.tmdb.org/t/p/w500/a.jpg",
        Some("huge"),
        None,
    )
    .await;
    assert_eq!(reply.status, 400);
    assert!(up.hits().is_empty());
}

#[test]
fn sizes_use_the_upstream_variants() {
    let s = |url: &str, size| sized(Url::parse(url).unwrap(), size).to_string();
    let tmdb = "https://image.tmdb.org/t/p/w500/a.jpg";
    assert_eq!(
        s(tmdb, Size::Thumb),
        "https://image.tmdb.org/t/p/w185/a.jpg"
    );
    assert_eq!(
        s(tmdb, Size::Poster),
        "https://image.tmdb.org/t/p/w342/a.jpg"
    );
    assert_eq!(
        s(tmdb, Size::Backdrop),
        "https://image.tmdb.org/t/p/w780/a.jpg"
    );
    assert_eq!(
        s(tmdb, Size::Original),
        "https://image.tmdb.org/t/p/original/a.jpg"
    );
    assert_eq!(
        s("https://image.tmdb.org/t/p/w780//show.jpg#x", Size::Thumb),
        "https://image.tmdb.org/t/p/w185//show.jpg"
    );
    let caa = "https://coverartarchive.org/release-group/1/front";
    assert_eq!(
        s(caa, Size::Thumb),
        "https://coverartarchive.org/release-group/1/front-250"
    );
    assert_eq!(
        s(&format!("{caa}-500"), Size::Poster),
        "https://coverartarchive.org/release-group/1/front-500"
    );
    assert_eq!(
        s(&format!("{caa}-250"), Size::Backdrop),
        "https://coverartarchive.org/release-group/1/front-1200"
    );
    assert_eq!(
        s(&format!("{caa}-500"), Size::Original),
        "https://coverartarchive.org/release-group/1/front-1200"
    );
    let ol = "https://covers.openlibrary.org/b/id/12-S.jpg";
    assert_eq!(
        s(ol, Size::Thumb),
        "https://covers.openlibrary.org/b/id/12-M.jpg"
    );
    for size in [Size::Poster, Size::Backdrop, Size::Original] {
        assert_eq!(s(ol, size), "https://covers.openlibrary.org/b/id/12-L.jpg");
    }
    assert_eq!(
        s(
            "https://covers.openlibrary.org/a/olid/OL1A-M.jpg?default=false",
            Size::Poster
        ),
        "https://covers.openlibrary.org/a/olid/OL1A-L.jpg?default=false"
    );
    // Unknown shapes are fetched unchanged.
    for url in [
        "https://image.tmdb.org/logo.png",
        "https://coverartarchive.org/release/1/123-500.jpg",
        "https://coverartarchive.org/release/1/front-x",
        "https://covers.openlibrary.org/b/id/12-X.jpg",
    ] {
        assert_eq!(s(url, Size::Thumb), url);
    }
}

#[tokio::test]
async fn sizes_change_what_is_fetched_and_stored() {
    let (up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let app = app(cache(dir.path(), &base, 1 << 20));
    let url = "https://image.tmdb.org/t/p/w500/a.jpg";
    let poster = call(&app, url, None, None).await;
    let thumb = call(&app, url, Some("thumb"), None).await;
    assert_eq!(poster.status, 200);
    assert_ne!(poster.body, thumb.body);
    assert_eq!(
        up.hits(),
        [
            "/image.tmdb.org/t/p/w342/a.jpg",
            "/image.tmdb.org/t/p/w185/a.jpg"
        ]
    );
    assert_eq!(files(dir.path()), 2);
}

#[tokio::test]
async fn stored_images_survive_an_offline_upstream_and_a_restart() {
    let (up, base, task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let first = app(cache(dir.path(), &base, 1 << 20));
    let url = "https://coverartarchive.org/release-group/9/front-500";
    let online = call(&first, url, Some("poster"), None).await;
    assert_eq!(online.status, 200);
    assert_eq!(online.headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(online.headers[header::CACHE_CONTROL], STORED);
    assert_eq!(online.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(online.headers.get("x-artwork").is_none());
    assert_eq!(
        online.body,
        jpeg("/coverartarchive.org/release-group/9/front-500", 0)
    );
    task.abort();
    let _ = task.await;
    let offline = call(&first, url, None, None).await;
    assert_eq!(offline.status, 200);
    assert_eq!(offline.body, online.body);
    let restarted = app(cache(dir.path(), &base, 1 << 20));
    let again = call(&restarted, url, None, None).await;
    assert_eq!(again.body, online.body);
    assert_eq!(again.headers[header::ETAG], online.headers[header::ETAG]);
    assert_eq!(up.hits().len(), 1);
    // Something never fetched shows the placeholder while offline.
    let missing = call(
        &restarted,
        "https://image.tmdb.org/t/p/w342/new.jpg",
        None,
        None,
    )
    .await;
    assert!(placeholder(&missing));
}

#[tokio::test]
async fn etags_answer_not_modified() {
    let (_up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let app = app(cache(dir.path(), &base, 1 << 20));
    let url = "https://image.tmdb.org/t/p/w342/png.png";
    let first = call(&app, url, None, None).await;
    assert_eq!(first.headers[header::CONTENT_TYPE], "image/png");
    let tag = first.headers[header::ETAG].to_str().unwrap().to_owned();
    assert!(tag.starts_with('"') && tag.len() == 34);
    let same = call(&app, url, None, Some(&tag)).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    assert!(same.body.is_empty());
    assert_eq!(same.headers[header::ETAG], tag.as_str());
    assert_eq!(same.headers[header::CACHE_CONTROL], STORED);
    let listed = call(&app, url, None, Some(&format!("\"other\", W/{tag}"))).await;
    assert_eq!(listed.status, StatusCode::NOT_MODIFIED);
    let other = call(&app, url, None, Some("\"other\"")).await;
    assert_eq!(other.status, 200);
    assert_eq!(other.body, first.body);
}

#[tokio::test]
async fn failures_show_the_placeholder_and_store_nothing() {
    let (up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let app = app(cache(dir.path(), &base, 1 << 20));
    for name in ["fail", "html", "svg", "large", "slow", "missing"] {
        let url = format!("https://image.tmdb.org/t/p/w500/{name}.jpg");
        let reply = call(&app, &url, None, None).await;
        assert!(placeholder(&reply), "{name}");
    }
    assert_eq!(files(dir.path()), 0);
    // A failure is remembered for a while instead of asked again.
    let before = up.hits().len();
    let reply = call(&app, "https://image.tmdb.org/t/p/w500/fail.jpg", None, None).await;
    assert!(placeholder(&reply));
    assert_eq!(up.hits().len(), before);
}

#[tokio::test]
async fn redirects_are_checked_on_every_hop() {
    let (up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let app = app(cache(dir.path(), &base, 1 << 20));
    // Three hops: same host, the archive, an archive mirror.
    let reply = call(
        &app,
        "https://coverartarchive.org/release-group/1/front-500",
        None,
        None,
    )
    .await;
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.body,
        jpeg("/ia800.us.archive.org/download/mbid-2/front-500.jpg", 0)
    );
    for n in 3..=7 {
        let url = format!("https://coverartarchive.org/release/{n}/front-500");
        assert!(placeholder(&call(&app, &url, None, None).await), "{n}");
    }
    // A redirect loop gives up after three hops.
    let url = "https://coverartarchive.org/release/8/front-500";
    assert!(placeholder(&call(&app, url, None, None).await));
    // Only the archives may send images to the Internet Archive.
    let url = "https://image.tmdb.org/t/p/w500/redirect.jpg";
    assert!(placeholder(&call(&app, url, None, None).await));
    let hits = up.hits();
    assert_eq!(hits.iter().filter(|h| h.contains("release/8")).count(), 4);
    assert!(
        hits.iter().all(|h| !h.starts_with("/evil")
            && !h.starts_with("/127")
            && h != "/archive.org/x.jpg"),
        "{hits:?}"
    );
}

/// Sends a chunked image without a length that grows past the limit.
#[tokio::test]
async fn bodies_are_capped_while_streaming() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = sent.clone();
    let _task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let counter = counter.clone();
            tokio::spawn(async move {
                let mut buf = [0; 4096];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nTransfer-Encoding: chunked\r\n\r\n")
                    .await;
                let mut chunk = vec![0u8; 1024 * 1024];
                chunk[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
                for _ in 0..64 {
                    let head = format!("{:x}\r\n", chunk.len());
                    if socket.write_all(head.as_bytes()).await.is_err()
                        || socket.write_all(&chunk).await.is_err()
                        || socket.write_all(b"\r\n").await.is_err()
                    {
                        return;
                    }
                    counter.fetch_add(chunk.len(), Ordering::SeqCst);
                }
                let _ = socket.write_all(b"0\r\n\r\n").await;
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let app = app(cache(dir.path(), &base, 1 << 30));
    let reply = call(
        &app,
        "https://image.tmdb.org/t/p/w342/stream.jpg",
        None,
        None,
    )
    .await;
    assert!(placeholder(&reply));
    assert_eq!(files(dir.path()), 0);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(sent.load(Ordering::SeqCst) < 32 * 1024 * 1024);
}

#[tokio::test]
async fn least_recently_served_images_are_evicted() {
    let (up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    // Each mock image is about 40 bytes, so three fit.
    let len = jpeg("/image.tmdb.org/t/p/w342/1.jpg", 0).len() as u64;
    let app = app(cache(dir.path(), &base, len * 3));
    let url = |n: u32| format!("https://image.tmdb.org/t/p/w342/{n}.jpg");
    for n in 1..=3 {
        call(&app, &url(n), None, None).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(files(dir.path()), 3);
    // Serving 1 again makes 2 the oldest.
    call(&app, &url(1), None, None).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    call(&app, &url(4), None, None).await;
    assert_eq!(files(dir.path()), 3);
    let fetched = up.hits().len();
    for n in [1, 3, 4] {
        call(&app, &url(n), None, None).await;
    }
    assert_eq!(up.hits().len(), fetched, "kept images come from disk");
    call(&app, &url(2), None, None).await;
    assert_eq!(
        up.hits().len(),
        fetched + 1,
        "the evicted image is fetched again"
    );
    let total: u64 = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|f| f.unwrap().metadata().unwrap().len())
        .sum();
    assert!(total <= len * 3);
}

#[tokio::test]
async fn a_restart_counts_earlier_files_against_the_limit() {
    let (_up, base, _task) = mock().await;
    let dir = tempfile::tempdir().unwrap();
    let len = jpeg("/image.tmdb.org/t/p/w342/1.jpg", 0).len() as u64;
    let big = app(cache(dir.path(), &base, 1 << 20));
    for n in 1..=4 {
        call(
            &big,
            &format!("https://image.tmdb.org/t/p/w342/{n}.jpg"),
            None,
            None,
        )
        .await;
    }
    std::fs::write(dir.path().join(".tmp-left-over"), b"x").unwrap();
    assert_eq!(files(dir.path()), 5);
    let small = app(cache(dir.path(), &base, len * 2));
    call(&small, "https://image.tmdb.org/t/p/w342/1.jpg", None, None).await;
    assert_eq!(files(dir.path()), 2);
}

#[test]
fn magic_bytes_decide_the_type() {
    assert_eq!(image_type(JPEG), Some("image/jpeg"));
    assert_eq!(image_type(b"GIF89a..."), Some("image/gif"));
    assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    assert_eq!(
        image_type(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
        None
    );
    assert_eq!(image_type(b"<!doctype html>"), None);
    assert_eq!(image_type(b""), None);
}

#[test]
fn proxy_addresses_only_allowed_images() {
    assert_eq!(
        proxy(
            "https://coverartarchive.org/release-group/1/front-500",
            Size::Poster
        )
        .as_deref(),
        Some(
            "/api/v1/artwork?url=https%3A%2F%2Fcoverartarchive%2Eorg%2Frelease%2Dgroup%2F1%2Ffront%2D500&size=poster"
        )
    );
    assert_eq!(proxy("https://evil.example/a.jpg", Size::Poster), None);
    assert_eq!(
        proxy("http://image.tmdb.org/t/p/w500/a.jpg", Size::Poster),
        None
    );
}

#[test]
fn only_public_addresses_are_dialled() {
    for good in [
        "93.184.216.34",
        "151.101.1.1",
        "2606:4700::6810:84e5",
        "64:ff9b::5db8:d822",
    ] {
        assert!(public(good.parse().unwrap()), "{good}");
    }
    for bad in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.10",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "255.255.255.255",
        "224.0.0.1",
        "::1",
        "::",
        "fd00::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "::ffff:192.168.1.1",
        "64:ff9b::a00:1",
        "2002:c0a8:0101::1",
    ] {
        assert!(!public(bad.parse().unwrap()), "{bad}");
    }
}

#[tokio::test]
async fn names_resolving_to_private_addresses_are_refused() {
    // localhost stands in for an allowed name that DNS points at the LAN.
    let err = public_addrs("localhost").await.unwrap_err();
    assert!(err.to_string().contains("no public address"), "{err}");
    // The real client dials through the same resolver, so it never connects.
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().to_owned(), 1 << 20);
    let err = cache
        .client
        .get("https://localhost:9/x.jpg")
        .send()
        .await
        .unwrap_err();
    assert!(format!("{err:?}").contains("no public address"), "{err:?}");
}

#[test]
fn cache_files_are_named_by_hash_only() {
    // The URL is parsed and normalized before hashing; nothing of it reaches the file name.
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().to_owned(), 1 << 20);
    for raw in [
        "https://image.tmdb.org/t/p/w342/../../../../etc/passwd",
        "https://image.tmdb.org/t/p/w342/%2e%2e%2f%2e%2e%2fetc%2fpasswd",
        "https://comicvine.gamespot.com/a/uploads/..%5c..%5cx.jpg",
    ] {
        let url = sized(allowed(raw).unwrap(), Size::Thumb);
        let name = key(&url);
        assert!(
            name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()),
            "{raw}"
        );
        assert_eq!(cache.path(&name).parent(), Some(dir.path()), "{raw}");
    }
    // The same image asked for with different spellings shares one file.
    let a = sized(
        allowed("https://IMAGE.TMDB.ORG/t/p/original/./a.jpg").unwrap(),
        Size::Thumb,
    );
    let b = sized(
        allowed("https://image.tmdb.org/t/p/w500/a.jpg").unwrap(),
        Size::Thumb,
    );
    assert_eq!(key(&a), key(&b));
}
