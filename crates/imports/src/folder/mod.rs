//! Add a folder that already holds movies and shows, without moving a file.
//!
//! A check reads the folder and looks titles up. The administrator then reviews every
//! file, adds the selected ones and can undo that later. A new title is saved together
//! with its first file, neither requested nor followed, so automation never sees it as
//! wanted. Only the database changes at any point.
use super::*;
use axum::{
    extract::Path as Param,
    routing::{delete, patch},
};
use std::collections::HashSet;

mod add;
mod check;
mod leftover;
mod names;
mod review;
mod storage;
mod undo;
pub use leftover::{Evidence, Found, Leftover, Sought, leftover, leftovers};
use review::{Entry, Library, Review};

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/imports/folders", get(list).post(start))
        .route("/imports/leftover", get(leftover::ask))
        .route("/imports/folders/{id}", delete(discard).get(show))
        .route("/imports/folders/{id}/continue", post(proceed))
        .route("/imports/folders/{id}/titles/{title}", patch(choose))
        .route("/imports/folders/{id}/files", patch(select))
        .route("/imports/folders/{id}/add", post(add))
        .route("/imports/folders/{id}/undo", get(undo_preview).post(undo))
}

/// Checks with a worker in this process. One in the database without a worker was
/// interrupted, by a restart or lost storage, and can be continued.
static RUNNING: LazyLock<Mutex<HashSet<Uuid>>> = LazyLock::new(Mutex::default);
struct Running(Uuid);
impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.lock().unwrap().remove(&self.0);
    }
}
/// Taken while the row of the check is locked, nobody can decide on an older state.
fn claim(id: Uuid) -> Option<Running> {
    let new = RUNNING.lock().unwrap().insert(id);
    // Only then. Dropping a guard takes the lock and ends the claim of someone else.
    new.then(|| Running(id))
}
fn running(id: Uuid) -> bool {
    RUNNING.lock().unwrap().contains(&id)
}

#[derive(Deserialize, Clone)]
struct Check {
    id: Uuid,
    root_folder_id: Option<Uuid>,
    root_name: String,
    root_path: String,
    media: Option<String>,
    created_by: Option<Uuid>,
    phase: String,
    position: Option<String>,
    registered: i32,
    skipped: i32,
    partial: bool,
    error: Option<String>,
    /// The storage went away. Nothing else is wrong.
    offline: bool,
    undone_at: Option<String>,
    /// The last undo that someone confirmed.
    confirmed: Option<undo::Confirmed>,
}

impl Check {
    /// An undo that stopped, and nobody saved what it was confirmed for. It must not go on.
    fn unconfirmed(&self) -> bool {
        self.phase == "undoing" && self.confirmed.as_ref().is_none_or(|c| c.titles.is_none())
    }
}

fn table_missing(e: sqlx::Error) -> Error {
    if e.as_database_error().and_then(|e| e.code()).as_deref() == Some("42P01") {
        return fail(
            StatusCode::CONFLICT,
            "The database needs an upgrade first. Back it up, then restart Hamster with HAMSTER_MIGRATE=true.",
        );
    }
    db(e)
}

/// Drafts of this feature were tried on databases before it was released. Those lack columns
/// that say what may be undone, so nothing goes on there until they are upgraded.
fn draft() -> Error {
    fail(
        StatusCode::CONFLICT,
        "This database comes from an earlier test build and needs a small upgrade before folders can be added or undone. Nothing was changed. See docs/upgrade-draft-folder-checks.md in the Hamster repository.",
    )
}

async fn upgraded(conn: &mut PgConnection) -> Result<(), Error> {
    let missing: bool = sqlx::query_scalar(
        "SELECT to_regclass('public.folder_checks') IS NOT NULL AND 2<>(SELECT count(*) FROM pg_attribute
            WHERE attrelid=to_regclass('public.folder_checks') AND attname IN ('offline','confirmed') AND NOT attisdropped)",
    )
    .fetch_one(conn)
    .await
    .map_err(db)?;
    if missing { Err(draft()) } else { Ok(()) }
}

fn decode<T: serde::de::DeserializeOwned>(rows: Vec<Value>) -> Result<Vec<T>, Error> {
    rows.into_iter()
        .map(|row| {
            serde_json::from_value(row).map_err(|error| {
                tracing::error!(%error, "folder check could not be read");
                fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "This check could not be read. Check the folder again.",
                )
            })
        })
        .collect()
}

async fn load(conn: &mut PgConnection, id: Uuid, lock: bool) -> Result<Check, Error> {
    let sql = format!(
        "SELECT to_jsonb(c) FROM folder_checks c WHERE id=$1{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    let row: Value = sqlx::query_scalar(&sql)
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(table_missing)?
        .ok_or_else(|| {
            fail(
                StatusCode::NOT_FOUND,
                "This check no longer exists. Check the folder again.",
            )
        })?;
    if ["offline", "confirmed"]
        .iter()
        .any(|key| row.get(key).is_none())
    {
        return Err(draft());
    }
    Ok(decode(vec![row])?.remove(0))
}

/// Everything the page shows, from the rows of the check and the current library.
async fn assess(conn: &mut PgConnection, check: &Check) -> Result<Review, Error> {
    let mut titles: Vec<review::Title> = decode(
        sqlx::query_scalar(
            "SELECT to_jsonb(t) FROM folder_check_titles t WHERE check_id=$1 ORDER BY lower(name),year,id",
        )
        .bind(check.id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db)?,
    )?;
    for title in &mut titles {
        title.settle();
    }
    review::agree(&mut titles);
    let files: Vec<review::File> = decode(
        sqlx::query_scalar(
            "SELECT to_jsonb(f) FROM folder_check_files f WHERE check_id=$1 ORDER BY season,episodes,relative_path COLLATE \"C\"",
        )
        .bind(check.id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db)?,
    )?;
    let no_key = hamster_discovery::tmdb_key(&mut *conn)
        .await
        .map_err(db)?
        .is_none();
    let chosen = |key: &str| -> Vec<_> {
        let choices = titles.iter().filter_map(|t| t.choice.as_ref());
        choices.filter_map(|c| c[key].as_str()).collect()
    };
    let years: Vec<i32> = titles
        .iter()
        .flat_map(|t| {
            let chosen = t.choice.as_ref().and_then(|c| c["year"].as_i64());
            [t.year, chosen.map(|y| y as i32)]
        })
        .flatten()
        .collect();
    let entries: Vec<Entry> = decode(
        sqlx::query_scalar(include_str!("library.sql"))
            .bind(check.root_folder_id)
            .bind(chosen("providerId"))
            .bind(&years)
            .bind(no_key)
            .bind(chosen("imdbId"))
            .fetch_all(&mut *conn)
            .await
            .map_err(db)?,
    )?;
    let mut library = Library {
        entries,
        episodes: vec![],
        no_key,
    };
    review::forget_gone(&mut titles, &library);
    let shows: Vec<_> = titles
        .iter()
        .filter(|t| t.section == "tvshows")
        .filter_map(|t| review::entry(t, &library).map(|e| e.id))
        .collect();
    library.episodes = decode(
        sqlx::query_scalar(include_str!("episodes.sql"))
            .bind(shows)
            .fetch_all(&mut *conn)
            .await
            .map_err(db)?,
    )?;
    Ok(review::review(&titles, &files, &library))
}

fn summary(check: &Check) -> Value {
    let busy = matches!(
        check.phase.as_str(),
        "scanning" | "matching" | "adding" | "undoing"
    );
    json!({
        "id":check.id,"root":check.root_name,"path":check.root_path,"media":check.media,
        "phase":check.phase,"registered":check.registered,"skipped":check.skipped,
        "partial":check.partial,"error":check.error,"position":check.position,
        "interrupted":busy && !running(check.id),"offline":check.offline,"undoneAt":check.undone_at,
        "unconfirmed":check.unconfirmed() && !running(check.id),
    })
}

/// Folders that can be checked, and earlier checks.
async fn list(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    let base = access(&user)?;
    upgraded(&mut *pool.acquire().await.map_err(db)?).await?;
    let roots = sqlx::query_as::<_, (Uuid, String, String, Option<String>)>(
        "SELECT id,name,path,media_type FROM root_folders
         WHERE media_type IS NULL OR media_type IN ('movies','tv') ORDER BY name,id",
    )
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    let rows = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(c)||jsonb_build_object(
            'movies',count(f.id) FILTER (WHERE f.state='added' AND t.section='movies'),
            'episodes',count(f.id) FILTER (WHERE f.state='added' AND t.section='tvshows'),
            'undone',count(f.id) FILTER (WHERE f.state='undone'),
            'files',count(f.id))
         FROM folder_checks c LEFT JOIN folder_check_files f ON f.check_id=c.id
            LEFT JOIN folder_check_titles t ON t.id=f.title_id
         GROUP BY c.id ORDER BY c.created_at DESC LIMIT 50",
    )
    .fetch_all(&pool)
    .await
    .map_err(table_missing)?;
    let mut checks = Vec::new();
    for row in rows {
        let mut item = summary(&decode::<Check>(vec![row.clone()])?.remove(0));
        for (key, column) in [
            ("createdAt", "created_at"),
            ("addedAt", "added_at"),
            ("movies", "movies"),
            ("episodes", "episodes"),
            ("undone", "undone"),
            ("files", "files"),
        ] {
            item[key] = row[column].clone();
        }
        checks.push(item);
    }
    let roots: Vec<_> = roots
        .into_iter()
        .filter(|(_, _, path, _)| Path::new(path).starts_with(&base))
        .map(|(id, name, path, media)| json!({"id":id,"name":name,"path":path,"media":media}))
        .collect();
    let key = hamster_discovery::tmdb_key(&pool).await.map_err(db)?;
    Ok(Json(
        json!({"roots":roots,"checks":checks,"lookup":key.is_some()}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Start {
    root_id: Uuid,
}

async fn start(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Start>,
) -> Reply {
    let base = access(&user)?;
    let mut tx = pool.begin().await.map_err(db)?;
    upgraded(&mut tx).await?;
    let (name, path, media) = sqlx::query_as::<_, (String, String, Option<String>)>(
        "SELECT name,path,media_type FROM root_folders
         WHERE id=$1 AND (media_type IS NULL OR media_type IN ('movies','tv')) FOR UPDATE",
    )
    .bind(input.root_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .filter(|(_, path, _)| Path::new(path).starts_with(&base))
    .ok_or_else(|| {
        fail(
            StatusCode::NOT_FOUND,
            "Choose a library folder for movies or TV shows.",
        )
    })?;
    online(&mut tx, &path).await?;
    let adding = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM folder_checks WHERE root_folder_id=$1 AND phase IN ('adding','undoing'))",
    )
    .bind(input.root_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(table_missing)?;
    if adding {
        return Err(fail(
            StatusCode::CONFLICT,
            "Files of this folder are still being added or undone. Finish that first.",
        ));
    }
    // An open review of the same folder is replaced. Finished ones stay for undo.
    sqlx::query("DELETE FROM folder_checks WHERE root_folder_id=$1 AND phase IN ('scanning','matching','review')")
        .bind(input.root_id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO folder_checks(root_folder_id,root_name,root_path,media,created_by) VALUES($1,$2,$3,$4,$5) RETURNING id",
    )
    .bind(input.root_id)
    .bind(name)
    .bind(path)
    .bind(media)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    spawn(pool, id);
    Ok(Json(json!({"id":id})))
}

/// Continue a check, an addition or an undo from what the database says.
fn spawn(pool: PgPool, id: Uuid) {
    if let Some(guard) = claim(id) {
        work(pool, id, guard);
    }
}

fn work(pool: PgPool, id: Uuid, guard: Running) {
    tokio::spawn(async move {
        let _guard = guard;
        loop {
            let phase = match pool.acquire().await {
                Ok(mut conn) => load(&mut conn, id, false).await,
                Err(e) => Err(db(e)),
            };
            let Ok(check) = phase else { return };
            let result = match check.phase.as_str() {
                "scanning" => check::scan(&pool, &check).await,
                "matching" => check::lookup(&pool, &check).await,
                "adding" => add::run(&pool, &check).await,
                "undoing" => undo::run(&pool, &check).await,
                _ => return,
            };
            if let Err((status, Json(body))) = result {
                // Keep the phase, so that Continue picks up here.
                let _ = sqlx::query("UPDATE folder_checks SET error=$2,offline=$3 WHERE id=$1")
                    .bind(id)
                    .bind(body["error"].as_str())
                    .bind(status == StatusCode::SERVICE_UNAVAILABLE)
                    .execute(&pool)
                    .await;
                return;
            }
        }
    });
}

async fn advance(pool: &PgPool, id: Uuid, phase: &str) -> Result<(), Error> {
    sqlx::query("UPDATE folder_checks SET phase=$2,error=NULL,offline=false WHERE id=$1")
        .bind(id)
        .bind(phase)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(())
}

async fn show(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    access(&user)?;
    let mut conn = pool.acquire().await.map_err(db)?;
    let check = load(&mut conn, id, false).await?;
    let mut body = summary(&check);
    if matches!(check.phase.as_str(), "review" | "added") {
        let found = assess(&mut conn, &check).await?;
        body["titles"] = json!(found.titles);
        body["files"] = json!(found.files);
        body["totals"] = json!(found.totals);
        body["listed"] = json!(found.listed);
        body["revision"] = json!(found.revision);
        body["unproven"] = json!(storage::unproven(&mut conn, &check).await?);
        body["lookup"] = json!(
            hamster_discovery::tmdb_key(&mut *conn)
                .await
                .map_err(db)?
                .is_some()
        );
    } else {
        body["progress"] = sqlx::query_scalar(
            "SELECT jsonb_build_object('files',(SELECT count(*) FROM folder_check_files WHERE check_id=$1),
                'titles',count(*),'lookedUp',count(*) FILTER (WHERE looked_up OR error IS NOT NULL),
                'queued',(SELECT count(*) FROM folder_check_files WHERE check_id=$1 AND state='queued'),
                'added',(SELECT count(*) FROM folder_check_files WHERE check_id=$1 AND state='added'),
                'failed',(SELECT count(*) FROM folder_check_files WHERE check_id=$1 AND state='failed'),
                'done',(SELECT count(*) FROM folder_check_files WHERE check_id=$1 AND state IN ('added','failed')))
             FROM folder_check_titles WHERE check_id=$1",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?;
    }
    Ok(Json(body))
}

async fn discard(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    access(&user)?;
    let deleted = sqlx::query(
        "DELETE FROM folder_checks WHERE id=$1 AND phase IN ('scanning','matching','review')",
    )
    .bind(id)
    .execute(&pool)
    .await
    .map_err(table_missing)?
    .rows_affected();
    if deleted == 0 {
        return Err(fail(
            StatusCode::CONFLICT,
            "Files were already added from this check. It is kept so that you can undo it.",
        ));
    }
    Ok(Json(json!({"id":id,"discarded":true})))
}

/// Retry lookups that failed, or go on after an interruption.
async fn proceed(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    access(&user)?;
    let mut tx = pool.begin().await.map_err(db)?;
    let check = load(&mut tx, id, true).await?;
    if check.phase == "added" {
        return Ok(Json(json!({"id":id})));
    }
    if check.unconfirmed() && !running(id) {
        // What was undone stays undone. The rest is an addition again, with its own summary.
        sqlx::query("UPDATE folder_checks SET phase='added',error=NULL,offline=false WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        return Ok(Json(json!({"id":id})));
    }
    if check.phase == "review" {
        sqlx::query("UPDATE folder_check_titles SET error=NULL WHERE check_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        sqlx::query("UPDATE folder_checks SET phase='matching',error=NULL WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    } else if !running(id) {
        sqlx::query("UPDATE folder_checks SET error=NULL,offline=false WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    // Before the lock goes, so that an undo sees that files are being added again.
    let guard = claim(id);
    tx.commit().await.map_err(db)?;
    if let Some(guard) = guard {
        work(pool, id, guard);
    }
    Ok(Json(json!({"id":id})))
}

async fn reviewing(conn: &mut PgConnection, id: Uuid) -> Result<Check, Error> {
    let check = load(conn, id, true).await?;
    if check.phase != "review" {
        return Err(fail(
            StatusCode::CONFLICT,
            "This check can no longer be changed. Reload the page.",
        ));
    }
    Ok(check)
}

/// What one choice changed, so a long review does not travel again with every click.
fn difference(before: Review, after: Review) -> Value {
    let titles: HashMap<_, _> = before.titles.iter().map(|t| (t.id, t)).collect();
    let files: HashMap<_, _> = before.files.iter().map(|f| (f.id, f)).collect();
    let titles: Vec<_> = after
        .titles
        .iter()
        .filter(|t| titles.get(&t.id) != Some(t))
        .collect();
    let files: Vec<_> = after
        .files
        .iter()
        .filter(|f| files.get(&f.id) != Some(f))
        .collect();
    json!({"titles":titles,"files":files,"totals":after.totals,"listed":after.listed,"revision":after.revision})
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Choice {
    /// A TMDB result. None goes back to the question.
    title: Option<Value>,
    #[serde(default)]
    leave_out: bool,
    /// The match stays, and it is this movie of the library that only has an IMDb ID.
    same_as: Option<Uuid>,
    /// Whether it is one of those movies is a question again.
    #[serde(default)]
    unsure: bool,
}

/// Another match of this check that is the same film, from a file under another name.
fn twins(review: &Review, title: Uuid) -> Vec<Uuid> {
    let film = |t: &review::TitleView| {
        let id = t.choice.as_ref().and_then(|c| c["providerId"].as_str());
        id.map(str::to_owned)
            .filter(|_| t.section == "movies" && matches!(t.state, "clear" | "chosen"))
    };
    let own = review.titles.iter().find(|t| t.id == title).and_then(film);
    review
        .titles
        .iter()
        .filter(|t| t.id == title || (own.is_some() && film(t) == own))
        .map(|t| t.id)
        .collect()
}

/// Whether a match is a movie that the library knows under another title. Only a person says
/// so, and it counts for every file of that film.
async fn identify(pool: &PgPool, id: Uuid, title: Uuid, same_as: Option<Uuid>) -> Reply {
    let mut tx = pool.begin().await.map_err(db)?;
    let check = reviewing(&mut tx, id).await?;
    let before = assess(&mut tx, &check).await?;
    let ids = twins(&before, title);
    if let Some(movie) = same_as {
        let own = before.titles.iter().find(|t| t.id == title);
        if own.is_some_and(|t| {
            let choice = t.choice.as_ref();
            choice.is_some_and(|c| c["imdbId"].is_string() && c["sameAs"].is_null())
        }) {
            return Err(fail(
                StatusCode::CONFLICT,
                "TMDB has confirmed which film this is, so your answer was not used. Nothing was added. If the match itself is wrong, choose another movie for this file.",
            ));
        }
        let offered = before
            .titles
            .iter()
            .any(|t| t.id == title && t.near_ids.contains(&movie))
            && !before
                .listed
                .iter()
                // With a file, nothing is added to it, so its folder does not matter.
                .any(|m| {
                    m["id"] == json!(movie) && m["elsewhere"].is_string() && m["hasFile"] != true
                });
        // From here on it is matched like any known IMDb ID.
        let done = sqlx::query(
            "UPDATE folder_check_titles t SET left_out=false,chosen=true,
                choice=coalesce(t.choice,t.options->0)||jsonb_build_object('imdbId',m.imdb_id,'sameAs',m.id,'sameAsTitle',m.title)
             FROM movies m WHERE t.id=ANY($1) AND m.id=$2 AND $3",
        )
        .bind(&ids)
        .bind(movie)
        .bind(offered)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        if done.rows_affected() == 0 {
            return Err(fail(
                StatusCode::CONFLICT,
                "Your library changed in the meantime. Look at this movie again.",
            ));
        }
    } else {
        sqlx::query(
            "UPDATE folder_check_titles SET
                chosen=NOT clear OR choice->>'providerId' IS DISTINCT FROM options->0->>'providerId',
                choice=CASE WHEN NOT clear OR choice->>'providerId' IS DISTINCT FROM options->0->>'providerId'
                    THEN choice-'imdbId'-'sameAs'-'sameAsTitle' END
             WHERE id=ANY($1) AND choice ? 'sameAs'",
        )
        .bind(&ids)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    sqlx::query("UPDATE folder_check_files SET selected=NULL,accepted=NULL WHERE title_id=ANY($1)")
        .bind(&ids)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let after = assess(&mut tx, &check).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(difference(before, after)))
}

async fn choose(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param((id, title)): Param<(Uuid, Uuid)>,
    Json(input): Json<Choice>,
) -> Reply {
    access(&user)?;
    let (section, original) = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT section,CASE WHEN clear THEN options->0->>'providerId' END FROM folder_check_titles WHERE id=$1 AND check_id=$2",
    )
    .bind(title)
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(table_missing)?
    .ok_or_else(|| fail(StatusCode::NOT_FOUND, "This title is no longer listed."))?;
    if input.same_as.is_some() || input.unsure {
        return identify(&pool, id, title, input.same_as).await;
    }
    let (mut choice, mut guide) = (None, None);
    if let Some(value) = input.title.filter(|_| !input.leave_out) {
        let mut asked = false;
        let mut hit: hamster_discovery::Metadata = serde_json::from_value(value)
            .map_err(|_| fail(StatusCode::BAD_REQUEST, "Choose one of the results."))?;
        let number = hit
            .provider_id()
            .and_then(|id| id.parse::<u32>().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "Choose one of the results."))?;
        // The guide comes from TMDB before anything is locked. A show that is in the
        // library already uses its own.
        if section == "tvshows" {
            guide = check::guide(&pool, &number.to_string()).await?
        } else {
            // Only what the lookup says counts, not what the request does.
            hit.set_imdb_id(None);
            asked = check::name_imdb(&pool, id, &mut hit).await?;
        }
        let mut hit = json!(hit);
        if asked && hit["imdbId"].is_null() {
            hit["imdbAsked"] = json!(true);
        }
        choice = Some(hit);
    } else if let Some(show) = original.filter(|_| section == "tvshows" && !input.leave_out) {
        // Back to the match the check found itself.
        guide = check::guide(&pool, &show).await?;
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let check = reviewing(&mut tx, id).await?;
    let before = assess(&mut tx, &check).await?;
    sqlx::query(
        "UPDATE folder_check_titles SET left_out=$2,choice=CASE WHEN $2 THEN choice ELSE $3 END,
            chosen=CASE WHEN $2 THEN chosen ELSE $3::jsonb IS NOT NULL END,
            guide=CASE WHEN $2 THEN guide ELSE $4 END WHERE id=$1",
    )
    .bind(title)
    .bind(input.leave_out)
    .bind(choice)
    .bind(guide)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // Earlier answers belonged to another title.
    sqlx::query("UPDATE folder_check_files SET selected=NULL,accepted=NULL WHERE title_id=$1")
        .bind(title)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let after = assess(&mut tx, &check).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(difference(before, after)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    ids: Vec<Uuid>,
    selected: Option<bool>,
    /// Corrects the number of one episode file. Also answers which one of several it is.
    season: Option<i32>,
    episode: Option<i32>,
}

async fn select(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
    Json(input): Json<Selected>,
) -> Reply {
    access(&user)?;
    let number = input.season.zip(input.episode);
    if input.ids.is_empty()
        || input.ids.len() > 5000
        || (number.is_some() && input.ids.len() != 1)
        || (number.is_none() && input.selected.is_none())
        || number.is_some_and(|(s, e)| !(0..=999).contains(&s) || !(0..=99999).contains(&e))
    {
        return Err(fail(StatusCode::BAD_REQUEST, "Choose the files to change."));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let check = reviewing(&mut tx, id).await?;
    let before = assess(&mut tx, &check).await?;
    let mut current = None;
    if let Some((season, episode)) = number {
        sqlx::query(
            "UPDATE folder_check_files SET season=$3,episodes=ARRAY[$4::integer],fixed=true,selected=NULL,accepted=NULL
             WHERE id=$1 AND check_id=$2",
        )
        .bind(input.ids[0])
        .bind(id)
        .bind(season)
        .bind(episode)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        current = Some(assess(&mut tx, &check).await?);
    }
    let seen = current.as_ref().unwrap_or(&before);
    if let Some(selected) = input.selected {
        let ids: HashSet<_> = input.ids.iter().copied().collect();
        let mut chosen: Vec<_> = seen.files.iter().filter(|f| ids.contains(&f.id)).collect();
        if selected {
            chosen.retain(|f| f.selectable);
            if ids.len() > 1 {
                chosen.retain(|f| !f.reason.is_some_and(review::one_by_one));
            } else if chosen.is_empty() {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "This file cannot be added as it is. Reload the page.",
                ));
            }
        }
        let list: Vec<_> = chosen.iter().map(|f| f.id).collect();
        let reasons: Vec<_> = chosen.iter().map(|f| f.reason).collect();
        if selected {
            let targets: HashSet<_> = chosen.iter().filter_map(|f| f.target.as_ref()).collect();
            let others: Vec<_> = seen
                .files
                .iter()
                .filter(|f| f.target.as_ref().is_some_and(|t| targets.contains(t)))
                .map(|f| f.id)
                .collect();
            sqlx::query(
                "UPDATE folder_check_files SET selected=false,accepted=NULL WHERE id=ANY($1)",
            )
            .bind(others)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        sqlx::query(
            "UPDATE folder_check_files f SET selected=$3,accepted=x.reason
             FROM unnest($1::uuid[],$2::text[]) AS x(id,reason) WHERE f.id=x.id",
        )
        .bind(list)
        .bind(reasons)
        .bind(selected)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    let after = assess(&mut tx, &check).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(difference(before, after)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmed {
    /// The `revision` of the review that was confirmed.
    revision: String,
    /// The administrator checked the mount of a folder without registered files.
    #[serde(default)]
    mounted: bool,
}

async fn add(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
    Json(input): Json<Confirmed>,
) -> Reply {
    access(&user)?;
    // Before anything is locked: slow storage must not hold up the page.
    let check = load(&mut *pool.acquire().await.map_err(db)?, id, false).await?;
    if check.phase == "review" {
        storage::ready(&pool, &check).await?;
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let check = load(&mut tx, id, true).await?;
    if matches!(check.phase.as_str(), "adding" | "added") {
        // Pressed twice, or sent again after a lost answer.
        return Ok(Json(json!({"id":id})));
    }
    let check = if check.phase == "review" {
        check
    } else {
        reviewing(&mut tx, id).await?
    };
    if !input.mounted && storage::unproven(&mut tx, &check).await? {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            &format!(
                "Hamster has no files in {} yet. Confirm that its storage is connected.",
                check.root_path
            ),
        ));
    }
    let found = assess(&mut tx, &check).await?;
    if found.revision != input.revision {
        return Err(fail(
            StatusCode::CONFLICT,
            "Your library or this review changed in the meantime. Look at the selection again.",
        ));
    }
    if found.totals.selected == 0 {
        return Err(fail(StatusCode::BAD_REQUEST, "Select files to add first."));
    }
    let files: Vec<_> = found.files.iter().filter(|f| f.selected).collect();
    sqlx::query(
        "UPDATE folder_check_files f SET state='queued',item_id=x.item
         FROM unnest($1::uuid[],$2::uuid[]) AS x(id,item) WHERE f.id=x.id",
    )
    .bind(files.iter().map(|f| f.id).collect::<Vec<_>>())
    .bind(files.iter().map(|f| f.item).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // An addition uses the match as it was reviewed. Its ID may come from another file of the film.
    sqlx::query(
        "UPDATE folder_check_titles t SET choice=x.choice FROM unnest($1::uuid[],$2::jsonb[]) AS x(id,choice)
         WHERE t.id=x.id AND t.section='movies' AND (t.choice IS NOT NULL OR t.clear)",
    )
    .bind(found.titles.iter().map(|t| t.id).collect::<Vec<_>>())
    .bind(found.titles.iter().map(|t| t.choice.clone()).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // Remember which titles were there before. Only the others may be created.
    sqlx::query(
        "UPDATE folder_check_titles t SET library_id=x.library FROM unnest($1::uuid[],$2::uuid[]) AS x(id,library) WHERE t.id=x.id",
    )
    .bind(found.titles.iter().map(|t| t.id).collect::<Vec<_>>())
    .bind(found.titles.iter().map(|t| t.library_id).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    sqlx::query("UPDATE folder_checks SET phase='adding',error=NULL,added_at=now(),created_by=$2 WHERE id=$1")
        .bind(id)
        .bind(user.id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    spawn(pool, id);
    Ok(Json(json!({"id":id})))
}

async fn undo_preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    access(&user)?;
    let mut tx = pool.begin().await.map_err(db)?;
    let check = load(&mut tx, id, false).await?;
    let seen = undo::look(&mut tx, &check).await?;
    Ok(Json(seen.body(&check)))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Undoing {
    /// The `revision` of the preview that was confirmed. Only an addition that has not
    /// added anything can be cancelled without one.
    revision: Option<String>,
}

async fn undo(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
    input: Option<Json<Undoing>>,
) -> Reply {
    access(&user)?;
    let input = input.map(|Json(input)| input).unwrap_or_default();
    // The lock holds back everything that adds to this check until the answer is certain.
    let mut tx = pool.begin().await.map_err(db)?;
    let check = load(&mut tx, id, true).await?;
    // Pressed twice, or sent again after a lost answer.
    let again = input.revision.is_some()
        && input.revision.as_ref() == check.confirmed.as_ref().map(|c| &c.revision);
    match check.phase.as_str() {
        // Not what an older build left without a confirmation. That needs one now.
        "undoing" if running(id) || !check.unconfirmed() => {
            return Ok(Json(json!({"id":id})));
        }
        "adding" | "added" if again => return Ok(Json(json!({"id":id}))),
        "adding" if running(id) => {
            return Err(fail(
                StatusCode::CONFLICT,
                "Files are being added right now, so nothing was undone.",
            ));
        }
        // An interrupted addition can be undone as far as it got.
        "adding" | "added" | "undoing" => (),
        _ => {
            return Err(fail(
                StatusCode::CONFLICT,
                "Nothing to undo yet. Wait until the files are added.",
            ));
        }
    }
    let seen = undo::look(&mut tx, &check).await?;
    match &input.revision {
        Some(revision) if *revision != seen.revision => {
            return Err(fail(
                StatusCode::CONFLICT,
                "The addition or its titles changed in the meantime, so nothing was undone. Look at the new summary, then confirm again.",
            ));
        }
        None if !seen.nothing_added() => {
            return Err(fail(
                StatusCode::CONFLICT,
                "Files were already added, so nothing was cancelled. Look at what an undo changes, then confirm it.",
            ));
        }
        _ => (),
    }
    sqlx::query("UPDATE folder_check_files SET state='found' WHERE check_id=$1 AND state='queued'")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    sqlx::query("UPDATE folder_checks SET phase='undoing',error=NULL,confirmed=$2 WHERE id=$1")
        .bind(id)
        .bind(json!(seen.confirmed()))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let guard = claim(id);
    tx.commit().await.map_err(db)?;
    // Without a claim, the worker that just finished adding goes on with the undo.
    if let Some(guard) = guard {
        work(pool, id, guard);
    }
    Ok(Json(json!({"id":id})))
}
