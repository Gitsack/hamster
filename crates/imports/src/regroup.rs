//! Repair albums that hold files belonging to other albums. Older scanners
//! credited an untagged file to its top-level library folder ("Old") and then
//! matched any album title by prefix, so one album could collect a whole tree.
//!
//! Reads tags, never writes them. Files on disk are never moved or deleted: a
//! stray file is relinked to the album and track its tags name, if that album
//! lives in the same library folder. A link is only removed, so the file shows
//! up again under Import > Library scan, when neither the tags, the path nor the
//! folder tie the file to this album. Running it twice changes nothing the
//! second time.
mod identity;
#[cfg(test)]
mod tests;
use super::*;
use axum::extract::Path as Param;
use identity::{
    Album, Identity, Ids, Tags, Verdict, disc_suffix, home, names, normalized, verdict,
};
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

struct Candidate {
    id: Uuid,
    artist: String,
    title: String,
    release: Option<Uuid>,
    release_group: Option<Uuid>,
    root_id: Option<Uuid>,
    root: Option<String>,
}
type Row = (
    Uuid,
    String,
    String,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
);
impl From<Row> for Candidate {
    fn from((id, artist, title, release, release_group, root_id, root): Row) -> Self {
        Self {
            id,
            artist,
            title,
            release,
            release_group,
            root_id,
            root,
        }
    }
}
impl Candidate {
    fn album(&self) -> Album {
        Album {
            artist: self.artist.clone(),
            title: self.title.clone(),
            ids: Ids {
                group: self.release_group.map(|id| id.to_string()),
                release: self.release.map(|id| id.to_string()),
            },
        }
    }
    fn label(&self) -> String {
        format!("\"{}\" by {}", self.title, self.artist)
    }
}
const ALBUM: &str = "SELECT a.id,p.name AS artist,a.title,a.musicbrainz_id AS release,
        a.musicbrainz_release_group_id AS release_group,r.id AS root_id,r.path AS root
     FROM albums a JOIN artists p ON p.id=a.artist_id LEFT JOIN root_folders r ON r.id=p.root_folder_id";

/// The one album a stray file fits. When several fit, an exact title wins:
/// "Album (Live)" goes to that album, not to "Album".
fn best<'a>(identity: &Identity, albums: &[&'a Candidate]) -> Option<&'a Candidate> {
    if let [one] = albums {
        return Some(one);
    }
    let title = normalized(identity.album.as_deref()?);
    let mut exact = albums.iter().filter(|a| normalized(&a.title) == title);
    exact.next().filter(|_| exact.next().is_none()).copied()
}

/// What the file says about itself, for the report.
fn claim(identity: &Identity) -> String {
    match (&identity.album, &identity.artist) {
        (Some(album), Some(artist)) => format!("\"{album}\" by {artist}"),
        (Some(album), None) => format!("\"{album}\""),
        (None, Some(artist)) => format!("artist {artist}"),
        (None, None) => "another MusicBrainz album".into(),
    }
}

/// The folders that hold this album. Files whose tags match decide. When no tag
/// matches, for example because the album is spelled differently in the library,
/// it is the folder with most files. Files scattered one per folder have none.
fn main_folders(files: &[(Uuid, String)], judged: &[Judged]) -> HashSet<String> {
    let count = |matching: bool| {
        let mut homes: HashMap<String, usize> = HashMap::new();
        for ((_, path), judged) in files.iter().zip(judged) {
            if !matching || judged.verdict == Verdict::Belongs {
                *homes.entry(home(path)).or_default() += 1;
            }
        }
        homes
    };
    let mut homes = count(true);
    if homes.is_empty() {
        homes = count(false);
        if homes.len() > 1 {
            homes.retain(|_, files| *files > 1);
        }
    }
    let most = homes.values().copied().max();
    homes.retain(|_, files| Some(*files) == most);
    homes.into_keys().collect()
}

struct Judged {
    /// Tags and what they say; None when the file could not be read.
    read: Option<(Tags, Identity)>,
    verdict: Verdict,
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
    let current: Candidate =
        sqlx::query_as::<_, Row>(&format!("{ALBUM} WHERE a.id=$1 FOR UPDATE OF a"))
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?
            .ok_or_else(|| fail(StatusCode::NOT_FOUND, "Album not found."))?
            .into();
    let here = current.album();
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
            let read = tags.get(file).cloned().flatten().map(|tags| {
                let identity = Identity::of(&tags, path);
                (tags, identity)
            });
            let verdict = read
                .as_ref()
                .map_or(Verdict::Unknown, |(_, identity)| verdict(identity, &here));
            Judged { read, verdict }
        })
        .collect();
    let main = main_folders(&files, &judged);
    let mut others: Option<Vec<Candidate>> = None;
    let mut claimed = HashSet::new();
    let mut report = Vec::new();
    let (mut moved, mut detached) = (0, 0);
    for ((file, path), Judged { read, verdict: v }) in files.iter().zip(judged) {
        // Why the file may stay although its tags do not confirm this album.
        let tied = if names(path, &here.title) {
            Some("the path names this album")
        } else if main.contains(&home(path)) {
            Some("it is in the album's main folder")
        } else {
            None
        };
        let mut target = Value::Null;
        let (action, reason) = match (&read, v) {
            (None, _) => (Action::Keep, "Tags could not be read.".to_owned()),
            (Some(_), Verdict::Belongs) => (Action::Keep, "Tags match this album.".to_owned()),
            (Some((_, identity)), Verdict::Unknown) => match tied {
                Some(tied) => (
                    Action::Keep,
                    format!("Tags name no complete album, but {tied}."),
                ),
                None if !identity.is_empty() => (
                    Action::Keep,
                    "Tags are incomplete and do not contradict this album.".to_owned(),
                ),
                None => (
                    Action::Detach,
                    "Untagged, and neither path nor folder ties it to this album.".to_owned(),
                ),
            },
            (Some((tags, identity)), Verdict::Foreign) => {
                if others.is_none() {
                    others = Some(
                        sqlx::query_as::<_, Row>(&format!("{ALBUM} WHERE a.id<>$1 ORDER BY a.id"))
                            .bind(id)
                            .fetch_all(&mut *tx)
                            .await
                            .map_err(db)?
                            .into_iter()
                            .map(Candidate::from)
                            .collect(),
                    );
                }
                // Paths are relative to the artist's library folder, so a file
                // can only move to an album in the same one.
                let (near, far): (Vec<_>, Vec<_>) = others
                    .iter()
                    .flatten()
                    .filter(|other| verdict(identity, &other.album()) == Verdict::Belongs)
                    .partition(|other| other.root_id.is_some() && other.root_id == current.root_id);
                let source =
                    if tags.album.is_some() || tags.artist.is_some() || tags.album_artist.is_some()
                    {
                        "Tags name"
                    } else {
                        "The folder names"
                    };
                let claim = format!("{source} {}", claim(identity));
                let found = best(identity, &near);
                let track = match found {
                    Some(album) => free_track(&mut tx, album.id, tags, path, &claimed).await?,
                    None => None,
                };
                if let (Some(album), Some((track, title))) = (found, track) {
                    claimed.insert(track);
                    target = json!({
                        "albumId": album.id,
                        "album": album.title,
                        "artist": album.artist,
                        "trackId": track,
                        "track": title,
                        "rootFolderId": album.root_id,
                        "rootPath": album.root,
                    });
                    (
                        Action::Move {
                            album: album.id,
                            track,
                        },
                        format!("{claim}, which is in this library folder."),
                    )
                } else if let (true, Some(album)) = (near.is_empty(), far.first()) {
                    let place = album
                        .root
                        .as_ref()
                        .map_or("no library folder".to_owned(), |root| {
                            format!("another library folder ({root})")
                        });
                    (
                        Action::Keep,
                        format!(
                            "{claim}, but {} is in {place}. Relinking would break the file.",
                            album.label()
                        ),
                    )
                } else {
                    let problem = match (found, near.is_empty()) {
                        (Some(album), _) => {
                            format!("{} has no free track for this file", album.label())
                        }
                        (None, true) => "no album in the library matches".to_owned(),
                        (None, false) => "several albums in the library match".to_owned(),
                    };
                    match tied {
                        Some(tied) => (Action::Keep, format!("{claim}, but {problem} and {tied}.")),
                        None => (
                            Action::Detach,
                            format!(
                                "{claim}; {problem}, and neither path nor folder ties it to this album."
                            ),
                        ),
                    }
                }
            }
        };
        let label = match &action {
            Action::Keep => "keep",
            Action::Move { .. } => {
                moved += 1;
                "move"
            }
            Action::Detach => {
                detached += 1;
                "unlink"
            }
        };
        let tags = read.as_ref().map(|(tags, _)| {
            json!({
                "artist": tags.album_artist.as_ref().or(tags.artist.as_ref()),
                "album": tags.album,
                "title": tags.title,
            })
        });
        report.push(json!({
            "id": file,
            "path": path,
            "action": label,
            "reason": reason,
            "tags": tags,
            "target": target,
        }));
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
    Ok(json!({
        "albumId": id,
        "album": current.title,
        "artist": current.artist,
        "rootPath": current.root,
        "applied": apply,
        "kept": report.len() - moved - detached,
        "moved": moved,
        "unlinked": detached,
        "files": report,
        "message": message,
    }))
}

/// One free track of `album` that the tags point at: disc and track number,
/// or else the exact title. Without a disc tag, "Album CD2" or a "CD 2" folder
/// tells the disc.
async fn free_track(
    tx: &mut PgConnection,
    album: Uuid,
    tags: &Tags,
    path: &str,
    claimed: &HashSet<Uuid>,
) -> Result<Option<(Uuid, String)>, Error> {
    let tracks = sqlx::query_as::<_, (Uuid, i32, i32, String)>(
        "SELECT t.id,t.disc_number,t.track_number,t.title FROM tracks t WHERE t.album_id=$1
         AND NOT EXISTS(SELECT FROM track_files f WHERE f.track_id=t.id OR f.id=t.track_file_id)
         ORDER BY t.disc_number,t.track_number,t.id FOR UPDATE",
    )
    .bind(album)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let folder = Path::new(path).parent().and_then(Path::file_name);
    let disc = tags
        .disc
        .or_else(|| tags.album.as_deref().and_then(disc_suffix))
        .or_else(|| folder.and_then(|f| f.to_str()).and_then(disc_suffix))
        .unwrap_or(1);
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
        .filter(|t| Some(t.2) == tags.track && t.1 == disc)
        .collect();
    Ok(match (by_number.as_slice(), by_title.as_slice()) {
        ([one], _) if by_title.is_empty() || by_title.contains(one) => Some((one.0, one.3.clone())),
        ([], [one]) => Some((one.0, one.3.clone())),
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
