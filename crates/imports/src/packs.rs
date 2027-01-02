//! Review a completed season or album folder. One collection per preview,
//! one transaction per file, never a background write or an overwrite.
use super::*;
use hamster_titles::{Identity, Issue, Series};
use std::collections::HashSet;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/imports/collections", get(collections))
        .route("/imports/pack/preview", post(preview))
        .route("/imports/pack/confirm", post(confirm))
}
fn invalid(reason: &str) -> Error {
    fail(StatusCode::UNPROCESSABLE_ENTITY, reason)
}
#[derive(Deserialize)]
struct Lookup {
    kind: Kind,
    #[serde(default)]
    q: String,
    id: Option<Uuid>,
}
async fn collections(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(filter): Query<Lookup>,
) -> Reply {
    let media = access(&user)?;
    let (label, art, join) = match filter.kind {
        Kind::Episode => (
            "concat_ws(' · ',i.title,i.year)",
            "i.poster_url",
            "tv_shows i JOIN root_folders r ON i.root_folder_id=r.id",
        ),
        Kind::Track => (
            "concat_ws(' · ',a.name,i.title)",
            "i.image_url",
            "albums i JOIN artists a ON i.artist_id=a.id JOIN root_folders r ON a.root_folder_id=r.id",
        ),
        // One audiobook, or one comic, manga or magazine series.
        Kind::Audiobook => (
            "concat_ws(' · ',a.name,i.title)",
            "i.cover_url",
            "books i JOIN authors a ON i.author_id=a.id AND i.kind='audiobook' JOIN root_folders r ON a.root_folder_id=r.id",
        ),
        Kind::Book => (
            "i.name",
            "i.image_url",
            "authors i JOIN root_folders r ON i.root_folder_id=r.id AND i.kind<>'author'",
        ),
        Kind::Movie => return Err(stale()),
    };
    let sql=format!("SELECT jsonb_build_object('id',i.id,'label',{label},'art',{art}) FROM {join} WHERE
      (r.media_type=$1 OR r.media_type IS NULL) AND (r.path=$2 OR starts_with(r.path,$2||'/'))
      AND ($3::uuid IS NULL OR i.id=$3) AND strpos(lower({label}),lower($4))>0 ORDER BY {label},i.id LIMIT 50");
    let rows = sqlx::query_scalar::<_, Value>(&sql)
        .bind(filter.kind.spec().media)
        .bind(media.to_str())
        .bind(filter.id)
        .bind(filter.q.trim())
        .fetch_all(&pool)
        .await
        .map_err(db)?;
    Ok(Json(Value::Array(rows)))
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    Copy,
    Hardlink,
    Move,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    kind: Kind,
    collection: Uuid,
    folder: String,
    method: Method,
}
struct Batch {
    user: Uuid,
    when: Instant,
    input: Input,
    choices: HashMap<usize, Choice>,
    complete: bool,
    download: Option<Uuid>,
    downloads: PathBuf,
    media: PathBuf,
}
struct Choice {
    plan: Plan,
    name: String,
}
static PREVIEWS: LazyLock<Mutex<HashMap<Uuid, Batch>>> = LazyLock::new(Mutex::default);
const TTL: Duration = Duration::from_secs(300);
type Row = (
    Uuid,
    String,
    String,
    String,
    i32,
    i32,
    String,
    bool,
    Option<Season>,
);

async fn catalog(pool: &PgPool, input: &Input) -> Result<Vec<Row>, Error> {
    let s = input.kind.spec();
    let (group, number, title, parent) = match input.kind {
        Kind::Episode => (
            "i.tv_show_id",
            "i.season_number,i.episode_number",
            "coalesce(i.title,'')",
            "p.title",
        ),
        Kind::Track => (
            "i.album_id",
            "i.disc_number,i.track_number",
            "i.title",
            "a.title",
        ),
        Kind::Audiobook => ("i.id", "0,0", "i.title", "p.name"),
        Kind::Book => (
            "p.id",
            "CASE p.kind WHEN 'comic' THEN 1 WHEN 'manga' THEN 2 WHEN 'magazine' THEN 3 ELSE 0 END,0",
            "coalesce(i.issue,'')",
            "p.name",
        ),
        Kind::Movie => {
            return Err(invalid(
                "Choose an album, a TV show, a series or an audiobook.",
            ));
        }
    };
    // Parts of an audiobook can be added until every file is registered.
    let part = if input.kind == Kind::Audiobook {
        " AND part_number IS NULL"
    } else {
        ""
    };
    let owned = if part.is_empty() {
        "coalesce(i.has_file,false) OR"
    } else {
        ""
    };
    let sql=format!("SELECT i.id,{},r.path,{title},{number},{parent}, {owned} EXISTS(SELECT FROM {f}_files WHERE {f}_id=i.id{part}),{}
        FROM {} WHERE {} AND {group}=$1 AND (r.media_type=$2 OR r.media_type IS NULL) ORDER BY 5,6,i.id LIMIT 10001",s.label,input.kind.season_sql(),s.join,s.filter,f=s.file);
    let rows = sqlx::query_as::<_, Row>(&sql)
        .bind(input.collection)
        .bind(s.media)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    if rows.is_empty() {
        return Err(invalid(
            "No entries found. Check metadata and the library folder.",
        ));
    }
    if rows.len() > 10000 {
        return Err(invalid("Collection too large. Import files individually."));
    }
    Ok(rows)
}

fn valid_folder(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 2048
        && !s.split('/').any(|w| {
            w.is_empty()
                || w.starts_with('.')
                || w.chars().any(|c| c.is_control() || c == '\\')
                || w.starts_with("_UNPACK_")
                || matches!(
                    w.to_ascii_lowercase().as_str(),
                    "incomplete" | "partial" | "tmp" | "temp"
                )
        })
}

// Refuse active downloads anywhere under this path. Moving a tracked
// download is limited to usenet clients so a torrent can keep seeding.
async fn source_state(pool: &PgPool, folder: &Path, input: &Input) -> Result<Option<Uuid>, Error> {
    let paths=sqlx::query_as::<_,(Uuid,String,String,Option<Uuid>,Option<String>,bool)>(
        "SELECT d.id,d.output_path,d.status,CASE WHEN $2='tv' AND d.episode_id IS NULL THEN d.tv_show_id WHEN $2='music' THEN d.album_id WHEN $2='books' AND $3 THEN d.book_id END,c.type,
         coalesce(d.progress=100 AND d.remaining_bytes=0 AND d.error_message IS NULL AND d.completed_at < now()-interval '1 minute',false)
         FROM downloads d LEFT JOIN download_clients c ON c.id=d.download_client_id
         WHERE d.output_path IS NOT NULL AND (rtrim(d.output_path,'/')=$1 OR starts_with(d.output_path,$1||'/')
         OR starts_with($1,rtrim(d.output_path,'/')||'/')) LIMIT 201")
        .bind(folder.to_str()).bind(input.kind.spec().media).bind(input.kind==Kind::Audiobook).fetch_all(pool).await.map_err(db)?;
    if paths.len() > 200 {
        return Err(invalid(
            "Too many overlapping downloads. Choose a smaller folder.",
        ));
    }
    let mut download = None;
    for (id, path, status, collection, client, ready) in paths {
        if matches!(status.as_str(), "queued" | "downloading" | "paused")
            || status == "importing" && !ready
        {
            return Err(invalid(
                "A download is still active or has not settled. Check Activity and retry in a minute.",
            ));
        }
        if input.method == Method::Move
            && (!ready || !matches!(client.as_deref(), Some("sabnzbd" | "nzbget")))
        {
            return Err(invalid(
                "Leave tracked sources in place for this client. Use Copy or Hardlink.",
            ));
        }
        if status == "importing" && Path::new(&path) == folder {
            if collection.is_some_and(|id| id != input.collection) || download.is_some() {
                return Err(invalid(
                    "This folder belongs to a different or overlapping request. Check Activity.",
                ));
            }
            if collection.is_some() {
                download = Some(id)
            }
        }
    }
    Ok(download)
}

fn normalized(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}
type Identities = HashMap<Uuid, Identity>;
fn series(row: &Row) -> Option<Series> {
    [Series::Comic, Series::Manga, Series::Magazine]
        .get(usize::try_from(row.4).ok()?.checked_sub(1)?)
        .copied()
}
fn target(
    path: &str,
    kind: Kind,
    rows: &[Row],
    identities: &Identities,
) -> Result<(usize, bool), &'static str> {
    let stem = normalized(
        Path::new(path)
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or_default(),
    );
    if stem.split_whitespace().any(|s| {
        matches!(
            s,
            "trailer" | "sample" | "incomplete" | "partial" | "preview"
        )
    }) {
        return Err("Sample or incomplete file");
    }
    let context = format!(" {} ", normalized(path));
    let mut candidates = Vec::new();
    let file = Path::new(path)
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    if kind == Kind::Audiobook {
        return if rows.first().is_some_and(|r| r.7) {
            Err("Already in library")
        } else {
            Ok((
                0,
                context.contains(&format!(" {} ", normalized(&rows[0].3))),
            ))
        };
    }
    for (i, r) in rows.iter().enumerate() {
        if identities.get(&r.0).is_some_and(|item| item.matches(file)) {
            candidates.push((i, true))
        }
    }
    if !candidates.is_empty() || kind == Kind::Book {
        // Use the special numbering only.
    } else if kind == Kind::Episode {
        let codes = stem
            .split_whitespace()
            .filter_map(|s| {
                let (season, episode) = s.strip_prefix('s')?.split_once('e')?;
                Some((season.parse::<i32>().ok()?, episode.parse::<i32>().ok()?))
            })
            .collect::<Vec<_>>();
        let [code] = codes.as_slice() else {
            return Err("Expected one episode code like S01E02");
        };
        if stem.split_whitespace().any(|s| {
            s.strip_prefix('e')
                .is_some_and(|n| n.parse::<i32>().is_ok())
        }) {
            return Err("Possible multi-episode file");
        }
        for (i, r) in rows.iter().enumerate() {
            if (r.4, r.5) == *code {
                candidates.push((i, context.contains(&format!(" {} ", normalized(&r.6)))))
            }
        }
    } else {
        let number = stem
            .split_whitespace()
            .next()
            .and_then(|w| w.parse::<i32>().ok());
        for (i, r) in rows.iter().enumerate() {
            let title = normalized(&r.3);
            if title.is_empty() || !(stem == title || stem.ends_with(&format!(" {title}"))) {
                continue;
            }
            let numbered = stem
                .split_once(' ')
                .is_some_and(|(_, text)| text == title && number == Some(r.5));
            let exact =
                (numbered || stem == title) && context.contains(&format!(" {} ", normalized(&r.6)));
            candidates.push((i, exact))
        }
    }
    match candidates.as_slice() {
        [] => Err("No match in this collection"),
        [(i, _)] if rows[*i].7 => Err("Already in library"),
        [candidate] => Ok(*candidate),
        _ => Err("Ambiguous match"),
    }
}

fn filename(row: &Row, kind: Kind, path: &Path, part: Option<i32>) -> String {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let name = if kind == Kind::Episode {
        format!("{} - S{:02}E{:02}", row.6, row.4, row.5)
    } else if let Some(issue) = series(row).and_then(|kind| Issue::parse(kind, &row.3)) {
        issue.title(&row.6)
    } else if kind == Kind::Audiobook {
        let part = part.map(|n| format!(" - Part {n:03}")).unwrap_or_default();
        format!("{} - {}{part}", row.6, row.3)
    } else {
        row.1.clone()
    };
    let safe = name.replace(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c), "_");
    let base = safe.trim().trim_matches('.');
    format!("{base}.{extension}")
}
/// Audiobooks come as one file per chapter.
fn limit(kind: Kind) -> usize {
    if kind == Kind::Audiobook { 500 } else { 100 }
}
/// Compare digits by value, so "Chapter 2" precedes "Chapter 10".
fn natural(path: &str) -> Vec<(u64, String)> {
    let mut key = vec![(0u64, String::new())];
    let mut digits = false;
    for c in path.to_lowercase().chars() {
        if let Some(n) = c.to_digit(10) {
            if !digits {
                key.push((0, String::new()))
            }
            let last = key.last_mut().expect("starts with one entry");
            last.0 = last.0.saturating_mul(10).saturating_add(n.into());
        } else {
            key.last_mut().expect("starts with one entry").1.push(c);
        }
        digits = c.is_ascii_digit();
    }
    key
}
fn inspect(
    batch: &mut Batch,
    rows: Vec<Row>,
    identities: Identities,
    mut walk: scan::Walk,
) -> Result<Vec<Value>, Error> {
    let max = limit(batch.input.kind);
    let parts = batch.input.kind == Kind::Audiobook && walk.paths.len() > 1;
    if parts {
        walk.paths.sort_by_cached_key(|path| natural(path));
    }
    let mut items = Vec::new();
    let mut groups = HashMap::<Uuid, usize>::new();
    let mut paths = HashMap::<String, usize>::new();
    batch.complete = !walk.truncated && walk.skipped == 0 && walk.paths.len() <= max;
    for (index, relative) in walk.paths.into_iter().take(max).enumerate() {
        let path = format!("{}/{}", batch.input.folder, relative);
        let source = batch.downloads.join(&path);
        let mut item = json!({"source":relative});
        let prepare = || -> Result<Choice, &'static str> {
            if !valid_folder(&path)
                || files::local(&source) != files::local(&batch.downloads).join(&path)
            {
                return Err("Unsafe or remapped path");
            }
            let (i, strong) = target(&path, batch.input.kind, &rows, &identities)?;
            let row = &rows[i];
            let part = parts.then_some(index as i32 + 1);
            let name = filename(row, batch.input.kind, &source, part);
            let dir = Path::new(&row.2);
            item["target"] = json!(row.1);
            item["strong"] = json!(strong);
            if name.len() > 255 || name.starts_with('.') {
                return Err("Invalid destination name");
            }
            let pair = files::open(
                &batch.downloads,
                &batch.media,
                &source,
                dir,
                Some(&name),
                row.8.as_ref(),
            )
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    "Destination exists"
                } else {
                    "Check file and folder permissions"
                }
            })?;
            item["destination"] = json!(dir.join(&pair.name));
            if !pair.settled() {
                return Err("File is too new or already hardlinked");
            }
            if batch.input.method != Method::Copy && !pair.can_link() {
                return Err("Different filesystems. Use Copy.");
            }
            item["bytes"] = json!(pair.stamp.bytes);
            item["id"] = json!(row.0);
            *groups.entry(row.0).or_default() += 1;
            *paths.entry(name.to_lowercase()).or_default() += 1;
            Ok(Choice {
                name,
                plan: Plan {
                    kind: batch.input.kind,
                    target: (row.0, row.1.clone(), row.2.clone(), row.8.clone()),
                    source,
                    link_in_place: false,
                    part,
                    stamp: pair.stamp,
                    user: batch.user,
                    created: batch.when,
                },
            })
        };
        match prepare() {
            Ok(choice) => {
                batch.choices.insert(index, choice);
            }
            Err(problem) => {
                item["problem"] = json!(problem);
                batch.complete = false;
            }
        }
        items.push(item)
    }
    for (index, choice) in &batch.choices {
        if (!parts && groups[&choice.plan.target.0] > 1) || paths[&choice.name.to_lowercase()] > 1 {
            items[*index]["duplicate"] = json!(true);
            batch.complete = false;
        }
    }
    Ok(items)
}

async fn preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Input>,
) -> Reply {
    let media = access(&user)?;
    let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
    let (mut batch, response) = prepare(&pool, user.id, media, downloads, input).await?;
    if batch.choices.is_empty() {
        return Ok(Json(response));
    }
    let token = Uuid::new_v4();
    batch.when = Instant::now();
    let mut pending = PREVIEWS.lock().unwrap();
    pending.retain(|_, b| b.when.elapsed() < TTL);
    if pending.len() >= 32 {
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending previews. Try again in five minutes.",
        ));
    }
    pending.insert(token, batch);
    let mut response = response;
    response["token"] = json!(token);
    Ok(Json(response))
}

async fn prepare(
    pool: &PgPool,
    user: Uuid,
    media: PathBuf,
    downloads: PathBuf,
    input: Input,
) -> Result<(Batch, Value), Error> {
    static SCAN: Semaphore = Semaphore::const_new(2);
    if !valid_folder(&input.folder) {
        return Err(invalid("Choose a folder relative to the download root."));
    }
    let folder = downloads.join(&input.folder);
    if files::local(&folder) != files::local(&downloads).join(&input.folder) {
        return Err(invalid("Use one mount for the download folder."));
    }
    let download = source_state(pool, &folder, &input).await?;
    let rows = catalog(pool, &input).await?;
    let ids = rows.iter().map(|r| r.0).collect::<Vec<_>>();
    let mut conn = pool.acquire().await.map_err(db)?;
    let identities = hamster_titles::identities(&mut conn, input.kind.spec().media, &ids)
        .await
        .map_err(db)?;
    let roots = rows.iter().map(|r| &r.2).collect::<HashSet<_>>();
    for root in roots {
        online(&mut conn, root).await?;
    }
    drop(conn);
    let slot = SCAN
        .try_acquire()
        .map_err(|_| fail(StatusCode::TOO_MANY_REQUESTS, "A scan is running."))?;
    let mut batch = Batch {
        user,
        when: Instant::now(),
        complete: false,
        choices: HashMap::new(),
        input,
        media,
        downloads,
        download,
    };
    let task = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let walk =
            scan::walk_formats(&folder, batch.input.kind.spec().extensions).map_err(file_error)?;
        let mut response = json!({"partial":walk.truncated||walk.skipped>0||walk.paths.len()>limit(batch.input.kind),"files":[]});
        response["files"] = Value::Array(inspect(&mut batch, rows, identities, walk)?);
        Ok::<_, Error>((batch, response))
    });
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .map_err(|_| fail(StatusCode::GATEWAY_TIMEOUT, "Storage did not respond."))?
        .map_err(internal)?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirm {
    token: Uuid,
    selected: Vec<usize>,
    #[serde(default)]
    move_sources: bool,
}

async fn confirm(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Confirm>,
) -> Reply {
    let media = access(&user)?;
    let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
    let permit = COPY
        .try_acquire()
        .map_err(|_| fail(StatusCode::TOO_MANY_REQUESTS, "Another import is running."))?;
    let batch = PREVIEWS
        .lock()
        .unwrap()
        .remove(&input.token)
        .filter(|b| {
            b.user == user.id
                && b.when.elapsed() < TTL
                && b.media == media
                && b.downloads == downloads
        })
        .ok_or_else(stale)?;
    tokio::spawn(async move {
        let _permit = permit;
        let _running = announce(&pool).await;
        commit(&pool, batch, input).await
    })
    .await
    .map_err(internal)?
}

fn checked(batch: &Batch, input: &Confirm) -> Result<(), Error> {
    if input.move_sources != (batch.input.method == Method::Move)
        || input.selected.is_empty()
        || input.selected.len() > limit(batch.input.kind)
    {
        return Err(stale());
    }
    let mut ids = HashSet::new();
    let mut paths = HashSet::new();
    for index in &input.selected {
        let entry = batch.choices.get(index).ok_or_else(stale)?;
        if (entry.plan.part.is_none() && !ids.insert(entry.plan.target.0))
            || !paths.insert(entry.name.to_lowercase())
        {
            return Err(invalid("Choose one file per destination."));
        }
    }
    Ok(())
}

async fn commit(pool: &PgPool, mut batch: Batch, input: Confirm) -> Reply {
    checked(&batch, &input)?;
    let total = input.selected.len();
    let complete = batch.complete && total == batch.choices.len();
    let folder = batch.downloads.join(&batch.input.folder);
    if source_state(pool, &folder, &batch.input).await? != batch.download {
        return Err(stale());
    }
    let mut expected = HashSet::new();
    let mut count = 0;
    for index in input.selected {
        let choice = batch.choices.remove(&index).ok_or_else(stale)?;
        let plan = choice.plan;
        let dest = PathBuf::from(&plan.target.2);
        let source = plan.source.clone();
        if batch.input.method != Method::Move {
            expected.insert(source.clone());
        }
        let method = batch.input.method;
        let stamp = plan.stamp.clone();
        let base = batch.media.clone();
        let downloads = batch.downloads.clone();
        // Check again for each file. The share can vanish during a long batch.
        if let Err((_, Json(problem))) =
            online(&mut *pool.acquire().await.map_err(db)?, &plan.target.2).await
        {
            return Ok(Json(
                json!({"count":count,"stopped":index,"reason":problem["error"]}),
            ));
        }
        let staged = tokio::task::spawn_blocking(move || {
            let pair = files::open(
                &downloads,
                &base,
                &plan.source,
                &dest,
                Some(&choice.name),
                plan.target.3.as_ref(),
            )
            .map_err(file_error)?;
            if pair.stamp != plan.stamp || !pair.settled() {
                return Err(stale());
            }
            let staged = if method == Method::Copy {
                pair.stage()
            } else {
                pair.stage_link(&plan.source)
            }
            .map_err(file_error)?;
            Ok::<_, Error>((staged, plan))
        })
        .await
        .map_err(internal)?;
        let (staged, plan) = match staged {
            Ok(pair) => pair,
            Err((_, Json(problem))) => {
                return Ok(Json(
                    json!({"count":count,"stopped":index,"reason":problem["error"]}),
                ));
            }
        };
        let root = PathBuf::from(&plan.target.2);
        let library = root.join(&staged.name);
        if let Err((_, Json(problem))) =
            record(pool.clone(), Some(staged), plan, batch.media.clone()).await
        {
            return Ok(Json(
                json!({"count":count,"stopped":index,"reason":problem["error"]}),
            ));
        }
        count += 1;
        if method == Method::Move
            && !(source_state(pool, &folder, &batch.input)
                .await
                .is_ok_and(|id| id == batch.download)
                && tokio::task::spawn_blocking(move || {
                    files::finish_move(&source, &root, &library, &stamp)
                })
                .await
                .map_err(internal)?
                .is_ok())
        {
            return Ok(Json(
                json!({"count":count,"stopped":index,"reason":"Imported, but could not finish retiring the source. Check the original folder and server logs."}),
            ));
        }
    }
    let mut closed = false;
    if complete
        && let Some(id) = batch.download
        && folder_unchanged(folder.clone(), batch.input.kind, expected).await
    {
        let updated=sqlx::query("UPDATE downloads SET status='completed',updated_at=now() WHERE id=$1 AND status='importing' AND rtrim(output_path,'/')=$2 AND episode_id IS NULL AND progress=100 AND remaining_bytes=0 AND error_message IS NULL AND completed_at < now()-interval '1 minute' AND (CASE WHEN $3='tv' THEN tv_show_id WHEN $3='books' THEN book_id ELSE album_id END)=$4")
            .bind(id).bind(folder.to_str()).bind(batch.input.kind.spec().media).bind(batch.input.collection)
            .execute(pool).await.map_err(db)?;
        closed = updated.rows_affected() == 1;
    }
    Ok(Json(
        json!({"count":count,"pending":batch.download.is_some()&&!closed}),
    ))
}

// Do not mark the queue item complete when files arrived or vanished during review.
async fn folder_unchanged(folder: PathBuf, kind: Kind, expected: HashSet<PathBuf>) -> bool {
    tokio::task::spawn_blocking(move || {
        scan::walk_formats(&folder, kind.spec().extensions).is_ok_and(|walk| {
            walk.skipped == 0
                && !walk.truncated
                && walk.paths.len() == expected.len()
                && walk
                    .paths
                    .iter()
                    .all(|path| expected.contains(&folder.join(path)))
        })
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::MetadataExt, time::SystemTime};

    #[test]
    fn ambiguous_and_unsafe_names_are_not_auto_selected() {
        let episode = (
            Uuid::new_v4(),
            "A".into(),
            "root".into(),
            "Pilot".into(),
            1,
            1,
            "Ordinary Days".into(),
            false,
            None,
        );
        let rows = [episode];
        assert_eq!(
            target(
                "Ordinary.Days.S01E01.mkv",
                Kind::Episode,
                &rows,
                &HashMap::new()
            ),
            Ok((0, true))
        );
        assert_eq!(
            target("Unknown.S01E01.mp4", Kind::Episode, &rows, &HashMap::new()),
            Ok((0, false))
        );
        for s in [
            "sample.S01E01.mkv",
            "S01E01E02.mkv",
            "S01E01-E02.mp4",
            "S01E01.S01E02.mp4",
        ] {
            assert!(target(s, Kind::Episode, &rows, &HashMap::new()).is_err());
        }
        for s in [
            "",
            "pack/../dir",
            "/incoming",
            "normal//nested",
            "..",
            "pack/.hidden",
            "temp/x",
        ] {
            assert!(!valid_folder(s));
        }
    }

    #[tokio::test]
    #[ignore = "requires isolated hamster_smoke database"]
    async fn preview_conflicts_and_publish_reviewed_files() {
        let _turn = crate::automatic::TURN.lock().await;
        let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT current_database()")
                .fetch_one(&pool)
                .await
                .unwrap(),
            "hamster_smoke"
        );
        let id = Uuid::new_v4();
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(id.to_string());
        let src = base.join("incoming");
        let dst = base.join("media");
        let folder = src.join("Album");
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir(&dst).unwrap();
        sqlx::query(
            "INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Test',$2,now())",
        )
        .bind(id)
        .bind(dst.to_str())
        .execute(&pool)
        .await
        .unwrap();
        for sql in [
            "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES ($1,'Artist',$1,now())",
            "INSERT INTO albums(id,artist_id,title,created_at) VALUES ($1,$1,'Album',now())",
            "INSERT INTO tracks(album_id,title,track_number,created_at) VALUES ($1,'Morning',1,now()), ($1,'Evening',2,now()), ($1,'Midnight',3,now())",
        ] {
            sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
        }
        for title in [
            "01 Morning.flac",
            "02 Evening.flac",
            "03 Midnight.flac",
            "03 Midnight.mp3",
        ] {
            let path = folder.join(title);
            fs::write(&path, "music").unwrap();
            fs::File::open(path)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(120))
                .unwrap();
        }
        let preview = |method| {
            prepare(
                &pool,
                id,
                dst.clone(),
                src.clone(),
                Input {
                    kind: Kind::Track,
                    folder: "Album".into(),
                    collection: id,
                    method,
                },
            )
        };
        let confirm = |selected, move_sources| Confirm {
            token: Uuid::new_v4(),
            selected,
            move_sources,
        };
        let (batch, _) = preview(Method::Copy).await.unwrap();
        assert!(checked(&batch, &confirm(vec![2, 3], false)).is_err());
        assert!(checked(&batch, &confirm(vec![1, 1], false)).is_err());
        for (i, method) in [Method::Copy, Method::Hardlink, Method::Move]
            .into_iter()
            .enumerate()
        {
            let (batch, response) = preview(method).await.unwrap();
            let entry = &response["files"][i];
            assert_eq!(entry["strong"], true);
            if i == 2 {
                assert_eq!(entry["duplicate"], true);
                assert!(checked(&batch, &confirm(vec![2], false)).is_err())
            }
            let source = folder.join(entry["source"].as_str().unwrap());
            let dest = PathBuf::from(entry["destination"].as_str().unwrap());
            let initial = source.metadata().unwrap().ino();
            let result = commit(&pool, batch, confirm(vec![i], method == Method::Move))
                .await
                .unwrap();
            assert_eq!(result.0["count"], 1, "{:?}", result.0);
            assert_eq!(fs::read(&dest).unwrap(), b"music");
            assert_eq!(source.exists(), method != Method::Move);
            assert_eq!(
                dest.metadata().unwrap().ino() == initial,
                method != Method::Copy
            );
        }
        let show = src.join("Ordinary Days");
        fs::create_dir(&show).unwrap();
        for sql in [
            "INSERT INTO download_clients(id,name,type,created_at) VALUES ($1,'Test','sabnzbd',now())",
            "INSERT INTO tv_shows(id,title,root_folder_id,created_at) VALUES ($1,'Ordinary Days',$1,now())",
            "INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES ($1,$1,1,now())",
            "INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,created_at) VALUES ($1,$1,1,1,now()), ($1,$1,1,2,now())",
        ] {
            sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
        }
        sqlx::query("INSERT INTO downloads(id,title,tv_show_id,download_client_id,output_path,status,progress,remaining_bytes,completed_at,created_at) VALUES ($1,'Ordinary Days',$1,$1,$2,'importing',100,0,now()-interval '5 minutes',now())")
            .bind(id).bind(show.to_str()).execute(&pool).await.unwrap();
        for title in ["S01E01.mkv", "S01E02.mkv"] {
            let path = show.join(title);
            fs::write(&path, "video").unwrap();
            fs::File::open(path)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(120))
                .unwrap();
        }
        let preview_show = |method| {
            prepare(
                &pool,
                id,
                dst.clone(),
                src.clone(),
                Input {
                    kind: Kind::Episode,
                    folder: "Ordinary Days".into(),
                    collection: id,
                    method,
                },
            )
        };
        let (batch, response) = preview_show(Method::Copy).await.unwrap();
        assert_eq!(batch.download, Some(id));
        assert_eq!(batch.choices.len(), 2);
        // A new destination after the preview blocks publication without clobbering.
        let season = dst.join("Ordinary Days/Season 01");
        assert!(!season.exists());
        fs::create_dir_all(&season).unwrap();
        let first = season.join("Ordinary Days - S01E01.mkv");
        assert_eq!(response["files"][0]["destination"], json!(&first));
        fs::write(&first, "unrelated").unwrap();
        let result = commit(&pool, batch, confirm(vec![0, 1], false))
            .await
            .unwrap();
        assert_eq!(result.0["count"], 0);
        assert_eq!(fs::read(&first).unwrap(), b"unrelated");
        fs::remove_file(first).unwrap();
        let (batch, _) = preview_show(Method::Move).await.unwrap();
        let result = commit(&pool, batch, confirm(vec![0, 1], true))
            .await
            .unwrap();
        assert_eq!(result.0["count"], 2);
        assert_eq!(result.0["pending"], false);
        assert_eq!(
            fs::read(season.join("Ordinary Days - S01E02.mkv")).unwrap(),
            b"video"
        );
        assert!(!show.join("S01E02.mkv").exists());
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT status FROM downloads WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap(),
            "completed"
        );
        for table in [
            "downloads",
            "download_clients",
            "tv_shows",
            "artists",
            "root_folders",
        ] {
            sqlx::query(&format!("DELETE FROM {table} WHERE id=$1"))
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        fs::remove_dir_all(base).unwrap()
    }
}
