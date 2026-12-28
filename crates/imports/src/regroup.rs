//! Repair albums that hold files belonging to other albums. Older scanners
//! credited an untagged file to its top-level library folder ("Old") and then
//! matched any album title by prefix, so one album could collect a whole tree.
//!
//! Reads tags, never writes them. Files on disk are never moved or deleted: a
//! stray file is relinked to the album and track its tags name, or its link is
//! removed so it shows up again under Import > Library scan. Running it twice
//! changes nothing the second time.
mod identity;
#[cfg(test)]
mod tests;
use super::*;
use axum::extract::Path as Param;
use identity::{Album, Identity, Tags, Verdict, home, normalized, verdict};
use std::collections::HashSet;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/files/music/regroup", get(suspects))
        .route("/albums/{id}/regroup", post(album))
}

/// Albums whose files sit in more than one album folder. Database only.
async fn suspects(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    links::authorize(&user, false)?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "WITH homes AS (
            SELECT f.album_id,regexp_replace(regexp_replace(f.relative_path,'/?[^/]*$',''),'/(cd|disc|disk)[ _.-]*[0-9]+$','','i') AS home
            FROM track_files f)
         SELECT jsonb_build_object('id',a.id,'title',a.title,'artist',p.name,'files',count(*),'folders',count(DISTINCT h.home))
         FROM homes h JOIN albums a ON a.id=h.album_id JOIN artists p ON p.id=a.artist_id
         GROUP BY a.id,a.title,p.name HAVING count(DISTINCT h.home)>1
         ORDER BY count(DISTINCT h.home) DESC,count(*) DESC,a.title,a.id LIMIT 200",
    )
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    Ok(Json(Value::Array(rows)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    #[serde(default)]
    apply: bool,
}

/// `POST /albums/{id}/regroup` previews; `{"apply":true}` writes.
async fn album(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
    Json(run): Json<Run>,
) -> Reply {
    static SLOT: Semaphore = Semaphore::const_new(1);
    links::authorize(&user, run.apply)?;
    let _permit = SLOT
        .try_acquire()
        .map_err(|_| fail(StatusCode::TOO_MANY_REQUESTS, "Another repair is running."))?;
    let files = sqlx::query_as::<_, (Uuid, Option<String>, String)>(
        "SELECT f.id,r.path,f.relative_path FROM track_files f JOIN albums a ON a.id=f.album_id
         JOIN artists p ON p.id=a.artist_id LEFT JOIN root_folders r ON r.id=p.root_folder_id
         WHERE f.album_id=$1 ORDER BY f.relative_path,f.id LIMIT 2001",
    )
    .bind(id)
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    if files.len() > 2000 {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Album too large to repair at once.",
        ));
    }
    if let Some(root) = files.iter().find_map(|f| f.1.as_deref()) {
        online(&mut *pool.acquire().await.map_err(db)?, root).await?;
    }
    let mut tags = HashMap::new();
    for (file, root, relative) in files {
        let read = match root {
            Some(root) => read_tags(root, relative).await,
            None => None,
        };
        tags.insert(file, read);
    }
    regroup(&pool, id, &tags, run.apply).await.map(Json)
}

async fn read_tags(root: String, relative: String) -> Option<Tags> {
    let media = hamster_playback::file::open(root, relative).await.ok()?;
    let mut cmd = hamster_transcode::subtitle_input(true, media.file)
        .await
        .ok()?;
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        cmd.args([
            "-show_entries",
            "format_tags:stream_tags",
            "-of",
            "json",
            "fd:",
        ])
        .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice::<Value>(&out.stdout)
        .ok()
        .map(|v| Tags::from_probe(&v))
}

enum Action {
    Keep,
    Move { album: Uuid, track: Uuid },
    Detach,
}

type Candidate = (Uuid, String, String, Option<Uuid>, Option<Uuid>);
fn mbids(a: Option<Uuid>, b: Option<Uuid>) -> Vec<String> {
    [a, b]
        .into_iter()
        .flatten()
        .map(|m| m.to_string())
        .collect()
}

/// `tags` maps every file of the album to its tags, or None when it could not
/// be read. Unreadable files are never touched.
pub(super) async fn regroup(
    pool: &PgPool,
    id: Uuid,
    tags: &HashMap<Uuid, Option<Tags>>,
    apply: bool,
) -> Result<Value, Error> {
    let mut tx = pool.begin().await.map_err(db)?;
    let (artist, title, release, group) =
        sqlx::query_as::<_, (String, String, Option<Uuid>, Option<Uuid>)>(
            "SELECT p.name,a.title,a.musicbrainz_id,a.musicbrainz_release_group_id
             FROM albums a JOIN artists p ON p.id=a.artist_id WHERE a.id=$1 FOR UPDATE OF a",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "Album not found."))?;
    let here = Album {
        artist,
        title,
        mbids: mbids(release, group),
    };
    let files = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id,relative_path FROM track_files WHERE album_id=$1 ORDER BY relative_path,id FOR UPDATE",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let judged: Vec<_> = files
        .iter()
        .map(|(file, path)| {
            let read = tags.get(file).cloned().flatten();
            let identity = read.as_ref().map(|t| Identity::of(t, path));
            let v = identity
                .as_ref()
                .map_or(Verdict::Unknown, |i| verdict(i, &here));
            (read, identity, v)
        })
        .collect();
    // The folder most tagged members share.
    let mut homes: HashMap<String, usize> = HashMap::new();
    for ((_, path), (_, _, v)) in files.iter().zip(&judged) {
        if *v == Verdict::Belongs {
            *homes.entry(home(path)).or_default() += 1;
        }
    }
    let dominant = homes
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(h, _)| h);
    let mut others: Option<Vec<Candidate>> = None;
    let mut claimed = HashSet::new();
    let mut report = Vec::new();
    let (mut moved, mut detached) = (0, 0);
    for ((file, path), (read, identity, v)) in files.iter().zip(judged) {
        let (reason, stray) = match (v, &identity) {
            (_, None) => ("Tags could not be read.", false),
            (Verdict::Belongs, _) => ("Tags match this album.", false),
            (Verdict::Foreign, _) => ("Tags name a different album.", true),
            (Verdict::Unknown, Some(_)) if names(path, &here.title) => {
                ("Untagged, the path names this album.", false)
            }
            (Verdict::Unknown, Some(_)) if dominant.as_deref() == Some(&home(path)) => {
                ("Untagged, in the album folder.", false)
            }
            (Verdict::Unknown, Some(_)) => ("Untagged and nothing ties it to this album.", true),
        };
        let mut action = Action::Keep;
        if stray {
            action = Action::Detach;
            if let (Some(identity), Some(read)) = (&identity, &read)
                && !identity.is_empty()
            {
                if others.is_none() {
                    others = Some(
                        sqlx::query_as(
                            "SELECT a.id,p.name,a.title,a.musicbrainz_id,a.musicbrainz_release_group_id
                             FROM albums a JOIN artists p ON p.id=a.artist_id WHERE a.id<>$1",
                        )
                        .bind(id)
                        .fetch_all(&mut *tx)
                        .await
                        .map_err(db)?,
                    );
                }
                let matches: Vec<_> = others
                    .iter()
                    .flatten()
                    .filter(|(_, artist, title, release, group)| {
                        let album = Album {
                            artist: artist.clone(),
                            title: title.clone(),
                            mbids: mbids(*release, *group),
                        };
                        verdict(identity, &album) == Verdict::Belongs
                    })
                    .collect();
                if let [(album, ..)] = matches.as_slice()
                    && let Some(track) = free_track(&mut tx, *album, read, &claimed).await?
                {
                    claimed.insert(track);
                    action = Action::Move {
                        album: *album,
                        track,
                    };
                }
            }
        }
        let (label, target) = match &action {
            Action::Keep => ("keep", Value::Null),
            Action::Move { album, track } => {
                moved += 1;
                ("move", json!({"albumId":album,"trackId":track}))
            }
            Action::Detach => {
                detached += 1;
                ("unlink", Value::Null)
            }
        };
        report.push(json!({"id":file,"path":path,"reason":reason,"action":label,"target":target}));
        if !apply {
            continue;
        }
        match action {
            Action::Keep => {}
            Action::Move { album, track } => {
                sqlx::query(
                    "UPDATE track_files SET album_id=$2,track_id=$3,updated_at=now() WHERE id=$1",
                )
                .bind(file)
                .bind(album)
                .bind(track)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            }
            Action::Detach => {
                sqlx::query("DELETE FROM track_files WHERE id=$1 AND album_id=$2")
                    .bind(file)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
        }
    }
    if apply {
        let mut albums: Vec<Uuid> = vec![id];
        for row in &report {
            if let Some(a) = row["target"]["albumId"]
                .as_str()
                .and_then(|s| s.parse().ok())
            {
                albums.push(a)
            }
        }
        sqlx::query(REFRESH)
            .bind(&albums)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    let message = match (moved + detached, apply) {
        (0, _) => "Every file fits this album.".to_owned(),
        (_, false) => format!("{moved} to relink, {detached} to unlink. Files stay on disk."),
        (_, true) => format!(
            "{moved} relinked, {detached} unlinked. Files remain on disk; unlinked files appear in Library scan."
        ),
    };
    Ok(
        json!({"albumId":id,"applied":apply,"moved":moved,"unlinked":detached,"files":report,"message":message}),
    )
}

/// The album title appears as whole words somewhere in the path.
fn names(path: &str, title: &str) -> bool {
    let title = normalized(title);
    !title.is_empty() && format!(" {} ", normalized(path)).contains(&format!(" {title} "))
}

/// One free track of `album` that the tags point at: disc and track number,
/// or else the exact title.
async fn free_track(
    tx: &mut PgConnection,
    album: Uuid,
    tags: &Tags,
    claimed: &HashSet<Uuid>,
) -> Result<Option<Uuid>, Error> {
    let tracks = sqlx::query_as::<_, (Uuid, i32, i32, String)>(
        "SELECT t.id,t.disc_number,t.track_number,t.title FROM tracks t WHERE t.album_id=$1
         AND NOT EXISTS(SELECT FROM track_files f WHERE f.track_id=t.id OR f.id=t.track_file_id)
         ORDER BY t.disc_number,t.track_number,t.id FOR UPDATE",
    )
    .bind(album)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let free = |t: &&(Uuid, i32, i32, String)| !claimed.contains(&t.0);
    let title = tags.title.as_deref().map(normalized).unwrap_or_default();
    let by_title: Vec<_> = tracks
        .iter()
        .filter(free)
        .filter(|t| !title.is_empty() && normalized(&t.3) == title)
        .collect();
    let by_number: Vec<_> = tracks
        .iter()
        .filter(free)
        .filter(|t| Some(t.2) == tags.track && t.1 == tags.disc.unwrap_or(1))
        .collect();
    Ok(match (by_number.as_slice(), by_title.as_slice()) {
        ([one], _) if by_title.is_empty() || by_title.contains(one) => Some(one.0),
        ([], [one]) => Some(one.0),
        _ => None,
    })
}

/// Recompute availability and the preferred file of every track on these albums.
pub(super) const REFRESH: &str = "WITH remaining AS (
        SELECT t.id,(SELECT f.id FROM track_files f WHERE f.album_id=t.album_id
            AND (f.track_id=t.id OR (f.track_id IS NULL AND f.id=t.track_file_id))
            ORDER BY (f.id=t.track_file_id) DESC NULLS LAST,f.date_added DESC NULLS LAST,f.id LIMIT 1) AS file_id
        FROM tracks t WHERE t.album_id=ANY($1))
     UPDATE tracks t SET has_file=(r.file_id IS NOT NULL),track_file_id=r.file_id,updated_at=now()
     FROM remaining r WHERE t.id=r.id
       AND (t.has_file IS DISTINCT FROM (r.file_id IS NOT NULL) OR t.track_file_id IS DISTINCT FROM r.file_id)";
