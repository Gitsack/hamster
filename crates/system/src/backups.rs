use super::{Error, error};
use axum::{
    Json,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use percent_encoding::percent_decode_str;
use rustix::fs::{Mode, OFlags};
use serde_json::{Value, json};
use sqlx::Connection;
use std::{
    env,
    fs::{File, Metadata},
    io::{Read, Seek},
    path::{Path as FsPath, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{process::Command, sync::Semaphore, time::timeout};
use tokio_util::io::ReaderStream;
use url::Url;
use uuid::Uuid;

static SLOT: Semaphore = Semaphore::const_new(1);
fn unavailable() -> Error {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "Set BACKUP_PATH to a dedicated, accessible directory outside web and media storage",
    )
}
fn missing() -> Error {
    error(StatusCode::NOT_FOUND, "Backup not found")
}
fn invalid_db() -> Error {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "A PostgreSQL database URL with explicit host and database is required for pg_dump",
    )
}

async fn directory() -> Result<PathBuf, Error> {
    let dir = PathBuf::from(env::var_os("BACKUP_PATH").ok_or_else(unavailable)?);
    let absolute = tokio::fs::canonicalize(&dir)
        .await
        .map_err(|_| unavailable())?;
    if absolute != dir
        || dir.parent().is_none()
        || !tokio::fs::metadata(&dir).await.is_ok_and(|m| m.is_dir())
    {
        return Err(unavailable());
    }
    for path in [
        env::var_os("WEB_DIR").unwrap_or_else(|| "web/dist".into()),
        env::var_os("HAMSTER_MEDIA_ROOT").unwrap_or_default(),
        env::var_os("HAMSTER_DOWNLOAD_ROOT").unwrap_or_default(),
    ] {
        if !path.is_empty()
            && let Ok(root) = tokio::fs::canonicalize(path).await
            && dir.starts_with(root)
        {
            return Err(unavailable());
        }
    }
    Ok(dir)
}
fn valid(name: &str) -> bool {
    name.strip_prefix("hamster-")
        .and_then(|v| v.strip_suffix(".dump"))
        .and_then(|v| Uuid::parse_str(v).ok())
        .is_some_and(|id| name == format!("hamster-{id}.dump"))
}
fn describe(name: &str, meta: &Metadata) -> Value {
    let created = meta.modified().ok().map(DateTime::<Utc>::from);
    json!({"name":name,"size":meta.len(),"createdAt":created})
}
pub(super) async fn list() -> Result<Json<Value>, Error> {
    if env::var_os("BACKUP_PATH").is_none() {
        return Ok(Json(json!({"directory":null,"running":false,"backups":[]})));
    }
    let dir = directory().await?;
    let mut entries = tokio::fs::read_dir(&dir).await.map_err(|_| unavailable())?;
    let mut items = Vec::new();
    while let Some(entry) = entries.next_entry().await.map_err(|_| unavailable())? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if valid(&name)
            && let Ok(meta) = entry.metadata().await
            && meta.is_file()
        {
            items.push(describe(&name, &meta))
        }
    }
    items.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
    Ok(Json(
        json!({"directory":dir,"running":SLOT.available_permits()==0,"backups":items,"restoreEnabled":env::var_os("HAMSTER_RESTORE_URL").is_some()}),
    ))
}
fn decode(value: &str) -> Result<String, Error> {
    let value = percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| invalid_db())?;
    if value.contains('\0') {
        return Err(invalid_db());
    }
    Ok(value.into_owned())
}
fn configure(cmd: &mut Command, raw: &str) -> Result<(), Error> {
    let url = Url::parse(raw).map_err(|_| invalid_db())?;
    let db = decode(url.path().strip_prefix('/').ok_or_else(invalid_db)?)?;
    if !matches!(url.scheme(), "postgresql" | "postgres")
        || db.is_empty()
        || db.contains(['=', '/'])
        || url.fragment().is_some()
    {
        return Err(invalid_db());
    }
    let host = url
        .host_str()
        .ok_or_else(invalid_db)?
        .trim_matches(['[', ']']);
    cmd.env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        .env("PGHOST", host)
        .env("PGPORT", url.port().unwrap_or(5432).to_string())
        .env("PGUSER", decode(url.username())?)
        .env("PGDATABASE", db)
        .env("PGCONNECT_TIMEOUT", "10");
    if let Some(password) = url.password() {
        cmd.env("PGPASSWORD", decode(password)?);
    }
    for (key, value) in url.query_pairs() {
        let name = match key.as_ref() {
            "sslmode" | "ssl-mode" => "PGSSLMODE",
            "sslrootcert" => "PGSSLROOTCERT",
            "sslcert" => "PGSSLCERT",
            "sslkey" => "PGSSLKEY",
            "application_name" => "PGAPPNAME",
            _ => return Err(invalid_db()),
        };
        cmd.env(name, value.as_ref());
    }
    Ok(())
}
async fn dump(mut cmd: Command, dir: &FsPath) -> Result<Value, Error> {
    let file = NamedTempFile::new_in(dir).map_err(|_| unavailable())?;
    let output = file.reopen().map_err(|_| unavailable())?;
    let failed = || {
        error(
            StatusCode::BAD_GATEWAY,
            "Database backup failed. Check pg_dump version, access and free space.",
        )
    };
    cmd.args(["--format=custom", "--no-owner", "--no-acl", "--no-password"])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::null());
    let status = timeout(Duration::from_secs(1800), cmd.status())
        .await
        .map_err(|_| error(StatusCode::GATEWAY_TIMEOUT, "Database backup timed out"))?
        .map_err(|_| {
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Could not start pg_dump. Install a matching PostgreSQL client.",
            )
        })?;
    let mut reader = file.reopen().map_err(|_| failed())?;
    let mut magic = [0; 5];
    if !status.success() || reader.read_exact(&mut magic).is_err() || &magic != b"PGDMP" {
        return Err(failed());
    }
    let name = format!("hamster-{}.dump", Uuid::new_v4());
    let file = file
        .persist_noclobber(dir.join(&name))
        .map_err(|_| unavailable())?;
    Ok(describe(
        &name,
        &file.metadata().map_err(|_| unavailable())?,
    ))
}
fn client(tool: &str, version: i32) -> Command {
    // pg_restore 17 emits SET transaction_timeout even for older archives.
    let path = format!("/usr/lib/postgresql/{}/bin/{tool}", version / 10000);
    if FsPath::new(&path).is_file() {
        Command::new(path)
    } else {
        Command::new(tool)
    }
}
const VERSION: &str = "SELECT current_setting('server_version_num')::int";

pub(super) async fn create(
    State(pool): State<sqlx::PgPool>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let _guard = SLOT
        .try_acquire()
        .map_err(|_| error(StatusCode::CONFLICT, "Backup already running"))?;
    let version = sqlx::query_scalar(VERSION)
        .fetch_one(&pool)
        .await
        .map_err(|_| invalid_db())?;
    let mut cmd = client("pg_dump", version);
    // Restoring an archive must not resurrect signed-out browsers.
    cmd.arg("--exclude-table-data=public.hamster_sessions");
    configure(&mut cmd, &crate::database_url().map_err(|_| invalid_db())?)?;
    let backup = dump(cmd, &directory().await?).await?;
    Ok((StatusCode::CREATED, Json(json!({"backup":backup}))))
}
fn open(dir: &FsPath, name: &str) -> Result<(File, u64), Error> {
    if !valid(name) {
        return Err(missing());
    }
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let root =
        rustix::fs::open(dir, flags | OFlags::DIRECTORY, Mode::empty()).map_err(|_| missing())?;
    let mut file: File = rustix::fs::openat(root, name, flags, Mode::empty())
        .map_err(|_| missing())?
        .into();
    let meta = file.metadata().map_err(|_| missing())?;
    let mut magic = [0; 5];
    if !meta.is_file() || file.read_exact(&mut magic).is_err() || &magic != b"PGDMP" {
        return Err(missing());
    }
    file.rewind().map_err(|_| missing())?;
    Ok((file, meta.len()))
}
pub(super) async fn download(Path(name): Path<String>) -> Result<Response, Error> {
    let dir = directory().await?;
    let filename = name.clone();
    let (file, len) = tokio::task::spawn_blocking(move || open(&dir, &filename))
        .await
        .map_err(|_| missing())??;
    let body = Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(file)));
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".into()),
            (header::CONTENT_LENGTH, len.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        body,
    )
        .into_response())
}

#[derive(serde::Deserialize)]
pub(super) struct Confirm {
    confirm: String,
}
pub(super) async fn remove(
    Path(name): Path<String>,
    Json(c): Json<Confirm>,
) -> Result<StatusCode, Error> {
    if c.confirm != name {
        return Err(error(StatusCode::BAD_REQUEST, "Confirm the archive name"));
    }
    let _guard = SLOT
        .try_acquire()
        .map_err(|_| error(StatusCode::CONFLICT, "Archive operation running"))?;
    let dir = directory().await?;
    tokio::task::spawn_blocking(move || {
        let (_file, _) = open(&dir, &name)?;
        std::fs::remove_file(dir.join(name)).map_err(|_| unavailable())?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
    .map_err(|_| unavailable())?
}
// Only a server-configured, empty recovery database. No --clean or --create.
pub(super) async fn restore(
    Path(name): Path<String>,
    Json(c): Json<Confirm>,
) -> Result<Json<Value>, Error> {
    if c.confirm != name {
        return Err(error(StatusCode::BAD_REQUEST, "Confirm the archive name"));
    }
    let _guard = SLOT
        .try_acquire()
        .map_err(|_| error(StatusCode::CONFLICT, "Archive operation running"))?;
    let url = env::var("HAMSTER_RESTORE_URL").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Configure a separate recovery database",
        )
    })?;
    let dir = directory().await?;
    let (file, _) = tokio::task::spawn_blocking(move || open(&dir, &name))
        .await
        .map_err(|_| unavailable())??;

    let dest = Url::parse(&url).map_err(|_| invalid_db())?;
    let db = decode(dest.path().trim_start_matches('/'))?;
    if !db.starts_with("hamster_recovery_")
        || !db.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Use a hamster_recovery_ database",
        ));
    }
    let mut conn = sqlx::postgres::PgConnection::connect(&url)
        .await
        .map_err(|_| invalid_db())?;
    let empty:bool=sqlx::query_scalar("SELECT current_database()=$1 AND NOT EXISTS (SELECT 1 FROM pg_class WHERE relnamespace='public'::regnamespace)").bind(&db).fetch_one(&mut conn).await.map_err(|_|invalid_db())?;
    if !empty {
        return Err(error(
            StatusCode::CONFLICT,
            "Recovery database must be empty",
        ));
    }
    let version = sqlx::query_scalar(VERSION)
        .fetch_one(&mut conn)
        .await
        .map_err(|_| invalid_db())?;
    let mut cmd = client("pg_restore", version);
    configure(&mut cmd, &url)?;
    let result = timeout(
        Duration::from_secs(600),
        cmd.kill_on_drop(true)
            .args([
                "--no-owner",
                "--no-privileges",
                "--single-transaction",
                "--exit-on-error",
                "--dbname",
                &db,
            ])
            .stdin(Stdio::from(file))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    )
    .await;
    if !matches!(result,Ok(Ok(status)) if status.success()) {
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "Recovery failed. Verify the destination and pg_restore version.",
        ));
    }
    Ok(Json(json!({"database":db})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_are_not_command_arguments() {
        let mut cmd = Command::new("pg_dump");
        configure(
            &mut cmd,
            "postgres://user:ex%40mple@host:5434/db?sslmode=require",
        )
        .unwrap();
        assert_eq!(cmd.as_std().get_args().count(), 0);
        let vars = cmd
            .as_std()
            .get_envs()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(vars[std::ffi::OsStr::new("PGPASSWORD")].unwrap(), "ex@mple");
        assert!(configure(&mut cmd, "postgres://u:p@h/db?host=other").is_err());
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn publish_only_successful_archives_and_reject_links() {
        let dir = tempfile::tempdir().unwrap();
        let mut fail = Command::new("sh");
        fail.args(["-c", "printf PGDMP; exit 1"]);
        assert!(dump(fail, dir.path()).await.is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        let mut success = Command::new("sh");
        success.args(["-c", "printf PGDMPtest"]);
        let backup = dump(success, dir.path()).await.unwrap();
        let name = backup["name"].as_str().unwrap();
        assert_eq!(open(dir.path(), name).unwrap().1, 9);
        let link = format!("hamster-{}.dump", Uuid::new_v4());
        std::os::unix::fs::symlink(dir.path().join(name), dir.path().join(&link)).unwrap();
        assert!(open(dir.path(), &link).is_err());
        assert!(open(dir.path(), &format!("../{name}")).is_err());
    }
}
