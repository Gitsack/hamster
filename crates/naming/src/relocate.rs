//! Move a title's files to another library folder, keeping their relative paths.
//!
//! Same safety rules as renaming: no symlinks, no paths outside the media
//! root, never replace an existing entry. Moves run in two phases. `place`
//! puts every file at its destination while the original stays in place
//! (a hard link, or an exclusive copy across file systems). Only after the
//! database commits does `cleanup` unlink the originals. A failure while
//! placing removes what was placed, so nothing changes on disk.
//!
//! A crash at any point leaves at least one complete copy that the database
//! points at: originals are only unlinked after the commit, and a copy is
//! written under a hidden temporary name and only linked to its real name
//! once it is complete and synced.
//!
//! Two paths can name one directory, as with a share mounted twice or a
//! case-insensitive share under two spellings. A file then looks present in
//! both folders, yet unlinking the old name would delete the only copy, so
//! directories are compared by device and inode, never by path.
use rustix::{
    fs::{AtFlags, Mode, OFlags, fstatvfs, linkat, mkdirat, openat, statat, unlinkat},
    io::Errno,
};
use std::{
    collections::HashSet,
    fs::{File, FileTimes},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use uuid::Uuid;

const FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOFOLLOW);

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}

/// Kept free on the destination after a copy, for the database and logs.
pub const RESERVE: u64 = 256 * 1024 * 1024;

fn full() -> io::Error {
    io::Error::new(
        io::ErrorKind::StorageFull,
        "Not enough free space in the new folder.",
    )
}

/// Bytes an unprivileged process can still write below `dir`.
fn available(dir: &File) -> io::Result<u64> {
    let stat = fstatvfs(dir)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Both folders are one directory reached by two paths.
#[derive(Debug)]
pub struct SameFolder;
impl std::fmt::Display for SameFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("The new folder is the same directory as the current one.")
    }
}
impl std::error::Error for SameFolder {}
pub fn is_same_folder(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<SameFolder>())
}
fn same_folder() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, SameFolder)
}

/// Device and inode of an open directory.
fn dir_id(dir: &File) -> io::Result<(u64, u64)> {
    let meta = dir.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

fn changed() -> io::Error {
    io::Error::other("A file changed while it was being moved.")
}

/// Test stand-in for a bind mount: paths below the first are opened below the second.
#[cfg(test)]
pub(crate) static MOUNTS: std::sync::Mutex<Vec<(PathBuf, PathBuf)>> =
    std::sync::Mutex::new(Vec::new());

/// Open a directory without following any symlink on the way.
fn open_dir(path: &Path) -> io::Result<File> {
    #[cfg(test)]
    let mounted = MOUNTS
        .lock()
        .unwrap()
        .iter()
        .find_map(|(at, real)| path.strip_prefix(at).ok().map(|rest| real.join(rest)));
    #[cfg(test)]
    let path = mounted.as_deref().unwrap_or(path);
    let mut dir = File::open("/")?;
    for part in path.strip_prefix("/").map_err(|_| invalid())?.components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        dir = openat(&dir, name, FLAGS | OFlags::DIRECTORY, Mode::empty())?.into();
    }
    Ok(dir)
}

/// Like `open_dir` below `root`, but `None` when a component is missing.
fn find_dir(root: &File, parts: &[&str]) -> io::Result<Option<File>> {
    let mut dir = root.try_clone()?;
    for name in parts {
        match openat(&dir, *name, FLAGS | OFlags::DIRECTORY, Mode::empty()) {
            Ok(next) => dir = next.into(),
            Err(Errno::NOENT) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Some(dir))
}

fn split(path: &str) -> io::Result<(Vec<&str>, &str)> {
    let parts: Vec<&str> = path.split('/').collect();
    if path.len() > 4096
        || parts.iter().any(|p| {
            p.is_empty()
                || p.starts_with('.')
                || p.contains('\\')
                || p.chars().any(char::is_control)
        })
    {
        return Err(invalid());
    }
    let (name, parents) = parts.split_last().ok_or_else(invalid)?;
    Ok((parents.to_vec(), name))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    changed: (i64, i64),
}
impl Identity {
    fn of(meta: &std::fs::Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
    fn same_file(&self, other: &Self) -> bool {
        (self.dev, self.ino) == (other.dev, other.ino)
    }
}

/// A regular file entry, opened without following symlinks.
fn regular(dir: &File, name: &str) -> io::Result<Option<(File, std::fs::Metadata)>> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(_) => (),
    }
    let file: File = openat(dir, name, FLAGS, Mode::empty())?.into();
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(invalid());
    }
    Ok(Some((file, meta)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Exists under the current folder and will move.
    Move,
    /// Not found under either folder. Nothing to move.
    Missing,
    /// Only found under the new folder, or both names are the same file.
    Present,
    /// Different files exist under both folders. Never replaced.
    Conflict,
}

#[derive(Debug)]
pub struct Item {
    pub path: String,
    pub bytes: u64,
    pub status: Status,
    source: Option<Identity>,
}

/// Untracked files that travel with the tracked ones when present, like
/// album covers beside the tracks. Missing or conflicting ones are skipped.
#[derive(Debug, Default)]
pub struct Extras(pub Vec<String>);

#[derive(Debug)]
pub struct Plan {
    pub from: PathBuf,
    pub to: PathBuf,
    pub items: Vec<Item>,
    /// The folders are on different devices, so every file is copied.
    pub cross_device: bool,
    /// Free bytes in the new folder when the plan was made.
    pub free: u64,
    /// Both folders, or a subfolder in both, are one directory.
    pub same_folder: bool,
}
impl Plan {
    /// Whether the new folder can take the copies. Hard links need no space.
    pub fn fits(&self) -> bool {
        !self.cross_device || self.bytes().saturating_add(RESERVE) <= self.free
    }
    pub fn count(&self, status: Status) -> usize {
        self.items.iter().filter(|i| i.status == status).count()
    }
    pub fn bytes(&self) -> u64 {
        self.items
            .iter()
            .filter(|i| i.status == Status::Move)
            .map(|i| i.bytes)
            .sum()
    }
    pub fn conflicts(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|i| i.status == Status::Conflict)
            .map(|i| i.path.clone())
            .collect()
    }
}

fn check_roots(media: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let clean = |p: &Path| {
        p.components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
    };
    if !media.is_absolute()
        || media.parent().is_none()
        || ![media, from, to].iter().all(|p| clean(p))
        || !from.starts_with(media)
        || !to.starts_with(media)
        || from == to
    {
        return Err(invalid());
    }
    Ok(())
}

/// Inspect every path under both folders. Paths are relative to each folder.
pub fn plan(media: &Path, from: &Path, to: &Path, paths: &[String]) -> io::Result<Plan> {
    plan_with(media, from, to, paths, &Extras::default())
}

/// Like [`plan`], with optional untracked files.
pub fn plan_with(
    media: &Path,
    from: &Path,
    to: &Path,
    paths: &[String],
    extras: &Extras,
) -> io::Result<Plan> {
    check_roots(media, from, to)?;
    let old = open_dir(from)?;
    // The new folder must exist. Subfolders are created when moving.
    let new = open_dir(to)?;
    let cross_device = old.metadata()?.dev() != new.metadata()?.dev();
    let free = available(&new)?;
    let mut same_folder = dir_id(&old)? == dir_id(&new)?;
    let mut seen = HashSet::new();
    let mut items = vec![];
    let tracked = paths.iter().map(|p| (p, false));
    for (path, optional) in tracked.chain(extras.0.iter().map(|p| (p, true))) {
        if !seen.insert(path.as_str()) {
            continue;
        }
        let (parents, name) = split(path)?;
        let (old_dir, new_dir) = (find_dir(&old, &parents)?, find_dir(&new, &parents)?);
        if let (Some(a), Some(b)) = (&old_dir, &new_dir) {
            same_folder |= dir_id(a)? == dir_id(b)?;
        }
        let source = match old_dir {
            Some(dir) => regular(&dir, name)?.map(|(_, m)| m),
            None => None,
        };
        let target = match new_dir {
            Some(dir) => regular(&dir, name)?.map(|(_, m)| m),
            None => None,
        };
        let source_id = source.as_ref().map(Identity::of);
        let target_id = target.as_ref().map(Identity::of);
        let status = match (source_id, target_id) {
            (None, None) => Status::Missing,
            (None, Some(_)) => Status::Present,
            (Some(a), Some(b)) if a.same_file(&b) => Status::Present,
            (Some(_), Some(_)) => Status::Conflict,
            (Some(_), None) => Status::Move,
        };
        if optional && matches!(status, Status::Missing | Status::Conflict) {
            continue;
        }
        items.push(Item {
            path: path.clone(),
            bytes: source.or(target).map_or(0, |m| m.len()),
            status,
            source: source_id,
        });
    }
    Ok(Plan {
        from: from.to_owned(),
        to: to.to_owned(),
        items,
        cross_device,
        free,
        same_folder,
    })
}

#[derive(Debug)]
struct Placed {
    path: String,
    source: Identity,
    target: Identity,
    copied: bool,
}

/// Files placed at their destination. The originals are still in place.
#[derive(Debug)]
pub struct Placement {
    from: PathBuf,
    to: PathBuf,
    placed: Vec<Placed>,
    created: Vec<PathBuf>,
    /// Hard links left in the new folder by an earlier, interrupted move.
    /// Cleanup removes their old names too. Rollback leaves them alone.
    adopted: Vec<Placed>,
}
impl Placement {
    pub fn len(&self) -> usize {
        self.placed.len()
    }
    pub fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }
}

/// Create missing folders below `root`, never following symlinks.
fn make_dirs(root: &Path, parts: &[&str], created: &mut Vec<PathBuf>) -> io::Result<File> {
    let mut dir = open_dir(root)?;
    let mut path = root.to_owned();
    for name in parts {
        path.push(name);
        match mkdirat(&dir, *name, Mode::from_raw_mode(0o777)) {
            Ok(()) => created.push(path.clone()),
            Err(Errno::EXIST) => (),
            Err(e) => return Err(e.into()),
        }
        dir = openat(&dir, *name, FLAGS | OFlags::DIRECTORY, Mode::empty())?.into();
    }
    Ok(dir)
}

/// Write a complete, synced copy under a hidden temporary name in `dir`.
/// Tracked paths never start with a dot, so it cannot shadow a real file,
/// and a crash here leaves no partial file under the real name. The name is
/// random: after a container restart the process ID repeats.
fn stage(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
    progress: &AtomicU64,
) -> io::Result<String> {
    if available(dir)? < meta.len().saturating_add(RESERVE) {
        return Err(full());
    }
    let temp = format!(".hamster-move-{}.part", Uuid::new_v4());
    let mut target: File = openat(
        dir,
        &temp,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(meta.permissions().mode() & 0o777),
    )?
    .into();
    let result = (|| {
        let mut buffer = vec![0; 1 << 20];
        let mut written = 0u64;
        loop {
            let n = source.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            target.write_all(&buffer[..n])?;
            written += n as u64;
            progress.fetch_add(n as u64, Ordering::Relaxed);
        }
        if written != meta.len() {
            return Err(changed());
        }
        target.set_times(FileTimes::new().set_modified(meta.modified()?))?;
        target.sync_all()
    })();
    if let Err(e) = result {
        let _ = unlinkat(dir, &temp, AtFlags::empty());
        return Err(e);
    }
    Ok(temp)
}

/// Give a staged copy its real name. linkat never replaces an existing entry.
fn publish(dir: &File, temp: &str, name: &str) -> io::Result<()> {
    let linked = linkat(dir, temp, dir, name, AtFlags::empty());
    let _ = unlinkat(dir, temp, AtFlags::empty());
    match linked {
        Ok(()) => dir.sync_all(),
        Err(Errno::EXIST) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(e) => Err(e.into()),
    }
}

fn copy(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
    name: &str,
    progress: &AtomicU64,
) -> io::Result<()> {
    let temp = stage(source, meta, dir, progress)?;
    publish(dir, &temp, name)
}

fn place_one(
    plan: &Plan,
    item: &Item,
    created: &mut Vec<PathBuf>,
    progress: &AtomicU64,
) -> io::Result<Placed> {
    let expected = item.source.ok_or_else(changed)?;
    let (parents, name) = split(&item.path)?;
    let old = open_dir(&plan.from)?;
    let source_dir = find_dir(&old, &parents)?.ok_or_else(changed)?;
    let (mut source, meta) = regular(&source_dir, name)?.ok_or_else(changed)?;
    if Identity::of(&meta) != expected {
        return Err(changed());
    }
    let target_dir = make_dirs(&plan.to, &parents, created)?;
    // linkat never replaces an existing entry.
    let copied = match linkat(&source_dir, name, &target_dir, name, AtFlags::empty()) {
        Ok(()) => false,
        Err(Errno::EXIST) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(Errno::XDEV | Errno::PERM | Errno::NOTSUP | Errno::MLINK) => {
            copy(&mut source, &meta, &target_dir, name, progress)?;
            true
        }
        Err(e) => return Err(e.into()),
    };
    let target = regular(&target_dir, name)?.ok_or_else(changed)?.1;
    let placed = Placed {
        path: item.path.clone(),
        source: expected,
        target: Identity::of(&target),
        copied,
    };
    if placed.target.same_file(&expected) == copied || target.len() != expected.size {
        let _ = unlinkat(&target_dir, name, AtFlags::empty());
        return Err(changed());
    }
    target_dir.sync_all()?;
    Ok(placed)
}

/// Put every movable file at its destination, or change nothing.
pub fn place(plan: &Plan) -> io::Result<Placement> {
    place_watched(plan, &AtomicU64::new(0))
}

/// Like [`place`], counting files and copied bytes into `progress`, so a
/// caller can tell a long copy from stalled storage.
pub fn place_watched(plan: &Plan, progress: &AtomicU64) -> io::Result<Placement> {
    place_with(plan, progress, |_| Ok(()))
}

fn place_with(
    plan: &Plan,
    progress: &AtomicU64,
    before: impl Fn(usize) -> io::Result<()>,
) -> io::Result<Placement> {
    if plan.same_folder {
        return Err(same_folder());
    }
    if plan.from == plan.to || plan.count(Status::Conflict) > 0 {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    // Refuse before touching anything. A copy fallback between bind mounts
    // on one device checks the space again for each file.
    if !plan.fits() {
        return Err(full());
    }
    let mut placement = Placement {
        from: plan.from.clone(),
        to: plan.to.clone(),
        placed: vec![],
        created: vec![],
        adopted: vec![],
    };
    for (i, item) in plan
        .items
        .iter()
        .filter(|i| i.status == Status::Move)
        .enumerate()
    {
        match before(i).and_then(|_| place_one(plan, item, &mut placement.created, progress)) {
            Ok(placed) => {
                progress.fetch_add(1, Ordering::Relaxed);
                placement.placed.push(placed)
            }
            Err(e) => {
                rollback(placement);
                return Err(e);
            }
        }
    }
    for item in plan.items.iter().filter(|i| i.status == Status::Present) {
        if let Some(adopted) = adopt(plan, item) {
            placement.adopted.push(adopted);
        }
    }
    Ok(placement)
}

/// A file present under both folders as the same inode, as an interrupted
/// move leaves it. Only the old name goes after the commit.
fn adopt(plan: &Plan, item: &Item) -> Option<Placed> {
    let (parents, name) = split(&item.path).ok()?;
    let entry = |root: &Path| -> Option<Identity> {
        let dir = find_dir(&open_dir(root).ok()?, &parents).ok()??;
        regular(&dir, name).ok()?.map(|(_, m)| Identity::of(&m))
    };
    let (source, target) = (entry(&plan.from)?, entry(&plan.to)?);
    source.same_file(&target).then(|| Placed {
        path: item.path.clone(),
        source,
        target,
        copied: false,
    })
}

fn remove_entry(root: &Path, path: &str, expected: &Identity) -> io::Result<()> {
    let (parents, name) = split(path)?;
    let dir = find_dir(&open_dir(root)?, &parents)?.ok_or_else(changed)?;
    let (_, meta) = regular(&dir, name)?.ok_or_else(changed)?;
    let current = Identity::of(&meta);
    if !current.same_file(expected) || current.size != expected.size {
        return Err(changed());
    }
    unlinkat(&dir, name, AtFlags::empty())?;
    dir.sync_all()
}

/// Undo `place`: remove placed files and the folders it created.
/// Returns destination paths that could not be removed.
pub fn rollback(placement: Placement) -> Vec<String> {
    let mut kept = vec![];
    for placed in placement.placed.iter().rev() {
        if remove_entry(&placement.to, &placed.path, &placed.target).is_err() {
            kept.push(placed.path.clone());
        }
    }
    for dir in placement.created.iter().rev() {
        if let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) {
            let _ = open_dir(parent)
                .and_then(|p| unlinkat(&p, name, AtFlags::REMOVEDIR).map_err(io::Error::from));
        }
    }
    kept
}

/// Whether the placed file exists at its new name, in a directory that is
/// not the one holding the old name.
fn separate(placement: &Placement, placed: &Placed) -> bool {
    let Ok((parents, name)) = split(&placed.path) else {
        return false;
    };
    let dir = |root: &Path| find_dir(&open_dir(root).ok()?, &parents).ok()?;
    let (Some(old), Some(new)) = (dir(&placement.from), dir(&placement.to)) else {
        return false;
    };
    match (dir_id(&old), dir_id(&new), regular(&new, name)) {
        (Ok(a), Ok(b), Ok(Some((_, meta)))) => {
            a != b && Identity::of(&meta).same_file(&placed.target)
        }
        _ => false,
    }
}

/// After the database commit: unlink the originals and their emptied folders.
/// Returns original paths that were kept because they changed meanwhile.
pub fn cleanup(placement: Placement) -> Vec<String> {
    let mut kept = vec![];
    let mut folders = HashSet::new();
    for placed in placement.placed.iter().chain(&placement.adopted) {
        // Never unlink unless the new name is a separate entry in another
        // directory that still holds the placed file.
        if !separate(&placement, placed) {
            kept.push(placed.path.clone());
            continue;
        }
        // A hard link must still be the placed file. A copy's original must be unchanged.
        let ok = if placed.copied {
            remove_entry(&placement.from, &placed.path, &placed.source)
        } else {
            remove_entry(&placement.from, &placed.path, &placed.target)
        };
        if ok.is_err() {
            kept.push(placed.path.clone());
        }
        let mut parent = Path::new(&placed.path).parent();
        while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
            folders.insert(p.to_owned());
            parent = p.parent();
        }
    }
    let mut folders: Vec<_> = folders.into_iter().collect();
    // Deepest first. REMOVEDIR only succeeds on empty folders.
    folders.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for folder in folders {
        let full = placement.from.join(&folder);
        if let (Some(parent), Some(name)) = (full.parent(), full.file_name()) {
            let _ = open_dir(parent)
                .and_then(|p| unlinkat(&p, name, AtFlags::REMOVEDIR).map_err(io::Error::from));
        }
    }
    kept
}

#[cfg(test)]
pub(crate) fn place_failing_at(plan: &Plan, at: usize) -> io::Result<Placement> {
    place_with(plan, &AtomicU64::new(0), |i| {
        if i == at {
            Err(io::Error::other("injected failure"))
        } else {
            Ok(())
        }
    })
}

#[cfg(test)]
pub(crate) fn copy_for_test(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
    name: &str,
) -> io::Result<()> {
    copy(source, meta, dir, name, &AtomicU64::new(0))
}

/// A copy interrupted after staging, as if the process died before publishing.
#[cfg(test)]
pub(crate) fn stage_for_test(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
) -> io::Result<String> {
    stage(source, meta, dir, &AtomicU64::new(0))
}
