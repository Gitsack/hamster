//! Bounded access to library folders that may live on a network share.
//!
//! A stalled NAS blocks system calls in the kernel, where they cannot be
//! cancelled. Run them on their own threads, stop waiting after a limit and
//! refuse further work on that folder until the stalled call returns.
use sqlx::{PgConnection, PgExecutor};
use std::{
    collections::HashMap,
    fmt, io,
    path::Path,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// Sleeping disks can take around ten seconds to spin up.
pub const PATIENCE: Duration = Duration::from_secs(15);

/// An empty file with this name tells Hamster that the folder is the library
/// although no registered file is left in it, for example after a clean-up.
pub const MARKER: &str = "hamster-library.txt";

/// Up to 100 files registered in the folder. Cheap enough for every check.
macro_rules! known {
    () => {
        "ARRAY(SELECT x.relative_path FROM (
        (SELECT f.relative_path FROM movie_files f JOIN movies p ON p.id=f.movie_id WHERE p.root_folder_id=r.id LIMIT 100)
        UNION ALL (SELECT f.relative_path FROM episode_files f JOIN tv_shows p ON p.id=f.tv_show_id WHERE p.root_folder_id=r.id LIMIT 100)
        UNION ALL (SELECT f.relative_path FROM book_files f JOIN books b ON b.id=f.book_id JOIN authors p ON p.id=b.author_id WHERE p.root_folder_id=r.id LIMIT 100)
        UNION ALL (SELECT f.relative_path FROM track_files f JOIN albums a ON a.id=f.album_id JOIN artists p ON p.id=a.artist_id WHERE p.root_folder_id=r.id LIMIT 100)
        ) x LIMIT 100)::text[]"
    };
}
/// Name, path and some of the library files registered in the folder.
pub const FOLDERS: &str = concat!(
    "SELECT r.name,r.path,",
    known!(),
    " FROM root_folders r ORDER BY r.name"
);
const KNOWN: &str = concat!("SELECT ", known!(), " FROM root_folders r WHERE r.path=$1");
/// The files above are often the oldest ones, which may all have been deleted.
const WIDER: &str = "SELECT x.relative_path FROM (
    SELECT p.root_folder_id,f.relative_path FROM movie_files f JOIN movies p ON p.id=f.movie_id
    UNION ALL SELECT p.root_folder_id,f.relative_path FROM episode_files f JOIN tv_shows p ON p.id=f.tv_show_id
    UNION ALL SELECT p.root_folder_id,f.relative_path FROM book_files f JOIN books b ON b.id=f.book_id JOIN authors p ON p.id=b.author_id
    UNION ALL SELECT p.root_folder_id,f.relative_path FROM track_files f JOIN albums a ON a.id=f.album_id JOIN artists p ON p.id=a.artist_id
    ) x JOIN root_folders r ON r.id=x.root_folder_id WHERE r.path=$1 ORDER BY random() LIMIT 500";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Offline {
    /// A file system call did not return in time.
    Stalled,
    /// The folder is missing or cannot be read.
    Unreadable,
    /// Files are registered here but none can be found, like a mount point
    /// without its share. Writing would fill the local disk instead.
    Unmounted,
}
impl Offline {
    pub fn code(self) -> &'static str {
        match self {
            Self::Stalled => "stalled",
            Self::Unreadable => "unreadable",
            Self::Unmounted => "unmounted",
        }
    }
}
impl fmt::Display for Offline {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Stalled => "The library storage is not responding.",
            Self::Unreadable => "The library folder is missing or unreadable.",
            Self::Unmounted => {
                "The library folder does not contain the files Hamster has registered in it. Its storage is probably not mounted. If you deleted or renamed them yourself, see System → Health."
            }
        })
    }
}

type Calls = HashMap<String, HashMap<u64, Instant>>;
static CALLS: LazyLock<Mutex<Calls>> = LazyLock::new(Default::default);

struct Call(String, u64);
impl Call {
    fn begin(root: &str, patience: Duration) -> Result<Self, Offline> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut calls = CALLS.lock().unwrap();
        let active = calls.entry(root.to_owned()).or_default();
        if active.values().any(|t| t.elapsed() >= patience) {
            return Err(Offline::Stalled);
        }
        active.insert(id, Instant::now());
        Ok(Self(root.to_owned(), id))
    }
}
impl Drop for Call {
    fn drop(&mut self) {
        let mut calls = CALLS.lock().unwrap();
        if let Some(active) = calls.get_mut(&self.0) {
            active.remove(&self.1);
            if active.is_empty() {
                calls.remove(&self.0);
            }
        }
    }
}

/// Run blocking file system work below `root`. While an earlier call there has
/// been stuck for longer than [`PATIENCE`], fail at once without a new thread.
pub async fn run<T: Send + 'static>(
    root: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Offline> {
    limited(root, PATIENCE, PATIENCE, work).await
}

async fn limited<T: Send + 'static>(
    root: &str,
    wait: Duration,
    patience: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Offline> {
    let call = Call::begin(root, patience)?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    // Not spawn_blocking: a stuck call must neither use up the shared pool nor
    // hold back shutdown.
    std::thread::Builder::new()
        .name("library-io".into())
        .spawn(move || {
            let result = work();
            drop(call);
            let _ = sender.send(result);
        })
        .map_err(|_| Offline::Unreadable)?;
    match tokio::time::timeout(wait, receiver).await {
        Ok(result) => result.map_err(|_| Offline::Unreadable),
        Err(_) => {
            tracing::warn!(root, "Library storage is not responding");
            Err(Offline::Stalled)
        }
    }
}

/// Whether the folder holds anything visible. Hidden entries can be leftovers
/// from an interrupted import.
fn populated(root: &Path) -> io::Result<bool> {
    for entry in std::fs::read_dir(root)? {
        if !entry?.file_name().as_encoded_bytes().starts_with(b".") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Check one folder, waiting at most `wait`. `has_files` tells whether the
/// library has files registered there, so a new empty folder stays usable.
pub async fn probe(root: &str, has_files: bool, wait: Duration) -> Result<(), Offline> {
    let path = root.to_owned();
    match limited(root, wait, PATIENCE, move || populated(Path::new(&path))).await? {
        Err(_) => Err(Offline::Unreadable),
        Ok(false) if has_files => Err(Offline::Unmounted),
        Ok(_) => Ok(()),
    }
}

/// Whether the marker or any of these files is there. One unreadable entry does
/// not matter while another one is found.
fn present(root: &Path, known: &[String]) -> io::Result<bool> {
    let mut failed = None;
    for path in std::iter::once(MARKER).chain(known.iter().map(String::as_str)) {
        if path.is_empty() {
            continue;
        }
        match std::fs::symlink_metadata(root.join(path)) {
            Ok(_) => return Ok(true),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) => {}
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(false), Err)
}

/// Like [`probe`], but also look for registered files. A leftover in the mount
/// point must not pass for the library.
pub async fn check(root: &str, known: Vec<String>, wait: Duration) -> Result<(), Offline> {
    probe(root, !known.is_empty(), wait).await?;
    if known.is_empty() {
        return Ok(());
    }
    let path = root.to_owned();
    match limited(root, wait, PATIENCE, move || {
        present(Path::new(&path), &known)
    })
    .await?
    {
        Ok(true) => Ok(()),
        Ok(false) => Err(Offline::Unmounted),
        Err(_) => Err(Offline::Unreadable),
    }
}

/// Registered files from the whole folder, for a second look when [`check`]
/// found none of the first ones.
pub async fn wider(db: impl PgExecutor<'_>, root: &str) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(WIDER).bind(root).fetch_all(db).await
}

/// Check a registered folder before writing to it.
pub async fn ready(conn: &mut PgConnection, root: &str) -> sqlx::Result<Result<(), Offline>> {
    let known = sqlx::query_scalar(KNOWN)
        .bind(root)
        .fetch_optional(&mut *conn)
        .await?
        .unwrap_or_default();
    match check(root, known, PATIENCE).await {
        Err(Offline::Unmounted) => {
            let known = wider(conn, root).await?;
            Ok(check(root, known, PATIENCE).await)
        }
        result => Ok(result),
    }
}

/// Titles whose files are moving to another library folder. Moves, renames
/// and removals of one title must not overlap: a rename during a move would
/// leave the copy behind, and two moves would undo each other's files.
pub mod turns;

pub mod moving {
    use std::{
        collections::{HashMap, HashSet},
        sync::{Arc, LazyLock, Mutex},
    };
    use uuid::Uuid;

    /// Shown when a title's files are busy.
    pub const BUSY: &str = "This title's files are being moved to another library folder. Try again when that has finished.";
    /// Shown when a library folder is busy.
    pub const ROOT_BUSY: &str = "Files are moving into or out of this library folder. Change or remove it when that has finished.";

    static MOVING: LazyLock<Mutex<HashSet<(&'static str, Uuid)>>> = LazyLock::new(Default::default);
    /// Library folders that moves use, with the number of moves using each.
    static ROOTS: LazyLock<Mutex<HashMap<Uuid, usize>>> = LazyLock::new(Default::default);

    /// Held while a title's files move. `owner` is its table: movies,
    /// tv_shows, artists or authors.
    pub struct Moving(&'static str, Uuid, Mutex<Vec<Uuid>>);
    impl Moving {
        /// Keep these library folders from being changed until the move ends.
        pub fn hold(&self, roots: &[Uuid]) {
            let mut held = self.2.lock().unwrap();
            let mut all = ROOTS.lock().unwrap();
            for root in roots {
                *all.entry(*root).or_default() += 1;
                held.push(*root);
            }
        }
    }
    impl Drop for Moving {
        fn drop(&mut self) {
            MOVING.lock().unwrap().remove(&(self.0, self.1));
            let mut all = ROOTS.lock().unwrap();
            for root in self.2.lock().unwrap().drain(..) {
                if let Some(n) = all.get_mut(&root) {
                    *n -= 1;
                    if *n == 0 {
                        all.remove(&root);
                    }
                }
            }
        }
    }

    /// Start a move, or `None` while one of this title is running.
    pub fn begin(owner: &'static str, id: Uuid) -> Option<Arc<Moving>> {
        MOVING
            .lock()
            .unwrap()
            .insert((owner, id))
            .then(|| Arc::new(Moving(owner, id, Mutex::default())))
    }

    /// Whether this title's files are moving.
    pub fn busy(owner: &str, id: Uuid) -> bool {
        MOVING
            .lock()
            .unwrap()
            .iter()
            .any(|(o, i)| *o == owner && *i == id)
    }

    /// Whether a move uses this library folder.
    pub fn root_busy(id: Uuid) -> bool {
        ROOTS.lock().unwrap().contains_key(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stalled_calls_fail_fast_until_they_return() {
        let short = Duration::from_millis(50);
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let stuck = limited("/stalled", short, short, move || blocked.recv()).await;
        assert_eq!(stuck.unwrap_err(), Offline::Stalled);

        // No second thread is started for the same folder. Others still work.
        let next = limited("/stalled", short, short, || panic!("must not run")).await;
        assert_eq!(next.unwrap_err(), Offline::Stalled);
        assert_eq!(limited("/other", short, short, || 1).await, Ok(1));

        release.send(()).unwrap();
        for _ in 0..100 {
            if !CALLS.lock().unwrap().contains_key("/stalled") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(limited("/stalled", short, short, || 2).await, Ok(2));
    }

    #[tokio::test]
    async fn empty_mount_points_are_offline_only_when_files_are_expected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let check = |expected| probe(root, expected, PATIENCE);
        assert_eq!(check(false).await, Ok(()));
        assert_eq!(check(true).await, Err(Offline::Unmounted));
        std::fs::write(dir.path().join(".hamster-1.part"), "").unwrap();
        assert_eq!(check(true).await, Err(Offline::Unmounted));
        std::fs::write(dir.path().join("Film.mkv"), "").unwrap();
        assert_eq!(check(true).await, Ok(()));
        let gone = dir.path().join("gone");
        assert_eq!(
            probe(gone.to_str().unwrap(), false, PATIENCE).await,
            Err(Offline::Unreadable)
        );
    }

    #[tokio::test]
    async fn a_leftover_in_the_mount_point_is_not_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let known = || vec!["Gone/Gone.mkv".to_owned(), "Film/Film.mkv".to_owned()];
        std::fs::write(dir.path().join("leftover.txt"), "").unwrap();
        assert_eq!(check(root, vec![], PATIENCE).await, Ok(()));
        assert_eq!(
            check(root, known(), PATIENCE).await,
            Err(Offline::Unmounted)
        );
        // One removed file is no outage while another one is there.
        std::fs::create_dir(dir.path().join("Film")).unwrap();
        std::fs::write(dir.path().join("Film/Film.mkv"), "").unwrap();
        assert_eq!(check(root, known(), PATIENCE).await, Ok(()));
        // An unreadable entry counts only when nothing else is found.
        let odd = || "x".repeat(300);
        let mixed = vec![odd(), "Film/Film.mkv".to_owned()];
        assert_eq!(check(root, mixed, PATIENCE).await, Ok(()));
        let failing = check(root, vec![odd()], PATIENCE).await;
        assert_eq!(failing, Err(Offline::Unreadable));
        // The marker confirms a folder whose files were all removed on purpose.
        std::fs::remove_dir_all(dir.path().join("Film")).unwrap();
        std::fs::write(dir.path().join(MARKER), "").unwrap();
        assert_eq!(check(root, known(), PATIENCE).await, Ok(()));
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn removing_one_episode_is_not_an_outage() -> sqlx::Result<()> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        let mut conn = pool.acquire().await?;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        for table in ["root_folders", "tv_shows", "episode_files"] {
            sqlx::query(&format!(
                "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS)"
            ))
            .execute(&mut *conn)
            .await?;
        }
        sqlx::query("INSERT INTO root_folders(name,path,created_at) VALUES('TV',$1,now())")
            .bind(root)
            .execute(&mut *conn)
            .await?;
        sqlx::raw_sql(
            "INSERT INTO tv_shows(title,root_folder_id,created_at) SELECT 'Show',id,now() FROM root_folders;
             INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
             SELECT gen_random_uuid(),id,p,1,now() FROM tv_shows,unnest(ARRAY['Show/1.mkv','Show/2.mkv']) p",
        )
        .execute(&mut *conn)
        .await?;
        std::fs::write(dir.path().join("leftover.txt"), "").unwrap();
        assert_eq!(ready(&mut conn, root).await?, Err(Offline::Unmounted));
        std::fs::create_dir(dir.path().join("Show")).unwrap();
        for (gone, left) in [("1", "2"), ("2", "1")] {
            let file = |name: &str| dir.path().join(format!("Show/{name}.mkv"));
            std::fs::write(file(left), "").unwrap();
            let _ = std::fs::remove_file(file(gone));
            assert_eq!(ready(&mut conn, root).await?, Ok(()), "{gone} removed");
        }
        // Only the newest of many episodes is left, outside the first sample.
        sqlx::raw_sql(
            "DELETE FROM episode_files;
             INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
             SELECT gen_random_uuid(),id,'Show/'||n||'.mkv',1,now() FROM tv_shows,generate_series(3,400) n",
        )
        .execute(&mut *conn)
        .await?;
        std::fs::remove_file(dir.path().join("Show/1.mkv")).unwrap();
        assert_eq!(ready(&mut conn, root).await?, Err(Offline::Unmounted));
        std::fs::write(dir.path().join("Show/400.mkv"), "").unwrap();
        assert_eq!(ready(&mut conn, root).await?, Ok(()));
        Ok(())
    }
}
