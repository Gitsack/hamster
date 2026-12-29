//! Covers read from the library files themselves, for titles without online artwork.
use super::*;
use axum::body::Bytes;
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::Duration,
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    process::Command,
    sync::Semaphore,
    time::timeout,
};

pub(super) const LIMIT: u64 = 32 * 1024 * 1024;
const SCALE: &str = "scale='min(500,iw)':-2";
/// Reading archives and videos is slow. A grid of covers waits in line.
static WORKERS: Semaphore = Semaphore::const_new(2);
/// Files without a cover are remembered too, so they are read only once.
type Cached = HashMap<(Uuid, u64), Option<Bytes>>;
static CACHE: LazyLock<Mutex<Cached>> = LazyLock::new(Mutex::default);

pub async fn serve(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((section, id)): Path<(String, Uuid)>,
) -> Result<Response, StatusCode> {
    let (kind, sql) = match section.as_str() {
        "books" => (
            Kind::Book,
            "SELECT id FROM book_files WHERE book_id=$1 ORDER BY part_number NULLS FIRST,relative_path,id LIMIT 1",
        ),
        // A series shows the cover of its first issue on disk.
        "authors" => (
            Kind::Book,
            "SELECT f.id FROM book_files f JOIN books b ON b.id=f.book_id WHERE b.author_id=$1
             ORDER BY b.series_position NULLS LAST,b.title,f.id LIMIT 1",
        ),
        "movies" => (
            Kind::Movie,
            "SELECT id FROM movie_files WHERE movie_id=$1 ORDER BY id LIMIT 1",
        ),
        _ => return Err(StatusCode::NOT_FOUND),
    };
    let file = sqlx::query_scalar::<_, Uuid>(sql)
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let (media, _) = kind.lookup(&pool, file).await?;
    let key = (file, media.len);
    let known = CACHE.lock().unwrap().get(&key).cloned();
    let image = match known {
        Some(image) => image,
        None => {
            let _slot = WORKERS
                .acquire()
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            let image = extract(media.file, media.mime).await;
            let mut cache = CACHE.lock().unwrap();
            if cache.len() >= 500 {
                cache.clear();
            }
            cache.insert(key, image.clone());
            image
        }
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        image.ok_or(StatusCode::NOT_FOUND)?,
    )
        .into_response())
}

pub(super) async fn extract(file: File, mime: &str) -> Option<Bytes> {
    let image = if mime.starts_with("video/") {
        still(&file, &["-ss", "5"])
            .await
            .or(still(&file, &[]).await)
    } else if mime.starts_with("audio/") {
        still(&file, &[]).await
    } else if mime == "application/pdf" {
        let mut page = program("pdftoppm");
        page.args(["-f", "1", "-l", "1", "-singlefile", "-jpeg"])
            .args(["-scale-to-x", "500", "-scale-to-y", "-1", "-"])
            .stdin(rewound(&file).await?);
        run(page, None).await
    } else {
        thumbnail(first_page(&file, mime == "application/epub+zip").await?).await
    }?;
    image.starts_with(&[0xff, 0xd8]).then(|| image.into())
}

pub(super) fn program(name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.kill_on_drop(true)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}

// Child processes share the offset of the already validated descriptor.
pub(super) async fn rewound(file: &File) -> Option<Stdio> {
    let mut file = file.try_clone().await.ok()?;
    file.rewind().await.ok()?;
    Some(file.into_std().await.into())
}

pub(super) async fn run(mut cmd: Command, input: Option<Vec<u8>>) -> Option<Vec<u8>> {
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let work = async {
        let mut child = cmd.spawn().ok()?;
        let writer = child.stdin.take().zip(input).map(|(mut pipe, data)| {
            tokio::spawn(async move {
                let _ = pipe.write_all(&data).await;
            })
        });
        let mut out = Vec::new();
        child
            .stdout
            .take()?
            .take(LIMIT + 1)
            .read_to_end(&mut out)
            .await
            .ok()?;
        if let Some(writer) = writer {
            writer.abort();
        }
        if out.is_empty() || out.len() as u64 > LIMIT {
            return None;
        }
        child.wait().await.ok()?.success().then_some(out)
    };
    timeout(Duration::from_secs(15), work).await.ok()?
}

/// Embedded artwork of an audiobook, or a frame of a video.
async fn still(file: &File, seek: &[&str]) -> Option<Vec<u8>> {
    let mut copy = file.try_clone().await.ok()?;
    copy.rewind().await.ok()?;
    let mut cmd = hamster_transcode::subtitle_input(false, copy).await.ok()?;
    cmd.arg("-nostdin").args(seek).args(["-i", "fd:"]);
    cmd.args(["-map", "0:v:0", "-frames:v", "1", "-vf", SCALE])
        .args(["-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"]);
    run(cmd, None).await
}

async fn thumbnail(image: Vec<u8>) -> Option<Vec<u8>> {
    let mut cmd = program("ffmpeg");
    cmd.args(["-v", "error", "-max_alloc", "268435456"])
        .args(["-protocol_whitelist", "pipe"])
        .args(["-format_whitelist", "jpeg_pipe,png_pipe,webp_pipe,gif"])
        .args(["-i", "pipe:0", "-frames:v", "1", "-vf", SCALE])
        .args(["-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"]);
    run(cmd, Some(image)).await
}

async fn first_page(file: &File, epub: bool) -> Option<Vec<u8>> {
    let names = listing(file).await?;
    entry(file, choose(&names, epub)?).await
}

/// libarchive reads the zip, rar and 7z archives used for comics and EPUB.
pub(super) async fn listing(file: &File) -> Option<String> {
    let mut list = program("bsdtar");
    list.args(["-tf", "-"]).stdin(rewound(file).await?);
    String::from_utf8(run(list, None).await?).ok()
}

pub(super) async fn entry(file: &File, listed: &str) -> Option<Vec<u8>> {
    let mut read = program("bsdtar");
    // Stop at the first match instead of reading the rest of the archive.
    read.args(["-xqOf", "-", "--"])
        .arg(pages::pattern(listed))
        .stdin(rewound(file).await?);
    run(read, None).await
}

pub(super) fn choose(names: &str, epub: bool) -> Option<&str> {
    let pages = sorted(names);
    let cover = |name: &&&str| epub && name.to_lowercase().contains("cover");
    pages.iter().find(cover).or(pages.first()).copied()
}

/// The images of an archive in reading order: page 2 comes before page 10.
pub(super) fn sorted(names: &str) -> Vec<&str> {
    let mut pages: Vec<_> = names
        .lines()
        .filter(|name| {
            let lower = name.to_lowercase();
            let base = lower.rsplit('/').next().unwrap_or_default();
            [".jpg", ".jpeg", ".png", ".webp", ".gif"]
                .iter()
                .any(|end| base.ends_with(end))
                && !base.starts_with('.')
                && !lower.starts_with("__macosx/")
        })
        .collect();
    pages.sort_by_cached_key(|name| natural(name));
    pages
}

/// Lowercase with every number padded, so plain comparison orders numbers by value.
fn natural(name: &str) -> String {
    let mut key = String::new();
    let mut digits = String::new();
    for c in name.to_lowercase().chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            key.push_str(&format!("{:0>20}", digits.trim_start_matches('0')));
            digits.clear();
        }
        key.push(c);
    }
    key
}
