use rustix::fs::{AtFlags, Mode, OFlags, linkat, openat, statat, unlinkat};
use std::{
    fs::File,
    io,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}
const FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOFOLLOW);
fn directory(path: &Path) -> io::Result<File> {
    let mut dir = File::open("/")?;
    for part in path.strip_prefix("/").map_err(|_| invalid())?.components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        dir = openat(&dir, name, FLAGS | OFlags::DIRECTORY, Mode::empty())?.into();
    }
    Ok(dir)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    pub inode: (u64, u64),
    changed: (i64, i64),
    directory: (u64, u64),
}
pub struct Pair {
    directory: PathBuf,
    dir: File,
    old: String,
    new: String,
    pub stamp: Stamp,
}

fn regular(dir: &File, name: &str) -> io::Result<std::fs::Metadata> {
    let file: File = openat(dir, name, FLAGS, Mode::empty())?.into();
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(invalid());
    }
    Ok(meta)
}

pub fn inspect(media: &Path, root: &Path, path: &str, new: &str) -> io::Result<Pair> {
    if !media.is_absolute()
        || media.parent().is_none()
        || !root.starts_with(media)
        || path.split('/').any(|p| {
            p.is_empty()
                || p.starts_with('.')
                || p.contains('\\')
                || p.chars().any(char::is_control)
        })
        || new.is_empty()
        || new.len() > 255
        || new.starts_with('.')
        || new.contains(['/', '\\'])
        || new.chars().any(char::is_control)
    {
        return Err(invalid());
    }
    let old = path.rsplit('/').next().ok_or_else(invalid)?;
    let parent_path = root.join(Path::new(path).parent().ok_or_else(invalid)?);
    let dir = directory(&parent_path)?;
    let parent = dir.metadata()?;
    let source = regular(&dir, old)?;
    if new != old {
        match statat(&dir, new, AtFlags::SYMLINK_NOFOLLOW) {
            Err(rustix::io::Errno::NOENT) => (),
            Err(e) => return Err(e.into()),
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        }
    }
    Ok(Pair {
        directory: parent_path,
        dir,
        old: old.into(),
        new: new.into(),
        stamp: Stamp {
            inode: (source.dev(), source.ino()),
            changed: (source.ctime(), source.ctime_nsec()),
            directory: (parent.dev(), parent.ino()),
        },
    })
}

impl Pair {
    fn check_directory(&self) -> io::Result<()> {
        let dir = directory(&self.directory)?.metadata()?;
        if (dir.dev(), dir.ino()) != self.stamp.directory {
            return Err(invalid());
        }
        Ok(())
    }

    // Do not follow a swapped source. linkat never replaces an existing entry.
    fn stage(&self) -> io::Result<()> {
        self.check_directory()?;
        let meta = regular(&self.dir, &self.old)?;
        if (meta.dev(), meta.ino()) != self.stamp.inode
            || (meta.ctime(), meta.ctime_nsec()) != self.stamp.changed
        {
            return Err(invalid());
        }
        linkat(
            &self.dir,
            self.old.as_str(),
            &self.dir,
            self.new.as_str(),
            AtFlags::empty(),
        )?;
        if let Err(error) = self.both_names().and_then(|_| self.dir.sync_all()) {
            let _ = self.remove(&self.new);
            return Err(error);
        }
        Ok(())
    }

    fn both_names(&self) -> io::Result<()> {
        self.check_directory()?;
        for name in [&self.old, &self.new] {
            let meta = regular(&self.dir, name)?;
            if (meta.dev(), meta.ino()) != self.stamp.inode || meta.nlink() < 2 {
                return Err(invalid());
            }
        }
        Ok(())
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        self.both_names()?;
        unlinkat(&self.dir, name, AtFlags::empty())?;
        self.dir.sync_all()
    }
}

// Do all potentially slow disk work outside the async runtime. Until the
// database acknowledges commit, the original directory entries stay intact.
pub fn publish(pairs: Vec<Pair>) -> io::Result<Vec<Pair>> {
    for (i, pair) in pairs.iter().enumerate() {
        if let Err(e) = pair.stage() {
            for previous in &pairs[..i] {
                let _ = previous.remove(&previous.new);
            }
            return Err(e);
        }
    }
    Ok(pairs)
}
pub fn cleanup(pairs: Vec<Pair>) -> Vec<String> {
    pairs
        .into_iter()
        .filter_map(|p| p.remove(&p.old).err().map(|_| p.old))
        .collect()
}
