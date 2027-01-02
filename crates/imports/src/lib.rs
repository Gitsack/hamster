//! Imports. Mount inside the server's authenticated administrator guard.
mod automatic;
mod cleanup;
mod client_files;
pub use automatic::run;
mod files;
mod folder;
pub use folder::{Evidence, Found, Leftover, Sought, leftover, leftovers};
mod links;
mod new_title;
mod packs;
mod regroup;
mod release;
mod removal;
mod routes;
mod scan;
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
type Season = (String, Option<i32>, i32);
type Target = (Uuid, String, String, Option<Season>);
fn fail(status: StatusCode, message: &str) -> Error {
    (status, Json(json!({"error":message})))
}
fn stale() -> Error {
    fail(
        StatusCode::CONFLICT,
        "Preview expired or files changed. Check the source and preview again.",
    )
}
fn db(e: sqlx::Error) -> Error {
    tracing::error!(code=?e.as_database_error().and_then(|e|e.code()),"import query failed");
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not update the library. Verify the destination before retrying.",
    )
}
/// A database that was not migrated still limits paths to 255 characters.
fn unsaved(e: sqlx::Error) -> Error {
    if e.as_database_error().and_then(|e| e.code()).as_deref() == Some("22001") {
        return fail(
            StatusCode::CONFLICT,
            "This path is too long for the current database. Nothing was linked or copied. Back up the database, restart Hamster with HAMSTER_MIGRATE=true and try again, or shorten the folder names.",
        );
    }
    db(e)
}
fn file_error(e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::AlreadyExists {
        return fail(
            StatusCode::CONFLICT,
            "The destination already exists. No files replaced.",
        );
    }
    tracing::warn!(kind=?e.kind(),"import file operation failed");
    fail(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Check file paths, permissions and available space. Only regular files and real directories are supported.",
    )
}
/// Refuse to write while the library storage is away. Downloads stay pending.
async fn online(conn: &mut PgConnection, root: &str) -> Result<(), Error> {
    hamster_storage::ready(conn, root)
        .await
        .map_err(db)?
        .map_err(|problem| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("{problem} Nothing was changed. Try again when the storage is back."),
            )
        })
}
fn access(user: &User) -> Result<PathBuf, Error> {
    if !user.is_admin
        || !matches!(
            std::env::var("HAMSTER_WRITABLE").as_deref(),
            Ok("true" | "1")
        )
    {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator write access required.",
        ));
    }
    root("HAMSTER_MEDIA_ROOT")
}
fn root(key: &str) -> Result<PathBuf, Error> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.parent().is_some())
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "Check the configured media and download roots.",
            )
        })
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .merge(client_files::router())
        .merge(folder::router())
        .merge(routes::router())
        .merge(links::router())
        .merge(new_title::router())
        .merge(packs::router())
        .merge(regroup::router())
        .merge(removal::router())
        .route("/files/cleanup-completed", post(cleanup::handle))
        .route("/imports/roots", get(scan::roots))
        .route("/imports/candidates", get(scan::candidates))
        .route("/imports/sources", get(sources))
        .route("/imports/targets", get(targets))
        .route("/imports/preview", post(preview))
        .route("/imports/confirm", post(confirm))
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Movie,
    Episode,
    Book,
    Audiobook,
    Track,
}

struct Spec {
    table: &'static str,
    label: &'static str,
    join: &'static str,
    media: &'static str,
    file: &'static str,
    extensions: &'static str,
    lock: &'static str,
    /// Limits which entries of the table a new file can belong to.
    filter: &'static str,
}
const AUDIOBOOK: &str = "m4b m4a mp3 flac aac ogg opus";
impl Kind {
    /// Lookups by an existing file record use the Book join for every format.
    const ALL: [Self; 5] = [
        Self::Movie,
        Self::Episode,
        Self::Book,
        Self::Audiobook,
        Self::Track,
    ];
    fn accepts(self, path: &Path) -> bool {
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                self.spec()
                    .extensions
                    .split_whitespace()
                    .any(|e| e.eq_ignore_ascii_case(ext))
            })
    }
    /// A registered book can hold text or audio.
    fn holds(self, path: &Path) -> bool {
        self.accepts(path) || (self == Self::Book && Self::Audiobook.accepts(path))
    }
    // Include the folder metadata in both preview and the locked target recheck.
    fn season_sql(self) -> &'static str {
        match self {
            Self::Episode => "ROW(p.title, p.year, i.season_number)",
            _ => "NULL::record",
        }
    }
    fn spec(self) -> Spec {
        let video = "mp4 m4v mkv webm avi mov wmv ts m2ts mpg mpeg";
        match self {
            Self::Movie => Spec {
                table: "movies",
                label: "concat_ws(' · ',i.title,i.year)",
                join: "movies i JOIN root_folders r ON r.id=i.root_folder_id",
                media: "movies",
                file: "movie",
                extensions: video,
                lock: "i,r",
                filter: "true",
            },
            Self::Episode => Spec {
                table: "episodes",
                label: "concat(p.title, ' · S', i.season_number, ' E', i.episode_number, ' ', i.title)",
                join: "episodes i JOIN tv_shows p ON i.tv_show_id=p.id JOIN root_folders r ON r.id=p.root_folder_id",
                media: "tv",
                file: "episode",
                extensions: video,
                lock: "i,p,r",
                filter: "true",
            },
            Self::Book => Spec {
                table: "books",
                label: "concat_ws(' · ',p.name,i.title)",
                join: "books i JOIN authors p ON p.id=i.author_id JOIN root_folders r ON r.id=p.root_folder_id",
                media: "books",
                file: "book",
                extensions: "epub pdf mobi azw3 cbz cbr cb7",
                lock: "i,p,r",
                filter: "i.kind<>'audiobook'",
            },
            Self::Audiobook => Spec {
                extensions: AUDIOBOOK,
                filter: "i.kind='audiobook'",
                ..Self::Book.spec()
            },
            Self::Track => Spec {
                table: "tracks",
                label: "concat_ws(' · ',p.name,a.title,i.track_number,i.title)",
                join: "tracks i JOIN albums a ON a.id=i.album_id JOIN artists p ON p.id=a.artist_id JOIN root_folders r ON r.id=p.root_folder_id",
                media: "music",
                file: "track",
                extensions: "mp3 flac m4a aac ogg opus wav",
                lock: "i,p,a,r",
                filter: "true",
            },
        }
    }
}

async fn find(
    conn: &mut PgConnection,
    kind: Kind,
    q: &str,
    id: Option<Uuid>,
    lock: bool,
) -> Result<Vec<Target>, Error> {
    find_free(conn, kind, q, id, lock, None).await
}
/// With a part number, also return an audiobook that lacks only this part.
async fn find_free(
    conn: &mut PgConnection,
    kind: Kind,
    q: &str,
    id: Option<Uuid>,
    lock: bool,
    part: Option<i32>,
) -> Result<Vec<Target>, Error> {
    let s = kind.spec();
    let free = match part {
        Some(part) if kind == Kind::Audiobook => format!(
            "NOT EXISTS(SELECT FROM book_files WHERE book_id=i.id AND coalesce(part_number,{part})={part})"
        ),
        _ => format!(
            "NOT COALESCE(i.has_file,false) AND NOT EXISTS(SELECT FROM {f}_files WHERE {f}_id=i.id)",
            f = s.file
        ),
    };
    let sql = format!(
        "SELECT i.id,{} AS label,r.path,{} FROM {} WHERE (r.media_type=$1 OR r.media_type IS NULL)
        AND {} AND {free}
        AND ($2::uuid IS NULL OR i.id=$2) AND strpos(lower({}),lower($3))>0
        ORDER BY label,i.id LIMIT 50 {}",
        s.label,
        kind.season_sql(),
        s.join,
        s.filter,
        s.label,
        if lock {
            format!("FOR UPDATE OF {}", s.lock)
        } else {
            String::new()
        }
    );
    sqlx::query_as(&sql)
        .bind(s.media)
        .bind(id)
        .bind(q)
        .fetch_all(conn)
        .await
        .map_err(db)
}

#[derive(Deserialize)]
struct Search {
    kind: Kind,
    #[serde(default)]
    q: String,
}
async fn targets(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(query): Query<Search>,
) -> Reply {
    let media = access(&user)?;
    let mut conn = pool.acquire().await.map_err(db)?;
    let rows = find(&mut conn, query.kind, &query.q, None, false).await?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .filter(|(_, _, path, _)| Path::new(path).starts_with(&media))
            .map(|(id, label, path, _)| json!({"id":id,"label":label,"root":path}))
            .collect(),
    )))
}
async fn sources(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    access(&user)?;
    let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
    let rows=sqlx::query_as::<_,(String,String)>("SELECT title,output_path FROM downloads WHERE status='importing' AND output_path IS NOT NULL AND progress>=100 ORDER BY completed_at DESC LIMIT 100").fetch_all(&pool).await.map_err(db)?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .filter_map(|(title, path)| {
                let path = Path::new(&path).strip_prefix(&downloads).ok()?.to_str()?;
                Some(json!({"title":title,"path":path}))
            })
            .collect(),
    )))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    kind: Kind,
    target_id: Uuid,
    root_id: Option<Uuid>,
    source: String,
    #[serde(default)]
    link_in_place: bool,
}
struct Plan {
    user: Uuid,
    kind: Kind,
    target: Target,
    source: PathBuf,
    link_in_place: bool,
    /// Set for one file of an audiobook in several parts.
    part: Option<i32>,
    stamp: files::Stamp,
    created: Instant,
}
static PLANS: LazyLock<Mutex<HashMap<Uuid, Plan>>> = LazyLock::new(Mutex::default);
static COPY: Semaphore = Semaphore::const_new(1);
fn internal(_: tokio::task::JoinError) -> Error {
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Import interrupted. Check the destination.",
    )
}
async fn preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Selection>,
) -> Reply {
    let media = access(&user)?;
    let source = PathBuf::from(input.source);
    let link_in_place = input.link_in_place;
    if !input.kind.accepts(&source) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Choose a supported file for this media type.",
        ));
    }
    let mut conn = pool.acquire().await.map_err(db)?;
    let target = find(&mut conn, input.kind, "", Some(input.target_id), false)
        .await?
        .pop()
        .ok_or_else(stale)?;
    if let Some(root_id) = input.root_id
        && (!link_in_place
            || !sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM root_folders WHERE id=$1 AND path=$2)",
            )
            .bind(root_id)
            .bind(&target.2)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?)
    {
        return Err(stale());
    }
    online(&mut conn, &target.2).await?;
    drop(conn);
    let dest = PathBuf::from(&target.2);
    let season = target.3.clone();
    let (source, name, stamp) = tokio::task::spawn_blocking(move || {
        if link_in_place {
            let stamp = files::existing(&media, &dest, &source).map_err(file_error)?;
            Ok((source.clone(), source, stamp))
        } else {
            let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
            let path = downloads.join(&source);
            let pair = files::open(&downloads, &media, &path, &dest, None, season.as_ref())
                .map_err(file_error)?;
            Ok((path, PathBuf::from(pair.name), pair.stamp))
        }
    })
    .await
    .map_err(internal)??;
    let token = Uuid::new_v4();
    let response = json!({"token":token,"title":target.1,"destination":Path::new(&target.2).join(name),"bytes":stamp.bytes});
    let mut plans = PLANS.lock().unwrap();
    plans.retain(|_, plan| plan.created.elapsed() < Duration::from_secs(300));
    if plans.len() >= 256 {
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending imports. Try again in five minutes.",
        ));
    }
    plans.insert(
        token,
        Plan {
            user: user.id,
            kind: input.kind,
            target,
            source,
            stamp,
            link_in_place,
            part: None,
            created: Instant::now(),
        },
    );
    Ok(Json(response))
}

#[derive(Deserialize)]
struct Confirmation {
    token: Uuid,
}
async fn confirm(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Confirmation>,
) -> Reply {
    let media = access(&user)?;
    let permit = COPY
        .try_acquire()
        .map_err(|_| fail(StatusCode::TOO_MANY_REQUESTS, "Another import is running."))?;
    let plan = PLANS
        .lock()
        .unwrap()
        .remove(&input.token)
        .filter(|p| p.user == user.id && p.created.elapsed() < Duration::from_secs(300))
        .ok_or_else(stale)?;
    // Finish the transaction if the browser disconnects during the copy.
    tokio::spawn(async move {
        let _permit = permit;
        online(&mut *pool.acquire().await.map_err(db)?, &plan.target.2).await?;
        if plan.link_in_place {
            return record(pool, None, plan, media).await;
        }
        let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
        let base = media.clone();
        let staged = tokio::task::spawn_blocking(move || {
            let pair = files::open(
                &downloads,
                &base,
                &plan.source,
                Path::new(&plan.target.2),
                None,
                plan.target.3.as_ref(),
            )
            .map_err(file_error)?;
            if pair.stamp != plan.stamp {
                return Err(stale());
            }
            Ok((pair.stage().map_err(file_error)?, plan))
        })
        .await
        .map_err(internal)??;
        record(pool, Some(staged.0), staged.1, media).await
    })
    .await
    .map_err(internal)?
}

async fn record(pool: PgPool, staged: Option<files::Staged>, plan: Plan, media: PathBuf) -> Reply {
    save(
        &pool,
        pool.begin().await.map_err(db)?,
        staged,
        plan,
        media,
        None,
    )
    .await
}

/// Refuse a path that any library entry of this root already uses.
async fn unregistered(conn: &mut PgConnection, root: &str, name: &str) -> Result<(), Error> {
    for kind in [Kind::Movie, Kind::Episode, Kind::Book, Kind::Track] {
        let spec = kind.spec();
        let check = format!(
            "SELECT EXISTS(SELECT FROM {} JOIN {f}_files x ON x.{f}_id=i.id WHERE r.path=$1 AND x.relative_path=$2)",
            spec.join,
            f = spec.file
        );
        if sqlx::query_scalar::<_, bool>(&check)
            .bind(root)
            .bind(name)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?
        {
            return Err(fail(
                StatusCode::CONFLICT,
                "This file is already registered.",
            ));
        }
    }
    Ok(())
}

async fn save(
    pool: &PgPool,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    staged: Option<files::Staged>,
    plan: Plan,
    media: PathBuf,
    download: Option<Uuid>,
) -> Reply {
    let data = json!({"id":plan.target.0,"title":plan.target.1,"mediaType":plan.kind.spec().media});
    let file = attach(&mut tx, staged, plan, media, download).await?;
    tx.commit().await.map_err(db)?;
    let notifications = pool.clone();
    tokio::spawn(async move {
        hamster_integrations::emit(&notifications, "import.completed", data).await;
    });
    Ok(Json(json!({"fileId":file})))
}

/// Register one file inside the caller's transaction, after checking the target and the
/// file once more. Returns the new file record.
async fn attach(
    tx: &mut PgConnection,
    staged: Option<files::Staged>,
    plan: Plan,
    media: PathBuf,
    download: Option<Uuid>,
) -> Result<Uuid, Error> {
    let id = plan.target.0;
    if find_free(&mut *tx, plan.kind, "", Some(id), true, plan.part)
        .await?
        .pop()
        != Some(plan.target.clone())
    {
        return Err(stale());
    }
    let name = if let Some(copy) = &staged {
        copy.name.clone()
    } else {
        let dest = PathBuf::from(&plan.target.2);
        let source = plan.source.clone();
        let stamp = hamster_storage::run(&plan.target.2, move || {
            files::existing(&media, &dest, &source)
        })
        .await
        .map_err(|problem| fail(StatusCode::SERVICE_UNAVAILABLE, &problem.to_string()))?
        .map_err(file_error)?;
        if stamp != plan.stamp {
            return Err(stale());
        }
        plan.source.to_str().ok_or_else(stale)?.to_owned()
    };
    // The target query locks the shared root. Check for an existing registration
    // after acquiring the lock, including stale records whose file is missing.
    unregistered(&mut *tx, &plan.target.2, &name).await?;
    let s = plan.kind.spec();
    let (column, value) = match plan.kind {
        Kind::Movie => ("", ""),
        Kind::Episode => (",tv_show_id", ",tv_show_id"),
        Kind::Book => (",format", ",lower(regexp_replace($2, '^.*[.]', ''))"),
        Kind::Audiobook => (
            ",format,part_number",
            ",lower(regexp_replace($2, '^.*[.]', '')),$4",
        ),
        Kind::Track => (",album_id", ",album_id"),
    };
    let insert = format!(
        "INSERT INTO {f}_files ({f}_id,relative_path,size_bytes,date_added,created_at{column}) SELECT id,$2,$3,now(),now(){value} FROM {table} WHERE id=$1 RETURNING id",
        f = s.file,
        table = s.table
    );
    let mut query = sqlx::query_scalar::<_, Uuid>(&insert)
        .bind(id)
        .bind(&name)
        .bind(plan.stamp.bytes);
    if plan.kind == Kind::Audiobook {
        query = query.bind(plan.part)
    }
    let file = query.fetch_one(&mut *tx).await.map_err(unsaved)?;
    let mut update = format!(
        "UPDATE {} SET has_file=true,requested=false,updated_at=now()",
        s.table
    );
    if matches!(plan.kind, Kind::Episode | Kind::Track) {
        update.push_str(&format!(",{}_file_id=$2", s.file))
    }
    update.push_str(" WHERE id=$1");
    let mut query = sqlx::query(&update).bind(id);
    if matches!(plan.kind, Kind::Episode | Kind::Track) {
        query = query.bind(file)
    }
    query.execute(&mut *tx).await.map_err(db)?;
    if plan.link_in_place {
        // A linked file no longer waits on the Review page, wherever it was linked from.
        sqlx::query("UPDATE unmatched_files u SET status='matched',updated_at=now() FROM root_folders r WHERE r.id=u.root_folder_id AND r.path=$1 AND u.relative_path=$2 AND u.status='pending'")
            .bind(&plan.target.2)
            .bind(&name)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    if !plan.link_in_place && plan.kind != Kind::Track {
        let sql = format!(
            "UPDATE downloads SET status='completed',completed_at=COALESCE(completed_at,now()),updated_at=now(),output_path=$1,nzb_info=CASE WHEN jsonb_typeof(nzb_info)='object' THEN nzb_info-'import' ELSE nzb_info END WHERE status='importing' AND progress>=100 AND (output_path=$1 OR starts_with($1,rtrim(output_path,'/')||'/')) AND {}_id=$2 AND ($3::uuid IS NULL OR id=$3)",
            s.file
        );
        let updated = sqlx::query(&sql)
            .bind(plan.source.to_str())
            .bind(id)
            .bind(download)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        if download.is_some() && updated.rows_affected() != 1 {
            return Err(stale());
        }
    }
    if let Some(staged) = staged {
        tokio::task::spawn_blocking(move || {
            staged.publish(Path::new(&plan.target.2), plan.stamp.bytes)
        })
        .await
        .map_err(internal)?
        .map_err(file_error)?;
    }
    Ok(file)
}

#[cfg(test)]
mod outage_tests;
#[cfg(test)]
mod tests;
