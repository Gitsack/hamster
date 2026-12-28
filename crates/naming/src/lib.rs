//! Administrator-reviewed, same-directory file naming. Mount behind the admin guard.
mod files;
mod pattern;
pub mod relocate;
#[cfg(test)]
mod tests;
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use hamster_auth::User;
use pattern::{KINDS, Kind};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    let mut routes = Router::new().route("/settings/naming-patterns", get(settings).put(update));
    for (path, kind) in [
        ("/movies/{id}/rename", Kind::Movies),
        ("/tvshows/{id}/rename", Kind::Tv),
        ("/artists/{id}/rename", Kind::Music),
        ("/authors/{id}/rename", Kind::Books),
    ] {
        routes = routes.route(path, post(rename).layer(Extension(kind)));
    }
    routes
}

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn fail(code: StatusCode, text: &str) -> Error {
    (code, Json(json!({"error":text})))
}
fn bad(text: &str) -> Error {
    fail(StatusCode::BAD_REQUEST, text)
}
fn stale() -> Error {
    fail(
        StatusCode::CONFLICT,
        "Preview expired or files changed. Preview again.",
    )
}
fn db(e: sqlx::Error) -> Error {
    tracing::error!(code=?e.as_database_error().and_then(|e|e.code()),"naming query failed");
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Library update failed. Inspect the files before retrying.",
    )
}
fn disk(e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::AlreadyExists {
        return fail(
            StatusCode::CONFLICT,
            "A destination already exists. No files replaced.",
        );
    }
    fail(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Check paths, permissions and hard link support. Files must be regular files under the configured media root, without symlinks.",
    )
}
fn access(user: &User, write: bool) -> Result<(), Error> {
    if !user.is_admin
        || (write
            && !matches!(
                std::env::var("HAMSTER_WRITABLE").as_deref(),
                Ok("1" | "true")
            ))
    {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator access required. Changes require write mode.",
        ));
    }
    Ok(())
}
async fn stored(conn: &mut PgConnection) -> Result<Value, Error> {
    let mut data =
        sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key='namingPatterns'")
            .fetch_optional(conn)
            .await
            .map_err(db)?
            .unwrap_or(json!({}));
    if let Some(raw) = data.as_str() {
        data = serde_json::from_str(raw).map_err(|_| bad("Invalid saved naming patterns."))?;
    }
    if !data.is_object()
        || KINDS
            .iter()
            .any(|k| data.get(k.fields().0).is_some_and(|v| !v.is_object()))
    {
        return Err(bad("Invalid saved naming patterns."));
    }
    Ok(data)
}
fn response(data: &Value) -> Json<Value> {
    Json(json!({"files":KINDS.map(|kind|kind.settings(data))}))
}
async fn settings(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    access(&user, false)?;
    let mut conn = pool.acquire().await.map_err(db)?;
    Ok(response(&stored(&mut conn).await?))
}
#[derive(Deserialize)]
struct Change {
    #[serde(rename = "mediaType")]
    kind: Kind,
    patterns: HashMap<String, String>,
}
async fn update(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(change): Json<Change>,
) -> Reply {
    access(&user, true)?;
    save_pattern(&pool, change).await
}

async fn save_pattern(pool: &PgPool, change: Change) -> Reply {
    let (media, field, _) = change.kind.fields();
    let value = change
        .patterns
        .get(field)
        .filter(|_| change.patterns.len() == 1)
        .ok_or_else(|| bad("Specify the file pattern for this library."))?;
    change.kind.validate(value)?;
    let mut tx = pool.begin().await.map_err(db)?;
    // Serialize merges, preserving legacy folder patterns and other libraries.
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('namingPatterns','{}',now()) ON CONFLICT(key) DO UPDATE SET updated_at=now()").execute(&mut *tx).await.map_err(db)?;
    let mut data = stored(&mut tx).await?;
    data[media][field] = json!(value);
    sqlx::query("UPDATE app_settings SET value=$1,updated_at=now() WHERE key='namingPatterns'")
        .bind(&data)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(response(&data))
}

struct Spec {
    table: &'static str,
    join: &'static str,
    values: &'static str,
    extensions: &'static str,
}
impl Kind {
    fn spec(self) -> Spec {
        let video = "mp4 m4v mkv webm avi mov wmv ts m2ts mpg mpeg";
        match self {
            Self::Movies => Spec {
                table: "movie_files",
                join: "JOIN movies p ON p.id=f.movie_id",
                values: "'movie_title',p.title,'year',p.year,'quality',f.quality",
                extensions: video,
            },
            Self::Tv => Spec {
                table: "episode_files",
                join: "JOIN episodes e ON e.id=f.episode_id JOIN tv_shows p ON p.id=e.tv_show_id",
                values: "'show_title',p.title,'episode_title',e.title,'season_number',e.season_number,'episode_number',e.episode_number",
                extensions: video,
            },
            Self::Music => Spec {
                table: "track_files",
                join: "JOIN tracks t ON t.id=f.track_id JOIN albums a ON a.id=t.album_id JOIN artists p ON p.id=a.artist_id",
                values: "'track_title',t.title,'track_number',t.track_number,'disc_number',t.disc_number",
                extensions: "mp3 flac m4a aac ogg opus wav",
            },
            Self::Books => Spec {
                table: "book_files",
                // Parts of an audiobook would all get the same name.
                join: "JOIN books b ON b.id=f.book_id AND f.part_number IS NULL JOIN authors p ON p.id=b.author_id",
                values: "'book_title',b.title,'year',left(b.release_date::text,4)",
                extensions: "epub pdf mobi azw3 cbz cbr cb7 m4b m4a mp3 flac aac ogg opus",
            },
        }
    }
}

#[derive(Debug, PartialEq)]
struct Item {
    id: Uuid,
    root: String,
    from: String,
    to: String,
    stamp: files::Stamp,
}
type Row = (Uuid, String, String, Value);
fn prepare(
    kind: Kind,
    pattern: String,
    media: PathBuf,
    rows: Vec<Row>,
) -> Result<(Vec<Item>, Vec<files::Pair>), Error> {
    kind.validate(&pattern)?;
    let mut destinations = HashSet::new();
    let mut sources = HashSet::new();
    let mut items = vec![];
    let mut pairs = vec![];
    for (id, root, from, values) in rows {
        let path = std::path::Path::new(&from);
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .filter(|ext| {
                kind.spec()
                    .extensions
                    .split_whitespace()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            })
            .ok_or_else(|| bad("Unsupported file extension."))?;
        let name = format!("{}.{extension}", pattern::render(&pattern, &values)?);
        let to = path.with_file_name(&name).to_string_lossy().into_owned();
        if from == to {
            continue;
        }
        let pair = files::inspect(&media, root.as_ref(), &from, &name).map_err(disk)?;
        if !destinations.insert((root.clone(), to.clone())) || !sources.insert(pair.stamp.inode) {
            return Err(fail(
                StatusCode::CONFLICT,
                "Several entries share a file or destination. Use a more specific naming pattern.",
            ));
        }
        items.push(Item {
            id,
            root,
            from,
            to,
            stamp: pair.stamp.clone(),
        });
        pairs.push(pair);
    }
    Ok((items, pairs))
}

struct Plan {
    user: Uuid,
    kind: Kind,
    target: Uuid,
    when: Instant,
    items: Vec<Item>,
}
static PENDING: LazyLock<Mutex<HashMap<Uuid, Plan>>> = LazyLock::new(Default::default);
fn preview(plan: Plan) -> Reply {
    let mut pending = PENDING.lock().unwrap();
    pending.retain(|_, p| p.when.elapsed() < Duration::from_secs(300));
    if pending.len() >= 64 {
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many open previews. Try again in five minutes.",
        ));
    }
    let items = plan
        .items
        .iter()
        .map(|i| json!({"from":i.from,"to":i.to}))
        .collect::<Vec<_>>();
    let token = Uuid::new_v4();
    if !items.is_empty() {
        pending.insert(token, plan);
    }
    Ok(Json(json!({"preview":true,"items":items,"token":token})))
}
fn take(token: Uuid, user: Uuid, kind: Kind, target: Uuid) -> Result<Vec<Item>, Error> {
    PENDING
        .lock()
        .unwrap()
        .remove(&token)
        .filter(|p| {
            p.user == user
                && p.kind == kind
                && p.target == target
                && p.when.elapsed() < Duration::from_secs(300)
        })
        .map(|p| p.items)
        .ok_or_else(stale)
}

#[derive(Deserialize, Default)]
struct Options {
    #[serde(default)]
    preview: bool,
}
#[derive(Deserialize)]
struct Confirm {
    token: Option<Uuid>,
}
async fn rename(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
    Query(options): Query<Options>,
    body: Option<Json<Confirm>>,
) -> Reply {
    access(&user, true)?;
    let media = std::env::var_os("HAMSTER_MEDIA_ROOT")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.parent().is_some())
        .ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "Configure a dedicated media root before renaming files.",
            )
        })?;
    let token = if options.preview {
        None
    } else {
        Some(
            body.and_then(|payload| payload.token)
                .ok_or_else(|| bad("Preview before confirming."))?,
        )
    };
    execute(pool, user.id, kind, id, media, token).await
}

async fn execute(
    pool: PgPool,
    user: Uuid,
    kind: Kind,
    target: Uuid,
    media: PathBuf,
    token: Option<Uuid>,
) -> Reply {
    // A rename while the files move to another folder would strand the copy.
    let owner = match kind {
        Kind::Movies => "movies",
        Kind::Tv => "tv_shows",
        Kind::Music => "artists",
        Kind::Books => "authors",
    };
    if hamster_storage::moving::busy(owner, target) {
        return Err(fail(StatusCode::CONFLICT, hamster_storage::moving::BUSY));
    }
    let expected = token.map(|t| take(t, user, kind, target)).transpose()?;
    let spec = kind.spec();
    let mut tx = pool.begin().await.map_err(db)?;
    if expected.is_some() {
        sqlx::query("SELECT id FROM app_settings WHERE key='namingPatterns' FOR SHARE")
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    let pattern = kind.pattern(&stored(&mut tx).await?).to_owned();
    let query = format!(
        "SELECT f.id,r.path,f.relative_path,jsonb_build_object({}) FROM {} f {}
        JOIN root_folders r ON r.id=p.root_folder_id
        WHERE p.id=$1 AND (r.media_type=$2 OR r.media_type IS NULL)
        ORDER BY f.id LIMIT 513 {}",
        spec.values,
        spec.table,
        spec.join,
        if expected.is_some() { "FOR UPDATE" } else { "" }
    );
    let rows = sqlx::query_as::<_, Row>(&query)
        .bind(target)
        .bind(kind.fields().0)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
    if rows.len() > 512 {
        return Err(bad("Rename supports up to 512 files per title or creator."));
    }
    let (items, pairs) = tokio::task::spawn_blocking(move || prepare(kind, pattern, media, rows))
        .await
        .map_err(|_| stale())??;
    // Refuse to orphan another catalog entry or to reuse a registered name
    // whose physical file is missing. All rows here belong to the same parent.
    if let Some(first) = items.first() {
        let paths = items
            .iter()
            .flat_map(|i| [i.from.as_str(), i.to.as_str()])
            .collect::<Vec<_>>();
        let mut count = 0;
        for category in KINDS {
            let other = category.spec();
            let sql = format!(
                "SELECT count(*) FROM {} f {} JOIN root_folders r ON r.id=p.root_folder_id WHERE r.path=$1 AND f.relative_path=ANY($2)",
                other.table, other.join
            );
            count += sqlx::query_scalar::<_, i64>(&sql)
                .bind(&first.root)
                .bind(&paths)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
        }
        if count != items.len() as i64 {
            return Err(fail(
                StatusCode::CONFLICT,
                "Another catalog entry uses one of these file names.",
            ));
        }
    }
    let Some(expected) = expected else {
        tx.rollback().await.map_err(db)?;
        return preview(Plan {
            user,
            kind,
            target,
            when: Instant::now(),
            items,
        });
    };
    if items != expected || items.is_empty() {
        return Err(stale());
    }
    let sql = format!(
        "UPDATE {} SET relative_path=$1,updated_at=now() WHERE id=$2 AND relative_path=$3",
        spec.table
    );
    for entry in &items {
        if sqlx::query(&sql)
            .bind(&entry.to)
            .bind(entry.id)
            .bind(&entry.from)
            .execute(&mut *tx)
            .await
            .map_err(db)?
            .rows_affected()
            != 1
        {
            return Err(stale());
        }
    }
    let pairs = tokio::task::spawn_blocking(move || files::publish(pairs))
        .await
        .map_err(|_| stale())?
        .map_err(disk)?;
    // If commit fails ambiguously, keep both names. Either database outcome
    // still resolves to the same bytes. Only acknowledged commits can unlink.
    tx.commit().await.map_err(db)?;
    let retained = tokio::task::spawn_blocking(move || files::cleanup(pairs))
        .await
        .map_err(|_| stale())?;
    Ok(Json(
        json!({"preview":false,"moved":items.len(),"retained":retained}),
    ))
}
