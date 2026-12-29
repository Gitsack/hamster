//! The structure, chapters and pictures of EPUB books for the in-browser reader.
//!
//! Everything in the archive is untrusted. Members are only ever read into memory by the name
//! the archive itself lists, never written to disk. Chapters and stylesheets leave as text in
//! JSON, so opening an address directly cannot run them. The reader sanitizes them.
use super::{cover::*, pages, *};
use axum::body::Bytes;
use percent_encoding::percent_decode_str;
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStrExt,
    sync::{Arc, LazyLock, Mutex},
};
use tokio::{fs::File, sync::Semaphore};

static WORKERS: Semaphore = Semaphore::const_new(4);
/// Bounds for one crafted archive. Members are read one at a time and `run` caps each of them,
/// also when the sizes in the archive are wrong.
const MEMBERS: usize = 20_000;
const UNPACKED: u64 = 2 * 1024 * 1024 * 1024;
const TEXT: usize = 8 * 1024 * 1024;
const NODES: u32 = 400_000;
const ENTRIES: usize = 5000;
const DEPTH: usize = 8;

type Problem = (StatusCode, Json<Value>);
fn problem(status: StatusCode) -> Problem {
    let text = match status {
        StatusCode::NOT_FOUND => "This part of the book or the file is not available.",
        StatusCode::SERVICE_UNAVAILABLE => "The library storage is not responding.",
        StatusCode::PAYLOAD_TOO_LARGE => "This book is too large to read in the browser.",
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => {
            "This book is copy-protected (DRM), so Hamster cannot open it. \
             Download it to read it in the app it was bought for."
        }
        StatusCode::UNPROCESSABLE_ENTITY => {
            "This EPUB file is damaged or incomplete and cannot be opened."
        }
        _ => "The file could not be read.",
    };
    // Only the text differs. 451 itself would claim a legal order.
    let status = match status {
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => StatusCode::UNPROCESSABLE_ENTITY,
        other => other,
    };
    (status, Json(json!({ "error": text })))
}

#[derive(Debug, PartialEq, serde::Serialize)]
pub(super) struct Chapter {
    pub path: String,
    /// Unpacked bytes, which weigh the chapter in the progress of the whole book.
    pub size: u64,
}
#[derive(Debug, PartialEq, serde::Serialize)]
pub(super) struct Heading {
    pub title: String,
    /// Index into the chapters.
    pub chapter: usize,
    pub anchor: Option<String>,
    pub depth: usize,
}
#[derive(serde::Serialize)]
pub(super) struct Book {
    pub language: Option<String>,
    /// Pages turn from right to left.
    pub rtl: bool,
    pub chapters: Vec<Chapter>,
    pub contents: Vec<Heading>,
    #[serde(skip)]
    members: Members,
}

/// The real name of each member, with its pattern for bsdtar and its size.
type Members = HashMap<String, (OsString, u64)>;
type Cached = HashMap<(Uuid, u64), Arc<Book>>;
static CACHE: LazyLock<Mutex<Cached>> = LazyLock::new(Mutex::default);

pub async fn structure(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Response, Problem> {
    let (_, book) = open(&pool, id).await.map_err(problem)?;
    Ok(Json(&*book).into_response())
}

/// A chapter or stylesheet as text inside JSON.
pub async fn text(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((id, path)): Path<(Uuid, String)>,
) -> Result<Json<Value>, Problem> {
    let data = member(&pool, id, &path).await.map_err(problem)?;
    if data.len() > TEXT {
        return Err(problem(StatusCode::PAYLOAD_TOO_LARGE));
    }
    Ok(Json(json!({ "text": decode(&data) })))
}

pub async fn image(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((id, path)): Path<(Uuid, String)>,
) -> Result<Response, Problem> {
    let data = member(&pool, id, &path).await.map_err(problem)?;
    let mime = pages::image_type(&data)
        .or_else(|| is_svg(&path, &data).then_some("image/svg+xml"))
        .ok_or_else(|| problem(StatusCode::UNPROCESSABLE_ENTITY))?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, pages::CACHED),
            // An SVG opened as a page of its own must stay a picture.
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            ),
        ],
        Bytes::from(data),
    )
        .into_response())
}

fn is_svg(path: &str, data: &[u8]) -> bool {
    let start = &data[..data.len().min(4096)];
    path.to_ascii_lowercase().ends_with(".svg") && start.windows(4).any(|part| part == b"<svg")
}

async fn member(pool: &PgPool, id: Uuid, path: &str) -> Result<Vec<u8>, StatusCode> {
    let (file, book) = open(pool, id).await?;
    let (pattern, size) = book.members.get(path).ok_or(StatusCode::NOT_FOUND)?;
    if *size > LIMIT {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let _slot = slot().await?;
    read(&file, pattern)
        .await
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)
}

async fn slot() -> Result<tokio::sync::SemaphorePermit<'static>, StatusCode> {
    WORKERS
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

async fn open(pool: &PgPool, id: Uuid) -> Result<(File, Arc<Book>), StatusCode> {
    let (media, _) = Kind::Book.lookup(pool, id).await?;
    if media.mime != "application/epub+zip" {
        return Err(StatusCode::NOT_FOUND);
    }
    let key = (id, media.len);
    let known = CACHE.lock().unwrap().get(&key).cloned();
    if let Some(book) = known {
        return Ok((media.file, book));
    }
    let _slot = slot().await?;
    let book = Arc::new(load(&media.file).await?);
    let mut cache = CACHE.lock().unwrap();
    if cache.len() >= 20 {
        cache.clear();
    }
    cache.insert(key, book.clone());
    Ok((media.file, book))
}

pub(super) async fn load(file: &File) -> Result<Book, StatusCode> {
    let broken = StatusCode::UNPROCESSABLE_ENTITY;
    let mut list = program("bsdtar");
    list.args(["-tvf", "-"])
        .stdin(rewound(file).await.ok_or(broken)?);
    let listed = String::from_utf8(run(list, None).await.ok_or(broken)?).map_err(|_| broken)?;
    let members = members(&listed);
    let total = members
        .values()
        .fold(0u64, |sum, member| sum.saturating_add(member.1));
    if members.len() > MEMBERS || total > UNPACKED {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let xml = async |path: &str| {
        let (pattern, _) = members.get(path)?;
        let data = read(file, pattern).await?;
        (data.len() <= TEXT).then(|| well_formed(&decode(&data)))
    };
    let licensed = ["META-INF/license.lcpl", "META-INF/sinf.xml"];
    if licensed.iter().any(|path| members.contains_key(*path))
        || xml("META-INF/encryption.xml")
            .await
            .is_some_and(|text| encrypted(&text))
    {
        return Err(StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
    }
    let container = xml("META-INF/container.xml").await.ok_or(broken)?;
    let root = package_path(&container).ok_or(broken)?;
    let package = xml(&root).await.ok_or(broken)?;
    let package = Package::parse(&package, &root, &members).ok_or(broken)?;
    if package.chapters.is_empty() {
        return Err(broken);
    }
    let mut contents = Vec::new();
    for path in package.navigation.iter().flatten() {
        if let Some(text) = xml(path).await {
            contents = headings(&text, path, &package.chapters);
        }
        if !contents.is_empty() {
            break;
        }
    }
    Ok(Book {
        language: package.language,
        rtl: package.rtl,
        chapters: package.chapters,
        contents,
        members,
    })
}

async fn read(file: &File, pattern: &OsString) -> Option<Vec<u8>> {
    let mut read = program("bsdtar");
    read.args(["-xqOf", "-", "--"])
        .arg(pattern)
        .stdin(rewound(file).await?);
    run(read, None).await
}

/// Regular files of `bsdtar -tv`: mode, links, owner, group, size, three date fields, name.
pub(super) fn members(listed: &str) -> Members {
    let mut members = Members::new();
    for line in listed.lines().filter(|line| line.starts_with('-')) {
        let mut rest = line;
        let mut size = None;
        for field in 0..8 {
            rest = rest.trim_start_matches(' ');
            let end = rest.find(' ').unwrap_or(rest.len());
            if field == 4 {
                size = rest[..end].parse().ok();
            }
            rest = &rest[end..];
        }
        let (Some(name), Some(size)) = (rest.strip_prefix(' '), size) else {
            continue;
        };
        let real = pages::unescape(name);
        // bsdtar stops at the first match, so the first of two equal names counts.
        members
            .entry(String::from_utf8_lossy(real.as_bytes()).into_owned())
            .or_insert_with(|| (pages::pattern(name), size));
    }
    members
}

/// EPUB requires UTF-8 or UTF-16. Anything else is most likely an old Western encoding.
pub(super) fn decode(data: &[u8]) -> String {
    let wide = |read: fn([u8; 2]) -> u16| {
        let units: Vec<_> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| read(*b))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match data {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(data) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            Err(_) => data.iter().map(|b| char::from(*b)).collect(),
        },
    }
}

/// Named entities such as `&nbsp;` need a DTD, which is never loaded. Without references to
/// entities the document cannot expand them either.
pub(super) fn well_formed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut parts = text.split('&');
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let name = part.split_once(';').map(|(name, _)| name);
        match name {
            Some("amp" | "lt" | "gt" | "quot" | "apos") => out.push('&'),
            Some(name) if name.starts_with('#') => out.push('&'),
            Some(name) if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                out.push(' ');
                out.push_str(&part[name.len() + 1..]);
                continue;
            }
            _ => out.push_str("&amp;"),
        }
        out.push_str(part);
    }
    out
}

fn document(text: &str) -> Option<Document<'_>> {
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: NODES,
        entity_resolver: None,
    };
    Document::parse_with_options(text, options).ok()
}
fn local<'a>(node: Node<'a, '_>) -> &'a str {
    node.tag_name().name()
}
fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// Scrambled fonts are not protection. The reader does not use embedded fonts.
pub(super) fn encrypted(text: &str) -> bool {
    const FONTS: [&str; 2] = [
        "http://www.idpf.org/2008/embedding",
        "http://ns.adobe.com/pdf/enc#RC",
    ];
    let Some(doc) = document(text) else {
        return true;
    };
    doc.descendants()
        .filter(|node| local(*node) == "EncryptedData")
        .any(|data| {
            !data
                .children()
                .find(|node| local(*node) == "EncryptionMethod")
                .and_then(|node| attribute(node, "Algorithm"))
                .is_some_and(|algorithm| FONTS.contains(&algorithm))
        })
}

fn package_path(container: &str) -> Option<String> {
    let doc = document(container)?;
    let path = doc
        .descendants()
        .filter(|node| local(*node) == "rootfile")
        .find_map(|node| attribute(node, "full-path"))?;
    resolve("", path).map(|(path, _)| path)
}

/// The archive path a link leads to, and its fragment. Nothing outside the archive.
pub(super) fn resolve(from: &str, href: &str) -> Option<(String, Option<String>)> {
    let text = |part: &str| percent_decode_str(part).decode_utf8_lossy().into_owned();
    let (path, anchor) = match href.trim().split_once('#') {
        Some((path, anchor)) => (path, Some(text(anchor)).filter(|a| !a.is_empty())),
        None => (href.trim(), None),
    };
    if path.is_empty() {
        return Some((from.to_owned(), anchor));
    }
    let path = path.split('?').next().unwrap_or_default();
    let scheme = path.split('/').next().is_some_and(|s| s.contains(':'));
    if scheme || path.starts_with("//") {
        return None;
    }
    let mut parts: Vec<String> = match path.starts_with('/') {
        true => Vec::new(),
        false => from.split('/').map(str::to_owned).collect(),
    };
    // Relative to the folder of the document.
    parts.pop();
    for part in text(path).split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name.to_owned()),
        }
    }
    Some((parts.join("/"), anchor))
}

struct Package {
    language: Option<String>,
    rtl: bool,
    chapters: Vec<Chapter>,
    /// The EPUB 3 navigation document, then the EPUB 2 one.
    navigation: [Option<String>; 2],
}

impl Package {
    fn parse(text: &str, root: &str, members: &Members) -> Option<Self> {
        let doc = document(text)?;
        let mut items = HashMap::new();
        let mut navigation = [None, None];
        let ends = |path: &str, all: &[&str]| {
            let path = path.to_ascii_lowercase();
            all.iter().any(|end| path.ends_with(end))
        };
        let manifest = doc.descendants().find(|n| local(*n) == "manifest")?;
        for item in manifest.children().filter(|n| local(*n) == "item") {
            let (Some(id), Some(href)) = (attribute(item, "id"), attribute(item, "href")) else {
                continue;
            };
            let Some((path, _)) = resolve(root, href) else {
                continue;
            };
            let mime = attribute(item, "media-type").unwrap_or_default();
            let properties = attribute(item, "properties").unwrap_or_default();
            if properties.split_whitespace().any(|p| p == "nav") {
                navigation[0] = Some(path.clone());
            } else if mime == "application/x-dtbncx+xml" {
                navigation[1] = Some(path.clone());
            }
            if mime.contains("html") || ends(&path, &[".xhtml", ".html", ".htm"]) {
                items.insert(id, path);
            }
        }
        let spine = doc.descendants().find(|n| local(*n) == "spine")?;
        let chapters = spine
            .children()
            .filter(|n| local(*n) == "itemref")
            .filter_map(|n| {
                let path = items.get(attribute(n, "idref")?)?;
                let size = members.get(path)?.1.max(1);
                Some(Chapter {
                    path: path.clone(),
                    size,
                })
            })
            .take(ENTRIES)
            .collect();
        let language = doc
            .descendants()
            .find(|n| local(*n) == "language")
            .and_then(|n| n.text())
            .map(|text| text.trim().to_owned())
            .filter(|text| {
                (1..=35).contains(&text.len())
                    && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        let base = language
            .as_deref()
            .and_then(|l| l.split('-').next())
            .unwrap_or_default()
            .to_ascii_lowercase();
        // Vertical Japanese and Chinese also turn right to left, but the reader sets
        // their lines horizontally.
        let rtl = match base.as_str() {
            "ar" | "arc" | "ckb" | "dv" | "fa" | "he" | "iw" | "ps" | "sd" | "syr" | "ug"
            | "ur" | "yi" => true,
            "ja" | "zh" | "ko" => false,
            _ => attribute(spine, "page-progression-direction") == Some("rtl"),
        };
        Some(Self {
            language,
            rtl,
            chapters,
            navigation,
        })
    }
}

fn headings(text: &str, path: &str, chapters: &[Chapter]) -> Vec<Heading> {
    let mut found = Vec::new();
    let Some(doc) = document(text) else {
        return found;
    };
    // An EPUB 2 table of contents nests navPoints, an EPUB 3 one lists.
    let map = doc.descendants().find(|n| local(*n) == "navMap");
    let nav = |n: &Node| local(*n) == "nav";
    let toc = |n: &Node| {
        attribute(*n, "type").is_some_and(|kind| kind.split_whitespace().any(|k| k == "toc"))
    };
    let start = map.or_else(|| {
        let nav = doc
            .descendants()
            .find(|n| nav(n) && toc(n))
            .or_else(|| doc.descendants().find(nav))?;
        nav.children().find(|n| local(*n) == "ol")
    });
    let mut positions = HashMap::new();
    for (index, chapter) in chapters.iter().enumerate() {
        positions.entry(chapter.path.as_str()).or_insert(index);
    }
    if let Some(start) = start {
        walk(start, 0, path, &positions, &mut found);
    }
    found
}

fn walk(
    list: Node,
    depth: usize,
    path: &str,
    positions: &HashMap<&str, usize>,
    found: &mut Vec<Heading>,
) {
    if depth >= DEPTH {
        return;
    }
    for entry in list
        .children()
        .filter(|n| matches!(local(*n), "li" | "navPoint"))
    {
        if found.len() >= ENTRIES {
            return;
        }
        let child = |names: &[&str]| entry.children().find(|n| names.contains(&local(*n)));
        let label = child(&["a", "span", "navLabel"]);
        let target = child(&["a"])
            .and_then(|n| attribute(n, "href"))
            .or_else(|| child(&["content"]).and_then(|n| attribute(n, "src")))
            .and_then(|href| resolve(path, href));
        let title = label.map(|label| {
            let text: String = label
                .descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            let words: Vec<_> = text.split_whitespace().collect();
            words.join(" ").chars().take(300).collect::<String>()
        });
        if let (Some(title), Some((target, anchor))) = (title, target)
            && let Some(chapter) = positions.get(target.as_str())
            && !title.is_empty()
        {
            found.push(Heading {
                title,
                chapter: *chapter,
                anchor,
                depth,
            });
        }
        let nested = match local(entry) {
            "navPoint" => Some(entry),
            _ => child(&["ol"]),
        };
        if let Some(nested) = nested {
            walk(nested, depth + 1, path, positions, found);
        }
    }
}

#[cfg(test)]
mod tests;
