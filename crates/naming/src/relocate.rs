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
//!
//! Every file in the new folder is created by the move itself. A file that
//! already has a target name there, whoever put it there, blocks the move:
//! it is never reused, replaced or removed.
use rustix::{
    fs::{
        AtFlags, Mode, OFlags, RenameFlags, fstatvfs, linkat, mkdirat, openat, renameat_with,
        statat, unlinkat,
    },
    io::Errno,
};
use std::{
    collections::HashSet,
    fs::{File, FileTimes},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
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

/// A new copy kept because its original disappeared while it was placed.
#[derive(Debug)]
pub struct Kept(pub String);
impl std::fmt::Display for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{} stays in the new folder because its original disappeared during the move.",
            self.0
        )
    }
}
impl std::error::Error for Kept {}
/// The path a failed move kept in the new folder, if any.
pub fn kept(e: &io::Error) -> Option<&str> {
    e.get_ref()?.downcast_ref::<Kept>().map(|k| k.0.as_str())
}

/// A move that failed partway, with the new names its rollback had to keep.
#[derive(Debug)]
pub struct Partial {
    pub error: io::Error,
    pub kept: Vec<String>,
}
impl std::fmt::Display for Partial {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{}. The new folder keeps {} file(s) that could not be removed safely: {}",
            self.error,
            self.kept.len(),
            self.kept.join(", ")
        )
    }
}
impl std::error::Error for Partial {}
/// The new names a failed move kept, if any. Never dropped silently.
pub fn kept_after(e: &io::Error) -> Option<&[String]> {
    e.get_ref()?
        .downcast_ref::<Partial>()
        .map(|p| p.kept.as_slice())
}
fn partial(error: io::Error, kept: Vec<String>) -> io::Error {
    if kept.is_empty() {
        return error;
    }
    tracing::warn!(?kept, %error, "a failed move kept files in the new folder");
    io::Error::new(error.kind(), Partial { error, kept })
}

/// Device and inode of an open directory.
fn dir_id(dir: &File) -> io::Result<(u64, u64)> {
    let meta = dir.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "The move was cancelled.")
}

/// How a running move reports progress and learns that it should stop.
#[derive(Clone, Copy)]
pub struct Control<'a> {
    /// Files placed, bytes copied and syncs done. A caller watching it can
    /// tell a long copy from stalled storage.
    pub progress: &'a AtomicU64,
    /// Checked before every file and every copied chunk.
    pub cancel: &'a AtomicBool,
}
impl Control<'_> {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        Ok(())
    }
    fn tick(&self, n: u64) {
        self.progress.fetch_add(n, Ordering::Relaxed);
    }
}

/// Sync a copy to disk after this many bytes, so the final sync stays short.
const SYNC_EVERY: u64 = 256 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    /// Test stand-in for a file system without hard links.
    pub(crate) static NO_HARD_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Test stand-in for a folder sync that fails.
    pub(crate) static FAIL_DIR_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Runs between copying a file and giving the copy its name.
    pub(crate) static AFTER_COPY: std::cell::RefCell<Option<Box<dyn Fn()>>> =
        const { std::cell::RefCell::new(None) };
    /// Folders synced so far, by path.
    pub(crate) static SYNCED: std::cell::RefCell<Vec<PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// An error the visibility check gets instead of looking.
    pub(crate) static STAT_ERROR: std::cell::Cell<Option<Errno>> = const { std::cell::Cell::new(None) };
    /// Test stand-in for mergerfs and NFS, which reject a rename that may not replace.
    pub(crate) static NO_NOREPLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Errors for the next unlinks of the rename fallback, as NFS can report
    /// them: `false` when the unlink did not happen, `true` when it did.
    pub(crate) static UNLINK_ERRORS: std::cell::RefCell<std::collections::VecDeque<Option<bool>>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// The unlink in the rename fallback. Tests can make it report an error.
fn unlink_old(dir: &File, name: &str) -> Result<(), Errno> {
    #[cfg(test)]
    if let Some(Some(happened)) = UNLINK_ERRORS.with_borrow_mut(|e| e.pop_front()) {
        if happened {
            unlinkat(dir, name, AtFlags::empty())?;
        }
        return Err(Errno::IO);
    }
    unlinkat(dir, name, AtFlags::empty())
}

/// statat for the visibility checks. Tests can inject an error.
fn stat_at(dir: &File, name: &str) -> Result<(), Errno> {
    #[cfg(test)]
    if let Some(e) = STAT_ERROR.get() {
        return Err(e);
    }
    statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map(|_| ())
}

/// A rename that never replaces. Tests can make it unsupported.
fn rename_noreplace(from_dir: &File, from: &str, to_dir: &File, to: &str) -> Result<(), Errno> {
    #[cfg(test)]
    if NO_NOREPLACE.get() {
        return Err(Errno::INVAL);
    }
    renameat_with(from_dir, from, to_dir, to, RenameFlags::NOREPLACE)
}

/// Test stand-in for a union file system such as mergerfs or overlayfs: the
/// first folder is a view that also shows every entry of the second, a
/// member disk. The test keeps separate inodes in each, as FUSE reports its
/// own, and a name change in one is mirrored to every view of that storage.
#[cfg(test)]
pub(crate) static POOLS: std::sync::Mutex<Vec<(PathBuf, PathBuf)>> =
    std::sync::Mutex::new(Vec::new());

/// Every other path that names the same storage as `path` in the test pools.
#[cfg(test)]
pub(crate) fn twins(path: &Path) -> Vec<PathBuf> {
    let pools = POOLS.lock().unwrap().clone();
    let mut seen = vec![path.to_owned()];
    let mut next = 0;
    while next < seen.len() {
        let here = seen[next].clone();
        next += 1;
        for (view, member) in &pools {
            for (a, b) in [(view, member), (member, view)] {
                if let Ok(rest) = here.strip_prefix(a) {
                    let there = b.join(rest);
                    if !seen.contains(&there) {
                        seen.push(there);
                    }
                }
            }
        }
    }
    seen.split_off(1)
}

/// Mirror an unlink or rename of `path` (to `to`) to its twins.
#[cfg(test)]
pub(crate) fn mirror(path: &Path, to: Option<&Path>) {
    for twin in twins(path) {
        match to {
            None => {
                let _ = std::fs::remove_file(&twin);
            }
            Some(to) => {
                let (Some(dir), Some(name)) = (twin.parent(), to.file_name()) else {
                    continue;
                };
                let _ = std::fs::rename(&twin, dir.join(name));
            }
        }
    }
}

/// Whether `name`, an entry of the new folder's `parents`, also shows up in
/// the old folder's `parents`. A union file system (a mergerfs pool over the
/// disk the new folder lives on) does that. Unlinking the pool's name would
/// then delete the copy as well, so such folders count as one.
fn shows_through(from: &Path, old_dir: &File, to: &Path, parents: &[&str], name: &str) -> bool {
    let _ = to;
    // Only "not found" means not visible. Any other answer is no proof.
    let visible = !matches!(stat_at(old_dir, name), Err(Errno::NOENT));
    #[cfg(test)]
    let visible = visible
        || POOLS.lock().unwrap().iter().any(|(pool, member)| {
            from.strip_prefix(pool).is_ok_and(|rest| {
                let mut path = member.join(rest);
                path.extend(parents);
                to.starts_with(member) && path.join(name).exists()
            })
        });
    #[cfg(not(test))]
    let _ = (from, parents);
    visible
}

/// Probe with a hidden file in the new folder whether the old folder shows it.
/// A folder that takes no probe cannot be told apart from the old one, so it
/// counts as the same: a read-only second view of a disk looks just like that.
fn pooled(from: &Path, old: &File, to: &Path, new: &File) -> bool {
    let probe = format!(".hamster-probe-{}.part", Uuid::new_v4());
    let created = openat(
        new,
        &probe,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    );
    if created.is_err() {
        return true;
    }
    let seen = shows_through(from, old, to, &[], &probe);
    let _ = unlinkat(new, &probe, AtFlags::empty());
    seen
}

fn sync_dir(dir: &File, path: &Path) -> io::Result<()> {
    #[cfg(test)]
    {
        if FAIL_DIR_SYNC.get() {
            return Err(io::Error::other("injected folder sync failure"));
        }
        SYNCED.with_borrow_mut(|synced| synced.push(path.to_owned()));
    }
    #[cfg(not(test))]
    let _ = path;
    dir.sync_all()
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
/// Device, inode, size and modification time. Not ctime: linking a second
/// name to an inode changes its ctime, so two names of one file would look
/// changed after the first was moved.
struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    modified: (i64, i64),
}
impl Identity {
    fn of(meta: &std::fs::Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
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
    /// Something already has this name under the new folder: a copy left by
    /// an interrupted move, the user's own file or another view of the same
    /// file. It is never reused, replaced or removed, so the move is refused.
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
    /// Bytes kept free on the new folder's file system after copying.
    pub reserve: u64,
}
impl Plan {
    /// Whether the new folder can take the copies. Hard links need no space.
    pub fn fits(&self) -> bool {
        !self.cross_device || self.bytes().saturating_add(self.reserve) <= self.free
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
    let mut same_folder = dir_id(&old)? == dir_id(&new)? || pooled(from, &old, to, &new);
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
        let look = |dir: Option<File>| match dir {
            Some(dir) => regular(&dir, name).map(|f| f.map(|(_, m)| m)),
            None => Ok(None),
        };
        let (source, target) = match (look(old_dir), look(new_dir)) {
            (Ok(source), Ok(target)) => (source, target),
            // A symlinked or otherwise odd cover is simply left where it is.
            _ if optional => continue,
            (Err(e), _) | (_, Err(e)) => return Err(e),
        };
        let source_id = source.as_ref().map(Identity::of);
        let target_id = target.as_ref().map(Identity::of);
        let status = match (source_id, target_id) {
            (None, None) => Status::Missing,
            (_, Some(_)) => Status::Conflict,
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
        reserve: RESERVE,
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
    /// Files this move created in the new folder, and nothing else.
    placed: Vec<Placed>,
    created: Vec<PathBuf>,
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
/// Each new folder's entry is synced in its parent, so a crash cannot lose a
/// folder whose files were synced. The deepest one is synced with its file.
fn make_dirs(root: &Path, parts: &[&str], created: &mut Vec<PathBuf>) -> io::Result<File> {
    let mut dir = open_dir(root)?;
    let mut path = root.to_owned();
    for name in parts {
        let parent = path.clone();
        path.push(name);
        match mkdirat(&dir, *name, Mode::from_raw_mode(0o777)) {
            Ok(()) => {
                created.push(path.clone());
                sync_dir(&dir, &parent)?;
            }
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
    control: Control,
    reserve: u64,
) -> io::Result<String> {
    if available(dir)? < meta.len().saturating_add(reserve) {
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
        let (mut written, mut unsynced) = (0u64, 0u64);
        loop {
            control.check()?;
            let n = source.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            target.write_all(&buffer[..n])?;
            written += n as u64;
            unsynced += n as u64;
            control.tick(n as u64);
            // Flush as we go: one sync of a whole film can outlast the stall limit.
            if unsynced >= SYNC_EVERY {
                target.sync_data()?;
                unsynced = 0;
                control.tick(1);
            }
        }
        if written != meta.len() {
            return Err(changed());
        }
        target.set_times(FileTimes::new().set_modified(meta.modified()?))?;
        target.sync_all()
    })();
    if let Err(e) = result {
        discard(dir, &temp);
        return Err(e);
    }
    Ok(temp)
}

/// Give a staged copy its real name. linkat never replaces an existing entry.
/// The caller syncs the folder, and removes the name again if that fails.
/// FAT, exFAT and many shares have no hard links: those get a rename that
/// refuses to replace instead. Without either, the copy is not placed.
fn publish(dir: &File, temp: &str, name: &str) -> io::Result<()> {
    let placed = match link_at(dir, temp, dir, name) {
        Err(Errno::PERM | Errno::NOTSUP | Errno::MLINK | Errno::NOSYS) => {
            rename_noreplace(dir, temp, dir, name)
        }
        linked => linked,
    };
    discard(dir, temp);
    match placed {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(e) => Err(e.into()),
    }
}

/// Rename without replacing, mirrored in the test pools. mergerfs and NFS
/// reject such a rename: there the name is hard-linked to its new name and
/// then unlinked, which never replaces either. With neither, it fails and
/// the caller keeps the file.
///
/// NFS can report an error for an unlink that did happen, so a failed unlink
/// is checked, never answered by removing the new name blindly: that name may
/// be the only one left. When restoring, the new name is the real one and is
/// never removed; a hidden extra name is harmless and stays.
fn rename_aside(
    dir: &File,
    root: &Path,
    path: &str,
    from: &str,
    to: &str,
    restoring: bool,
) -> io::Result<()> {
    match rename_noreplace(dir, from, dir, to) {
        Ok(()) => (),
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {
            link_at(dir, from, dir, to)?;
            let file = |name: &str| match regular(dir, name) {
                Ok(Some((_, meta))) => Some(Identity::of(&meta)),
                _ => None,
            };
            let linked = file(to);
            // Only once both names are the same regular file may the old one go.
            if !matches!((file(from), linked), (Some(a), Some(b)) if a.same_file(&b)) {
                tracing::warn!(
                    path,
                    from,
                    to,
                    "a hard link was not the same file, both names kept"
                );
                return Err(changed());
            }
            if let Err(e) = unlink_old(dir, from) {
                match file(from) {
                    // It did happen: the file now has only its new name.
                    None => (),
                    // It did not: the old name is intact. Remove the extra
                    // name, unless it is the real name being restored.
                    Some(old) if linked.is_some_and(|l| l.same_file(&old)) => {
                        if !restoring {
                            let _ = unlinkat(dir, to, AtFlags::empty());
                        } else {
                            tracing::warn!(
                                path,
                                from,
                                "kept a hidden extra name after a failed unlink"
                            );
                        }
                        return Err(e.into());
                    }
                    // Something else has the old name now: keep everything.
                    Some(_) => return Err(e.into()),
                }
            }
        }
        Err(e) => return Err(e.into()),
    }
    #[cfg(test)]
    {
        let here = root.join(path);
        let parent = here.parent().unwrap_or(root);
        mirror(&parent.join(from), Some(&parent.join(to)));
    }
    #[cfg(not(test))]
    let _ = (root, path);
    Ok(())
}

/// Remove a staged copy this move wrote.
fn discard(dir: &File, temp: &str) {
    let _ = unlinkat(dir, temp, AtFlags::empty());
}

/// The new folder already has this name. Never replaced, reused or removed.
fn exists(path: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{path} already exists in the new folder"),
    )
}

#[cfg(test)]
fn copy(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
    name: &str,
    control: Control,
    reserve: u64,
) -> io::Result<()> {
    let temp = stage(source, meta, dir, control, reserve)?;
    #[cfg(test)]
    AFTER_COPY.with_borrow(|hook| hook.as_ref().map(|f| f()));
    publish(dir, &temp, name)
}

fn link(source_dir: &File, name: &str, target_dir: &File) -> Result<(), Errno> {
    link_at(source_dir, name, target_dir, name)
}

/// linkat, which never replaces an entry. Tests can switch hard links off.
fn link_at(from: &File, old: &str, to: &File, new: &str) -> Result<(), Errno> {
    #[cfg(test)]
    if NO_HARD_LINKS.get() {
        return Err(Errno::PERM);
    }
    linkat(from, old, to, new, AtFlags::empty())
}

fn place_one(
    plan: &Plan,
    item: &Item,
    created: &mut Vec<PathBuf>,
    control: Control,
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
    let copied = match link(&source_dir, name, &target_dir) {
        Ok(()) => false,
        Err(Errno::EXIST) => return Err(exists(&item.path)),
        // Other devices, and file systems without hard links (FAT, many shares).
        Err(Errno::XDEV | Errno::PERM | Errno::NOTSUP | Errno::MLINK | Errno::NOSYS) => {
            let temp = stage(&mut source, &meta, &target_dir, control, plan.reserve)?;
            #[cfg(test)]
            AFTER_COPY.with_borrow(|hook| hook.as_ref().map(|f| f()));
            // The copy's random name showing up in the old folder means both
            // paths are one storage, such as a pool and one of its disks.
            if shows_through(&plan.from, &source_dir, &plan.to, &parents, &temp) {
                discard(&target_dir, &temp);
                return Err(same_folder());
            }
            // An edit while copying would leave a mix of old and new content.
            if Identity::of(&source.metadata()?) != expected {
                discard(&target_dir, &temp);
                return Err(changed());
            }
            publish(&target_dir, &temp, name).map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    exists(&item.path)
                } else {
                    e
                }
            })?;
            true
        }
        Err(e) => return Err(e.into()),
    };
    // The new name exists now, and this move made it. Any failure from here
    // on removes it again while the original is still there. Without the
    // original the new name may be the only copy left: it stays.
    let finish = || {
        let target = regular(&target_dir, name)?.ok_or_else(changed)?.1;
        let placed = Placed {
            path: item.path.clone(),
            source: expected,
            target: Identity::of(&target),
            copied,
        };
        if placed.target.same_file(&expected) == copied || target.len() != expected.size {
            return Err(changed());
        }
        let mut here = plan.to.clone();
        here.extend(&parents);
        sync_dir(&target_dir, &here)?;
        Ok(placed)
    };
    finish().map_err(|e| {
        if holds(&plan.from, &item.path, &expected) {
            let _ = unlinkat(&target_dir, name, AtFlags::empty());
            e
        } else {
            tracing::warn!(path = item.path, %e, "kept a new copy whose original is gone");
            io::Error::other(Kept(item.path.clone()))
        }
    })
}

/// Put every movable file at its destination, or change nothing.
pub fn place(plan: &Plan) -> io::Result<Placement> {
    let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
    place_watched(
        plan,
        Control {
            progress: &progress,
            cancel: &cancel,
        },
    )
}

/// Like [`place`], reporting progress and stopping early once cancelled.
/// A cancelled move removes what it placed before it returns.
pub fn place_watched(plan: &Plan, control: Control) -> io::Result<Placement> {
    place_with(plan, control, |_| Ok(()))
}

fn place_with(
    plan: &Plan,
    control: Control,
    before: impl Fn(usize) -> io::Result<()>,
) -> io::Result<Placement> {
    if plan.same_folder {
        return Err(same_folder());
    }
    if plan.from == plan.to {
        return Err(same_folder());
    }
    if let Some(first) = plan.conflicts().first() {
        return Err(exists(first));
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
    };
    for (i, item) in plan
        .items
        .iter()
        .filter(|i| i.status == Status::Move)
        .enumerate()
    {
        let next = before(i)
            .and_then(|_| control.check())
            .and_then(|_| place_one(plan, item, &mut placement.created, control));
        match next {
            Ok(placed) => {
                control.tick(1);
                placement.placed.push(placed)
            }
            Err(e) => {
                let kept = rollback(placement);
                return Err(partial(e, kept));
            }
        }
    }
    Ok(placement)
}

/// Remove `path` below `root`, but only once it is proven not to take the
/// other copy along: the name is first renamed aside, then the copy that
/// stays (`keep` below `other`) must still be there, be the same file and be
/// readable. A pool, overlay or any other view that ties the two together
/// fails that check, and the name is restored. Never unlink on doubt.
fn remove_verified(
    root: &Path,
    path: &str,
    expected: &Identity,
    exact: bool,
    other: &Path,
    keep: &Identity,
) -> io::Result<()> {
    let (parents, name) = split(path)?;
    let dir = find_dir(&open_dir(root)?, &parents)?.ok_or_else(changed)?;
    let (_, meta) = regular(&dir, name)?.ok_or_else(changed)?;
    let current = Identity::of(&meta);
    if !current.same_file(expected)
        || current.size != expected.size
        || (exact && current.modified != expected.modified)
    {
        return Err(changed());
    }
    let aside = format!(".hamster-check-{}.part", Uuid::new_v4());
    rename_aside(&dir, root, path, name, &aside, false)?;
    let still =
        matches!(regular(&dir, &aside), Ok(Some((_, m))) if Identity::of(&m).same_file(expected));
    if !still || !readable(other, path, keep) {
        if rename_aside(&dir, root, path, &aside, name, true).is_err() {
            tracing::error!(path, aside, "could not restore a file after a failed check");
        }
        return Err(changed());
    }
    unlinkat(&dir, aside.as_str(), AtFlags::empty())?;
    #[cfg(test)]
    {
        let mut here = root.to_owned();
        here.extend(&parents);
        mirror(&here.join(&aside), None);
    }
    dir.sync_all()
}

/// Whether `path` below `root` is `expected` and its data can be read.
fn readable(root: &Path, path: &str, expected: &Identity) -> bool {
    let Ok((parents, name)) = split(path) else {
        return false;
    };
    let Ok(Some(dir)) = open_dir(root).and_then(|r| find_dir(&r, &parents)) else {
        return false;
    };
    let Ok(Some((mut file, meta))) = regular(&dir, name) else {
        return false;
    };
    if !Identity::of(&meta).same_file(expected) || meta.len() != expected.size {
        return false;
    }
    // Both ends: a view that kept the name but lost the data fails here.
    let mut buffer = vec![0; 64 * 1024];
    let tail = meta.len().saturating_sub(buffer.len() as u64);
    use std::io::Seek;
    let head = file.read(&mut buffer).is_ok();
    head && file.seek(io::SeekFrom::Start(tail)).is_ok() && file.read(&mut buffer).is_ok()
}

/// Whether `path` below `root` is still the file `expected` names.
fn holds(root: &Path, path: &str, expected: &Identity) -> bool {
    let Ok((parents, name)) = split(path) else {
        return false;
    };
    let Ok(Some(dir)) = open_dir(root).and_then(|r| find_dir(&r, &parents)) else {
        return false;
    };
    matches!(regular(&dir, name), Ok(Some((_, meta)))
        if Identity::of(&meta).same_file(expected) && meta.len() == expected.size)
}

/// Undo `place`: remove placed files and the folders it created.
/// A new name only goes while the old name still holds the original, so
/// undoing never removes the last copy, whatever happened meanwhile.
/// Returns destination paths that were kept.
pub fn rollback(placement: Placement) -> Vec<String> {
    let mut kept = vec![];
    for placed in placement.placed.iter().rev() {
        if !holds(&placement.from, &placed.path, &placed.source)
            || remove_verified(
                &placement.to,
                &placed.path,
                &placed.target,
                false,
                &placement.from,
                &placed.source,
            )
            .is_err()
        {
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
    for placed in &placement.placed {
        // Never unlink unless the new name is a separate entry in another
        // directory that still holds the placed file.
        if !separate(&placement, placed) {
            kept.push(placed.path.clone());
            continue;
        }
        // A hard link must still be the placed file. A copy's original must be unchanged.
        let (expected, exact) = if placed.copied {
            (&placed.source, true)
        } else {
            (&placed.target, false)
        };
        let ok = remove_verified(
            &placement.from,
            &placed.path,
            expected,
            exact,
            &placement.to,
            &placed.target,
        );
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
    let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
    place_with(
        plan,
        Control {
            progress: &progress,
            cancel: &cancel,
        },
        |i| {
            if i == at {
                Err(io::Error::other("injected failure"))
            } else {
                Ok(())
            }
        },
    )
}

#[cfg(test)]
pub(crate) fn copy_for_test(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
    name: &str,
) -> io::Result<()> {
    let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
    let control = Control {
        progress: &progress,
        cancel: &cancel,
    };
    copy(source, meta, dir, name, control, RESERVE)
}

/// A copy interrupted after staging, as if the process died before publishing.
#[cfg(test)]
pub(crate) fn stage_for_test(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
) -> io::Result<String> {
    let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
    stage(
        source,
        meta,
        dir,
        Control {
            progress: &progress,
            cancel: &cancel,
        },
        RESERVE,
    )
}

#[cfg(test)]
pub(crate) fn stage_with_for_test(
    source: &mut File,
    meta: &std::fs::Metadata,
    dir: &File,
    control: Control,
) -> io::Result<String> {
    stage(source, meta, dir, control, RESERVE)
}
