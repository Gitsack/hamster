//! Single pages of comics, manga, magazines and PDF books for the in-browser reader.
use super::{cover::*, *};
use axum::body::Bytes;
use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    sync::{Arc, LazyLock, Mutex},
};
use tokio::{fs::File, sync::Semaphore};

/// Kept apart from the cover workers, so a grid of covers never holds up a reader.
static WORKERS: Semaphore = Semaphore::const_new(4);
/// Enough for any real book and a bound on what one crafted archive can keep in memory.
const MOST: usize = 5000;
/// Longest side of a rendered PDF page. Also bounds the bitmap of an extreme page shape.
const PDF_PIXELS: &str = "2200";

#[derive(Clone)]
enum Pages {
    Archive(Arc<Vec<String>>),
    Pdf(usize),
}

impl Pages {
    fn len(&self) -> usize {
        match self {
            Self::Archive(names) => names.len(),
            Self::Pdf(count) => *count,
        }
    }
}

/// Listing an archive reads through all of it, so each file is listed only once.
type Cached = HashMap<(Uuid, u64), Pages>;
static CACHE: LazyLock<Mutex<Cached>> = LazyLock::new(Mutex::default);

/// The address names one library file, so a page never changes while it is being read.
pub const CACHED: &str = "private, max-age=86400, immutable";

type Problem = (StatusCode, Json<Value>);
fn problem(status: StatusCode) -> Problem {
    let text = match status {
        StatusCode::NOT_FOUND => "This page or file is not available.",
        StatusCode::UNPROCESSABLE_ENTITY => "This file has no pages Hamster can read.",
        StatusCode::SERVICE_UNAVAILABLE => "The library storage is not responding.",
        _ => "The file could not be read.",
    };
    (status, Json(json!({ "error": text })))
}

pub async fn count(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, Problem> {
    let (_, pages) = open(&pool, id).await.map_err(problem)?;
    Ok(Json(json!({ "pages": pages.len() })))
}

/// `number` counts from 1. Archives answer with the stored image, PDFs with a rendered JPEG.
pub async fn page(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((id, number)): Path<(Uuid, usize)>,
) -> Result<Response, Problem> {
    let (file, pages) = open(&pool, id).await.map_err(problem)?;
    if number == 0 || number > pages.len() {
        return Err(problem(StatusCode::NOT_FOUND));
    }
    let _slot = WORKERS
        .acquire()
        .await
        .map_err(|_| problem(StatusCode::SERVICE_UNAVAILABLE))?;
    let image = match &pages {
        Pages::Archive(names) => entry(&file, &names[number - 1]).await,
        Pages::Pdf(_) => render(&file, number).await,
    };
    let (image, mime) = image
        .and_then(|image| image_type(&image).map(|mime| (image, mime)))
        .ok_or_else(|| problem(StatusCode::UNPROCESSABLE_ENTITY))?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, CACHED),
        ],
        Bytes::from(image),
    )
        .into_response())
}

async fn open(pool: &PgPool, id: Uuid) -> Result<(File, Pages), StatusCode> {
    let (media, _) = Kind::Book.lookup(pool, id).await?;
    let pdf = match media.mime {
        "application/pdf" => true,
        "application/vnd.comicbook+zip"
        | "application/vnd.comicbook-rar"
        | "application/x-7z-compressed" => false,
        _ => return Err(StatusCode::UNPROCESSABLE_ENTITY),
    };
    let key = (id, media.len);
    let known = CACHE.lock().unwrap().get(&key).cloned();
    if let Some(pages) = known {
        return Ok((media.file, pages));
    }
    let _slot = WORKERS
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let pages = if pdf {
        pdf_length(&media.file).await.map(Pages::Pdf)
    } else {
        listing(&media.file).await.map(|names| {
            let names = sorted(&names).into_iter().take(MOST);
            Pages::Archive(Arc::new(names.map(str::to_owned).collect()))
        })
    }
    .filter(|pages| pages.len() > 0)
    .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let mut cache = CACHE.lock().unwrap();
    if cache.len() >= 100 {
        cache.clear();
    }
    cache.insert(key, pages.clone());
    Ok((media.file, pages))
}

// Poppler seeks in a named file but copies a pipe first. This name is the already
// validated descriptor, not a path in the library.
const DESCRIPTOR: &str = "/dev/stdin";

async fn pdf_length(file: &File) -> Option<usize> {
    let mut info = program("pdfinfo");
    info.arg(DESCRIPTOR).stdin(rewound(file).await?);
    String::from_utf8_lossy(&run(info, None).await?)
        .lines()
        .find_map(|line| line.strip_prefix("Pages:"))?
        .trim()
        .parse()
        .ok()
}

async fn render(file: &File, number: usize) -> Option<Vec<u8>> {
    let number = number.to_string();
    let mut page = program("pdftoppm");
    page.args(["-f", &number, "-l", &number, "-singlefile"])
        .args(["-jpeg", "-jpegopt", "quality=88"])
        .args(["-scale-to", PDF_PIXELS, DESCRIPTOR])
        .stdin(rewound(file).await?);
    run(page, None).await
}

/// Archive members are untrusted. Only these formats reach the browser, whatever their name.
pub(super) fn image_type(image: &[u8]) -> Option<&'static str> {
    if image.starts_with(&[0xff, 0xd8]) {
        Some("image/jpeg")
    } else if image.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if image.starts_with(b"GIF8") {
        Some("image/gif")
    } else if image.starts_with(b"RIFF") && image.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// bsdtar lists unprintable bytes as octal and a backslash as two. Undo that.
pub(super) fn unescape(listed: &str) -> OsString {
    let bytes = listed.as_bytes();
    let mut name = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let octal = bytes
            .get(at + 1..at + 4)
            .filter(|digits| bytes[at] == b'\\' && digits.iter().all(|d| (b'0'..=b'7').contains(d)))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        let byte = octal.unwrap_or(bytes[at]);
        at += if octal.is_some() {
            4
        } else if byte == b'\\' && bytes.get(at + 1) == Some(&b'\\') {
            2
        } else {
            1
        };
        name.push(byte);
    }
    OsString::from_vec(name)
}

/// The listed name with the characters escaped that bsdtar's patterns treat specially.
pub(super) fn pattern(listed: &str) -> OsString {
    let mut name = Vec::with_capacity(listed.len());
    for byte in unescape(listed).into_vec() {
        if b"\\*?[]^$".contains(&byte) {
            name.push(b'\\');
        }
        name.push(byte);
    }
    OsString::from_vec(name)
}
