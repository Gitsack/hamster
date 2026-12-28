//! Library settings of a title or creator: quality profile, library folder
//! and monitoring. Mounted behind the admin guard.
//!
//! File paths are stored relative to the owner's library folder. Changing the
//! folder therefore needs an explicit choice: move the files along
//! (`moveFiles: true`) or only point Hamster at the new folder (`false`).
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
};
use hamster_naming::relocate::{self, Status};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Movie,
    Show,
    Artist,
    Author,
}
impl Kind {
    fn table(self) -> &'static str {
        match self {
            Self::Movie => "movies",
            Self::Show => "tv_shows",
            Self::Artist => "artists",
            Self::Author => "authors",
        }
    }
    fn media(self) -> &'static str {
        match self {
            Self::Movie => "movies",
            Self::Show => "tv",
            Self::Artist => "music",
            Self::Author => "books",
        }
    }
    // Every path stored relative to this owner's library folder.
    fn files(self) -> &'static str {
        match self {
            Self::Movie => {
                "SELECT relative_path,size_bytes,id FROM movie_files WHERE movie_id=$1
                 UNION ALL SELECT p,size_bytes,v.id FROM media_versions v,
                    LATERAL (VALUES (v.relative_path),(v.staged_source_path)) x(p)
                 WHERE v.movie_id=$1 AND p IS NOT NULL"
            }
            Self::Show => {
                "SELECT relative_path,size_bytes,id FROM episode_files WHERE tv_show_id=$1
                 UNION ALL SELECT p,size_bytes,v.id FROM media_versions v,
                    LATERAL (VALUES (v.relative_path),(v.staged_source_path)) x(p)
                 WHERE v.tv_show_id=$1 AND p IS NOT NULL"
            }
            Self::Artist => {
                "SELECT f.relative_path,f.size_bytes,f.id FROM track_files f
                 JOIN albums a ON a.id=f.album_id WHERE a.artist_id=$1"
            }
            Self::Author => {
                "SELECT f.relative_path,f.size_bytes,f.id FROM book_files f
                 JOIN books b ON b.id=f.book_id WHERE b.author_id=$1"
            }
        }
    }
}

pub fn router() -> Router<PgPool> {
    let mut routes = Router::new();
    for (name, kind) in [
        ("movies", Kind::Movie),
        ("tvshows", Kind::Show),
        ("artists", Kind::Artist),
        ("authors", Kind::Author),
    ] {
        routes = routes.route(
            &format!("/{name}/{{id}}/settings"),
            get(
                move |State(pool): State<PgPool>,
                      Path(id): Path<Uuid>,
                      Query(query): Query<Preview>| async move {
                    read(&pool, kind, id, query.root_folder_id, media_root()).await
                },
            )
            .put(
                move |State(pool): State<PgPool>,
                      Path(id): Path<Uuid>,
                      Json(change): Json<Change>| async move {
                    let media = media_root().filter(|_| writable());
                    // A disconnected client must not interrupt moves and their cleanup.
                    tokio::spawn(async move { apply(&pool, kind, id, change, media).await })
                        .await
                        .map_err(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "Update failed."))?
                },
            ),
        );
    }
    routes
}

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn fail(code: StatusCode, text: &str) -> Error {
    (code, Json(json!({"error":text})))
}
fn invalid(text: &str) -> Error {
    fail(StatusCode::UNPROCESSABLE_ENTITY, text)
}
fn db(e: sqlx::Error) -> Error {
    // Lock timeout or deadlock: an import or rename is busy with these files.
    if matches!(
        e.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("55P03" | "40P01")
    ) {
        return fail(
            StatusCode::CONFLICT,
            "Files of this title are being changed. Try again in a moment.",
        );
    }
    tracing::error!(%e, "title settings query failed");
    fail(StatusCode::INTERNAL_SERVER_ERROR, "Library update failed.")
}
fn offline(text: String) -> Error {
    fail(StatusCode::SERVICE_UNAVAILABLE, &text)
}
fn short(plan: &relocate::Plan) -> String {
    format!(
        "Not enough free space in the new folder: the files need {} MiB plus {} MiB headroom, {} MiB are free. Nothing was moved.",
        plan.bytes().div_ceil(1 << 20),
        relocate::RESERVE >> 20,
        plan.free >> 20
    )
}
/// Whether either library folder is offline, as in the library-away mode:
/// a stalled share, a missing folder or an empty mount point.
async fn storage(conn: &mut PgConnection, from: &str, to: &str) -> Result<Option<String>, Error> {
    for (which, root) in [("current", from), ("new", to)] {
        if let Err(problem) = hamster_storage::ready(&mut *conn, root).await.map_err(db)? {
            return Ok(Some(format!(
                "The {which} library folder {root} is offline. {problem} Nothing was moved."
            )));
        }
    }
    Ok(None)
}
/// Inspect the files with the storage time limit, so a stalled share fails fast.
async fn inspect(
    media: PathBuf,
    from: &str,
    to: &str,
    paths: Vec<String>,
    extras: relocate::Extras,
) -> Result<std::io::Result<relocate::Plan>, String> {
    let (f, t) = (PathBuf::from(from), PathBuf::from(to));
    hamster_storage::run(from, move || {
        relocate::plan_with(&media, &f, &t, &paths, &extras)
    })
    .await
    .map_err(|problem| {
        format!("The library folder {from} is offline. {problem} Nothing was moved.")
    })
}
const SAME_FOLDER: &str = "Hamster cannot prove that the new folder is separate storage: it may be the same disk seen twice, a pool or overlay that contains the current folder, or a folder Hamster cannot write to. Nothing was moved. Choose Keep files where they are if the files are already there.";
fn disk(e: std::io::Error) -> Error {
    // A failed move that had to keep files: the usual answer plus those files.
    if relocate::kept_after(&e).is_some() {
        return match e.into_inner().map(|e| e.downcast::<relocate::Partial>()) {
            Some(Ok(partial)) => report_kept(disk(partial.error), partial.kept),
            _ => fail(StatusCode::INTERNAL_SERVER_ERROR, "Moving files failed."),
        };
    }
    if relocate::is_same_folder(&e) {
        return invalid(SAME_FOLDER);
    }
    if let Some(path) = relocate::kept(&e) {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("{e} Nothing was changed in the library. Check both folders."),
                "kept": [path],
            })),
        );
    }
    if e.kind() == std::io::ErrorKind::StorageFull {
        return fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough free space in the new folder. Nothing was moved.",
        );
    }
    if e.kind() == std::io::ErrorKind::AlreadyExists {
        // Names the file when the move knows it.
        return fail(
            StatusCode::CONFLICT,
            &format!(
                "{}. Hamster never replaces or reuses a file there. Nothing was moved.",
                e
            ),
        );
    }
    tracing::warn!(%e, "moving files failed");
    fail(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Could not move the files. Nothing was changed. Check that both folders are reachable, writable and contain only regular files without symlinks.",
    )
}

fn writable() -> bool {
    matches!(
        std::env::var("HAMSTER_WRITABLE").as_deref(),
        Ok("1" | "true")
    )
}
fn media_root() -> Option<PathBuf> {
    std::env::var_os("HAMSTER_MEDIA_ROOT")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.parent().is_some())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    root_folder_id: Option<Uuid>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Change {
    quality_profile_id: Option<Uuid>,
    root_folder_id: Option<Uuid>,
    monitored: Option<bool>,
    move_files: Option<bool>,
}

struct Current {
    profile: Option<Uuid>,
    root: Option<Uuid>,
    path: Option<String>,
    monitored: bool,
}

async fn current(
    conn: &mut PgConnection,
    kind: Kind,
    id: Uuid,
    lock: bool,
) -> Result<Current, Error> {
    let sql = format!(
        "SELECT t.quality_profile_id,t.root_folder_id,r.path,t.monitored FROM {} t
         LEFT JOIN root_folders r ON r.id=t.root_folder_id WHERE t.id=$1 {}",
        kind.table(),
        if lock { "FOR UPDATE OF t" } else { "" }
    );
    let (profile, root, path, monitored) =
        sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<String>, bool)>(&sql)
            .bind(id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db)?
            .ok_or_else(|| fail(StatusCode::NOT_FOUND, "Not found."))?;
    Ok(Current {
        profile,
        root,
        path,
        monitored,
    })
}

/// Untracked files that belong with the tracked ones: album covers, which
/// playback serves from beside the tracks. A folder that also holds another
/// artist's tracks keeps its cover, since that artist still shows it.
async fn extras(
    conn: &mut PgConnection,
    kind: Kind,
    id: Uuid,
    root: Option<Uuid>,
    paths: &[String],
) -> Result<relocate::Extras, Error> {
    if kind != Kind::Artist {
        return Ok(relocate::Extras::default());
    }
    let folders: std::collections::BTreeSet<String> = paths
        .iter()
        .filter_map(|p| p.rsplit_once('/').map(|(dir, _)| dir.to_owned()))
        .collect();
    let shared: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT d FROM track_files f JOIN albums a ON a.id=f.album_id
         JOIN artists p ON p.id=a.artist_id,
         LATERAL (SELECT regexp_replace(f.relative_path,'/[^/]*$','') d) x
         WHERE p.id<>$1 AND p.root_folder_id=$2 AND d=ANY($3)",
    )
    .bind(id)
    .bind(root)
    .bind(folders.iter().cloned().collect::<Vec<_>>())
    .fetch_all(conn)
    .await
    .map_err(db)?;
    Ok(relocate::Extras(
        folders
            .into_iter()
            .filter(|dir| !shared.contains(dir))
            .flat_map(|dir| hamster_playback::COVERS.map(|name| format!("{dir}/{name}")))
            .collect(),
    ))
}

async fn files(conn: &mut PgConnection, kind: Kind, id: Uuid) -> Result<Vec<(String, i64)>, Error> {
    Ok(records(conn, kind, id)
        .await?
        .into_iter()
        .map(|r| (r.path, r.bytes))
        .collect())
}

/// One stored file: its path, size and the record that holds it.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Record {
    path: String,
    bytes: i64,
    id: Uuid,
}

/// The title's file records, sorted. Comparing them before and after a copy
/// also catches a file deleted and imported again under the same name.
async fn records(conn: &mut PgConnection, kind: Kind, id: Uuid) -> Result<Vec<Record>, Error> {
    let mut rows: Vec<Record> = sqlx::query_as::<_, (String, Option<i64>, Uuid)>(kind.files())
        .bind(id)
        .fetch_all(conn)
        .await
        .map_err(db)?
        .into_iter()
        .map(|(path, bytes, id)| Record {
            path,
            bytes: bytes.unwrap_or(0),
            id,
        })
        .collect();
    rows.sort();
    Ok(rows)
}

/// A compatible library folder's path, or a 422.
async fn folder(conn: &mut PgConnection, kind: Kind, id: Uuid) -> Result<String, Error> {
    sqlx::query_scalar::<_, String>(
        "SELECT path FROM root_folders WHERE id=$1 AND (media_type IS NULL OR media_type=$2)",
    )
    .bind(id)
    .bind(kind.media())
    .fetch_optional(conn)
    .await
    .map_err(db)?
    .ok_or_else(|| invalid("Choose a library folder for this media type."))
}

/// Paths that another title also uses under either folder. Moving them
/// would break that title, so they count as conflicts.
async fn shared(
    conn: &mut PgConnection,
    id: Uuid,
    roots: [&str; 2],
    paths: &[String],
) -> Result<Vec<String>, Error> {
    sqlx::query_scalar::<_, String>(
        "WITH links(root_id,owner,path) AS (
            SELECT m.root_folder_id,m.id,f.relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id
            UNION ALL SELECT t.root_folder_id,t.id,f.relative_path FROM episode_files f JOIN tv_shows t ON t.id=f.tv_show_id
            UNION ALL SELECT a.root_folder_id,a.id,f.relative_path FROM book_files f JOIN books b ON b.id=f.book_id JOIN authors a ON a.id=b.author_id
            UNION ALL SELECT a.root_folder_id,a.id,f.relative_path FROM track_files f JOIN albums b ON b.id=f.album_id JOIN artists a ON a.id=b.artist_id
            UNION ALL SELECT coalesce(m.root_folder_id,t.root_folder_id),coalesce(m.id,t.id),p.path FROM media_versions v
                LEFT JOIN movies m ON m.id=v.movie_id LEFT JOIN tv_shows t ON t.id=v.tv_show_id
                CROSS JOIN LATERAL (VALUES (v.relative_path),(v.staged_source_path)) p(path)
        )
        SELECT DISTINCT l.path FROM links l JOIN root_folders r ON r.id=l.root_id
        WHERE l.owner<>$1 AND l.path=ANY($2) AND r.path=ANY($3) ORDER BY 1",
    )
    .bind(id)
    .bind(paths)
    .bind(roots.map(str::to_owned).to_vec())
    .fetch_all(conn)
    .await
    .map_err(db)
}

fn summary(plan: &relocate::Plan, shared: &[String]) -> Value {
    let mut conflicts = plan.conflicts();
    conflicts.extend(shared.iter().cloned());
    conflicts.sort();
    conflicts.dedup();
    json!({
        "files": plan.count(Status::Move),
        "bytes": plan.bytes(),
        "missing": plan.count(Status::Missing),
        "conflicts": conflicts,
    })
}

pub(crate) async fn read(
    pool: &PgPool,
    kind: Kind,
    id: Uuid,
    target: Option<Uuid>,
    media: Option<PathBuf>,
) -> Reply {
    let mut conn = pool.acquire().await.map_err(db)?;
    let now = current(&mut conn, kind, id, false).await?;
    let list = files(&mut conn, kind, id).await?;
    let mut body = json!({
        "qualityProfileId": now.profile,
        "rootFolderId": now.root,
        "rootFolderPath": now.path,
        "monitored": now.monitored,
        "mediaType": kind.media(),
        "files": list.len(),
        "bytes": list.iter().map(|(_, b)| b).sum::<i64>(),
    });
    let Some(target) = target.filter(|t| Some(*t) != now.root) else {
        return Ok(Json(body));
    };
    let to = folder(&mut conn, kind, target).await?;
    let paths: Vec<String> = list.into_iter().map(|(p, _)| p).collect();
    let mut preview = json!({"rootFolderId": target, "to": to, "from": now.path});
    let unavailable = if now.path.is_none() {
        Some("This title has no library folder yet, so there is nothing to move.")
    } else if media.is_none() {
        Some("Moving files needs HAMSTER_MEDIA_ROOT and write mode.")
    } else {
        None
    };
    if let Some(reason) = unavailable {
        preview["unavailable"] = json!(reason);
    } else if let (Some(media), Some(from)) = (media, now.path.clone()) {
        let shared = shared(&mut conn, id, [&from, &to], &paths).await?;
        let extras = extras(&mut conn, kind, id, now.root, &paths).await?;
        let plan = match storage(&mut conn, &from, &to).await? {
            Some(problem) => Err(problem),
            None => inspect(media, &from, &to, paths, extras).await,
        };
        match plan {
            Err(problem) => preview["unavailable"] = json!(problem),
            Ok(Ok(plan)) => {
                let s = summary(&plan, &shared);
                for key in ["files", "bytes", "missing", "conflicts"] {
                    preview[key] = s[key].clone();
                }
                preview["copy"] = json!(plan.cross_device);
                preview["free"] = json!(plan.free);
                if plan.same_folder {
                    preview["unavailable"] = json!(SAME_FOLDER);
                } else if !plan.fits() {
                    preview["unavailable"] = json!(short(&plan));
                }
            }
            Ok(Err(e)) => {
                tracing::warn!(%e, "move preview failed");
                preview["unavailable"] = json!(
                    "Cannot inspect the files. Check that both folders are reachable and below the media root."
                );
            }
        }
    }
    body["move"] = preview;
    Ok(Json(body))
}

/// How long a move may go without progress before the storage counts as stalled.
const STALL: std::time::Duration = std::time::Duration::from_secs(60);

/// `media` is the media root when file moves are allowed (write mode).
pub(crate) async fn apply(
    pool: &PgPool,
    kind: Kind,
    id: Uuid,
    change: Change,
    media: Option<PathBuf>,
) -> Reply {
    apply_with(
        pool,
        kind,
        id,
        change,
        media,
        STALL,
        relocate::place_watched,
    )
    .await
}

type Place = fn(&relocate::Plan, relocate::Control) -> std::io::Result<relocate::Placement>;

/// What phase one moved, checked again under the locks before committing.
struct Moved {
    root: Option<Uuid>,
    from: String,
    to: String,
    paths: Vec<String>,
    records: Vec<Record>,
    placement: relocate::Placement,
}

use hamster_storage::moving::{self, Moving};

fn busy_error() -> Error {
    fail(StatusCode::CONFLICT, moving::BUSY)
}

/// Kept copies after a failed move: their originals were renamed or removed
/// meanwhile, so the copies are the only ones left. Never silently.
fn report_kept(mut error: Error, kept: Vec<String>) -> Error {
    if !kept.is_empty() {
        tracing::warn!(?kept, "a failed move kept files in the new folder");
        error.1.0["error"] = json!(format!(
            "{} The new folder keeps {} file(s) that could not be removed safely: {}.",
            error.1.0["error"].as_str().unwrap_or("The move failed."),
            kept.len(),
            kept.join(", ")
        ));
        error.1.0["kept"] = json!(kept);
    }
    error
}

/// Two phases, so a long copy never holds locks that imports need:
/// 1. Without a transaction or table lock: check, plan and place the files.
/// 2. Briefly, in lock order root folders → title → file tables (the order
///    imports use, so they cannot deadlock): check nothing changed meanwhile,
///    update and commit. Only then are the originals unlinked.
///
/// Any failure after phase one removes what it placed.
pub(crate) async fn apply_with(
    pool: &PgPool,
    kind: Kind,
    id: Uuid,
    change: Change,
    media: Option<PathBuf>,
    stall: std::time::Duration,
    place: Place,
) -> Reply {
    if change.quality_profile_id.is_none()
        && change.root_folder_id.is_none()
        && change.monitored.is_none()
    {
        return Err(invalid("Nothing to change."));
    }
    // Released when this function returns, after cleanup or rollback.
    // One folder change per title: a second move would take the first one's
    // hard links for its own, and the first one's rollback would then remove
    // the only remaining names.
    let busy = match change.root_folder_id {
        Some(_) => Some(moving::begin(kind.table(), id).ok_or_else(busy_error)?),
        None => None,
    };
    let moved = if change.move_files == Some(true) {
        prepare(pool, kind, id, &change, media, (stall, place), busy.clone()).await?
    } else {
        None
    };
    let result = commit(pool, kind, id, &change, moved.as_ref()).await;
    match (result, moved) {
        (Ok(()), Some(moved)) => {
            let count = moved.placement.len();
            let kept = tokio::task::spawn_blocking(move || relocate::cleanup(moved.placement))
                .await
                .unwrap_or_default();
            let mut body = read(pool, kind, id, None, None).await?.0;
            body["moved"] = json!(count);
            body["kept"] = json!(kept);
            Ok(Json(body))
        }
        (Ok(()), None) => {
            let mut body = read(pool, kind, id, None, None).await?.0;
            body["moved"] = json!(0);
            body["kept"] = json!([]);
            Ok(Json(body))
        }
        (Err(Committed::Unknown(e)), _) => {
            // The outcome is unknown. Both copies stay, so either state still finds the files.
            Err(e)
        }
        (Err(Committed::No(e)), moved) => {
            let kept = match moved {
                Some(moved) => {
                    tokio::task::spawn_blocking(move || relocate::rollback(moved.placement))
                        .await
                        .unwrap_or_default()
                }
                None => vec![],
            };
            Err(report_kept(e, kept))
        }
    }
}

async fn busy_encoding(conn: &mut PgConnection, kind: Kind, id: Uuid) -> Result<(), Error> {
    let column = match kind {
        Kind::Movie => "movie_id",
        Kind::Show => "tv_show_id",
        _ => return Ok(()),
    };
    let busy = sqlx::query_scalar::<_, bool>(&format!(
        "SELECT EXISTS(SELECT FROM media_versions WHERE {column}=$1 AND status IN ('queued','encoding'))"
    ))
    .bind(id)
    .fetch_one(conn)
    .await
    .map_err(db)?;
    if busy {
        return Err(fail(
            StatusCode::CONFLICT,
            "Wait until encoding finishes before moving the files.",
        ));
    }
    Ok(())
}

/// Phase one: everything up to placed files, without locks.
async fn prepare(
    pool: &PgPool,
    kind: Kind,
    id: Uuid,
    change: &Change,
    media: Option<PathBuf>,
    (stall, place): (std::time::Duration, Place),
    busy: Option<Arc<Moving>>,
) -> Result<Option<Moved>, Error> {
    let mut conn = pool.acquire().await.map_err(db)?;
    let now = current(&mut conn, kind, id, false).await?;
    let Some(target) = change.root_folder_id.filter(|r| Some(*r) != now.root) else {
        return Ok(None);
    };
    let to = folder(&mut conn, kind, target).await?;
    let Some(media) = media else {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Moving files needs HAMSTER_MEDIA_ROOT and write mode.",
        ));
    };
    let from = now.path.clone().ok_or_else(|| {
        invalid("This title has no library folder yet. Keep the files where they are.")
    })?;
    busy_encoding(&mut conn, kind, id).await?;
    // Neither folder may change its path until this move has ended.
    if let Some(busy) = &busy {
        busy.hold(
            &[now.root, Some(target)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
        );
    }
    let records = records(&mut conn, kind, id).await?;
    let mut paths: Vec<String> = records.iter().map(|r| r.path.clone()).collect();
    paths.dedup();
    let shared = shared(&mut conn, id, [&from, &to], &paths).await?;
    // Refuse up front while either folder is offline or too full.
    if let Some(problem) = storage(&mut conn, &from, &to).await? {
        return Err(offline(problem));
    }
    let extras = extras(&mut conn, kind, id, now.root, &paths).await?;
    drop(conn);
    let plan = inspect(media, &from, &to, paths.clone(), extras)
        .await
        .map_err(offline)?
        .map_err(disk)?;
    if plan.same_folder {
        return Err(invalid(SAME_FOLDER));
    }
    if !shared.is_empty() || !plan.conflicts().is_empty() {
        let conflicts = summary(&plan, &shared)["conflicts"].clone();
        let names: Vec<&str> = conflicts
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        return Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!(
                    "These files already exist in the new folder or belong to another title: {}. Hamster never replaces or reuses them. Nothing was moved.",
                    names.join(", ")
                ),
                "conflicts": conflicts,
            })),
        ));
    }
    if !plan.fits() {
        return Err(fail(StatusCode::INSUFFICIENT_STORAGE, &short(&plan)));
    }
    let placement = watched(plan, stall, place, busy).await?;
    Ok(Some(Moved {
        root: now.root,
        from,
        to,
        paths,
        records,
        placement,
    }))
}

/// Run `place` on its own thread. A long copy is fine while it makes
/// progress. Once nothing moves for `stall`, cancel it and stop waiting. The
/// title stays busy until the stuck call returns and its files are removed.
async fn watched(
    plan: relocate::Plan,
    stall: std::time::Duration,
    place: Place,
    busy: Option<Arc<Moving>>,
) -> Result<relocate::Placement, Error> {
    let progress = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (send, mut receive) = tokio::sync::oneshot::channel();
    let (counter, stop) = (progress.clone(), cancel.clone());
    std::thread::Builder::new()
        .name("library-move".into())
        .spawn(move || {
            let control = relocate::Control {
                progress: &counter,
                cancel: &stop,
            };
            let _ = send.send(place(&plan, control));
        })
        .map_err(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "Moving files failed."))?;
    let mut seen = 0;
    loop {
        match tokio::time::timeout(stall, &mut receive).await {
            Ok(Ok(result)) => {
                return result.map_err(disk);
            }
            Ok(Err(_)) => {
                return Err(fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Moving files failed.",
                ));
            }
            Err(_) => {
                let now = progress.load(Ordering::Relaxed);
                if now != seen {
                    seen = now;
                    continue;
                }
                tracing::warn!("library storage stopped responding while moving files");
                cancel.store(true, Ordering::Relaxed);
                tokio::spawn(async move {
                    if let Ok(Ok(placed)) = receive.await {
                        let kept = tokio::task::spawn_blocking(move || relocate::rollback(placed))
                            .await
                            .unwrap_or_default();
                        if !kept.is_empty() {
                            tracing::warn!(
                                ?kept,
                                "an abandoned move kept copies whose originals are gone"
                            );
                        }
                    }
                    drop(busy);
                });
                return Err(fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "The library storage stopped responding while moving the files. Nothing was changed. Files copied so far are removed once it responds again.",
                ));
            }
        }
    }
}

enum Committed {
    /// Rolled back or never started: undo placed files.
    No(Error),
    /// The commit itself failed: it may or may not have applied.
    Unknown(Error),
}

/// Phase two: validate, check that nothing changed since phase one, update.
async fn commit(
    pool: &PgPool,
    kind: Kind,
    id: Uuid,
    change: &Change,
    moved: Option<&Moved>,
) -> Result<(), Committed> {
    let mut tx = pool.begin().await.map_err(db).map_err(Committed::No)?;
    let checks = async {
        // Bounded waits: an import holding these locks finishes quickly.
        sqlx::query("SET LOCAL lock_timeout = '30s'")
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        // Root folder rows first, like imports, which lock them FOR UPDATE.
        let roots: Vec<Uuid> = [change.root_folder_id, moved.and_then(|m| m.root)]
            .into_iter()
            .flatten()
            .collect();
        // FOR SHARE, not KEY SHARE: their paths must not change until the commit.
        let paths: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id,path FROM root_folders WHERE id=ANY($1) ORDER BY id FOR SHARE",
        )
        .bind(&roots)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
        if let Some(moved) = moved {
            let path_of = |root: Option<Uuid>| {
                paths
                    .iter()
                    .find(|(id, _)| Some(*id) == root)
                    .map(|(_, p)| p.as_str())
            };
            // The files went to `to`. A library folder pointed elsewhere
            // meanwhile would leave the records naming the wrong place.
            if path_of(moved.root) != Some(moved.from.as_str())
                || path_of(change.root_folder_id) != Some(moved.to.as_str())
            {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "A library folder's path changed while the files were being moved. Nothing was changed. Try again.",
                ));
            }
        }
        let now = current(&mut tx, kind, id, true).await?;
        if let Some(profile) = change.quality_profile_id {
            let ok = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM quality_profiles WHERE id=$1 AND (media_type IS NULL OR media_type=$2))",
            )
            .bind(profile)
            .bind(kind.media())
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
            if !ok {
                return Err(invalid("Choose a quality profile for this media type."));
            }
        }
        let target = change.root_folder_id.filter(|r| Some(*r) != now.root);
        if let Some(target) = target {
            folder(&mut tx, kind, target).await?;
            if change.move_files.is_none() {
                return Err((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({
                        "error": "Choose whether to move the files to the new folder.",
                        "needsMoveChoice": true,
                    })),
                ));
            }
        }
        if let Some(moved) = moved {
            // Keep imports, removals and renames out until the commit.
            sqlx::query(
                "LOCK TABLE movie_files, episode_files, media_versions, book_files, track_files
                 IN SHARE ROW EXCLUSIVE MODE",
            )
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            busy_encoding(&mut tx, kind, id).await?;
            if now.root != moved.root
                || target.is_none()
                || records(&mut tx, kind, id).await? != moved.records
            {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "The title's files changed while they were being moved. Nothing was changed. Try again.",
                ));
            }
            // Another title may have started using one of these files meanwhile.
            let taken = shared(&mut tx, id, [&moved.from, &moved.to], &moved.paths).await?;
            if !taken.is_empty() {
                return Err((
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": "Another title started using some of these files while they were being moved. Nothing was changed.",
                        "conflicts": taken,
                    })),
                ));
            }
        }
        let mut sets = vec![];
        if change.quality_profile_id.is_some() {
            sets.push("quality_profile_id=$2");
        }
        if target.is_some() {
            sets.push("root_folder_id=$3");
        }
        if change.monitored.is_some() {
            sets.push("monitored=$4");
            if matches!(kind, Kind::Artist | Kind::Author) {
                sets.push(
                    "monitored_at=CASE WHEN $4 THEN COALESCE(monitored_at,now()) ELSE NULL END",
                );
            }
        }
        sets.push("updated_at=now()");
        // Identifiers are constants. Never interpolate supplied values.
        sqlx::query(&format!(
            "UPDATE {} SET {} WHERE id=$1",
            kind.table(),
            sets.join(",")
        ))
        .bind(id)
        .bind(change.quality_profile_id)
        .bind(target)
        .bind(change.monitored.unwrap_or(false))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        Ok(())
    };
    checks.await.map_err(Committed::No)?;
    tx.commit().await.map_err(db).map_err(Committed::Unknown)
}

#[cfg(test)]
#[path = "title_settings_tests.rs"]
mod tests;
