//! Reads a folder in bounded steps and looks its titles up. Saves its position after
//! every step, so a restart continues instead of starting over.
use super::names::{self, Found};
use super::*;
use hamster_discovery::{Metadata, ShowGuide, video_by_id, video_search};
use std::sync::Arc;

const MAX_FILES: i64 = 20_000;
/// Files inspected per call to the storage, which has a time limit.
const CHUNK: usize = 200;
/// A file that changed this recently may still be copied.
const SETTLED: i64 = 60;

struct Read {
    path: String,
    stamp: Option<files::Stamp>,
}

fn away(problem: impl std::fmt::Display) -> Error {
    fail(StatusCode::SERVICE_UNAVAILABLE, &problem.to_string())
}

/// Inspect files below a root without following a stalled storage forever.
async fn inspect(root: &str, paths: Vec<String>) -> Result<Vec<Read>, Error> {
    let media = super::super::root("HAMSTER_MEDIA_ROOT")?;
    let dest = PathBuf::from(root);
    hamster_storage::run(root, move || {
        paths
            .into_iter()
            .map(|path| Read {
                stamp: files::existing(&media, &dest, Path::new(&path)).ok(),
                path,
            })
            .collect()
    })
    .await
    .map_err(away)
}

/// The folder is still the one that this step started with.
async fn unmoved(check: &Check, place: (u64, u64)) -> Result<(), Error> {
    if storage::identity(&check.root_path).await? == place {
        return Ok(());
    }
    Err(away(
        "The storage of the library folder changed during the check.",
    ))
}

pub(super) async fn scan(pool: &PgPool, check: &Check) -> Result<(), Error> {
    let place = storage::identity(&check.root_path).await?;
    storage::ready(pool, check).await?;
    let folder = check.root_path.clone();
    let after = check.position.clone();
    let walk = hamster_storage::run(&check.root_path, move || {
        scan::walk_from(
            Path::new(&folder),
            Kind::Movie.spec().extensions,
            after.as_deref(),
            Arc::default(),
            true,
        )
    })
    .await
    .map_err(away)?;
    let walk = match walk {
        Ok(walk) => walk,
        // Renamed, deleted or on a share below this folder that went away. That is no proof
        // of lost storage, and what is left must not pass for the rest of the folder.
        Err(fault) if fault.lost => {
            storage::ready(pool, check).await?;
            unmoved(check, place).await?;
            return Err(fail(
                StatusCode::CONFLICT,
                &format!(
                    "The check stopped at “{}”, which can no longer be found. The rest of the folder was not checked.",
                    fault.at
                ),
            ));
        }
        Err(fault) if fault.at.is_empty() => {
            return Err(away("The library folder could not be read."));
        }
        Err(fault) => return Err(away(format!("“{}” could not be read.", fault.at))),
    };
    if walk.stopped && walk.last.is_none() {
        return Err(away("The next folder took too long to read."));
    }
    let mut skipped = walk.skipped();
    let partial = walk.truncated() && !walk.stopped;
    let known: HashSet<String> = sqlx::query_scalar(
        "SELECT f.relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id JOIN root_folders r ON r.id=m.root_folder_id
            WHERE r.path=$1 AND f.relative_path=ANY($2)
         UNION SELECT f.relative_path FROM episode_files f JOIN tv_shows s ON s.id=f.tv_show_id JOIN root_folders r ON r.id=s.root_folder_id
            WHERE r.path=$1 AND f.relative_path=ANY($2)",
    )
    .bind(&check.root_path)
    .bind(&walk.paths)
    .fetch_all(pool)
    .await
    .map_err(db)?
    .into_iter()
    .collect();
    let mut left = Vec::new();
    for path in walk.paths {
        if known.contains(&path) {
            continue;
        }
        if names::extra(&path) {
            skipped += 1
        } else {
            left.push(path)
        }
    }
    let mut read = Vec::new();
    for chunk in left.chunks(CHUNK) {
        read.extend(inspect(&check.root_path, chunk.to_vec()).await?);
    }
    let sizes: Vec<i64> = read
        .iter()
        .filter_map(|f| Some(f.stamp.as_ref()?.bytes))
        .collect();
    let registered = registered(pool, &sizes).await?;
    // Nothing of this step counts if the storage went away meanwhile.
    storage::ready(pool, check).await?;
    unmoved(check, place).await?;

    let mut tx = pool.begin().await.map_err(db)?;
    // Discarded while this step was reading.
    if load(&mut tx, check.id, true).await?.position != check.position {
        return Ok(());
    }
    let mut shows: HashMap<(String, Option<i32>, Option<String>), Uuid> =
        sqlx::query_as::<_, (Uuid, String, Option<i32>, Option<String>)>(
            "SELECT id,name,year,tmdb_id FROM folder_check_titles WHERE check_id=$1 AND section='tvshows'",
        )
        .bind(check.id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?
        .into_iter()
        .map(|(id, name, year, tmdb)| ((names::key(&name), year, tmdb), id))
        .collect();
    let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint")
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    for file in read {
        let Some(stamp) = file.stamp else {
            skipped += 1;
            continue;
        };
        let (section, name, numbers) = match names::read(&file.path, check.media.as_deref()) {
            Found::Movie(name) => ("movies", name, None),
            Found::Episode(name, numbers) => ("tvshows", name, Some(numbers)),
        };
        let mut problem = None;
        let mut detail = None;
        if check.media.as_deref() == Some("movies") && section == "tvshows" {
            problem = Some("wrong_type");
        } else if let Some(path) = registered.get(&stamp.inode()) {
            (problem, detail) = (Some("same_file"), Some(path.clone()));
        } else if now - stamp.modified() < SETTLED {
            problem = Some("settling");
        }
        let mut title = None;
        if problem.is_none() {
            let key = (names::key(&name.title), name.year, name.tmdb.clone());
            title = shows.get(&key).copied().filter(|_| section == "tvshows");
            if title.is_none() {
                let id: Uuid = sqlx::query_scalar(
                    "INSERT INTO folder_check_titles(check_id,section,name,year,tmdb_id) VALUES($1,$2,$3,$4,$5) RETURNING id",
                )
                .bind(check.id)
                .bind(section)
                .bind(&name.title)
                .bind(name.year)
                .bind(&name.tmdb)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
                if section == "tvshows" {
                    shows.insert(key, id);
                }
                title = Some(id);
            }
        }
        let numbers = numbers.unwrap_or(names::Numbers {
            season: None,
            episodes: vec![],
            guessed: false,
        });
        sqlx::query(
            "INSERT INTO folder_check_files(check_id,title_id,relative_path,size_bytes,modified_at,stamp,inode,problem,detail,season,episodes,guessed)
             VALUES($1,$2,$3,$4,to_timestamp($5::bigint),$6,$7,$8,$9,$10,$11,$12) ON CONFLICT DO NOTHING",
        )
        .bind(check.id)
        .bind(title)
        .bind(&file.path)
        .bind(stamp.bytes)
        .bind(stamp.modified())
        .bind(stamp.fingerprint())
        .bind(stamp.inode())
        .bind(problem)
        .bind(detail)
        .bind(numbers.season)
        .bind(&numbers.episodes)
        .bind(numbers.guessed)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM folder_check_files WHERE check_id=$1")
            .bind(check.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    let full = walk.stopped && count >= MAX_FILES;
    sqlx::query(
        "UPDATE folder_checks SET position=$2,registered=registered+$3,skipped=skipped+$4,partial=partial OR $5,
            phase=CASE WHEN $6 THEN 'scanning' ELSE 'matching' END WHERE id=$1",
    )
    .bind(check.id)
    .bind(walk.last)
    .bind(known.len() as i32)
    .bind(skipped as i32)
    .bind(partial || full)
    .bind(walk.stopped && !full)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(())
}

/// Library files that could be one of these under another name: same size, then the same
/// device and inode. Covers hard links and library folders that overlap.
async fn registered(pool: &PgPool, sizes: &[i64]) -> Result<HashMap<String, String>, Error> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT r.path,f.relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id JOIN root_folders r ON r.id=m.root_folder_id
            WHERE f.size_bytes=ANY($1)
         UNION ALL SELECT r.path,f.relative_path FROM episode_files f JOIN tv_shows s ON s.id=f.tv_show_id JOIN root_folders r ON r.id=s.root_folder_id
            WHERE f.size_bytes=ANY($1) ORDER BY 1",
    )
    .bind(sizes)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let mut roots: HashMap<String, Vec<String>> = HashMap::new();
    for (root, path) in rows {
        roots.entry(root).or_default().push(path);
    }
    let mut found = HashMap::new();
    for (root, paths) in roots {
        for chunk in paths.chunks(CHUNK) {
            // Another folder may be offline. It cannot hold the same files then.
            let Ok(read) = inspect(&root, chunk.to_vec()).await else {
                break;
            };
            for file in read {
                if let Some(stamp) = file.stamp {
                    let full = Path::new(&root).join(&file.path);
                    found.insert(stamp.inode(), full.to_string_lossy().into_owned());
                }
            }
        }
    }
    Ok(found)
}

#[derive(Deserialize, Clone)]
struct Open {
    id: Uuid,
    section: String,
    name: String,
    year: Option<i32>,
    tmdb_id: Option<String>,
}

/// Someone may be waiting for their choice to be saved.
const IMDB_TIME: std::time::Duration = std::time::Duration::from_secs(4);
/// Failed IMDb ID lookups in a row after which a check does without them.
const IMDB_MISSES: u32 = 3;
/// How many of them each check has had since the last answer. Searches can work while these
/// lookups do not, and each film would then wait for the whole time. A new check starts at
/// none, and so does one that is continued.
static MISSES: LazyLock<Mutex<HashMap<Uuid, u32>>> = LazyLock::new(Mutex::default);

/// An answer without an IMDb ID is an answer.
fn note_imdb(check: Uuid, answered: bool) {
    let mut misses = MISSES.lock().unwrap();
    if answered {
        misses.remove(&check);
        return;
    }
    let count = misses.entry(check).or_default();
    *count += 1;
    if *count == IMDB_MISSES {
        tracing::info!(%check, "no more IMDb IDs are looked up for this folder check");
    }
}

fn asks_imdb(check: Uuid) -> bool {
    MISSES.lock().unwrap().get(&check).copied().unwrap_or(0) < IMDB_MISSES
}

struct Answer {
    /// The first option is the match.
    clear: bool,
    /// TMDB answered the question for its IMDb ID.
    asked: bool,
    options: Vec<Metadata>,
    guide: Option<Value>,
}

fn media(section: &str) -> &'static str {
    if section == "movies" { "movies" } else { "tv" }
}

/// Seasons and episodes from TMDB, unless the library has the show and its own guide.
pub(super) async fn guide(pool: &PgPool, id: &str) -> Result<Option<Value>, Error> {
    let owned: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM tv_shows WHERE tmdb_id=$1)")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    if owned {
        return Ok(None);
    }
    Ok(Some(json!(ShowGuide::fetch(pool, id).await?)))
}

/// Lists from IMDb know a film only by its IMDb ID, so it is kept while TMDB can be asked. A
/// search does not tell it. The match is good without it, so a failed lookup changes nothing.
/// Says whether TMDB answered, as it may not know the ID either.
pub(super) async fn name_imdb(
    pool: &PgPool,
    check: Uuid,
    hit: &mut Metadata,
) -> Result<bool, Error> {
    if hit.imdb_id().is_some() {
        return Ok(false);
    }
    let Some(id) = hit.provider_id().map(str::to_owned) else {
        return Ok(false);
    };
    let (known, owned): (Option<String>, bool) = sqlx::query_as(
        "SELECT coalesce((SELECT max(imdb_id) FROM movies WHERE tmdb_id=$1),
            (SELECT max(snapshot->>'imdb') FROM folder_check_titles WHERE section='movies' AND snapshot->>'tmdb'=$1)),
            EXISTS(SELECT FROM movies WHERE tmdb_id=$1 AND has_file)",
    )
    .bind(&id)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    hit.set_imdb_id(known);
    // A movie that has its file is not added, so nobody needs to know.
    if hit.imdb_id().is_none()
        && !owned
        && asks_imdb(check)
        && let Ok(id) = id.parse()
    {
        let answer = tokio::time::timeout(IMDB_TIME, video_by_id(pool, "movies", id)).await;
        let answered = matches!(answer, Ok(Ok(_)));
        note_imdb(check, answered);
        if let Ok(Ok(Some(found))) = answer {
            hit.set_imdb_id(found.imdb_id().map(str::to_owned));
        }
        return Ok(answered);
    }
    Ok(false)
}

/// Matched movies whose IMDb ID TMDB did not tell when it was asked. An answer by hand does not
/// count as one.
#[derive(Deserialize)]
struct Nameless {
    ids: Vec<Uuid>,
    film: String,
    hit: Metadata,
}

async fn nameless(pool: &PgPool, check: Uuid) -> Result<Vec<Nameless>, Error> {
    decode(
        sqlx::query_scalar(
            "SELECT jsonb_build_object('ids',jsonb_agg(id),'film',hit->>'providerId','hit',(array_agg(hit))[1])
             FROM (SELECT id,name,CASE WHEN chosen THEN choice ELSE options->0 END AS hit FROM folder_check_titles
                WHERE check_id=$1 AND section='movies' AND NOT left_out AND (chosen OR (looked_up AND clear))) t
             WHERE NOT hit ?| ARRAY['imdbVerified','imdbAsked'] AND (NOT hit ? 'imdbId' OR hit ? 'sameAs') AND hit->>'providerId' IS NOT NULL
             GROUP BY hit->>'providerId' ORDER BY min(lower(name)),hit->>'providerId'",
        )
        .bind(check)
        .fetch_all(pool)
        .await
        .map_err(db)?,
    )
}

/// Asks for them once more. Matches and answers stay stored as they are. See `review::agree`
/// for what happens if TMDB contradicts one.
async fn name_again(pool: &PgPool, check: Uuid, films: Vec<Nameless>) -> Result<(), Error> {
    let mut films = films.into_iter().peekable();
    while films.peek().is_some() && asks_imdb(check) {
        let mut tasks = tokio::task::JoinSet::new();
        for mut film in films.by_ref().take(4) {
            let pool = pool.clone();
            film.hit.set_imdb_id(None);
            tasks.spawn(async move {
                let answered = name_imdb(&pool, check, &mut film.hit).await;
                (answered, film)
            });
        }
        while let Some(done) = tasks.join_next().await {
            let (answered, film) = done.map_err(internal)?;
            let answered = answered?;
            let found = match film.hit.imdb_id() {
                Some(id) => json!({"imdbId":id}),
                None if answered => json!({"imdbAsked":true}),
                None => continue,
            };
            sqlx::query(
                "UPDATE folder_check_titles SET choice=choice||CASE WHEN choice ? 'sameAs' AND $2::jsonb ? 'imdbId'
                        THEN jsonb_build_object('imdbVerified',$2::jsonb->'imdbId') ELSE $2::jsonb END,
                    options=CASE WHEN options->0->>'providerId'=$3
                        THEN jsonb_set(options,'{0}',(options->0)||$2) ELSE options END
                 WHERE id=ANY($1)",
            )
            .bind(&film.ids)
            .bind(found)
            .bind(&film.film)
            .execute(pool)
            .await
            .map_err(db)?;
        }
    }
    Ok(())
}

/// Only an exact title and year that a single entry has is clear. A TMDB number in the
/// name is, too. Everything else keeps the candidates for a person to choose from.
async fn answer(pool: &PgPool, check: Uuid, open: &Open) -> Result<Answer, Error> {
    let media = media(&open.section);
    let mut found = Answer {
        clear: false,
        asked: false,
        options: vec![],
        guide: None,
    };
    if let Some(id) = open.tmdb_id.as_deref().and_then(|id| id.parse().ok())
        && let Some(hit) = video_by_id(pool, media, id).await?
    {
        found.clear = true;
        found.options = vec![hit];
    } else if !open.name.is_empty() {
        let wanted = names::key(&open.name);
        let same = |hit: &Metadata| names::key(hit.title()) == wanted;
        let mut hits = video_search(pool, media, &open.name, open.year).await?;
        let exact: Vec<_> = (0..hits.len())
            .filter(|i| open.year.is_some() && hits[*i].year() == open.year && same(&hits[*i]))
            .collect();
        if let [only] = exact.as_slice() {
            found.clear = true;
            found.options = vec![hits.swap_remove(*only)];
        } else if exact.is_empty() && open.year.is_some() {
            // Neighbouring years are worth offering, never worth assuming.
            let more = video_search(pool, media, &open.name, None).await?;
            let seen: HashSet<_> = hits
                .iter()
                .filter_map(|h| h.provider_id().map(str::to_owned))
                .collect();
            hits.extend(
                more.into_iter()
                    .filter(|hit| hit.provider_id().is_some_and(|id| !seen.contains(id))),
            );
        }
        if !found.clear {
            hits.sort_by_key(|hit| {
                let years = open.year.zip(hit.year()).map_or(0, |(a, b)| (a - b).abs());
                (!same(hit), years)
            });
            hits.truncate(6);
            found.options = hits;
        }
    }
    if open.section == "movies" && found.clear {
        found.asked = name_imdb(pool, check, &mut found.options[0]).await?;
    }
    if open.section == "tvshows"
        && found.clear
        && let Some(id) = found.options[0].provider_id()
    {
        found.guide = guide(pool, id).await?;
    }
    Ok(found)
}

pub(super) async fn lookup(pool: &PgPool, check: &Check) -> Result<(), Error> {
    let open: Vec<Open> = decode(
        sqlx::query_scalar(
            "SELECT to_jsonb(t) FROM folder_check_titles t WHERE check_id=$1 AND NOT looked_up AND NOT chosen ORDER BY lower(name),id",
        )
        .bind(check.id)
        .fetch_all(pool)
        .await
        .map_err(db)?,
    )?;
    let key = hamster_discovery::tmdb_key(pool).await.map_err(db)?;
    if key.is_none() {
        return advance(pool, check.id, "review").await;
    }
    // Before this run adds any: those had their one lookup.
    let nameless = nameless(pool, check.id).await?;
    // Several files can carry the same name. Ask once.
    let mut groups: Vec<Vec<Open>> = Vec::new();
    let mut index = HashMap::new();
    for title in open {
        let same = (
            title.section.clone(),
            names::key(&title.name),
            title.year,
            title.tmdb_id.clone(),
        );
        let at = *index.entry(same).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[at].push(title);
    }
    MISSES.lock().unwrap().remove(&check.id);
    let mut failures = 0;
    for chunk in groups.chunks(4) {
        // The provider client keeps to the limits of TMDB.
        let mut tasks = tokio::task::JoinSet::new();
        for group in chunk {
            let (pool, check, group) = (pool.clone(), check.id, group.clone());
            tasks.spawn(async move { (answer(&pool, check, &group[0]).await, group) });
        }
        while let Some(done) = tasks.join_next().await {
            let (result, group) = done.map_err(internal)?;
            let ids: Vec<_> = group.iter().map(|t| t.id).collect();
            let saved = match result {
                Ok(found) => {
                    failures = 0;
                    let mut options = json!(found.options);
                    if found.asked && options[0]["imdbId"].is_null() {
                        options[0]["imdbAsked"] = json!(true);
                    }
                    sqlx::query(
                        "UPDATE folder_check_titles SET looked_up=true,error=NULL,clear=$2,options=$3,guide=$4 WHERE id=ANY($1)",
                    )
                    .bind(&ids)
                    .bind(found.clear)
                    .bind(options)
                    .bind(found.guide)
                    .execute(pool)
                    .await
                }
                Err((_, Json(body))) => {
                    failures += 1;
                    sqlx::query("UPDATE folder_check_titles SET error=$2 WHERE id=ANY($1)")
                        .bind(&ids)
                        .bind(body["error"].as_str().unwrap_or("TMDB did not answer."))
                        .execute(pool)
                        .await
                }
            }
            .map_err(db)?;
            if saved.rows_affected() == 0 {
                // Discarded meanwhile.
                return Ok(());
            }
        }
        if failures >= 4 {
            // TMDB is away. What is left stays "not looked up yet" and can be retried.
            break;
        }
    }
    if failures < 4 {
        name_again(pool, check.id, nameless).await?;
    }
    advance(pool, check.id, "review").await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_failures_in_a_row_stop_the_lookups_of_one_check() {
        let (check, other) = (Uuid::new_v4(), Uuid::new_v4());
        for answered in [false, false, true, false, false] {
            note_imdb(check, answered);
            assert!(asks_imdb(check));
        }
        note_imdb(check, false);
        assert!(!asks_imdb(check));
        assert!(asks_imdb(other), "Another check is not affected");
    }
}
