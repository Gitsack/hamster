//! Explicit, one-file cleanup. Keep the queue record and a deterministic
//! recoverable sibling on the same filesystem, even if the request disconnects.
use super::*;
use rustix::fs::{Mode, RenameFlags, openat, renameat_with};
use std::{fs::File, io::Read, os::unix::fs::MetadataExt};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    id: Option<Uuid>,
    token: Option<Uuid>,
}
#[derive(Clone, PartialEq)]
struct Candidate {
    id: Uuid,
    source: PathBuf,
    library: PathBuf,
    trash: PathBuf,
    source_stamp: files::Stamp,
    copy_stamp: files::Stamp,
}
type Previews = HashMap<Uuid, (Uuid, Instant, Candidate)>;
static PENDING: LazyLock<Mutex<Previews>> = LazyLock::new(Mutex::default);
static VERIFY: Semaphore = Semaphore::const_new(1);

const SAFE:&str = "FROM downloads d JOIN download_clients c ON c.id=d.download_client_id
 WHERE c.type IN ('sabnzbd','nzbget') AND d.status='completed' AND d.progress=100
 AND d.remaining_bytes=0 AND d.error_message IS NULL
 AND d.completed_at < now() - interval '1 minute' AND d.output_path IS NOT NULL
 AND num_nonnulls(d.movie_id,d.episode_id,d.book_id)=1 AND d.album_id IS NULL AND d.release_id IS NULL
 AND NOT EXISTS (SELECT FROM downloads x WHERE x.id<>d.id AND
    (x.output_path=d.output_path OR starts_with(d.output_path,x.output_path||'/')
     OR starts_with(x.output_path,d.output_path||'/')
     OR (x.status IN ('queued','downloading','paused','importing') AND
     (x.movie_id=d.movie_id OR x.episode_id=d.episode_id OR x.book_id=d.book_id))))";

pub(super) async fn handle(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Input>,
) -> Reply {
    let media = access(&user)?;
    let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
    if downloads.starts_with(&media) || media.starts_with(&downloads) {
        return Err(stale());
    }
    let Some(id) = input.id else {
        if input.token.is_some() {
            return Err(stale());
        }
        let rows=sqlx::query_as::<_,(Uuid,String,String)>(&format!("SELECT d.id,d.title,d.output_path {SAFE} AND starts_with(d.output_path,$1) ORDER BY d.completed_at DESC LIMIT 100"))
            .bind(format!("{}/",downloads.display())).fetch_all(&pool).await.map_err(db)?;
        let entries = tokio::task::spawn_blocking(move || {
            rows.into_iter()
                .filter_map(|(id, title, path)| {
                    let relative = Path::new(&path).strip_prefix(&downloads).ok()?;
                    files::existing(&downloads, &downloads, relative).ok()?;
                    Some(json!({"id":id,"title":title,"source":relative}))
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(internal)?;
        return Ok(Json(json!({"entries":entries})));
    };
    let expected = if let Some(token) = input.token {
        let (owner, time, plan) = PENDING.lock().unwrap().remove(&token).ok_or_else(stale)?;
        if owner != user.id || plan.id != id || time.elapsed() > Duration::from_secs(300) {
            return Err(stale());
        }
        Some(plan)
    } else {
        None
    };
    let permit = VERIFY
        .try_acquire()
        .map_err(|_| fail(StatusCode::CONFLICT, "Another file is being checked."))?;
    tokio::spawn(async move {
        let _permit = permit;
        if let Some(expected) = expected {
            let mut tx = pool.begin().await.map_err(db)?;
            let plan = check(&mut tx, id, downloads, media, Some(&expected)).await?;
            tx.commit().await.map_err(db)?;
            return Ok(Json(json!({"trash":plan.trash,"source":plan.source})));
        }
        // Autocommit releases locks before potentially lengthy byte comparisons.
        let mut conn = pool.acquire().await.map_err(db)?;
        let plan = check(&mut conn, id, downloads, media, None).await?;
        let token = Uuid::new_v4();
        let result = json!({"token":token,"source":plan.source,"library":plan.library,"trash":plan.trash,"bytes":plan.source_stamp.bytes});
        let mut pending = PENDING.lock().unwrap();
        pending.retain(|_, (_, time, _)| time.elapsed() < Duration::from_secs(300));
        if pending.len() >= 128 {
            return Err(fail(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many pending previews.",
            ));
        }
        pending.insert(token, (user.id, Instant::now(), plan));
        Ok(Json(result))
    }).await.map_err(internal)?
}

async fn check(
    conn: &mut PgConnection,
    id: Uuid,
    downloads: PathBuf,
    media: PathBuf,
    expected: Option<&Candidate>,
) -> Result<Candidate, Error> {
    let (path,kind,target) = sqlx::query_as::<_,(String,String,Uuid)>(&format!("SELECT d.output_path,d.media_type,coalesce(d.movie_id,d.episode_id,d.book_id) {SAFE}
    AND d.id=$1 AND ((d.movie_id IS NOT NULL AND d.media_type='movies') OR (d.episode_id IS NOT NULL AND d.media_type='tv') OR (d.book_id IS NOT NULL AND d.media_type='books')) FOR UPDATE OF d,c"))
    .bind(id).fetch_optional(&mut *conn).await.map_err(db)?.ok_or_else(stale)?;
    let media_kind = match kind.as_str() {
        "movies" => Kind::Movie,
        "tv" => Kind::Episode,
        "books" => Kind::Book,
        _ => return Err(stale()),
    };
    let spec = media_kind.spec();
    let rows=sqlx::query_as::<_,(String,String,i64)>(&format!("SELECT r.path,x.relative_path,x.size_bytes FROM {} JOIN {f}_files x ON x.{f}_id=i.id WHERE i.id=$1 AND i.has_file AND (r.media_type=$2 OR r.media_type IS NULL) LIMIT 2 FOR SHARE OF {},x",spec.join,spec.lock,f=spec.file))
        .bind(target).bind(kind).fetch_all(&mut *conn).await.map_err(db)?;
    let [(root, relative, bytes)] = rows.try_into().map_err(|_| stale())?;
    let source = PathBuf::from(path);
    let library = Path::new(&root).join(&relative);

    let filename = if media_kind == Kind::Episode {
        Path::new(&relative).file_name().ok_or_else(stale)?
    } else {
        std::ffi::OsStr::new(&relative)
    };
    if source.file_name() != Some(filename)
        || files::local(&downloads).starts_with(files::local(Path::new(&root)))
        || files::local(Path::new(&root)).starts_with(files::local(&downloads))
        || !media_kind.holds(&source)
    {
        return Err(stale());
    }
    let trash = source.with_file_name(format!(".hamster-{id}.trash"));
    let previous = expected.cloned();
    tokio::task::spawn_blocking(move || {
        let inspect = || {
            let src = source.strip_prefix(&downloads).map_err(|_| stale())?;
            let source_stamp = files::existing(&downloads, &downloads, src).map_err(file_error)?;
            let copy_stamp = files::existing(&media, Path::new(&root), Path::new(&relative))
                .map_err(file_error)?;
            if source_stamp.bytes != bytes || copy_stamp.bytes != bytes {
                return Err(stale());
            }
            Ok(Candidate {
                id,
                source: source.clone(),
                library: library.clone(),
                trash: trash.clone(),
                source_stamp,
                copy_stamp,
            })
        };
        let open = |path: &Path| -> Result<(File, File), Error> {
            let parent = files::directory(path.parent().ok_or_else(stale)?).map_err(file_error)?;
            let file: File = openat(
                &parent,
                path.file_name().ok_or_else(stale)?,
                files::FLAGS,
                Mode::empty(),
            )
            .map_err(|_| stale())?
            .into();
            let stat = file.metadata().map_err(file_error)?;
            if !stat.is_file() || stat.nlink() != 1 || stat.len() != bytes as u64 {
                return Err(stale());
            }
            Ok((parent, file))
        };
        let plan = inspect()?;
        if previous.as_ref().is_some_and(|p| p != &plan) {
            return Err(stale());
        }
        let (dir, mut original) = open(&source)?;
        let (_, mut copy) = open(&library)?;
        let source_root = files::directory(&downloads).map_err(file_error)?;
        let library_root = files::directory(Path::new(&root)).map_err(file_error)?;
        if files::inspect(&original, &source_root).map_err(file_error)? != plan.source_stamp
            || files::inspect(&copy, &library_root).map_err(file_error)? != plan.copy_stamp
        {
            return Err(stale());
        }
        let name = source.file_name().ok_or_else(stale)?;
        let hidden = trash.file_name().ok_or_else(stale)?;
        if rustix::fs::statat(&dir, hidden, rustix::fs::AtFlags::SYMLINK_NOFOLLOW).err()
            != Some(rustix::io::Errno::NOENT)
            || original
                .metadata()
                .map_err(file_error)?
                .modified()
                .map_err(file_error)?
                .elapsed()
                .ok()
                .is_none_or(|age| age.as_secs() < 60)
        {
            return Err(stale());
        }
        let (mut a, mut b) = (vec![0; 131072], vec![0; 131072]);
        // Only the preview reads the complete streams. Confirmation requires
        // identical inode, ctime, length and root stamps for both copies.
        let mut left = if previous.is_none() { bytes as u64 } else { 0 };
        while left > 0 {
            let n = left.min(a.len() as u64) as usize;
            original.read_exact(&mut a[..n]).map_err(file_error)?;
            copy.read_exact(&mut b[..n]).map_err(file_error)?;
            if a[..n] != b[..n] {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "The library copy differs from the download.",
                ));
            }
            left -= n as u64;
        }
        if inspect()? != plan {
            return Err(stale());
        }
        if previous.is_some() {
            renameat_with(&dir, name, &dir, hidden, RenameFlags::NOREPLACE)
                .map_err(|e| file_error(e.into()))?;
            dir.sync_all().map_err(file_error)?;
        }
        Ok(plan)
    })
    .await
    .map_err(internal)?
}

#[cfg(test)]
pub(super) async fn exercise(
    pool: &PgPool,
    id: Uuid,
    downloads: &Path,
    media: &Path,
    relative: &str,
) {
    use std::fs;
    let mut tx = pool.begin().await.unwrap();
    let src = downloads.join(Path::new(relative).file_name().unwrap());
    let dst = media.join(relative);
    macro_rules! attempt {
        ($preview:expr) => {
            check(
                &mut tx,
                id,
                downloads.to_owned(),
                media.to_owned(),
                $preview,
            )
            .await
        };
    }
    assert!(attempt!(None).is_err());
    sqlx::query(
        "INSERT INTO download_clients(id,name,type,created_at) VALUES($1,'Test','sabnzbd',now())",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("UPDATE downloads SET download_client_id=$1 WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let plan = attempt!(None).unwrap();
    assert!(src.exists() && !plan.trash.exists());
    fs::write(&plan.trash, "existing").unwrap();
    assert!(attempt!(Some(&plan)).is_err());
    assert_eq!(fs::read_to_string(&plan.trash).unwrap(), "existing");
    fs::remove_file(&plan.trash).unwrap();
    sqlx::query("UPDATE downloads SET status='downloading' WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(attempt!(Some(&plan)).is_err());
    sqlx::query("UPDATE downloads SET status='completed' WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    fs::write(&dst, "mismatch").unwrap();
    assert!(attempt!(None).is_err());
    assert!(attempt!(Some(&plan)).is_err());
    fs::remove_file(&dst).unwrap();
    std::os::unix::fs::symlink(&src, &dst).unwrap();
    assert!(attempt!(None).is_err());
    fs::remove_file(&dst).unwrap();
    fs::write(&dst, "original").unwrap();
    assert!(attempt!(Some(&plan)).is_err());
    let current = attempt!(None).unwrap();
    attempt!(Some(&current)).unwrap();
    assert!(!src.exists());
    assert_eq!(fs::read_to_string(&dst).unwrap(), "original");
    assert_eq!(fs::read_to_string(&current.trash).unwrap(), "original");
    fs::rename(&current.trash, &src).unwrap();
    tx.rollback().await.unwrap();
}
