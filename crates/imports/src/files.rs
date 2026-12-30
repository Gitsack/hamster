use rustix::fs::{AtFlags, Mode, OFlags, linkat, openat, unlinkat};
use std::{
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
};
use uuid::Uuid;

pub(super) const FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}

// Pin every component, including the configured roots. Never reopen a validated path.
pub(super) fn directory(path: &Path) -> io::Result<File> {
    let path = local(path);
    let relative = path.strip_prefix("/").map_err(|_| invalid())?;
    if relative.as_os_str().is_empty() {
        return Err(invalid());
    }
    let mut current = File::open("/")?;
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        current = openat(&current, name, FLAGS | OFlags::DIRECTORY, Mode::empty())?.into();
    }
    Ok(current)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    pub bytes: i64,
    pub(super) links: u64,
    src: (u64, u64, i64, i64),
    modified: (i64, i64),
    dest: (u64, u64),
}

impl Stamp {
    /// Tells whether a file changed since an earlier check. Without the device, whose
    /// number can differ after a restart or a new mount.
    pub(super) fn fingerprint(&self) -> String {
        let (_, inode, changed, nanos) = self.src;
        let (modified, part) = self.modified;
        format!("{inode}:{changed}.{nanos}:{modified}.{part}:{}", self.bytes)
    }
    /// The same for every name of one file.
    pub(super) fn inode(&self) -> String {
        format!("{}:{}", self.src.0, self.src.1)
    }
    pub(super) fn modified(&self) -> i64 {
        self.modified.0
    }
}

pub(super) fn inspect(source: &File, dir: &File) -> io::Result<Stamp> {
    let s = source.metadata()?;
    let d = dir.metadata()?;
    if !s.is_file() || s.len() == 0 {
        return Err(invalid());
    }
    Ok(Stamp {
        bytes: s.len().try_into().map_err(|_| invalid())?,
        links: s.nlink(),
        src: (s.dev(), s.ino(), s.ctime(), s.ctime_nsec()),
        modified: (s.mtime(), s.mtime_nsec()),
        dest: (d.dev(), d.ino()),
    })
}

pub struct Pair {
    source: File,
    dir: File,
    pub name: String,
    pub stamp: Stamp,
}

fn relative_name(name: &str, season: Option<&super::Season>) -> io::Result<String> {
    let Some((title, year, number)) = season else {
        return Ok(name.to_owned());
    };
    let title = title.replace(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c), "_");
    let title = title.trim_matches([' ', '.']);
    if title.is_empty() || *number < 0 {
        return Err(invalid());
    }
    let show = match year {
        Some(year) => format!("{title} ({year})"),
        None => title.to_owned(),
    };
    if show.len() > 255 {
        return Err(invalid());
    }
    Ok(format!("{show}/Season {number:02}/{name}"))
}

// Stage at the pinned library root. Walk the destination one component at a
// time and only create missing folders when publishing a confirmed import.
fn destination(root: &File, relative: &str, create: bool) -> io::Result<File> {
    let mut dir = root.try_clone()?;
    let parent = Path::new(relative).parent().ok_or_else(invalid)?;
    for part in parent.components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        let open = || openat(&dir, name, FLAGS | OFlags::DIRECTORY, Mode::empty());
        dir = match open() {
            Err(rustix::io::Errno::NOENT) if create => {
                match rustix::fs::mkdirat(&dir, name, Mode::from_raw_mode(0o775)) {
                    Ok(()) => dir.sync_all()?,
                    Err(rustix::io::Errno::EXIST) => (),
                    Err(e) => return Err(e.into()),
                }
                open()?
            }
            result => result?,
        }
        .into();
    }
    Ok(dir)
}

pub(super) fn open(
    downloads: &Path,
    media: &Path,
    path: &Path,
    dest: &Path,
    filename: Option<&str>,
    season: Option<&super::Season>,
) -> io::Result<Pair> {
    if downloads.starts_with(media)
        || local(downloads).starts_with(local(dest))
        || local(dest).starts_with(local(downloads))
        || media.starts_with(downloads)
        || !path.starts_with(downloads)
        || !dest.starts_with(media)
    {
        return Err(invalid());
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(invalid)?;
    if name.starts_with('.') || name.chars().any(|c| c.is_control() || c == '\\') {
        return Err(invalid());
    }
    let parent = directory(path.parent().ok_or_else(invalid)?)?;
    let source: File = openat(&parent, name, FLAGS, Mode::empty())?.into();
    let name = filename.unwrap_or(name);
    if name.is_empty()
        || name.starts_with('.')
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err(invalid());
    }
    let dir = directory(dest)?;
    let relative = relative_name(name, season)?;
    if local(&dest.join(&relative)) != local(dest).join(&relative) {
        return Err(invalid());
    }
    match destination(&dir, &relative, false).and_then(|parent| {
        rustix::fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into)
    }) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
    }
    let stamp = inspect(&source, &dir)?;
    Ok(Pair {
        source,
        dir,
        name: relative,
        stamp,
    })
}

// Inspect a registered root without opening any writable descriptors.
pub fn existing(media: &Path, root: &Path, relative: &Path) -> io::Result<Stamp> {
    if !root.starts_with(media)
        || !root.is_absolute()
        || relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        || relative.to_str().is_none_or(|s| {
            s.split('/').any(|p| {
                p.is_empty() || p.starts_with('.') || p.chars().any(|c| c.is_control() || c == '\\')
            })
        })
    {
        return Err(invalid());
    }
    let dir = directory(root)?;
    let parent = directory(&root.join(relative.parent().ok_or_else(invalid)?))?;
    let file: File = openat(
        &parent,
        relative.file_name().ok_or_else(invalid)?,
        FLAGS,
        Mode::empty(),
    )?
    .into();
    inspect(&file, &dir)
}

pub struct Staged {
    linked: Option<Stamp>,
    dir: File,
    out: File,
    tmp: String,
    pub name: String,
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.owns_temporary_name().is_ok() {
            let _ = unlinkat(&self.dir, self.tmp.as_str(), AtFlags::empty());
        }
    }
}

impl Staged {
    fn owns_temporary_name(&self) -> io::Result<()> {
        let file: File = openat(&self.dir, self.tmp.as_str(), FLAGS, Mode::empty())?.into();
        let actual = file.metadata()?;
        let expected = self.out.metadata()?;
        if (actual.dev(), actual.ino()) != (expected.dev(), expected.ino()) {
            return Err(invalid());
        }
        Ok(())
    }

    // Atomic no-clobber publish. Unlink only the temporary name, never the download.
    pub fn publish(&self, root: &Path, bytes: i64) -> io::Result<()> {
        // A mount or directory may have been replaced during a long copy.
        let current = directory(root)?.metadata()?;
        let original = self.dir.metadata()?;
        if (current.dev(), current.ino()) != (original.dev(), original.ino())
            || self.out.metadata()?.len() != bytes as u64
        {
            return Err(invalid());
        }
        if let Some(expected) = &self.linked
            && &inspect(&self.out, &self.dir)? != expected
        {
            return Err(invalid());
        }
        self.owns_temporary_name()?;
        let dir = destination(&self.dir, &self.name, true)?;
        let name = Path::new(&self.name).file_name().ok_or_else(invalid)?;
        linkat(&self.dir, self.tmp.as_str(), &dir, name, AtFlags::empty())?;
        dir.sync_all()
    }
}

impl Pair {
    pub(super) fn settled(&self) -> bool {
        self.source.metadata().is_ok_and(|s| {
            s.nlink() == 1
                && s.modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() >= 60)
        })
    }
    pub fn stage(self) -> io::Result<Staged> {
        let tmp = format!(".hamster-{}.part", Uuid::new_v4());
        let out: File = openat(
            &self.dir,
            tmp.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR | Mode::RGRP,
        )?
        .into();
        let mut staged = Staged {
            linked: None,
            out,
            dir: self.dir,
            tmp,
            name: self.name,
        };
        let size = self.stamp.bytes as u64;
        if io::copy(&mut (&self.source).take(size), &mut staged.out)? != size
            || inspect(&self.source, &staged.dir)? != self.stamp
        {
            return Err(invalid());
        }
        staged.out.sync_all()?;
        Ok(staged)
    }
}

impl Pair {
    pub(super) fn can_link(&self) -> bool {
        self.stamp.src.0 == self.stamp.dest.0 && self.settled()
    }

    // Only link a single settled file. Bind both names to the descriptor
    // inspected at preview, then publish through the ordinary no-clobber path.
    pub(super) fn stage_link(self, path: &Path) -> io::Result<Staged> {
        if !self.can_link() {
            return Err(invalid());
        }
        let parent = directory(path.parent().ok_or_else(invalid)?)?;
        let source = path.file_name().ok_or_else(invalid)?;
        let current: File = openat(&parent, source, FLAGS, Mode::empty())?.into();
        if inspect(&current, &self.dir)? != self.stamp {
            return Err(invalid());
        }
        let tmp = format!(".hamster-{}.part", Uuid::new_v4());
        linkat(&parent, source, &self.dir, tmp.as_str(), AtFlags::empty())?;
        let mut staged = Staged {
            linked: None,
            dir: self.dir,
            out: self.source,
            tmp,
            name: self.name,
        };
        staged.owns_temporary_name()?;
        let linked = inspect(&staged.out, &staged.dir)?;
        if linked.links != 2 || linked.modified != self.stamp.modified {
            return Err(invalid());
        }
        staged.linked = Some(linked);
        Ok(staged)
    }
}

// Move retires the download name only AFTER its verified second name and
// database record are durable. No copying over or replacing an existing path.
pub(super) fn finish_move(
    path: &Path,
    root: &Path,
    library: &Path,
    stamp: &Stamp,
) -> io::Result<()> {
    use rustix::fs::{RenameFlags, renameat_with};
    let parent = directory(path.parent().ok_or_else(invalid)?)?;
    let root = directory(root)?;
    let dest = directory(library.parent().ok_or_else(invalid)?)?;
    let src = path.file_name().ok_or_else(invalid)?;
    let name = library.file_name().ok_or_else(invalid)?;
    let check = |entry: &std::ffi::OsStr| -> io::Result<()> {
        for (dir, leaf) in [(&parent, entry), (&dest, name)] {
            let file: File = openat(dir, leaf, FLAGS, Mode::empty())?.into();
            let now = inspect(&file, &root)?;
            if now.links != 2
                || now.modified != stamp.modified
                || (now.src.0, now.src.1, now.bytes, now.dest)
                    != (stamp.src.0, stamp.src.1, stamp.bytes, stamp.dest)
            {
                return Err(invalid());
            }
        }
        Ok(())
    };
    check(src)?;
    let temp = format!(".hamster-{}.moving", Uuid::new_v4());
    let hidden = std::ffi::OsStr::new(&temp);
    renameat_with(&parent, src, &parent, hidden, RenameFlags::NOREPLACE)?;
    if let Err(e) =
        check(hidden).and_then(|_| unlinkat(&parent, hidden, AtFlags::empty()).map_err(Into::into))
    {
        if renameat_with(&parent, hidden, &parent, src, RenameFlags::NOREPLACE).is_err() {
            tracing::error!(temporary=%temp,"Check staged move in download folder");
        }
        return Err(e);
    }
    parent.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn season_folders_are_safe_and_only_created_on_publish() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        let src = base.join("incoming");
        let dst = base.join("library");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        let path = src.join("special.mkv");
        fs::write(&path, "video").unwrap();
        let season = ("...A/B: Test".into(), Some(2026), 0);
        let pair = open(&src, &dst, &path, &dst, None, Some(&season)).unwrap();
        assert_eq!(pair.name, "A_B_ Test (2026)/Season 00/special.mkv");
        let show = dst.join("A_B_ Test (2026)");
        let file = dst.join(&pair.name);
        let staged = pair.stage().unwrap();
        assert!(!show.exists());
        fs::create_dir(&show).unwrap();
        let outside = base.join("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, show.join("Season 00")).unwrap();
        assert!(staged.publish(&dst, 5).is_err());
        assert!(open(&src, &dst, &path, &dst, None, Some(&season)).is_err());
        assert!(!outside.join("special.mkv").exists());
        fs::remove_file(show.join("Season 00")).unwrap();
        staged.publish(&dst, 5).unwrap();
        drop(staged);
        assert_eq!(fs::read(&file).unwrap(), b"video");
        assert!(open(&src, &dst, &path, &dst, None, Some(&season)).is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn refuses_escapes_and_preserves_a_racing_destination() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        let src = base.join("incoming");
        let dst = base.join("library");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        let path = src.join("movie.mp4");
        fs::write(&path, "source").unwrap();
        symlink(&path, src.join("link.mp4")).unwrap();
        symlink(&src, dst.join("linked")).unwrap();
        for other in [
            src.join("link.mp4"),
            src.join("../incoming/movie.mp4"),
            base.join("other"),
        ] {
            assert!(open(&src, &dst, &other, &dst, None, None).is_err());
        }
        assert!(open(&src, &dst, &path, &dst.join("linked"), None, None).is_err());
        assert!(existing(&dst, &dst, Path::new("linked/movie.mp4")).is_err());
        assert!(existing(&dst, &dst, Path::new("../incoming/movie.mp4")).is_err());
        assert!(existing(&dst, &src, Path::new("movie.mp4")).is_err());
        assert!(existing(&src, &src, Path::new("link.mp4")).is_err());
        let staged = open(&src, &dst, &path, &dst, None, None)
            .unwrap()
            .stage()
            .unwrap();
        let temporary = dst.join(&staged.tmp);
        fs::remove_file(&temporary).unwrap();
        symlink(&path, &temporary).unwrap();
        assert!(staged.publish(&dst, 6).is_err());
        drop(staged);
        assert!(temporary.is_symlink());
        fs::remove_file(temporary).unwrap();
        let staged = open(&src, &dst, &path, &dst, None, None)
            .unwrap()
            .stage()
            .unwrap();
        assert!(staged.publish(&src, 6).is_err());
        let dest = dst.join("movie.mp4");
        fs::write(&dest, "existing").unwrap();
        assert_eq!(
            staged.publish(&dst, 6).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        drop(staged);
        assert_eq!(fs::read_to_string(dest).unwrap(), "existing");
        assert_eq!(fs::read_to_string(path).unwrap(), "source");
        assert_eq!(fs::read_dir(dst).unwrap().count(), 2);
        fs::remove_dir_all(base).unwrap();
    }
}

// Preserve logical paths in the database, previews and download inventory.
pub(super) fn local(path: &Path) -> std::path::PathBuf {
    mapped(path, &std::env::var("SERVICE_PATH_MAP").unwrap_or_default())
}

fn mapped(path: &Path, rules: &str) -> std::path::PathBuf {
    rules
        .split(',')
        .filter_map(|entry| {
            let (from, to) = entry.split_once(':')?;
            let (from, to) = (Path::new(from.trim()), Path::new(to.trim()));
            if ![from, to].iter().all(|p| {
                p.is_absolute()
                    && p.parent().is_some()
                    && !p.components().any(|c| c == Component::ParentDir)
            }) {
                return None;
            }
            let suffix = path.strip_prefix(from).ok()?;
            Some((from.components().count(), to.join(suffix)))
        })
        .max_by_key(|(len, _)| *len)
        .map_or_else(|| path.to_owned(), |(_, path)| path)
}

#[test]
fn maps_longest_complete_prefix() {
    let rules = "/downloads:/mnt/nas/download,/downloads/tv:/mnt/shows";
    assert_eq!(
        mapped(Path::new("/downloads/tv/one"), rules),
        Path::new("/mnt/shows/one")
    );
    assert_eq!(
        mapped(Path::new("/downloads"), rules),
        Path::new("/mnt/nas/download")
    );
    assert_eq!(
        mapped(Path::new("/downloads2"), rules),
        Path::new("/downloads2")
    );
}
