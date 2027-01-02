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
/// Files that are looked for before TMDB is asked. With more, all count as there.
const LOOKED_AT: usize = 2000;
/// For IMDb IDs. See `Found::deferred` for what is not known by then.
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

/// What is known about a title.
#[derive(Default)]
pub struct Found {
    /// The TMDB ID, if it is known by now.
    pub tmdb: Option<String>,
    pub left: Option<Leftover>,
    /// The library has it from a folder check, maybe under another title. For lists only.
    pub owned: bool,
    /// Why TMDB could not tell whether this is a movie from a folder check: an undone one that
    /// may still have its file, or one in the library whose IMDb ID is not known. Only with a
    /// TMDB key, and only if nothing here can tell either.
    pub deferred: Option<String>,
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
    /// Why TMDB did not say which film this is.
    unreached: Option<String>,
    /// It could be a checked film that nobody knows the IMDb ID of.
    doubtful: bool,
    owned: bool,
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
            unreached: None,
            doubtful: false,
            owned: false,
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

    /// Only its IMDb ID is known, and no checked title has the same.
    fn open(&self) -> bool {
        self.tmdb.is_none() && self.imdb.is_some() && self.same.is_empty()
    }

    fn near(&self, film: &Film) -> bool {
        let years = self.year.zip(film.year);
        years.is_none_or(|(a, b)| a.abs_diff(b) <= 1)
    }

    /// Takes over what is known about the checked films with its IMDb ID.
    fn recall(&mut self, films: &[Film], imdb: impl Fn(&Film) -> Option<&String>) {
        let same: Vec<_> = films
            .iter()
            .filter(|film| imdb(film).is_some() && imdb(film) == self.imdb.as_ref())
            .collect();
        let mut tmdb: Vec<_> = same.iter().map(|film| &film.tmdb).collect();
        tmdb.sort();
        tmdb.dedup();
        if let [Some(id)] = tmdb.as_slice() {
            self.ids.push(id.clone());
            self.tmdb = Some(id.clone());
        }
        self.same = same.iter().map(|film| film.id).collect();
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

/// An undone movie, or one that is still in the library.
#[derive(Deserialize)]
struct Film {
    id: Uuid,
    kept: bool,
    tmdb: Option<String>,
    year: Option<i32>,
    /// Saved with the check or by the undo.
    imdb: Option<String>,
    /// The path names it, such as `Ember (2016) {imdb-tt12}`. Two different ones prove nothing.
    tag: Option<String>,
}

/// IMDb and TMDB may disagree on a title, and different films may share title and year. So
/// an IMDb ID is compared with the saved ones first. TMDB is only asked if an undone film
/// from around that year has none and may still have its file. If it cannot be asked, the
/// path may help. What is open then is marked, see `Found::deferred`.
///
/// With `kept`, the same goes for films that a check linked and that are in the library
/// without an IMDb ID. They count whether or not their file is there.
async fn identify(pool: &PgPool, targets: &mut [Target], kept: bool) -> Result<(), Error> {
    if !kept && !targets.iter().any(Target::open) {
        return Ok(());
    }
    let mut films: Vec<Film> = decode(
        sqlx::query_scalar(include_str!("leftover_films.sql"))
            .bind(kept)
            .fetch_all(pool)
            .await
            .map_err(db)?,
    )?;
    let keyed = hamster_discovery::tmdb_key(pool).await.map_err(db)?;
    let mut unnamed = Vec::new();
    if keyed.is_some() {
        // Several checks can hold the same film, and only one of them its IMDb ID.
        let known: HashMap<_, _> = films
            .iter()
            .filter_map(|film| Some((film.tmdb.clone()?, film.imdb.clone()?)))
            .collect();
        for film in films.iter_mut().filter(|film| film.imdb.is_none()) {
            film.imdb = film.tmdb.as_ref().and_then(|id| known.get(id)).cloned();
        }
        for target in targets.iter_mut().filter(|t| t.open()) {
            target.recall(&films, |film| film.imdb.as_ref());
        }
        let open: Vec<_> = targets.iter().filter(|t| t.open()).collect();
        unnamed = films
            .iter()
            .filter(|film| film.imdb.is_none() && open.iter().any(|t| t.near(film)))
            .collect();
        let there = still_there(pool, &unnamed).await?;
        // TMDB can only tell a film in the library apart by its own ID.
        unnamed.retain(|film| there.contains(&film.id) || (film.kept && film.tmdb.is_some()));
        ask_tmdb(pool, targets, &unnamed).await;
    }
    for target in targets.iter_mut().filter(|t| t.open()) {
        target.recall(&films, |film| film.imdb.as_ref().or(film.tag.as_ref()));
        // A path that names another film rules this one out.
        let doubt = |film: &&Film| film.tag.is_none() && target.near(film);
        target.doubtful = unnamed.iter().any(doubt);
    }
    for target in targets.iter_mut() {
        target.owned = films.iter().any(|film| {
            film.kept
                && (target.same.contains(&film.id)
                    || (film.tmdb.is_some() && film.tmdb == target.tmdb))
        });
    }
    learn(pool, targets).await
}

/// Saves what TMDB said about films in the library, so that the next sync need not ask.
async fn learn(pool: &PgPool, targets: &[Target]) -> Result<(), Error> {
    let (tmdb, imdb): (Vec<_>, Vec<_>) = targets
        .iter()
        .filter(|target| target.owned && target.same.is_empty())
        .filter_map(|target| Some((target.tmdb.clone()?, target.imdb.clone()?)))
        .unzip();
    if tmdb.is_empty() {
        return Ok(());
    }
    sqlx::query(include_str!("leftover_learn.sql"))
        .bind(tmdb)
        .bind(imdb)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(())
}

/// Which of the films have a file that nothing replaced and that is not known to be gone.
async fn still_there(pool: &PgPool, films: &[&Film]) -> Result<HashSet<Uuid>, Error> {
    let ids: Vec<Uuid> = films.iter().map(|film| film.id).collect();
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    type Listed = (Uuid, Uuid, String, String, Uuid, String, String);
    let rows: Vec<Listed> = sqlx::query_as(include_str!("leftover_files.sql"))
        .bind(&ids)
        .bind(LOOKED_AT as i64 + 1)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    if rows.len() > LOOKED_AT {
        return Ok(ids.into_iter().collect());
    }
    let (titles, rows): (Vec<_>, Vec<Row>) = rows
        .into_iter()
        .map(|(title, a, b, c, d, e, f)| (title, (a, b, c, d, e, f)))
        .unzip();
    let seen = look_at(pool, rows.clone()).await?;
    Ok(titles
        .into_iter()
        .zip(rows)
        .filter(|(_, row)| seen.get(&place(row)).is_some_and(Option::is_some))
        .map(|(title, _)| title)
        .collect())
}

async fn ask_tmdb(pool: &PgPool, targets: &mut [Target], films: &[&Film]) {
    let open: Vec<(usize, String)> = targets
        .iter()
        .enumerate()
        .filter(|(_, target)| target.open() && films.iter().any(|film| target.near(film)))
        .filter_map(|(n, target)| Some((n, target.imdb.clone()?)))
        .collect();
    let started = std::time::Instant::now();
    // In a row, so that a few IDs that TMDB has trouble with do not stop the rest every time.
    let mut failed = 0;
    let mut reason = "TMDB took too long to answer.".to_owned();
    for some in open.chunks(LOOKUPS) {
        if failed >= FAILED_LOOKUPS || started.elapsed() > LOOKUP_TIME {
            tracing::info!("some IMDb IDs were not looked up");
            for (n, _) in some {
                targets[*n].unreached = Some(reason.clone());
            }
            continue;
        }
        let mut lookups = tokio::task::JoinSet::new();
        for (n, imdb) in some.iter().cloned() {
            let pool = pool.clone();
            lookups.spawn(async move { (n, hamster_discovery::movie_by_imdb(&pool, &imdb).await) });
        }
        while let Some(done) = lookups.join_next().await {
            let Ok((n, answer)) = done else { continue };
            match answer {
                Ok(id) => {
                    failed = 0;
                    targets[n].ids.extend(id.clone());
                    targets[n].tmdb = id;
                }
                Err((_, Json(body))) => {
                    failed += 1;
                    if let Some(text) = body["error"].as_str() {
                        reason = text.to_owned();
                    }
                    targets[n].unreached = Some(reason.clone());
                }
            }
        }
    }
}

/// None if no file is left, or if the folder is there and the files are not. `kind` is
/// "movie" or "tv", as in a request. Nothing else has checks.
pub async fn leftover(
    pool: &PgPool,
    kind: &str,
    sought: Sought<'_>,
) -> Result<Option<Leftover>, Error> {
    Ok(find_all(pool, kind, &[sought], false)
        .await?
        .pop()
        .and_then(|found| found.left))
}

/// The same for the titles of a list, in their order. With a TMDB key, this also recognizes
/// movies that a folder check linked, see `Found::owned`.
pub async fn leftovers(
    pool: &PgPool,
    kind: &str,
    sought: &[Sought<'_>],
) -> Result<Vec<Found>, Error> {
    let keyed = hamster_discovery::tmdb_key(pool).await.map_err(db)?;
    find_all(pool, kind, sought, kind == "movie" && keyed.is_some()).await
}

async fn find_all(
    pool: &PgPool,
    kind: &str,
    sought: &[Sought<'_>],
    kept: bool,
) -> Result<Vec<Found>, Error> {
    let none = || sought.iter().map(|_| Found::default()).collect();
    let section = match kind {
        "movie" => "movies",
        "tv" => "tvshows",
        _ => return Ok(none()),
    };
    let checked = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM folder_check_titles t JOIN folder_check_files f ON f.title_id=t.id
            WHERE t.section=$1 AND (f.state='undone' OR ($2 AND f.state='added')))",
    )
    .bind(section)
    .bind(kept)
    .fetch_one(pool)
    .await;
    match checked {
        // Before the upgrade there are no checks either.
        Err(e) if e.as_database_error().and_then(|e| e.code()).as_deref() == Some("42P01") => {
            return Ok(none());
        }
        checked => {
            if !checked.map_err(db)? {
                return Ok(none());
            }
        }
    }
    let mut targets = Vec::new();
    for sought in sought {
        targets.push(Target::new(pool, section == "movies", sought).await?);
    }
    if section == "movies" {
        identify(pool, &mut targets, kept).await?;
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

    let seen = look_at(pool, files.iter().flat_map(|(_, rows)| rows).cloned()).await?;
    Ok(files
        .into_iter()
        .zip(targets)
        .map(|((sure, rows), target)| {
            let found = rows
                .into_iter()
                .filter_map(|row| Some(((*seen.get(&place(&row))?)?, row)))
                .collect();
            let left = summary(found, !sure);
            let uncertain = !sure && !target.owned && (target.doubtful || left.is_some());
            Found {
                deferred: target.unreached.filter(|_| uncertain),
                tmdb: target.tmdb,
                owned: target.owned,
                left,
            }
        })
        .collect())
}

type Place = (Uuid, String, String);
fn place(row: &Row) -> Place {
    (row.0, row.4.clone(), row.5.clone())
}

/// Looks at each folder once. None as in `look`.
async fn look_at(
    pool: &PgPool,
    rows: impl IntoIterator<Item = Row>,
) -> Result<HashMap<Place, Option<Evidence>>, Error> {
    let mut folders: HashMap<Uuid, Vec<Row>> = HashMap::new();
    for row in rows {
        folders.entry(row.0).or_default().push(row);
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
        for (row, state) in group.iter().zip(states) {
            seen.insert(place(row), state);
        }
    }
    Ok(seen)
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
