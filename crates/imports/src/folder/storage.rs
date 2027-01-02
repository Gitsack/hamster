//! Tells a lost share from files that are really gone. A disconnected share leaves its
//! mount point behind, empty or with something else in it. The library folder check knows
//! that by its registered files. A new folder has none, so the files this check found
//! count as well: at least one must still be the very same file.
use super::*;

/// Files of the check to look for. The first one found is enough.
const SAMPLE: i64 = 500;

fn away(problem: impl std::fmt::Display) -> Error {
    fail(StatusCode::SERVICE_UNAVAILABLE, &problem.to_string())
}

/// The registered files of the folder, as every other import checks them.
pub(super) async fn library(pool: &PgPool, root: &str) -> Result<(), Error> {
    let mut conn = pool.acquire().await.map_err(db)?;
    hamster_storage::ready(&mut conn, root)
        .await
        .map_err(db)?
        .map_err(away)
}

/// The files this check found. Usually a single look at the disk.
pub(super) async fn previewed(pool: &PgPool, check: &Check) -> Result<(), Error> {
    let known = sqlx::query_as::<_, (String, String)>(
        "SELECT relative_path,stamp FROM folder_check_files WHERE check_id=$1 ORDER BY random() LIMIT $2",
    )
    .bind(check.id)
    .bind(SAMPLE)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    if known.is_empty() {
        return Ok(());
    }
    let media = super::super::root("HAMSTER_MEDIA_ROOT")?;
    let root = PathBuf::from(&check.root_path);
    let found = hamster_storage::run(&check.root_path, move || {
        known.iter().any(|(path, stamp)| {
            files::existing(&media, &root, Path::new(path))
                .is_ok_and(|now| now.fingerprint() == *stamp)
        })
    })
    .await
    .map_err(away)?;
    if found {
        return Ok(());
    }
    Err(away(
        "None of the files from this check are in the library folder any more. Its storage is probably not mounted. Reconnect it, or check the folder again if you replaced the files.",
    ))
}

pub(super) async fn ready(pool: &PgPool, check: &Check) -> Result<(), Error> {
    library(pool, &check.root_path).await?;
    previewed(pool, check).await
}

/// Changes when something is mounted over the folder, or no longer is.
pub(super) async fn identity(root: &str) -> Result<(u64, u64), Error> {
    use std::os::unix::fs::MetadataExt;
    let path = root.to_owned();
    hamster_storage::run(root, move || {
        std::fs::metadata(path).map(|m| (m.dev(), m.ino()))
    })
    .await
    .map_err(away)?
    .map_err(|_| away("The library folder is missing or unreadable."))
}

/// No file of this folder is registered yet, so nothing but the administrator can tell
/// whether its storage is mounted.
pub(super) async fn unproven(conn: &mut PgConnection, check: &Check) -> Result<bool, Error> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT FROM movie_files f JOIN movies m ON m.id=f.movie_id WHERE m.root_folder_id=$1)
            AND NOT EXISTS(SELECT FROM episode_files f JOIN tv_shows s ON s.id=f.tv_show_id WHERE s.root_folder_id=$1)",
    )
    .bind(check.root_folder_id)
    .fetch_one(conn)
    .await
    .map_err(db)
}
