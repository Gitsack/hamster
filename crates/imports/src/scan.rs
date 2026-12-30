use super::*;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};
use std::{collections::HashSet, fs::File, io};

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
    let task = tokio::task::spawn_blocking(move || (walk(Path::new(&path), scan.kind), permit));
    let (result, _permit) = tokio::time::timeout(Duration::from_secs(8), task)
        .await
        .map_err(|_| {
            fail(
                StatusCode::GATEWAY_TIMEOUT,
                "Library folder did not respond.",
            )
        })?
        .map_err(internal)?;
    suggestions(&pool, scan, result.map_err(file_error)?).await
}

pub(super) struct Walk {
    pub(super) paths: Vec<String>,
    visited: usize,
    pub(super) skipped: usize,
    pub(super) truncated: bool,
    deadline: Instant,
}
fn walk(root: &Path, kind: Kind) -> io::Result<Walk> {
    walk_formats(root, kind.spec().extensions)
}

pub(super) fn walk_formats(root: &Path, extensions: &str) -> io::Result<Walk> {
    let mut walk = Walk {
        paths: vec![],
        visited: 0,
        skipped: 0,
        truncated: false,
        deadline: Instant::now() + Duration::from_secs(6),
    };
    walk.visit(files::directory(root)?, "", 0, extensions)?;
    walk.paths.sort();
    Ok(walk)
}

impl Walk {
    fn visit(&mut self, dir: File, prefix: &str, depth: usize, extensions: &str) -> io::Result<()> {
        for entry in Dir::read_from(&dir)? {
            if self.visited >= 4096 || self.paths.len() >= 2000 || Instant::now() >= self.deadline {
                self.truncated = true;
                break;
            }
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                self.skipped += 1;
                continue;
            };
            if name == "." || name == ".." {
                continue;
            }
            self.visited += 1;
            if name.starts_with('.') || name.chars().any(|c| c.is_control() || c == '\\') {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let Ok(info) = statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
                self.skipped += 1;
                continue;
            };
            match FileType::from_raw_mode(info.st_mode) {
                FileType::Directory => {
                    if depth >= 12 {
                        self.truncated = true;
                        continue;
                    }
                    let Ok(next) =
                        openat(&dir, name, files::FLAGS | OFlags::DIRECTORY, Mode::empty())
                    else {
                        self.skipped += 1;
                        continue;
                    };
                    if self
                        .visit(next.into(), &format!("{rel}/"), depth + 1, extensions)
                        .is_err()
                    {
                        self.skipped += 1
                    }
                }
                FileType::RegularFile if info.st_size > 0 => {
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
    // Never offer files that a link would refuse. Checking after the walk also
    // notices a share that went away during it.
    let mut conn = pool.acquire().await.map_err(db)?;
    let root: String = sqlx::query_scalar("SELECT path FROM root_folders WHERE id=$1")
        .bind(scan.root_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?;
    online(&mut conn, &root).await?;
    drop(conn);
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
    walk.paths.retain(|p| !known.contains(p));
    if walk.paths.len() > 100 {
        walk.paths.truncate(100);
        walk.truncated = true
    }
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
    if targets.len() > 2000 {
        targets.truncate(2000);
        walk.truncated = true
    }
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
        json!({"files":items,"skipped":walk.skipped,"truncated":walk.truncated,"registered":known.len()}),
    ))
}

#[cfg(test)]
pub(super) async fn check(pool: &PgPool, root_id: Uuid, kind: Kind, path: &Path, registered: bool) {
    let report = suggestions(pool, Scan { root_id, kind }, walk(path, kind).unwrap())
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
        let scanned = walk(&folder, Kind::Movie).unwrap();
        assert_eq!(scanned.paths, ["films/movie.MKV"]);
        assert!(scanned.truncated);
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
