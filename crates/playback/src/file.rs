use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header::*},
    response::Response,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rustix::fs::{Mode, OFlags, openat};
use std::{
    io,
    path::{Component, Path},
    pin::Pin,
    task::{Context, Poll, ready},
    time::SystemTime,
};
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncSeekExt, ReadBuf},
    time::Sleep,
};
use tokio_util::io::ReaderStream;

pub struct Media {
    pub file: File,
    pub mime: &'static str,
    name: String,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

pub(crate) fn content_type(path: &Path) -> &'static str {
    // Never serve arbitrary active content inline from a media directory.
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "ts" | "m2ts" => "video/mp2t",
        "mpg" | "mpeg" => "video/mpeg",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "m4b" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "wma" => "audio/x-ms-wma",
        "ape" => "audio/ape",
        "wv" => "audio/wavpack",
        "dsf" => "audio/dsf",
        "dff" => "audio/dff",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "epub" => "application/epub+zip",
        "pdf" => "application/pdf",
        "mobi" => "application/x-mobipocket-ebook",
        "cbz" => "application/vnd.comicbook+zip",
        "cbr" => "application/vnd.comicbook-rar",
        "cb7" => "application/x-7z-compressed",
        _ => "application/octet-stream",
    }
}

// Pin each directory by descriptor. Never re-open a validated path by name.
/// Open `relative` below `root` one component at a time, without following links.
// NONBLOCK prevents an imported FIFO from tying up a worker indefinitely.
fn descend(root: &Path, relative: &Path, directory: bool) -> io::Result<std::fs::File> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    if !root.is_absolute()
        || root.parent().is_none()
        || root.components().any(|c| c == Component::ParentDir)
    {
        return Err(invalid());
    }
    let mut fd: std::fs::File = rustix::fs::open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?
    .into();
    let mut parts = relative.components().peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(segment) = component else {
            return Err(invalid());
        };
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        if directory || parts.peek().is_some() {
            flags |= OFlags::DIRECTORY;
        }
        fd = openat(&fd, segment, flags, Mode::empty())?.into();
    }
    Ok(fd)
}

/// Names in the folder that holds `relative`, up to a sane limit.
pub async fn siblings(root: &str, relative: &str) -> Result<Vec<String>, StatusCode> {
    let (path, relative) = (root.to_owned(), relative.to_owned());
    let list = move || -> io::Result<Vec<String>> {
        let parent = Path::new(&relative).parent().unwrap_or(Path::new(""));
        let folder = descend(Path::new(&path), parent, true)?;
        let mut names = Vec::new();
        for entry in rustix::fs::Dir::read_from(&folder)?.take(10_000) {
            if let Ok(name) = entry?.file_name().to_str()
                && !matches!(name, "." | "..")
            {
                names.push(name.to_owned());
            }
        }
        Ok(names)
    };
    hamster_storage::run(root, list)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map_err(|_| StatusCode::NOT_FOUND)
}

fn confined(root: &Path, relative: &Path) -> io::Result<Media> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let name = relative
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(invalid)?
        .to_owned();
    let fd = descend(root, relative, false)?;
    let meta = fd.metadata()?;
    if !meta.is_file() {
        return Err(invalid());
    }
    Ok(Media {
        file: File::from_std(fd),
        name,
        mime: content_type(relative),
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

pub async fn open(root: String, relative: String) -> Result<Media, StatusCode> {
    let path = root.clone();
    let result = hamster_storage::run(&root, move || {
        confined(Path::new(&path), Path::new(&relative))
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if let Ok(media) = result {
        return Ok(media);
    }
    // Tell a missing file from a missing share.
    match hamster_storage::probe(&root, true, hamster_storage::PATIENCE).await {
        Ok(()) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// End a stream when a single read stalls. Time spent waiting for a slow or
/// paused client does not count.
struct Patient<R> {
    inner: R,
    limit: Option<Pin<Box<Sleep>>>,
}
impl<R: AsyncRead + Unpin> AsyncRead for Patient<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        if let Poll::Ready(result) = Pin::new(&mut this.inner).poll_read(cx, buf) {
            this.limit = None;
            return Poll::Ready(result);
        }
        let limit = this
            .limit
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(hamster_storage::PATIENCE)));
        ready!(limit.as_mut().poll(cx));
        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
    }
}

// Single byte range, end exclusive. Ignore unsupported units and multipart requests.
fn range(headers: &HeaderMap, len: u64) -> Result<Option<(u64, u64)>, ()> {
    if headers.contains_key(IF_RANGE) || headers.get_all(RANGE).iter().count() != 1 {
        return Ok(None);
    }
    let value = headers[RANGE].to_str().map_err(|_| ())?;
    let Some((unit, bounds)) = value.split_once('=') else {
        return Err(());
    };
    if !unit.eq_ignore_ascii_case("bytes") || bounds.contains(',') {
        return Ok(None);
    }
    let (a, b) = bounds.trim().split_once('-').ok_or(())?;
    let number = |s: &str| {
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(());
        }
        s.parse::<u64>().map_err(|_| ())
    };
    let (start, end) = if a.is_empty() {
        (len.saturating_sub(number(b)?), len)
    } else {
        (
            number(a)?,
            if b.is_empty() {
                len
            } else {
                number(b)?.saturating_add(1).min(len)
            },
        )
    };
    if start >= end {
        return Err(());
    }
    Ok(Some((start, end)))
}

impl Media {
    pub async fn serve(
        mut self,
        headers: HeaderMap,
        head: bool,
        download: bool,
    ) -> Result<Response, StatusCode> {
        let mut reply = Response::builder()
            .header(ACCEPT_RANGES, "bytes")
            .header(X_CONTENT_TYPE_OPTIONS, "nosniff");
        let (start, end) = match range(&headers, self.len) {
            Ok(None) => (0, self.len),
            Ok(Some((start, end))) => {
                reply = reply.status(StatusCode::PARTIAL_CONTENT).header(
                    CONTENT_RANGE,
                    format!("bytes {start}-{}/{}", end - 1, self.len),
                );
                (start, end)
            }
            Err(()) => {
                return reply
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(CONTENT_RANGE, format!("bytes */{}", self.len))
                    .body(Body::empty())
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
        if download {
            let ascii = self
                .name
                .chars()
                .map(|c| {
                    if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '%') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect::<String>();
            let encoded = utf8_percent_encode(&self.name, NON_ALPHANUMERIC);
            reply = reply.header(
                CONTENT_DISPOSITION,
                format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}"),
            );
        }
        let body = if head {
            Body::empty()
        } else {
            if start != 0 {
                self.file
                    .seek(io::SeekFrom::Start(start))
                    .await
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            }
            Body::from_stream(ReaderStream::with_capacity(
                Patient {
                    inner: self.file.take(end - start),
                    limit: None,
                },
                64 * 1024,
            ))
        };
        reply
            .header(CONTENT_LENGTH, end - start)
            .header(CONTENT_TYPE, self.mime)
            .body(body)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use std::{fs, os::unix::fs::symlink};

    #[tokio::test(start_paused = true)]
    async fn stalled_reads_end_but_paused_clients_do_not() {
        use tokio::io::AsyncWriteExt;
        let (mut storage, inner) = tokio::io::duplex(8);
        let mut reader = Patient { inner, limit: None };
        let mut buffer = [0; 4];
        storage.write_all(b"filmreel").await.unwrap();
        reader.read_exact(&mut buffer).await.unwrap();
        tokio::time::sleep(hamster_storage::PATIENCE * 10).await;
        reader.read_exact(&mut buffer).await.unwrap();
        assert_eq!(&buffer, b"reel");
        let error = reader.read_exact(&mut buffer).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn missing_share_differs_from_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let get = || open(dir.path().to_str().unwrap().into(), "film.mkv".into());
        assert_eq!(get().await.err(), Some(StatusCode::SERVICE_UNAVAILABLE));
        fs::write(dir.path().join("other.mkv"), "x").unwrap();
        assert_eq!(get().await.err(), Some(StatusCode::NOT_FOUND));
    }

    fn request(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, value.parse().unwrap());
        headers
    }

    #[test]
    fn parses_single_ranges_without_overflow() {
        for (spec, expected) in [
            ("bytes=0-0", (0, 1)),
            ("bytes=-2", (8, 10)),
            ("bytes=2-", (2, 10)),
            ("bytes=-500", (0, 10)),
            ("bytes=8-18446744073709551615", (8, 10)),
        ] {
            assert_eq!(range(&request(spec), 10), Ok(Some(expected)));
        }
        for spec in [
            "bytes=10-",
            "bytes=5-3",
            "bytes=-0",
            "bytes=-",
            "bytes=x-y",
            "bytes=+1-",
        ] {
            assert!(range(&request(spec), 10).is_err());
        }
        assert!(range(&request("bytes=0-"), 0).is_err());
        assert_eq!(range(&request("bytes=1-2,4-5"), 10), Ok(None));
    }

    #[test]
    fn rejects_escape_components_symlinks_and_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("media");
        fs::create_dir(&root).unwrap();
        let other = tmp.path().join("outside");
        fs::write(&other, "private").unwrap();
        symlink(&other, root.join("link")).unwrap();
        symlink(tmp.path(), root.join("parent")).unwrap();
        fs::create_dir(root.join("folder")).unwrap();
        for path in [
            "../outside",
            "link",
            "parent/outside",
            "folder",
            "",
            other.to_str().unwrap(),
        ] {
            assert!(confined(&root, Path::new(path)).is_err());
        }
    }

    #[tokio::test]
    async fn seek_and_stream_the_same_open_file() {
        let dir = tempfile::tempdir().unwrap();
        let name = Path::new("Film.MP4");
        let path = dir.path().join(name);
        fs::write(&path, "abcdefgh").unwrap();
        let media = confined(dir.path(), name).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, "changed!").unwrap();
        let response = media
            .serve(request("bytes=2-4"), false, false)
            .await
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()[CONTENT_TYPE], "video/mp4");
        assert_eq!(response.headers()[CONTENT_LENGTH], "3");
        assert_eq!(response.headers()[CONTENT_RANGE], "bytes 2-4/8");
        assert_eq!(to_bytes(response.into_body(), 8).await.unwrap(), "cde");
    }

    #[tokio::test]
    async fn head_and_invalid_ranges_never_send_file_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let name = Path::new("Ü\"\nSong.mp3");
        fs::write(dir.path().join(name), "test").unwrap();
        let media = || confined(dir.path(), name).unwrap();
        let head = media().serve(HeaderMap::new(), true, true).await.unwrap();
        assert_eq!(head.headers()[CONTENT_LENGTH], "4");
        assert_eq!(head.headers()[CONTENT_TYPE], "audio/mpeg");
        assert!(
            head.headers()[CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .contains("%C3%9C%22%0A")
        );
        assert!(to_bytes(head.into_body(), 0).await.unwrap().is_empty());
        let bad = media()
            .serve(request("bytes=4-"), false, false)
            .await
            .unwrap();
        assert_eq!(bad.status(), 416);
        assert_eq!(bad.headers()[CONTENT_RANGE], "bytes */4");
        assert!(to_bytes(bad.into_body(), 0).await.unwrap().is_empty());
    }
}
