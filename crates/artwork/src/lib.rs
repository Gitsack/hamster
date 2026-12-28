//! Same-origin artwork. Browsers never contact TMDB, the Cover Art Archive or
//! Open Library themselves: the server fetches each image once, keeps it on
//! disk and serves it from there afterwards, also while the upstream is down.
//!
//! Only a short list of image hosts is reachable, over HTTPS on the default port.
//! Redirects are followed by hand and every hop is checked again.
use axum::{
    Extension, Router,
    body::Bytes,
    extract::Query,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use hamster_auth::User;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::{
    Url,
    dns::{Addrs, Name, Resolve, Resolving},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    fmt::Write as _,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    io::AsyncReadExt,
    sync::{OnceCell, Semaphore},
};

#[cfg(test)]
mod tests;

/// Image hosts the server may contact for artwork, each with the path prefix
/// its images live under. Hosts that also serve web pages are limited to
/// their image paths.
pub const HOSTS: [(&str, &str); 8] = [
    ("image.tmdb.org", "/"),
    ("coverartarchive.org", "/"),
    ("covers.openlibrary.org", "/"),
    // Recommendation posters and streaming service logos.
    ("simkl.in", "/posters/"),
    ("images.justwatch.com", "/"),
    // Comic and audiobook covers stored by the editions providers.
    ("comicvine.gamespot.com", "/a/uploads/"),
    ("m.media-amazon.com", "/images/"),
    ("images-na.ssl-images-amazon.com", "/images/"),
];
/// Largest image accepted from an upstream, whatever it announces.
pub const MAX_BODY: usize = 10 * 1024 * 1024;
const MAX_HOPS: usize = 3;
const DEFAULT_MAX_BYTES: u64 = 1024 * 1024 * 1024;
const FETCHES: usize = 4;
/// A failed image is not requested again for this long.
const RETRY: Duration = Duration::from_secs(60);
/// Cache-Control of a stored image. The URL names one image variant forever.
pub const STORED: &str = "private, max-age=31536000, immutable";
/// Cache-Control of the placeholder, so a later visit retries soon.
pub const FALLBACK: &str = "private, max-age=300";
/// Neutral tile in place of an image that could not be loaded. It stretches
/// to the box of a poster, a cover or a backdrop alike. Its intrinsic size of
/// one pixel lets the grids show their media icon instead, as they already do
/// for tiny images.
const PLACEHOLDER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" viewBox="0 0 1 1" preserveAspectRatio="none"><rect width="1" height="1" fill="#7f7f7f" fill-opacity=".2"/></svg>"##;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Thumb,
    #[default]
    Poster,
    Backdrop,
    Original,
}

impl Size {
    pub fn name(self) -> &'static str {
        match self {
            Self::Thumb => "thumb",
            Self::Poster => "poster",
            Self::Backdrop => "backdrop",
            Self::Original => "original",
        }
    }
}

/// A browser-facing artwork address for an allowed remote image.
pub fn proxy(raw: &str, size: Size) -> Option<String> {
    allowed(raw)?;
    Some(format!(
        "/api/v1/artwork?url={}&size={}",
        utf8_percent_encode(raw, NON_ALPHANUMERIC),
        size.name()
    ))
}

/// The URL when the browser may ask for it: HTTPS to an allowed host by name,
/// without credentials or a port.
pub fn allowed(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    let listed = url.domain().is_some_and(|host| {
        HOSTS
            .iter()
            .any(|&(name, prefix)| host == name && url.path().starts_with(prefix))
    });
    (plain_https(&url) && listed).then_some(url)
}

fn plain_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.domain().is_some()
}

/// Addresses an artwork host may resolve to. A poisoned or local DNS answer
/// for an allowed name must not reach the LAN, the host or cloud metadata.
fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                // Shared address space (carrier NAT, Tailscale) and benchmarking.
                || (a == 100 && b & 0xc0 == 64)
                || (a == 198 && b & 0xfe == 18)
                || (a == 192 && b == 0 && c == 0))
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            let embedded = |v4: [u16; 2]| {
                public(IpAddr::V4(Ipv4Addr::from(
                    (u32::from(v4[0]) << 16) | u32::from(v4[1]),
                )))
            };
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || s[0] & 0xffc0 == 0xfec0
                || (s[0] == 0x2001 && s[1] == 0x0db8))
                // NAT64 and 6to4 carry an IPv4 address that must be public too.
                && !(s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] && !embedded([s[6], s[7]]))
                && !(s[0] == 0x2002 && !embedded([s[1], s[2]]))
        }
    }
}

/// The public addresses of a host name, or an error when it has none.
async fn public_addrs(host: &str) -> Result<Vec<SocketAddr>, BoxError> {
    let addrs: Vec<_> = tokio::net::lookup_host((host, 0))
        .await?
        .filter(|addr| public(addr.ip()))
        .collect();
    if addrs.is_empty() {
        return Err(format!("{host} has no public address").into());
    }
    Ok(addrs)
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// DNS for the artwork client. Checking the addresses actually connected to
/// leaves no window for DNS rebinding between a check and the request.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addrs = public_addrs(name.as_str()).await?;
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

/// The two archives store their images at the Internet Archive and redirect
/// there. Every other redirect stays on the host of the original request.
fn redirect_allowed(origin: &str, next: &Url) -> bool {
    let Some(host) = next.domain().filter(|_| plain_https(next)) else {
        return false;
    };
    let archive = host == "archive.org" || host.ends_with(".archive.org");
    host == origin
        || (archive && matches!(origin, "coverartarchive.org" | "covers.openlibrary.org"))
}

/// Ask the upstream for its own variant that fits the requested size.
/// Unknown shapes stay as they are.
pub fn sized(mut url: Url, size: Size) -> Url {
    url.set_fragment(None);
    let mut parts: Vec<String> = url.path().split('/').map(str::to_owned).collect();
    let last = parts.len() - 1;
    let changed = match url.domain() {
        // /t/p/<variant>/<file>
        Some("image.tmdb.org") if parts.len() >= 5 && parts[1] == "t" && parts[2] == "p" => {
            parts[3] = match size {
                Size::Thumb => "w185",
                Size::Poster => "w342",
                Size::Backdrop => "w780",
                Size::Original => "original",
            }
            .into();
            true
        }
        // .../front or .../front-<width>
        Some("coverartarchive.org")
            if parts[last] == "front"
                || parts[last]
                    .strip_prefix("front-")
                    .is_some_and(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit())) =>
        {
            parts[last] = match size {
                Size::Thumb => "front-250",
                Size::Poster => "front-500",
                Size::Backdrop | Size::Original => "front-1200",
            }
            .into();
            true
        }
        // .../<id>-S.jpg, -M or -L
        Some("covers.openlibrary.org") => {
            match parts[last]
                .strip_suffix(".jpg")
                .and_then(|stem| stem.rsplit_once('-'))
                .filter(|(id, letter)| !id.is_empty() && matches!(*letter, "S" | "M" | "L"))
            {
                Some((id, _)) => {
                    let letter = if size == Size::Thumb { "M" } else { "L" };
                    parts[last] = format!("{id}-{letter}.jpg");
                    true
                }
                None => false,
            }
        }
        _ => false,
    };
    if changed {
        url.set_path(&parts.join("/"));
    }
    url
}

/// The image type, recognized by its first bytes. SVG, HTML and anything
/// else an upstream may answer with are refused.
pub fn image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn key(url: &Url) -> String {
    hex(&Sha256::digest(url.as_str().as_bytes()))
}

fn etag(data: &[u8]) -> String {
    format!("\"{}\"", hex(&Sha256::digest(data)[..16]))
}

fn default_dir() -> PathBuf {
    let absolute = |key: &str| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))
        .unwrap_or_else(env::temp_dir)
        .join("hamster-artwork")
}

pub struct Image {
    pub data: Bytes,
    pub mime: &'static str,
    pub etag: String,
}

struct Entry {
    len: u64,
    used: SystemTime,
    etag: Option<String>,
}

#[derive(Default)]
struct Index {
    entries: HashMap<String, Entry>,
    total: u64,
}

impl Index {
    fn insert(&mut self, key: String, entry: Entry) {
        self.total += entry.len;
        if let Some(old) = self.entries.insert(key, entry) {
            self.total -= old.len;
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(old) = self.entries.remove(key) {
            self.total -= old.len;
        }
    }
}

/// Images on disk, named by the hash of their size-specific upstream URL.
pub struct Cache {
    dir: PathBuf,
    max_bytes: u64,
    client: reqwest::Client,
    fetches: Semaphore,
    loaded: OnceCell<()>,
    index: Mutex<Index>,
    failed: Mutex<HashMap<String, Instant>>,
    /// Tests send every request to a local plain HTTP server instead.
    #[cfg(test)]
    origin: Option<Url>,
}

impl Cache {
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self::with_timeout(dir, max_bytes, Duration::from_secs(10))
    }

    fn with_timeout(dir: PathBuf, max_bytes: u64, total: Duration) -> Self {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            // Every connection, including each redirect hop, resolves through
            // PublicOnly. A proxy would resolve the name itself, so none is used.
            .dns_resolver(Arc::new(PublicOnly))
            .no_proxy()
            .connect_timeout(total.min(Duration::from_secs(5)))
            .timeout(total)
            .user_agent(concat!("Hamster/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("HTTP client");
        Self {
            dir,
            max_bytes,
            client,
            fetches: Semaphore::new(FETCHES),
            loaded: OnceCell::new(),
            index: Mutex::default(),
            failed: Mutex::default(),
            #[cfg(test)]
            origin: None,
        }
    }

    /// ARTWORK_CACHE_PATH and ARTWORK_CACHE_MAX_BYTES, or a directory in the
    /// user's cache and one GiB.
    pub fn from_env() -> Self {
        let dir = env::var_os("ARTWORK_CACHE_PATH")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_dir);
        let max = env::var("ARTWORK_CACHE_MAX_BYTES")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_MAX_BYTES);
        Self::new(dir, max)
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(key)
    }

    /// Files left by an earlier run count towards the limit. Their
    /// modification time records when they were last served.
    async fn load(&self) {
        self.loaded
            .get_or_init(|| async {
                let Ok(mut dir) = tokio::fs::read_dir(&self.dir).await else {
                    return;
                };
                let mut found = Vec::new();
                while let Ok(Some(item)) = dir.next_entry().await {
                    let name = item.file_name().to_string_lossy().into_owned();
                    let Ok(meta) = item.metadata().await else {
                        continue;
                    };
                    if name.starts_with(".tmp-") {
                        let _ = tokio::fs::remove_file(item.path()).await;
                    } else if meta.is_file()
                        && name.len() == 64
                        && name.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                        found.push((name, meta.len(), used));
                    }
                }
                {
                    let mut index = self.index.lock().unwrap();
                    for (name, len, used) in found {
                        let etag = None;
                        index.insert(name, Entry { len, used, etag });
                    }
                }
                self.evict(None).await;
            })
            .await;
    }

    async fn read(&self, key: &str) -> Option<Image> {
        let path = self.path(key);
        let mut data = Vec::new();
        let read = async {
            let file = tokio::fs::File::open(&path).await?;
            file.take(MAX_BODY as u64 + 1).read_to_end(&mut data).await
        };
        if read.await.is_err() {
            self.index.lock().unwrap().remove(key);
            return None;
        }
        let Some(mime) = image_type(&data).filter(|_| data.len() <= MAX_BODY) else {
            let _ = tokio::fs::remove_file(&path).await;
            self.index.lock().unwrap().remove(key);
            return None;
        };
        let now = SystemTime::now();
        let (tag, touch) = {
            let mut index = self.index.lock().unwrap();
            let entry = index.entries.get_mut(key);
            let tag = entry
                .as_ref()
                .and_then(|e| e.etag.clone())
                .unwrap_or_else(|| etag(&data));
            let touch = match entry {
                Some(entry) => {
                    let stale = now
                        .duration_since(entry.used)
                        .is_ok_and(|age| age > Duration::from_secs(3600));
                    entry.used = now;
                    entry.etag = Some(tag.clone());
                    stale
                }
                None => {
                    let len = data.len() as u64;
                    let etag = Some(tag.clone());
                    index.insert(
                        key.to_owned(),
                        Entry {
                            len,
                            used: now,
                            etag,
                        },
                    );
                    true
                }
            };
            (tag, touch)
        };
        if touch {
            // Keep the order of use across restarts.
            let _ = tokio::task::spawn_blocking(move || {
                std::fs::File::open(path).and_then(|f| f.set_modified(now))
            })
            .await;
        }
        Some(Image {
            data: data.into(),
            mime,
            etag: tag,
        })
    }

    /// The image from disk, or fetched once and stored. None when the upstream
    /// cannot deliver a usable image.
    pub async fn get(&self, url: &Url) -> Option<Image> {
        self.load().await;
        let key = key(url);
        if let Some(image) = self.read(&key).await {
            return Some(image);
        }
        if self
            .failed
            .lock()
            .unwrap()
            .get(&key)
            .is_some_and(|at| at.elapsed() < RETRY)
        {
            return None;
        }
        let _slot = self.fetches.acquire().await.ok()?;
        // Another request may have stored it while this one waited.
        if let Some(image) = self.read(&key).await {
            return Some(image);
        }
        let Some(data) = self.fetch(url.clone()).await else {
            let mut failed = self.failed.lock().unwrap();
            failed.retain(|_, at| at.elapsed() < RETRY);
            failed.insert(key, Instant::now());
            return None;
        };
        let mime = image_type(&data)?;
        let tag = etag(&data);
        if let Err(err) = self.store(&key, &data, &tag).await {
            tracing::warn!(%err, dir = %self.dir.display(), "artwork not cached");
        }
        Some(Image {
            data,
            mime,
            etag: tag,
        })
    }

    async fn store(&self, key: &str, data: &[u8], tag: &str) -> std::io::Result<()> {
        let len = data.len() as u64;
        if len > self.max_bytes {
            return Ok(());
        }
        let mut builder = tokio::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(&self.dir).await?;
        let temp = self.dir.join(format!(
            ".tmp-{key}-{}",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let written = async {
            tokio::fs::write(&temp, data).await?;
            tokio::fs::rename(&temp, self.path(key)).await
        };
        if let Err(err) = written.await {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(err);
        }
        let used = SystemTime::now();
        let etag = Some(tag.to_owned());
        self.index
            .lock()
            .unwrap()
            .insert(key.to_owned(), Entry { len, used, etag });
        self.evict(Some(key)).await;
        Ok(())
    }

    /// Drop the least recently served images until the total fits.
    async fn evict(&self, keep: Option<&str>) {
        let victims = {
            let mut index = self.index.lock().unwrap();
            if index.total <= self.max_bytes {
                return;
            }
            let mut order: Vec<(SystemTime, String, u64)> = index
                .entries
                .iter()
                .filter(|(k, _)| Some(k.as_str()) != keep)
                .map(|(k, e)| (e.used, k.clone(), e.len))
                .collect();
            order.sort();
            let mut excess = index.total - self.max_bytes;
            let mut victims = Vec::new();
            for (_, key, len) in order {
                if excess == 0 {
                    break;
                }
                excess = excess.saturating_sub(len);
                index.remove(&key);
                victims.push(key);
            }
            victims
        };
        for key in victims {
            let _ = tokio::fs::remove_file(self.path(&key)).await;
        }
    }

    fn target(&self, url: &Url) -> Url {
        #[cfg(test)]
        if let Some(origin) = &self.origin {
            let mut local = origin.clone();
            local.set_path(&format!(
                "{}{}",
                url.domain().unwrap_or_default(),
                url.path()
            ));
            local.set_query(url.query());
            return local;
        }
        url.clone()
    }

    async fn fetch(&self, mut url: Url) -> Option<Bytes> {
        let origin = url.domain()?.to_owned();
        for hop in 0..=MAX_HOPS {
            let mut response = self
                .client
                .get(self.target(&url))
                .header(header::ACCEPT, "image/webp,image/png,image/jpeg,image/gif")
                .send()
                .await
                .ok()?;
            let status = response.status();
            if status.is_redirection() {
                let location = response.headers().get(header::LOCATION)?.to_str().ok()?;
                let next = url.join(location).ok()?;
                if hop == MAX_HOPS || !redirect_allowed(&origin, &next) {
                    tracing::debug!(%url, %next, "artwork redirect refused");
                    return None;
                }
                url = next;
                continue;
            }
            if !status.is_success()
                || response
                    .content_length()
                    .is_some_and(|n| n > MAX_BODY as u64)
            {
                return None;
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.ok()? {
                if body.len() + chunk.len() > MAX_BODY {
                    return None;
                }
                body.extend_from_slice(&chunk);
            }
            return image_type(&body).map(|_| body.into());
        }
        None
    }
}

#[derive(Deserialize)]
struct Params {
    url: String,
    #[serde(default)]
    size: Size,
}

fn fresh(headers: &HeaderMap, tag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|v| v.trim())
        .any(|v| v == "*" || v.strip_prefix("W/").unwrap_or(v) == tag)
}

async fn artwork(
    _: Extension<User>,
    Extension(cache): Extension<Arc<Cache>>,
    Query(params): Query<Params>,
    headers: HeaderMap,
) -> Response {
    let Some(url) = allowed(&params.url) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let url = sized(url, params.size);
    let Some(image) = cache.get(&url).await else {
        return (
            [
                (header::CONTENT_TYPE, "image/svg+xml"),
                (header::CACHE_CONTROL, FALLBACK),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::HeaderName::from_static("x-artwork"), "placeholder"),
            ],
            PLACEHOLDER,
        )
            .into_response();
    };
    let Ok(tag) = HeaderValue::from_str(&image.etag) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let common = [
        (header::ETAG, tag),
        (header::CACHE_CONTROL, HeaderValue::from_static(STORED)),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
    ];
    if fresh(&headers, &image.etag) {
        return (StatusCode::NOT_MODIFIED, common).into_response();
    }
    (
        common,
        [(header::CONTENT_TYPE, HeaderValue::from_static(image.mime))],
        image.data,
    )
        .into_response()
}

pub fn routes<S: Clone + Send + Sync + 'static>(cache: Arc<Cache>) -> Router<S> {
    Router::new()
        .route("/artwork", get(artwork))
        .layer(Extension(cache))
}

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    routes(Arc::new(Cache::from_env()))
}
