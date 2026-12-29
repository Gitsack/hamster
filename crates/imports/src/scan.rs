use super::*;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};
use std::{
    collections::{BTreeSet, HashSet},
    fs::File,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

fn scope(user: &User) -> Result<PathBuf, Error> {
    if !user.is_admin {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    root("HAMSTER_MEDIA_ROOT")
}

pub(super) async fn roots(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    let base = scope(&user)?;
    let rows = sqlx::query_as::<_, (Uuid, String, String, Option<String>)>(
        "SELECT id,name,path,media_type FROM root_folders ORDER BY name,id",
    )
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .filter(|(_, _, p, _)| Path::new(p).starts_with(&base))
            .map(|(id, name, _, media)| json!({"id":id,"name":name,"media":media}))
            .collect(),
    )))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Scan {
    pub(super) kind: Kind,
    pub(super) root_id: Uuid,
    /// Continue behind this path, the `next` of the previous report.
    pub(super) after: Option<String>,
}

/// Ends the walk early when the browser gives up on the request, so its place is free
/// for the next scan.
struct CancelOnDrop(Arc<AtomicBool>);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed)
    }
}

pub(super) async fn candidates(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(scan): Query<Scan>,
) -> Reply {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let base = scope(&user)?;
    let permit = SLOT.try_acquire().map_err(|_| {
        fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Another library scan is running.",
        )
    })?;
    let path = sqlx::query_scalar::<_, String>(
        "SELECT path FROM root_folders WHERE id=$1 AND (media_type=$2 OR media_type IS NULL)",
    )
    .bind(scan.root_id)
    .bind(scan.kind.spec().media)
    .fetch_optional(&pool)
    .await
    .map_err(db)?
    .filter(|p| Path::new(p).starts_with(&base))
    .ok_or_else(|| {
        fail(
            StatusCode::NOT_FOUND,
            "Choose a registered folder for this media type.",
        )
    })?;
    // Keep the permit in the worker if a NAS call stalls after the request times out.
    let after = scan.after.clone();
    let cancel = CancelOnDrop(Arc::default());
    let cancelled = cancel.0.clone();
    let task = tokio::task::spawn_blocking(move || {
        let extensions = scan.kind.spec().extensions;
        let walk = walk_from(Path::new(&path), extensions, after.as_deref(), cancelled);
        (walk, permit)
    });
    let (result, _permit) = tokio::time::timeout(Duration::from_secs(8), task)
        .await
        .map_err(|_| {
            fail(
                StatusCode::GATEWAY_TIMEOUT,
                "Library folder did not respond.",
            )
        })?
        .map_err(internal)?;
    let walk = result.map_err(file_error)?;
    if walk.stopped && walk.last.is_none() {
        // Without a new position, continuing would repeat this step forever.
        return Err(fail(
            StatusCode::GATEWAY_TIMEOUT,
            "The next folder took too long to read. Try again.",
        ));
    }
    suggestions(&pool, scan, walk).await
}

const MAX_VISITED: usize = 4096;
const MAX_FILES: usize = 2000;
const MAX_DEPTH: usize = 12;
const PAGE: usize = 100;

pub(super) struct Walk {
    pub(super) paths: Vec<String>,
    visited: usize,
    // Unreadable entries and folders below the depth limit, each stored as the number
    // of paths found before it. A page that ends early leaves the rest to the next one.
    skips: Vec<usize>,
    deep: Vec<usize>,
    /// More entries follow `last`, the newest entry visited.
    stopped: bool,
    last: Option<String>,
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
}
#[cfg(test)]
fn walk(root: &Path, kind: Kind, after: Option<&str>) -> io::Result<Walk> {
    walk_from(root, kind.spec().extensions, after, Arc::default())
}

pub(super) fn walk_formats(root: &Path, extensions: &str) -> io::Result<Walk> {
    let mut walk = walk_from(root, extensions, None, Arc::default())?;
    walk.paths.sort();
    Ok(walk)
}

/// Visit entries in name order, folder by folder, so that `after` marks one position.
/// It is only compared with names read from disk and never opened.
fn walk_from(
    root: &Path,
    extensions: &str,
    after: Option<&str>,
    cancelled: Arc<AtomicBool>,
) -> io::Result<Walk> {
    let mut walk = Walk {
        paths: vec![],
        visited: 0,
        skips: vec![],
        deep: vec![],
        stopped: false,
        last: None,
        deadline: Instant::now() + Duration::from_secs(6),
        cancelled,
    };
    let after: Vec<_> = after
        .map(|path| path.split('/').collect())
        .unwrap_or_default();
    walk.visit(files::directory(root)?, "", 0, &after, extensions)?;
    Ok(walk)
}

impl Walk {
    pub(super) fn skipped(&self) -> usize {
        self.skips.len()
    }
    pub(super) fn truncated(&self) -> bool {
        self.stopped || !self.deep.is_empty()
    }
    fn expired(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }
    fn skip(&mut self) {
        self.skips.push(self.paths.len())
    }

    /// The next names in order, starting with the one `after` points at. Holds no more
    /// than this walk can still visit, however large the folder is.
    fn names(&mut self, dir: &File, after: &[&str]) -> io::Result<BTreeSet<String>> {
        // One extra for the entry being resumed and one to notice that more follow.
        let room = MAX_VISITED.saturating_sub(self.visited) + 2;
        let mut names = BTreeSet::new();
        for entry in Dir::read_from(dir)? {
            if self.expired() {
                self.stopped = true;
                return Ok(BTreeSet::new());
            }
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                // A resumed folder has already counted these.
                if after.is_empty() {
                    self.skip()
                }
                continue;
            };
            if name.starts_with('.')
                || name.chars().any(|c| c.is_control() || c == '\\')
                || after.first().is_some_and(|first| name < *first)
                || (names.len() == room
                    && names
                        .last()
                        .is_some_and(|last: &String| last.as_str() < name))
            {
                continue;
            }
            names.insert(name.to_owned());
            if names.len() > room {
                names.pop_last();
            }
        }
        Ok(names)
    }

    fn visit(
        &mut self,
        dir: File,
        prefix: &str,
        depth: usize,
        after: &[&str],
        extensions: &str,
    ) -> io::Result<()> {
        for name in self.names(&dir, after)? {
            let name = name.as_str();
            let rel = format!("{prefix}{name}");
            // An earlier page visited this entry. Only the rest of a folder is still open.
            let resumed = after.first() == Some(&name);
            let inner = if resumed { &after[1..] } else { &[] };
            if !resumed {
                if self.visited >= MAX_VISITED || self.paths.len() >= MAX_FILES || self.expired() {
                    self.stopped = true;
                    return Ok(());
                }
                self.visited += 1;
                self.last = Some(rel.clone());
            }
            let Ok(info) = statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
                if !resumed {
                    self.skip()
                }
                continue;
            };
            match FileType::from_raw_mode(info.st_mode) {
                FileType::Directory => {
                    if depth >= MAX_DEPTH {
                        if !resumed {
                            self.deep.push(self.paths.len())
                        }
                        continue;
                    }
                    let opened =
                        openat(&dir, name, files::FLAGS | OFlags::DIRECTORY, Mode::empty());
                    let read = opened.map_err(io::Error::from).and_then(|next| {
                        self.visit(
                            next.into(),
                            &format!("{rel}/"),
                            depth + 1,
                            inner,
                            extensions,
                        )
                    });
                    if read.is_err() && (!resumed || !inner.is_empty()) {
                        self.skip()
                    }
                    if self.stopped {
                        return Ok(());
                    }
                }
                FileType::RegularFile if info.st_size > 0 && !resumed => {
                    if let Some((_, ext)) = name.rsplit_once('.')
                        && extensions
                            .split_whitespace()
                            .any(|e| e.eq_ignore_ascii_case(ext))
                    {
                        self.paths.push(rel)
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }

    /// Keep the first `count` paths and leave everything behind them to the next page.
    fn cut(&mut self, count: usize) {
        self.paths.truncate(count);
        self.skips.retain(|position| *position < count);
        self.deep.retain(|position| *position < count);
        self.last = self.paths.last().cloned();
        self.stopped = true;
    }
}

fn words(text: &str) -> String {
    let mut s = String::from(" ");
    for w in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        s.push_str(&w.to_lowercase());
        s.push(' ');
    }
    s
}
struct Match {
    id: Uuid,
    label: String,
    title: String,
    hint: String,
}
impl Match {
    fn score(&self, path: &str) -> usize {
        if self.title.len() <= 2 || !path.contains(&self.title) {
            return 0;
        }
        if !self.hint.trim().is_empty() && path.contains(&self.hint) {
            self.title.len() + 1000
        } else {
            self.title.len()
        }
    }
}
pub(super) async fn suggestions(pool: &PgPool, scan: Scan, mut walk: Walk) -> Reply {
    let mut known = HashSet::new();
    for kind in [Kind::Movie, Kind::Book, Kind::Episode, Kind::Track] {
        let spec = kind.spec();
        let sql = format!(
            "SELECT DISTINCT x.relative_path FROM {} JOIN {f}_files x ON x.{f}_id=i.id WHERE r.id=$1 AND x.relative_path=ANY($2::text[])",
            spec.join,
            f = spec.file
        );
        known.extend(
            sqlx::query_scalar::<_, String>(&sql)
                .bind(scan.root_id)
                .bind(&walk.paths)
                .fetch_all(pool)
                .await
                .map_err(db)?,
        );
    }
    let unregistered = walk.paths.iter().enumerate();
    let overflow = unregistered.filter(|(_, p)| !known.contains(*p)).nth(PAGE);
    if let Some((end, _)) = overflow {
        walk.cut(end)
    }
    let found = walk.paths.len();
    walk.paths.retain(|p| !known.contains(p));
    let registered = found - walk.paths.len();
    let (skipped, too_deep) = (walk.skipped(), !walk.deep.is_empty());
    let next = walk.last.take().filter(|_| walk.stopped);
    let s = scan.kind.spec();
    let (title, hint) = match scan.kind {
        Kind::Movie => ("i.title", "coalesce(i.year::text,'')"),
        Kind::Episode => (
            "concat('s',lpad(i.season_number::text,greatest(2,length(i.season_number::text)),'0'),'e',lpad(i.episode_number::text,greatest(2,length(i.episode_number::text)),'0'))",
            "p.title",
        ),
        // The album, not the artist: a top-level folder such as "Old" would
        // otherwise favour every track of an artist that happens to share its name.
        Kind::Track => ("i.title", "a.title"),
        Kind::Book | Kind::Audiobook => ("i.title", "p.name"),
    };
    let sql = format!(
        "SELECT i.id,{}, {title}, {hint} FROM {} WHERE r.id=$1 AND {} AND NOT COALESCE(i.has_file,false) AND NOT EXISTS(SELECT FROM {f}_files WHERE {f}_id=i.id) ORDER BY i.id LIMIT 2001",
        s.label,
        s.join,
        s.filter,
        f = s.file
    );
    let mut targets = sqlx::query_as::<_, (Uuid, String, String, String)>(&sql)
        .bind(scan.root_id)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let targets_limited = targets.len() > 2000;
    targets.truncate(2000);
    let items = tokio::task::spawn_blocking(move || {
        let targets: Vec<_> = targets
            .into_iter()
            .map(|(id, label, title, hint)| Match {
                id,
                label,
                title: words(&title),
                hint: words(&hint),
            })
            .collect();
        let mut items = Vec::new();
        for path in walk.paths {
            let haystack = words(&path);
            let mut candidates: Vec<_> = targets
                .iter()
                .filter_map(|t| {
                    let score = t.score(&haystack);
                    (score > 0).then_some((score, t))
                })
                .collect();
            candidates.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
            let matches: Vec<_> = candidates
                .iter()
                .take(3)
                .map(|(_, t)| json!({"id":t.id,"label":t.label}))
                .collect();
            items.push(json!({"path":path,"matches":matches}));
        }
        items
    })
    .await
    .map_err(internal)?;
    Ok(Json(
        json!({"files":items,"skipped":skipped,"registered":registered,"next":next,"tooDeep":too_deep,
            "targetsLimited":targets_limited,"truncated":next.is_some()||too_deep||targets_limited}),
    ))
}

#[cfg(test)]
pub(super) async fn check(pool: &PgPool, root_id: Uuid, kind: Kind, path: &Path, registered: bool) {
    let report = suggestions(
        pool,
        Scan {
            root_id,
            kind,
            after: None,
        },
        walk(path, kind, None).unwrap(),
    )
    .await
    .unwrap()
    .0;
    let files = report["files"].as_array().unwrap();
    if registered {
        assert!(files.is_empty());
    } else {
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["matches"][0]["id"], json!(root_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn scoped_walk_skips_hidden_files_symlinks_wrong_formats_and_deep_trees() {
        let folder = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        fs::create_dir_all(folder.join("films")).unwrap();
        fs::write(folder.join("films/movie.MKV"), "video").unwrap();
        fs::write(folder.join("films/.hidden.mkv"), "video").unwrap();
        fs::write(folder.join("films/music.mp3"), "music").unwrap();
        fs::write(folder.join("films/empty.mkv"), "").unwrap();
        symlink(folder.join("films"), folder.join("cycle")).unwrap();
        symlink(folder.join("films/movie.MKV"), folder.join("link.mkv")).unwrap();
        fs::create_dir_all(folder.join("deep/".repeat(15))).unwrap();
        let scanned = walk(&folder, Kind::Movie, None).unwrap();
        assert_eq!(scanned.paths, ["films/movie.MKV"]);
        assert!(scanned.truncated() && !scanned.stopped);
        // A request the browser gave up on stops reading at once.
        let flag = Arc::<AtomicBool>::default();
        drop(CancelOnDrop(flag.clone()));
        let given_up = walk_from(&folder, "mkv", None, flag).unwrap();
        assert!(given_up.stopped && given_up.visited == 0);
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn a_walk_continues_from_any_entry_without_gaps_or_repeats() {
        let folder = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        // Names around the separator sort differently as whole paths.
        for dir in ["a", "a b", "a-b/c", "empty", "z"] {
            fs::create_dir_all(folder.join(dir)).unwrap();
        }
        let files = [
            "a/1.mkv",
            "a/2.mkv",
            "a b/1.mkv",
            "a-b/c/1.mkv",
            "a-b/d.mkv",
            "a.mkv",
            "z/ü.mkv",
        ];
        for file in files {
            fs::write(folder.join(file), "video").unwrap();
        }
        let all = walk(&folder, Kind::Movie, None).unwrap();
        assert_eq!(all.paths, files);
        let entries = ["a", "a b", "a-b", "a-b/c", "empty", "z"];
        for (after, seen) in files
            .iter()
            .enumerate()
            .map(|(i, file)| (*file, i + 1))
            .chain(entries.into_iter().zip([0, 2, 3, 3, 6, 6]))
        {
            let rest = walk(&folder, Kind::Movie, Some(after)).unwrap();
            assert_eq!(rest.paths, files[seen..], "{after}");
        }
        for outside in ["../a", "/etc", ".."] {
            let rest = walk(&folder, Kind::Movie, Some(outside)).unwrap();
            assert!(rest.paths.iter().all(|path| files.contains(&path.as_str())));
        }
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn folders_above_every_limit_are_finished_in_bounded_steps() {
        let folder = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        fs::create_dir_all(folder.join("many")).unwrap();
        for i in 0..5000 {
            // Mostly other formats, so the entry limit is reached before the file limit.
            let ext = if i % 2 == 0 { "mkv" } else { "txt" };
            fs::write(folder.join(format!("many/{i:04}.{ext}")), "x").unwrap();
        }
        fs::write(folder.join("zulu.mkv"), "x").unwrap();
        let (mut found, mut after, mut steps) = (vec![], None::<String>, 0);
        loop {
            let step = walk(&folder, Kind::Movie, after.as_deref()).unwrap();
            assert!(step.visited <= MAX_VISITED && step.paths.len() <= MAX_FILES);
            found.extend(step.paths);
            steps += 1;
            if !step.stopped {
                break;
            }
            assert!(step.last > after);
            after = step.last;
        }
        assert_eq!((steps, found.len()), (2, 2501));
        assert!(found.is_sorted_by(|a, b| a < b));
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn matching_uses_complete_words_and_prefers_the_right_year() {
        let movie = Match {
            id: Uuid::new_v4(),
            label: String::new(),
            title: words("River"),
            hint: words("2022"),
        };
        assert_eq!(movie.score(&words("Driver.mkv")), 0);
        assert!(movie.score(&words("RIVER.2022.mkv")) > movie.score(&words("river.mkv")));
    }
}
