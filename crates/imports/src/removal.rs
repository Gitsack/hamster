//! Single file and TV series removal. Only a reviewed, one-use
//! preview may touch disk. Detaching a record never needs filesystem access.
use super::*;
use rustix::fs::{AtFlags, Mode, RenameFlags, openat, renameat_with, unlinkat};
use std::fs::File;
mod records;
mod series;
mod shows;
#[cfg(test)]
use shows::{execute_series, prepare_series};
#[cfg(test)]
mod series_tests;
#[cfg(test)]
mod tests;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .merge(shows::router())
        .route("/files/removal/detach", post(detach))
        .route("/files/removal/preview", post(preview))
        .route("/files/removal/confirm", post(confirm))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    section: String,
    id: Uuid,
    episode_id: Option<Uuid>,
    files: Vec<SelectedFile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectedFile {
    id: Uuid,
    path: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    token: Uuid,
    confirm: String,
}
#[derive(PartialEq, Debug)]
struct Record {
    id: Uuid,
    root: PathBuf,
    path: String,
    bytes: i64,
}
struct Plan {
    user: Uuid,
    when: Instant,
    selected: Selection,
    records: Vec<Record>,
    stamps: Vec<files::Stamp>,
}
const TTL: Duration = Duration::from_secs(300);
static PENDING: LazyLock<Mutex<HashMap<Uuid, Plan>>> = LazyLock::new(Mutex::default);

fn validate(s: &Selection) -> Result<(), Error> {
    if s.files.is_empty()
        || s.files.len() > 128
        || s.files
            .iter()
            .any(|f| f.path.len() > 4096 || f.path.is_empty())
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Select up to 128 library files.",
        ));
    }
    Ok(())
}

async fn detach(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(selected): Json<Selection>,
) -> Reply {
    links::authorize(&user, true)?;
    validate(&selected)?;
    let mut tx = pool.begin().await.map_err(db)?;
    let rows = records::load(&mut tx, &selected, false).await?;
    records::remove(&mut tx, &selected).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"unlinked":rows.len()})))
}
async fn preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(selected): Json<Selection>,
) -> Reply {
    prepare(&pool, user.id, access(&user)?, selected).await
}
async fn confirm(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(body): Json<Confirmation>,
) -> Reply {
    let media = access(&user)?;
    if body.confirm != "delete" {
        return Err(fail(StatusCode::BAD_REQUEST, "Confirm permanent deletion."));
    }
    // A disconnected client must not interrupt the commit and final cleanup.
    tokio::spawn(async move { execute(&pool, user.id, media, body.token).await })
        .await
        .map_err(internal)?
}

/// Refuse while the files' title is moving to another library folder:
/// removing a file mid-move would strand its copy in the new folder.
async fn moving(conn: &mut PgConnection, s: &Selection) -> Result<(), Error> {
    use hamster_storage::moving::{BUSY, busy};
    let owner: Option<(&str, Uuid)> = match s.section.as_str() {
        "movies" => Some(("movies", s.id)),
        "tvshows" => Some(("tv_shows", s.id)),
        "albums" => sqlx::query_scalar("SELECT artist_id FROM albums WHERE id=$1")
            .bind(s.id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db)?
            .map(|id| ("artists", id)),
        "books" => sqlx::query_scalar("SELECT author_id FROM books WHERE id=$1")
            .bind(s.id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db)?
            .map(|id| ("authors", id)),
        "versions" => sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>)>(
            "SELECT movie_id,tv_show_id FROM media_versions WHERE id=$1",
        )
        .bind(s.id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db)?
        .and_then(|row| match row {
            (Some(movie), _) => Some(("movies", movie)),
            (None, Some(show)) => Some(("tv_shows", show)),
            _ => None,
        }),
        _ => None,
    };
    if owner.is_some_and(|(table, id)| busy(table, id)) {
        return Err(fail(StatusCode::CONFLICT, BUSY));
    }
    Ok(())
}

fn changed() -> Error {
    fail(
        StatusCode::CONFLICT,
        "The preview expired or a file changed. Review the files again.",
    )
}
fn disk_error() -> Error {
    fail(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Cannot safely delete this file. Check its location, size and folder permissions.",
    )
}

fn inspect(media: &Path, record: &Record, section: &str) -> Result<files::Stamp, Error> {
    let path = Path::new(&record.path);
    let kind = match section {
        "movies" | "versions" => Kind::Movie,
        "tvshows" => Kind::Episode,
        "albums" => Kind::Track,
        "books" => Kind::Book,
        _ => return Err(changed()),
    };
    let parent = path.parent().ok_or_else(changed)?;
    let local_root = files::local(&record.root);
    if !local_root.starts_with(files::local(media))
        || files::local(&record.root.join(parent)) != local_root.join(parent)
        || !kind.holds(path)
    {
        return Err(disk_error());
    }
    let stamp = files::existing(media, &record.root, path).map_err(|_| disk_error())?;
    if stamp.links != 1 {
        return Err(fail(
            StatusCode::CONFLICT,
            "This file has multiple hard links. You can remove it from Hamster and keep it on disk.",
        ));
    }
    if stamp.bytes != record.bytes {
        return Err(changed());
    }
    Ok(stamp)
}
async fn prepare(pool: &PgPool, user: Uuid, media: PathBuf, selected: Selection) -> Reply {
    validate(&selected)?;
    let mut tx = pool.begin().await.map_err(db)?;
    let records = records::load(&mut tx, &selected, true).await?;
    tx.commit().await.map_err(db)?;
    let plan = tokio::task::spawn_blocking(move || {
        let stamps = records
            .iter()
            .map(|r| inspect(&media, r, &selected.section))
            .collect::<Result<Vec<_>, _>>()?;
        Ok::<_, Error>(Plan {
            user,
            when: Instant::now(),
            selected,
            records,
            stamps,
        })
    })
    .await
    .map_err(internal)??;
    let token = Uuid::new_v4();
    let files: Vec<_> = plan
        .records
        .iter()
        .map(|f| json!({"id":f.id,"path":f.path,"bytes":f.bytes}))
        .collect();
    let mut pending = PENDING.lock().unwrap();
    pending.retain(|_, p| p.when.elapsed() < TTL);
    if pending.len() >= 128 {
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending removal previews. Try again in a few minutes.",
        ));
    }
    pending.insert(token, plan);
    Ok(Json(json!({"token":token,"files":files})))
}

// Move each file to a unique sibling first. If staging or the transaction
// fails, restore without overwriting anything that appeared in the meantime.
struct Staged {
    dir: File,
    name: String,
    hidden: String,
    file: File,
    restore: bool,
}
impl Staged {
    fn check(&self) -> Result<(), Error> {
        let current: File = openat(&self.dir, self.hidden.as_str(), files::FLAGS, Mode::empty())
            .map_err(|_| changed())?
            .into();
        if files::inspect(&current, &self.dir).map_err(|_| changed())?
            != files::inspect(&self.file, &self.dir).map_err(|_| changed())?
        {
            return Err(changed());
        }
        Ok(())
    }
    fn stage(
        media: &Path,
        record: &Record,
        section: &str,
        stamp: &files::Stamp,
    ) -> Result<Self, Error> {
        if &inspect(media, record, section)? != stamp {
            return Err(changed());
        }
        let path = Path::new(&record.path);
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(changed)?
            .to_owned();
        let root = files::directory(&record.root).map_err(|_| disk_error())?;
        let dir = files::directory(&record.root.join(path.parent().ok_or_else(changed)?))
            .map_err(|_| disk_error())?;
        let file: File = openat(&dir, name.as_str(), files::FLAGS, Mode::empty())
            .map_err(|_| changed())?
            .into();
        if &files::inspect(&file, &root).map_err(|_| changed())? != stamp {
            return Err(changed());
        }
        let hidden = format!(".hamster-{}.deleting", Uuid::new_v4());
        renameat_with(
            &dir,
            name.as_str(),
            &dir,
            hidden.as_str(),
            RenameFlags::NOREPLACE,
        )
        .map_err(|_| disk_error())?;
        let staged = Self {
            dir,
            name,
            hidden,
            file,
            restore: true,
        };
        staged.check()?;
        Ok(staged)
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        if self.restore
            && renameat_with(
                &self.dir,
                self.hidden.as_str(),
                &self.dir,
                self.name.as_str(),
                RenameFlags::NOREPLACE,
            )
            .is_err()
        {
            tracing::error!(temporary=%self.hidden,original=%self.name,"File removal needs manual recovery");
        }
    }
}

async fn execute(pool: &PgPool, user: Uuid, media: PathBuf, token: Uuid) -> Reply {
    let plan = {
        let mut pending = PENDING.lock().unwrap();
        if !pending
            .get(&token)
            .is_some_and(|p| p.user == user && p.when.elapsed() < TTL)
        {
            return Err(changed());
        }
        pending.remove(&token).ok_or_else(changed)?
    };
    let mut tx = pool.begin().await.map_err(db)?;
    if records::load(&mut tx, &plan.selected, true).await? != plan.records {
        return Err(changed());
    }
    records::remove(&mut tx, &plan.selected).await?;
    finish(tx, media, plan.records, plan.stamps, plan.selected.section).await
}

// Both file and series removals use the same staged operation. Keep the
// database locks through the last rename and restore on any failed commit.
async fn finish(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    media: PathBuf,
    records: Vec<Record>,
    stamps: Vec<files::Stamp>,
    section: String,
) -> Reply {
    if records.len() != stamps.len() {
        return Err(changed());
    }
    let staged = tokio::task::spawn_blocking(move || {
        records
            .iter()
            .zip(&stamps)
            .map(|(r, s)| Staged::stage(&media, r, &section, s))
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(internal)??;
    tx.commit().await.map_err(db)?;
    tokio::task::spawn_blocking(move || {
        let count = staged.len();
        let mut failed = false;
        for mut file in staged {
            file.restore = false;
            if file.check().is_err() || unlinkat(&file.dir, file.hidden.as_str(), AtFlags::empty()).is_err() {
                tracing::error!(temporary=%file.hidden,original=%file.name,"Could not finish permanent file deletion");
                failed = true;
            }
        }
        if failed {
            return Err(fail(StatusCode::INTERNAL_SERVER_ERROR,"Removed from Hamster, but disk cleanup is incomplete. Check server logs for the remaining files."));
        }
        Ok(Json(json!({"deleted":count})))
    }).await.map_err(internal)?
}
