//! Files that an undo left in their folder. Approving a request for such a title would
//! download it again, so the administrator hears about them first. Records alone prove
//! nothing: each file is looked at now, and nothing here links one.
use super::*;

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
    folders: Vec<Value>,
}

type Row = (Uuid, String, String, Uuid, String, String);
/// A few paths are enough to recognize a title.
const SHOWN: usize = 3;
/// Other files that tell whether the storage is there.
const WITNESSES: i64 = 200;

/// `kind` is "movie" or "tv", as in a request. None if no file is left, or if the folder
/// is there and the files are not.
pub async fn leftover(
    pool: &PgPool,
    kind: &str,
    external: &str,
    season: Option<i32>,
) -> Result<Option<Leftover>, Error> {
    let section = match kind {
        "movie" => "movies",
        "tv" => "tvshows",
        _ => return Ok(None),
    };
    let rows = sqlx::query_as::<_, Row>(include_str!("leftover.sql"))
        .bind(section)
        .bind(external)
        .bind(season)
        .fetch_all(pool)
        .await;
    let rows = match rows {
        // Before the upgrade there are no checks either.
        Err(e) if e.as_database_error().and_then(|e| e.code()).as_deref() == Some("42P01") => {
            return Ok(None);
        }
        rows => rows.map_err(db)?,
    };
    let mut found = Vec::new();
    for group in rows.chunk_by(|a, b| a.0 == b.0) {
        let states = match look(pool, group).await {
            Ok(states) => states,
            Err((status, body)) if status == StatusCode::SERVICE_UNAVAILABLE => {
                tracing::info!(root = group[0].2, reason = %body.0["error"], "could not look for files of an undone addition");
                vec![Some(Evidence::Unknown); group.len()]
            }
            Err(error) => return Err(error),
        };
        found.extend(
            group
                .iter()
                .zip(states)
                .filter_map(|(row, state)| Some((state?, row))),
        );
    }
    let Some(state) = found.iter().map(|(state, _)| *state).max() else {
        return Ok(None);
    };
    found.retain(|(of, _)| *of == state);
    let mut folders: Vec<Value> = found
        .iter()
        .map(|(_, row)| json!({"id":row.0,"name":row.1}))
        .collect();
    folders.dedup();
    Ok(Some(Leftover {
        state,
        count: found.len(),
        paths: found
            .iter()
            .take(SHOWN)
            .map(|(_, row)| row.4.clone())
            .collect(),
        folders,
    }))
}

/// Looks at files of one folder. None means that the storage is there and the file is not.
async fn look(pool: &PgPool, files: &[Row]) -> Result<Vec<Option<Evidence>>, Error> {
    let (root_id, _, root, ..) = &files[0];
    storage::library(pool, root).await?;
    let mut checks: Vec<Uuid> = files.iter().map(|f| f.3).collect();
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
