//! Files that an undo left in their folder. Once such a title is wanted, it would be
//! downloaded again, so the administrator hears about them first. Records alone prove
//! nothing: each file is looked at now, and nothing here links one.
use super::*;
use std::{collections::HashMap, time::Duration};

/// What a look at the folder says, from the least to the most certain.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Evidence {
    /// Not found, but the storage may just be away.
    Unknown,
    /// Something else is in its place, or the file was edited.
    Changed,
    /// The very file that was checked.
    Present,
}

/// For administrators only: it names folders and paths.
#[derive(serde::Serialize, Debug)]
pub struct Leftover {
    pub state: Evidence,
    count: usize,
    paths: Vec<String>,
    pub folders: Vec<Value>,
    /// Only title and year agree, and no provider could tell whether it is the same film.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
}

type Row = (Uuid, String, String, Uuid, String, String);
/// A few paths are enough to recognize a title.
const SHOWN: usize = 3;
/// Other files that tell whether the storage is there.
const WITNESSES: i64 = 200;
/// For IMDb IDs. What is not known by then counts as unsure.
const LOOKUP_TIME: Duration = Duration::from_secs(20);
const LOOKUPS: usize = 4;
const FAILED_LOOKUPS: usize = 3;

/// What is about to be wanted.
#[derive(Default)]
pub struct Sought<'a> {
    /// The TMDB or library ID.
    pub id: Option<&'a str>,
    /// The IMDb ID of a movie whose TMDB ID is not known.
    pub imdb: Option<&'a str>,
    /// Title and year of a movie. They only count without a TMDB ID.
    pub title: Option<&'a str>,
    pub year: Option<i32>,
    /// Of a show, with -1 for all regular ones.
    pub seasons: Option<Vec<i32>>,
    pub episode: Option<i32>,
}

/// The same with everything that the library and TMDB know about it.
struct Target {
    ids: Vec<String>,
    tmdb: Option<String>,
    imdb: Option<String>,
    title: Option<String>,
    year: Option<i32>,
    /// Checked titles with the same IMDb ID.
    same: Vec<Uuid>,
}

impl Target {
    async fn new(pool: &PgPool, movies: bool, sought: &Sought<'_>) -> Result<Self, Error> {
        let mut target = Self {
            ids: sought.id.map(str::to_owned).into_iter().collect(),
            tmdb: sought
                .id
                .filter(|id| id.parse::<u32>().is_ok())
                .map(str::to_owned),
            imdb: sought.imdb.map(str::to_owned),
            title: sought.title.map(str::to_owned),
            year: sought.year,
            same: Vec::new(),
        };
        // A page or a request may only know the library ID.
        if let Some(id) = sought.id.and_then(|id| Uuid::parse_str(id).ok()) {
            let sql = if movies {
                "SELECT tmdb_id,imdb_id,title,year FROM movies WHERE id=$1 AND kind='movie'"
            } else {
                "SELECT tmdb_id,NULL,NULL,NULL::integer FROM tv_shows WHERE id=$1"
            };
            type Known = (Option<String>, Option<String>, Option<String>, Option<i32>);
            let known: Option<Known> = sqlx::query_as(sql)
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(db)?;
            if let Some((tmdb, imdb, title, year)) = known {
                target.ids.extend(tmdb.clone());
                (target.tmdb, target.imdb) = (tmdb, imdb);
                (target.title, target.year) = (title, year);
            }
        }
        Ok(target)
    }

    /// Some(true) if this is the undone title, Some(false) if nobody can tell.
    fn is(&self, undone: &Undone) -> Option<bool> {
        let (id, tmdb, library, imdb, title, year) = undone;
        if self.same.contains(id)
            || [tmdb, library]
                .into_iter()
                .flatten()
                .any(|id| self.ids.contains(id))
        {
            return Some(true);
        }
        // Two films with IDs of their own are different, whatever they are called.
        if (self.tmdb.is_some() && tmdb.is_some()) || (self.imdb.is_some() && imdb.is_some()) {
            return None;
        }
        let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
        (same(self.title.as_deref()?, title.as_deref()?)
            && (self.year.is_none() || year.is_none() || self.year == *year))
            .then_some(false)
    }
}

/// Check title, TMDB ID, library ID, IMDb ID in the library, title and year.
type Undone = (
    Uuid,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i32>,
);

/// IMDb and TMDB may disagree on a title, and different films may share title and year. So
/// an IMDb ID is translated. Only if a film from around that year was undone.
async fn identify(pool: &PgPool, targets: &mut [Target], years: &[Option<i32>]) {
    let near = |year: Option<i32>| {
        year.is_none()
            || years
                .iter()
                .any(|undone| undone.is_none_or(|y| y.abs_diff(year.unwrap_or(y)) <= 1))
    };
    let open: Vec<(usize, String)> = targets
        .iter()
        .enumerate()
        .filter(|(_, target)| target.tmdb.is_none() && near(target.year))
        .filter_map(|(n, target)| Some((n, target.imdb.clone()?)))
        .collect();
    let started = std::time::Instant::now();
    let mut failed = 0;
    for some in open.chunks(LOOKUPS) {
        if failed >= FAILED_LOOKUPS || started.elapsed() > LOOKUP_TIME {
            tracing::info!("some IMDb IDs were not looked up");
            break;
        }
        let mut lookups = tokio::task::JoinSet::new();
        for (n, imdb) in some.iter().cloned() {
            let pool = pool.clone();
            lookups.spawn(async move { (n, hamster_discovery::movie_by_imdb(&pool, &imdb).await) });
        }
        while let Some(done) = lookups.join_next().await {
            match done {
                Ok((n, Ok(Some(id)))) => {
                    targets[n].ids.push(id.clone());
                    targets[n].tmdb = Some(id);
                }
                Ok((_, Ok(None))) => {}
                _ => failed += 1,
            }
        }
    }
}

/// Without an answer from TMDB, an IMDb ID can still be known here: the library had it when
/// the addition was undone, or the path names it, such as `Ember (2016) {imdb-tt12}`. A path
/// with two different ones proves nothing. Most movies have neither.
async fn recall(pool: &PgPool, targets: &mut [Target]) -> Result<(), Error> {
    let open = |target: &Target| target.tmdb.is_none() && target.imdb.is_some();
    let wanted: Vec<_> = targets
        .iter()
        .filter(|t| open(t))
        .map(|t| &t.imdb)
        .collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let known: Vec<(String, Uuid, Option<String>)> =
        sqlx::query_as(include_str!("leftover_imdb.sql"))
            .bind(wanted)
            .fetch_all(pool)
            .await
            .map_err(db)?;
    for target in targets.iter_mut().filter(|t| open(t)) {
        let same = known
            .iter()
            .filter(|(imdb, ..)| Some(imdb) == target.imdb.as_ref());
        let (titles, mut tmdb): (Vec<_>, Vec<_>) = same.map(|(_, id, tmdb)| (*id, tmdb)).unzip();
        tmdb.dedup();
        if let [Some(id)] = tmdb.as_slice() {
            target.ids.push(id.clone());
            target.tmdb = Some(id.clone());
        }
        target.same = titles;
    }
    Ok(())
}

/// None if no file is left, or if the folder is there and the files are not. `kind` is
/// "movie" or "tv", as in a request. Nothing else has checks.
pub async fn leftover(
    pool: &PgPool,
    kind: &str,
    sought: Sought<'_>,
) -> Result<Option<Leftover>, Error> {
    Ok(leftovers(pool, kind, &[sought])
        .await?
        .pop()
        .and_then(|(_, found)| found))
}

/// The same for many titles, in their order. Each folder is looked at once. With the TMDB ID
/// of each, if it is known by now.
pub async fn leftovers(
    pool: &PgPool,
    kind: &str,
    sought: &[Sought<'_>],
) -> Result<Vec<(Option<String>, Option<Leftover>)>, Error> {
    let none = || sought.iter().map(|_| (None, None)).collect();
    let section = match kind {
        "movie" => "movies",
        "tv" => "tvshows",
        _ => return Ok(none()),
    };
    let years = sqlx::query_scalar::<_, Option<i32>>(
        "SELECT DISTINCT (t.snapshot->>'year')::integer FROM folder_check_titles t WHERE t.section=$1
            AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='undone')",
    )
    .bind(section)
    .fetch_all(pool)
    .await;
    let years = match years {
        // Before the upgrade there are no checks either.
        Err(e) if e.as_database_error().and_then(|e| e.code()).as_deref() == Some("42P01") => {
            return Ok(none());
        }
        years => years.map_err(db)?,
    };
    if years.is_empty() {
        return Ok(none());
    }
    let mut targets = Vec::new();
    for sought in sought {
        targets.push(Target::new(pool, section == "movies", sought).await?);
    }
    if section == "movies" {
        identify(pool, &mut targets, &years).await;
        recall(pool, &mut targets).await?;
    }
    let mut undone: Vec<Undone> = sqlx::query_as(
        "SELECT t.id,t.snapshot->>'tmdb',t.library_id::text,t.snapshot->>'imdb',t.snapshot->>'title',(t.snapshot->>'year')::integer
         FROM folder_check_titles t WHERE t.section=$1
            AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='undone')
            AND (t.id=ANY($4) OR t.snapshot->>'tmdb'=ANY($2) OR t.library_id::text=ANY($2)
                OR lower(trim(t.snapshot->>'title')) IN (SELECT lower(trim(x)) FROM unnest($3::text[]) x))",
    )
    .bind(section)
    .bind(targets.iter().flat_map(|t| t.ids.clone()).collect::<Vec<_>>())
    .bind(targets.iter().filter_map(|t| t.title.clone()).collect::<Vec<_>>())
    .bind(targets.iter().flat_map(|t| t.same.clone()).collect::<Vec<_>>())
    .fetch_all(pool)
    .await
    .map_err(db)?;

    // Several checks can hold the same film, and only one of them its IMDb ID.
    let known: HashMap<_, _> = undone
        .iter()
        .filter_map(|(_, tmdb, _, imdb, ..)| Some((tmdb.clone()?, imdb.clone()?)))
        .collect();
    for (_, tmdb, _, imdb, ..) in &mut undone {
        if imdb.is_none() {
            *imdb = tmdb.as_ref().and_then(|id| known.get(id)).cloned();
        }
    }

    let mut files: Vec<(bool, Vec<Row>)> = Vec::new();
    for (target, sought) in targets.iter().zip(sought) {
        let matches: Vec<_> = undone.iter().map(|t| (t.0, target.is(t))).collect();
        let sure = matches.iter().any(|(_, is)| *is == Some(true));
        let titles: Vec<Uuid> = matches
            .iter()
            .filter(|(_, is)| *is == Some(sure))
            .map(|(id, _)| *id)
            .collect();
        let rows = if titles.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as(include_str!("leftover.sql"))
                .bind(section)
                .bind(titles)
                .bind(&sought.seasons)
                .bind(sought.episode)
                .bind(&target.ids)
                .fetch_all(pool)
                .await
                .map_err(db)?
        };
        files.push((sure, rows));
    }

    let mut folders: HashMap<Uuid, Vec<Row>> = HashMap::new();
    for row in files.iter().flat_map(|(_, rows)| rows) {
        folders.entry(row.0).or_default().push(row.clone());
    }
    let mut seen = HashMap::new();
    for mut group in folders.into_values() {
        group.sort_by(|a, b| (&a.4, &a.5).cmp(&(&b.4, &b.5)));
        group.dedup_by(|a, b| (&a.4, &a.5) == (&b.4, &b.5));
        let states = match look(pool, &group).await {
            Ok(states) => states,
            Err((status, body)) if status == StatusCode::SERVICE_UNAVAILABLE => {
                tracing::info!(root = group[0].2, reason = %body.0["error"], "could not look for files of an undone addition");
                vec![Some(Evidence::Unknown); group.len()]
            }
            Err(error) => return Err(error),
        };
        for (row, state) in group.into_iter().zip(states) {
            seen.insert((row.0, row.4, row.5), state);
        }
    }
    Ok(files
        .into_iter()
        .zip(targets)
        .map(|((sure, rows), target)| {
            let found = rows
                .into_iter()
                .filter_map(|row| {
                    let state = *seen.get(&(row.0, row.4.clone(), row.5.clone()))?;
                    Some((state?, row))
                })
                .collect();
            (target.tmdb, summary(found, !sure))
        })
        .collect())
}

fn summary(mut found: Vec<(Evidence, Row)>, unsure: bool) -> Option<Leftover> {
    let state = found.iter().map(|(state, _)| *state).max()?;
    found.retain(|(of, _)| *of == state);
    let mut folders: Vec<Value> = found
        .iter()
        .map(|(_, row)| json!({"id":row.0,"name":row.1}))
        .collect();
    folders.dedup();
    Some(Leftover {
        state,
        count: found.len(),
        paths: found
            .iter()
            .take(SHOWN)
            .map(|(_, row)| row.4.clone())
            .collect(),
        folders,
        unsure,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Question {
    kind: String,
    id: Option<String>,
    /// Separated by commas. All regular ones if left out.
    seasons: Option<String>,
    episode: Option<i32>,
    title: Option<String>,
    year: Option<i32>,
}

/// The web client asks this right before it marks a title as wanted. It changes nothing.
pub(super) async fn ask(
    State(pool): State<PgPool>,
    Query(question): Query<Question>,
) -> Result<Json<Value>, Error> {
    let seasons = question.seasons.as_deref().unwrap_or("-1").split(',');
    let seasons = seasons
        .map(|n| n.parse().ok().filter(|n| (-1..=999).contains(n)))
        .collect::<Option<Vec<i32>>>()
        .filter(|_| matches!(question.kind.as_str(), "movie" | "tv"))
        .ok_or_else(|| {
            fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Name a movie, or a show and its seasons.",
            )
        })?;
    let show = question.kind == "tv";
    let typed = !show && question.title.is_some() && question.year.is_some();
    let found = leftover(
        &pool,
        &question.kind,
        Sought {
            id: question.id.as_deref().filter(|id| !id.is_empty()),
            title: question.title.as_deref().filter(|_| typed),
            year: question.year.filter(|_| typed),
            seasons: show.then_some(seasons),
            episode: question.episode.filter(|_| show),
            ..Default::default()
        },
    )
    .await?;
    Ok(Json(json!({"leftover":found})))
}

/// Looks at files of one folder. None means that the storage is there and the file is not.
async fn look(pool: &PgPool, files: &[Row]) -> Result<Vec<Option<Evidence>>, Error> {
    let (root_id, _, root, ..) = &files[0];
    storage::library(pool, root).await?;
    let mut checks: Vec<Uuid> = files.iter().map(|f| f.3).collect();
    checks.sort();
    checks.dedup();
    // Any registered file, or an unchanged one of the same checks.
    let witnesses = sqlx::query_as::<_, (String, Option<String>)>(
        "(SELECT f.relative_path,NULL AS stamp FROM movie_files f JOIN movies m ON m.id=f.movie_id WHERE m.root_folder_id=$1 LIMIT $3)
         UNION ALL (SELECT f.relative_path,NULL FROM episode_files f JOIN tv_shows s ON s.id=f.tv_show_id WHERE s.root_folder_id=$1 LIMIT $3)
         UNION ALL (SELECT relative_path,stamp FROM folder_check_files WHERE check_id=ANY($2) LIMIT $3)",
    )
    .bind(root_id)
    .bind(checks)
    .bind(WITNESSES)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let media = super::super::root("HAMSTER_MEDIA_ROOT")?;
    let wanted: Vec<_> = files.iter().map(|f| (f.4.clone(), f.5.clone())).collect();
    let folder = PathBuf::from(root);
    hamster_storage::run(root, move || {
        let see = |path: &str| files::existing(&media, &folder, Path::new(path)).ok();
        let mut states: Vec<_> = wanted
            .iter()
            .map(|(path, stamp)| match see(path) {
                Some(now) if now.fingerprint() == *stamp => Some(Evidence::Present),
                Some(_) => Some(Evidence::Changed),
                None => None,
            })
            .collect();
        let there = states.contains(&Some(Evidence::Present))
            || !states.contains(&None)
            || witnesses.iter().any(|(path, stamp)| {
                see(path)
                    .is_some_and(|now| stamp.as_ref().is_none_or(|old| now.fingerprint() == *old))
            });
        if !there {
            for state in &mut states {
                state.get_or_insert(Evidence::Unknown);
            }
        }
        states
    })
    .await
    .map_err(|problem| fail(StatusCode::SERVICE_UNAVAILABLE, &problem.to_string()))
}
