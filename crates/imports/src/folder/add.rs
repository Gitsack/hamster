//! Links the confirmed files, each in its own transaction. A new title is saved with
//! its first file, so an interruption never leaves a title waiting for one.
use super::*;
use hamster_discovery::{Metadata, OwnedTitle, ShowGuide};

/// What an administrator can change on a title. Undo compares it with today.
pub(super) fn snapshot(section: &str) -> &'static str {
    if section == "movies" {
        "SELECT jsonb_build_object('title',title,'year',year,'tmdb',tmdb_id,'kind',kind,'requested',coalesce(requested,false),
            'monitored',monitored,'profile',quality_profile_id,'folder',root_folder_id) FROM movies WHERE id=$1"
    } else {
        "SELECT jsonb_build_object('title',title,'year',year,'tmdb',tmdb_id,'type',series_type,'requested',coalesce(requested,false),
            'monitored',monitored,'profile',quality_profile_id,'folder',root_folder_id,
            'seasons',(SELECT jsonb_object_agg(season_number,coalesce(requested,false)) FROM seasons WHERE tv_show_id=tv_shows.id))
         FROM tv_shows WHERE id=$1"
    }
}

#[derive(Deserialize)]
struct Queued {
    id: Uuid,
    title_id: Uuid,
    relative_path: String,
    stamp: String,
    season: Option<i32>,
    episodes: Vec<i32>,
    item_id: Option<Uuid>,
    modified: i64,
}

#[derive(Deserialize)]
struct Owner {
    section: String,
    options: Value,
    choice: Option<Value>,
    clear: bool,
    guide: Option<Value>,
    library_id: Option<Uuid>,
}

pub(super) async fn run(pool: &PgPool, check: &Check) -> Result<(), Error> {
    let media = root("HAMSTER_MEDIA_ROOT")?;
    let queue: Vec<Queued> = decode(
        sqlx::query_scalar(
            "SELECT to_jsonb(f)||jsonb_build_object('modified',extract(epoch FROM modified_at)::bigint)
             FROM folder_check_files f WHERE check_id=$1 AND state='queued' ORDER BY title_id,season,episodes,relative_path",
        )
        .bind(check.id)
        .fetch_all(pool)
        .await
        .map_err(db)?,
    )?;
    let mut checked: Option<Instant> = None;
    for (at, file) in queue.iter().enumerate() {
        // Lost storage or a database problem concerns every file. Each `?` here stops and
        // keeps the rest queued for Continue. The library check reads many rows, so its
        // answer counts for a few seconds. The previewed files are looked at every time.
        if checked.is_none_or(|at| at.elapsed() > FRESH) {
            storage::library(pool, &check.root_path).await?;
            checked = Some(Instant::now());
        }
        storage::previewed(pool, check).await?;
        let id = file.id;
        let mut result = link(pool, check, file, &media).await;
        if matches!(&result, Err((status, _)) if !status.is_server_error()) {
            // The share may have been away for just this moment.
            storage::ready(pool, check).await?;
            result = link(pool, check, file, &media).await;
        }
        if let Err((status, Json(body))) = result {
            if status.is_server_error() {
                return Err((status, Json(body)));
            }
            if status == CHANGED {
                // The preview no longer describes the folder. Say so once, not per file.
                let changed = changed(check, &queue[at..], &media).await?;
                // Missing files mean nothing if the share just went away.
                storage::ready(pool, check).await?;
                sqlx::query("UPDATE folder_check_files SET state='failed',error=$2 WHERE id=ANY($1) AND state='queued'")
                    .bind(&changed)
                    .bind(body["error"].as_str())
                    .execute(pool)
                    .await
                    .map_err(db)?;
                if changed.len() < queue.len() - at {
                    return Err(gone(&if changed.len() > 1 {
                        format!(
                            "{} files changed or disappeared after the preview.",
                            changed.len()
                        )
                    } else {
                        format!(
                            "“{}” changed or disappeared after the preview.",
                            file.relative_path
                        )
                    }));
                }
                break;
            }
            sqlx::query("UPDATE folder_check_files SET state='failed',error=$2 WHERE id=$1 AND state='queued'")
                .bind(id)
                .bind(body["error"].as_str())
                .execute(pool)
                .await
                .map_err(db)?;
        }
    }
    advance(pool, check.id, "added").await?;
    let (movies, episodes) = sqlx::query_as::<_, (i64, i64)>(
        "SELECT count(*) FILTER (WHERE t.section='movies'),count(*) FILTER (WHERE t.section='tvshows')
         FROM folder_check_files f JOIN folder_check_titles t ON t.id=f.title_id WHERE f.check_id=$1 AND f.state='added'",
    )
    .bind(check.id)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    // One message for the whole folder.
    for (count, one, kind) in [(movies, "movie", "movies"), (episodes, "episode", "tv")] {
        if count > 0 {
            let plural = if count == 1 { "" } else { "s" };
            let data = json!({"id":check.id,"mediaType":kind,
                "title":format!("{count} {one}{plural} from {}", check.root_name)});
            hamster_integrations::emit(pool, "import.completed", data).await;
        }
    }
    Ok(())
}

/// How long one look at the registered files counts.
const FRESH: std::time::Duration = std::time::Duration::from_secs(3);

fn gone(message: &str) -> Error {
    fail(StatusCode::CONFLICT, message)
}

/// A file is no longer the one that was previewed.
const CHANGED: StatusCode = StatusCode::PRECONDITION_FAILED;

/// The previewed file itself. Another one of the same name, size and date is refused.
async fn same(check: &Check, file: &Queued, media: &Path) -> Result<files::Stamp, Error> {
    let (base, dest, path) = (
        media.to_owned(),
        PathBuf::from(&check.root_path),
        PathBuf::from(&file.relative_path),
    );
    hamster_storage::run(&check.root_path, move || {
        files::existing(&base, &dest, &path)
    })
    .await
    .map_err(|problem| fail(StatusCode::SERVICE_UNAVAILABLE, &problem.to_string()))?
    .ok()
    .filter(|now| now.fingerprint() == file.stamp)
    .ok_or_else(|| {
        fail(
            CHANGED,
            "The file changed or disappeared after the preview. Check the folder again to add it.",
        )
    })
}

/// Which of the waiting files need a new preview.
async fn changed(check: &Check, queue: &[Queued], media: &Path) -> Result<Vec<Uuid>, Error> {
    let mut found = Vec::new();
    for file in queue {
        match same(check, file, media).await {
            Err((CHANGED, _)) => found.push(file.id),
            Err(error) => return Err(error),
            Ok(_) => (),
        }
    }
    Ok(found)
}

async fn link(pool: &PgPool, check: &Check, file: &Queued, media: &Path) -> Result<(), Error> {
    let source = PathBuf::from(&file.relative_path);
    let stamp = same(check, file, media).await?;
    let root_id = check
        .root_folder_id
        .ok_or_else(|| gone("The library folder was removed."))?;

    let mut tx = pool.begin().await.map_err(db)?;
    let owner: Owner = decode(vec![
        sqlx::query_scalar("SELECT to_jsonb(t) FROM folder_check_titles t WHERE id=$1 FOR UPDATE")
            .bind(file.title_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?,
    ])?
    .remove(0);
    let movie = owner.section == "movies";
    let mut choice = owner
        .choice
        .or_else(|| owner.options.get(0).filter(|_| owner.clear).cloned());
    if let Some(choice) = choice.as_mut().filter(|_| owner.library_id.is_none()) {
        // The movie that this was said to be is gone, and its ID with it.
        review::unlink(choice);
    }
    let imdb = choice
        .as_ref()
        .and_then(|c| c["imdbId"].as_str().filter(|_| movie).map(str::to_owned));
    let library = match owner.library_id {
        Some(id) => id,
        None => {
            let choice = choice.ok_or_else(|| gone("This file has no match."))?;
            let id = create(&mut tx, check, root_id, movie, choice, owner.guide).await?;
            sqlx::query("UPDATE folder_check_titles SET library_id=$2,created=true WHERE id=$1")
                .bind(file.title_id)
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            id
        }
    };
    let missing =
        || gone("Its entry in the library was removed or changed. Check the folder again.");
    let item = if movie {
        library
    } else {
        let found: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM episodes WHERE tv_show_id=$1 AND season_number=$2 AND episode_number=$3",
        )
        .bind(library)
        .bind(file.season)
        .bind(file.episodes.first())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        found.ok_or_else(missing)?
    };
    if file.item_id.is_some_and(|id| id != item) {
        return Err(missing());
    }
    let kind = if movie { Kind::Movie } else { Kind::Episode };
    let target = find(&mut tx, kind, "", Some(item), true)
        .await?
        .pop()
        .filter(|target| target.2 == check.root_path)
        .ok_or_else(missing)?;
    let (table, files_table) = if movie {
        ("movies", "movie_files")
    } else {
        ("episodes", "episode_files")
    };
    let requested: bool = sqlx::query_scalar(&format!(
        "SELECT coalesce(requested,false) FROM {table} WHERE id=$1"
    ))
    .bind(item)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    let review: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM unmatched_files WHERE root_folder_id=$1 AND relative_path=$2 AND status='pending' FOR UPDATE",
    )
    .bind(root_id)
    .bind(&file.relative_path)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let plan = Plan {
        user: check.created_by.unwrap_or_default(),
        kind,
        target,
        source,
        link_in_place: true,
        part: None,
        stamp,
        created: Instant::now(),
    };
    let linked = attach(&mut tx, None, plan, media.to_owned(), None).await?;
    // The age of the file, or a whole old collection would count as just imported.
    sqlx::query(&format!(
        "UPDATE {files_table} SET date_added=least(to_timestamp($2::bigint),now()) WHERE id=$1"
    ))
    .bind(linked)
    .bind(file.modified)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // With the IMDb ID, which outlives an undo there. See leftover.rs.
    sqlx::query(&format!(
        "UPDATE folder_check_titles SET snapshot=jsonb_strip_nulls(jsonb_build_object('imdb',$3::text))
            ||coalesce(snapshot,({})) WHERE id=$2",
        snapshot(&owner.section)
    ))
    .bind(library)
    .bind(file.title_id)
    .bind(imdb)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "UPDATE folder_check_files SET state='added',error=NULL,item_id=$2,file_id=$3,was_requested=$4,review_ids=$5 WHERE id=$1",
    )
    .bind(file.id)
    .bind(item)
    .bind(linked)
    .bind(requested)
    .bind(review)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // The share may have gone away while this was saved. Then nothing of it stays.
    same(check, file, media).await?;
    tx.commit().await.map_err(db)
}

async fn create(
    conn: &mut PgConnection,
    check: &Check,
    root: Uuid,
    movie: bool,
    choice: Value,
    guide: Option<Value>,
) -> Result<Uuid, Error> {
    let unreadable = |_| gone("This match could not be read. Check the folder again.");
    let data: Metadata = serde_json::from_value(choice).map_err(unreadable)?;
    let guide: Option<ShowGuide> = guide
        .filter(|_| !movie)
        .map(serde_json::from_value)
        .transpose()
        .map_err(unreadable)?;
    let media = if movie { "movies" } else { "tv" };
    let mut title = OwnedTitle::stored(media, data, guide, root, check.created_by)?;
    title.insert(conn).await.map_err(|(status, body)| {
        if status == StatusCode::CONFLICT {
            // Someone added it after the review. Their request must stay as it is.
            return gone(
                "This title was added to your library in the meantime. Check the folder again.",
            );
        }
        (status, body)
    })
}
