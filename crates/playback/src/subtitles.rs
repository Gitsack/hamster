//! Text subtitles of a video: tracks inside the file, files next to it and
//! downloads kept in the database. Nothing here writes to a media folder.
mod find;
mod language;
mod provider;
mod sidecar;
mod text;
use super::*;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, SystemTime},
};
use tokio::{fs::File, io::AsyncReadExt, process::Command, sync::Semaphore, time::timeout};
static WORKERS: Semaphore = Semaphore::const_new(2);
type Problem = hamster_providers::Error;
/// Set on devices that use a shared account without signing in.
type Local = Option<Extension<hamster_auth::LocalAccess>>;
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route(
            "/settings/subtitle-extraction",
            get(read_extraction).put(save_extraction),
        )
        .route(
            "/settings/subtitle-pruning",
            get(read_policy).put(save_policy),
        )
        .merge(find::router())
        .route("/playback/show/{id}/subtitles", get(season))
        .route("/playback/{kind}/{id}/subtitles", get(index))
        .route(
            "/playback/{kind}/{id}/subtitles/{track}",
            get(vtt).delete(remove),
        )
        .route(
            "/playback/{kind}/{id}/subtitles/{track}/timing",
            axum::routing::put(timing),
        )
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Policy {
    enabled: bool,
    max_tracks: usize,
    keep_languages: Vec<String>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: false,
            max_tracks: 10,
            keep_languages: Vec::new(),
        }
    }
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Extraction {
    enabled: bool,
}
impl Default for Extraction {
    fn default() -> Self {
        Self { enabled: true }
    }
}
type Reply = Result<Json<Value>, StatusCode>;
async fn load<T: Default + serde::de::DeserializeOwned>(
    pool: &PgPool,
    key: &str,
) -> Result<T, StatusCode> {
    let row = sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key=$1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .map_err(db_error)?;
    Ok(row
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}
async fn store(pool: PgPool, key: &str, value: Value) -> Reply {
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES($1,$2,now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()").bind(key).bind(&value).execute(&pool).await.map_err(db_error)?;
    Ok(Json(json!({"options":value})))
}
fn admin(user: User) -> Result<(), StatusCode> {
    if user.is_admin {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}
async fn read_policy(Extension(u): Extension<User>, State(p): State<PgPool>) -> Reply {
    admin(u)?;
    Ok(Json(
        json!({"options":load::<Policy>(&p,"rustSubtitlePruning").await?}),
    ))
}
async fn read_extraction(Extension(u): Extension<User>, State(p): State<PgPool>) -> Reply {
    admin(u)?;
    Ok(Json(
        json!({"options":load::<Extraction>(&p,"rustSubtitleExtraction").await?}),
    ))
}
async fn save_policy(
    Extension(u): Extension<User>,
    State(p): State<PgPool>,
    Json(mut v): Json<Policy>,
) -> Reply {
    admin(u)?;
    if !(1..=100).contains(&v.max_tracks) || v.keep_languages.len() > 100 {
        return Err(INVALID);
    }
    let mut languages: Vec<String> = Vec::new();
    for entered in &v.keep_languages {
        let code = language::code(entered);
        if code == "und" {
            return Err(INVALID);
        }
        if !languages.contains(&code) {
            languages.push(code);
        }
    }
    v.keep_languages = languages;
    store(p, "rustSubtitlePruning", json!(v)).await
}
async fn save_extraction(
    Extension(u): Extension<User>,
    State(p): State<PgPool>,
    Json(v): Json<Extraction>,
) -> Reply {
    admin(u)?;
    store(p, "rustSubtitleExtraction", json!(v)).await
}
/// The preferred languages, also when they were saved in an older spelling.
async fn preferred(pool: &PgPool) -> Result<Vec<String>, StatusCode> {
    let policy: Policy = load(pool, "rustSubtitlePruning").await?;
    Ok(spelled(&policy.keep_languages))
}
fn spelled(languages: &[String]) -> Vec<String> {
    languages.iter().map(|l| language::code(l)).collect()
}

/// One choice in the player.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    /// Stream number, `sidecar:NAME` or `added:ID`.
    id: String,
    source: &'static str,
    /// Stream number of an embedded track.
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<u64>,
    language: String,
    label: Option<String>,
    forced: bool,
    hearing_impaired: bool,
    /// Milliseconds this user moved the track. Positive is later.
    offset: i32,
}

/// Preferred languages first, full subtitles before forced ones. The limit
/// applies to tracks inside the file only: others were put there on purpose.
fn arrange(mut tracks: Vec<Track>, policy: &Policy) -> Vec<Track> {
    let preferred = spelled(&policy.keep_languages);
    tracks.sort_by_key(|t| (language::rank(&preferred, &t.language), t.forced));
    let mut embedded = 0;
    tracks.retain(|t| {
        embedded += usize::from(t.source == "embedded");
        !policy.enabled || t.source != "embedded" || embedded <= policy.max_tracks
    });
    tracks
}
pub(super) async fn output(mut command: Command, max: u64) -> Result<Vec<u8>, StatusCode> {
    timeout(Duration::from_secs(30), async {
        let mut child = command
            .spawn()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or(INVALID)?
            .take(max + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| INVALID)?;
        if bytes.len() as u64 > max || !child.wait().await.map_err(|_| INVALID)?.success() {
            return Err(INVALID);
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
}
async fn streams(file: File) -> Result<Vec<Track>, StatusCode> {
    let mut command = hamster_transcode::subtitle_input(true, file).await?;
    command.args([
        "-select_streams",
        "s",
        "-show_entries",
        "stream=index,codec_name:stream_tags=language,title:stream_disposition=forced,hearing_impaired",
        "-of",
        "json",
        "fd:",
    ]);
    let data: Value =
        serde_json::from_slice(&output(command, 128 * 1024).await?).map_err(|_| INVALID)?;
    Ok(data["streams"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .filter_map(|s| {
            if !matches!(
                s["codec_name"].as_str(),
                Some("ass" | "ssa" | "subrip" | "webvtt" | "mov_text" | "text")
            ) {
                return None;
            }
            let index = s["index"].as_u64()?;
            let title = s["tags"]["title"].as_str().unwrap_or_default().trim();
            Some(Track {
                id: index.to_string(),
                source: "embedded",
                index: Some(index),
                language: language::code(s["tags"]["language"].as_str().unwrap_or_default()),
                label: (!title.is_empty()).then(|| title.chars().take(80).collect()),
                forced: s["disposition"]["forced"] == 1,
                hearing_impaired: s["disposition"]["hearing_impaired"] == 1,
                ..Track::default()
            })
        })
        .take(100)
        .collect())
}

/// Probing takes a moment on a network share, and details ask for it often.
type Version = (u64, Option<SystemTime>);
type Probes = HashMap<Uuid, (Version, Vec<Track>)>;
static PROBED: Mutex<Option<Probes>> = Mutex::new(None);

async fn embedded(id: Uuid, media: file::Media) -> Result<Vec<Track>, StatusCode> {
    let version = (media.len, media.modified);
    let lock = || PROBED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((known, tracks)) = lock().get_or_insert_default().get(&id)
        && *known == version
    {
        return Ok(tracks.clone());
    }
    let _slot = WORKERS
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let tracks = streams(media.file).await?;
    let mut guard = lock();
    let cache = guard.get_or_insert_default();
    if cache.len() >= 5000 {
        cache.clear();
    }
    cache.insert(id, (version, tracks.clone()));
    Ok(tracks)
}

/// A read-only preview can run against a database that predates the tables.
fn or_empty<T>(rows: Result<Vec<T>, sqlx::Error>) -> Result<Vec<T>, StatusCode> {
    match rows {
        Err(e)
            if e.as_database_error()
                .is_some_and(|e| e.code().as_deref() == Some("42P01")) =>
        {
            Ok(Vec::new())
        }
        other => other.map_err(db_error),
    }
}

/// Whose downloads a request may touch.
fn owner(user: &User, local: &Local) -> Option<Uuid> {
    local.is_none().then_some(user.id)
}

/// Every track of one file. A file that cannot be probed still offers the others.
/// Downloads only show to the member who added them, never on a shared device.
async fn tracks(
    pool: &PgPool,
    kind: &str,
    id: Uuid,
    user: &User,
    local: &Local,
) -> Result<Vec<Track>, StatusCode> {
    let (root, path, _) = Kind::video(kind)?.locate(pool, id).await?;
    let extraction: Extraction = load(pool, "rustSubtitleExtraction").await?;
    let policy: Policy = load(pool, "rustSubtitlePruning").await?;
    let inside = if extraction.enabled {
        match file::open(root.clone(), path.clone()).await {
            Ok(media) => embedded(id, media).await,
            Err(status) => Err(status),
        }
    } else {
        Ok(Vec::new())
    };
    let beside = sidecars(&root, &path).await.unwrap_or_default();
    let added = or_empty(
        sqlx::query_as::<_, (Uuid, String, String, bool, bool)>(
            "SELECT id,language,release,hearing_impaired,forced FROM downloaded_subtitles
             WHERE file_id=$1 AND kind=$2 AND added_by=$3 ORDER BY created_at,id",
        )
        .bind(id)
        .bind(kind)
        .bind(owner(user, local))
        .fetch_all(pool)
        .await,
    )?;
    let failed = inside.as_ref().err().copied();
    let mut all = inside.unwrap_or_default();
    all.extend(beside.into_iter().map(|s| Track {
        id: format!("sidecar:{}", s.name),
        source: "sidecar",
        language: s.language,
        label: s.label,
        forced: s.forced,
        hearing_impaired: s.hearing_impaired,
        ..Track::default()
    }));
    all.extend(
        added
            .into_iter()
            .map(|(id, language, release, hearing_impaired, forced)| Track {
                id: format!("added:{id}"),
                source: "added",
                language,
                label: (!release.is_empty()).then_some(release),
                hearing_impaired,
                forced,
                ..Track::default()
            }),
    );
    if let Some(status) = failed.filter(|_| all.is_empty()) {
        return Err(status);
    }
    let offsets: HashMap<String, i32> = or_empty(
        sqlx::query_as::<_, (String, i32)>(
            "SELECT track,offset_ms FROM subtitle_timings WHERE user_id=$1 AND file_id=$2 AND kind=$3",
        )
        .bind(user.id)
        .bind(id)
        .bind(kind)
        .fetch_all(pool)
        .await,
    )?
    .into_iter()
    .collect();
    for track in &mut all {
        track.offset = offsets.get(&track.id).copied().unwrap_or(0);
    }
    Ok(arrange(all, &policy))
}

async fn sidecars(root: &str, path: &str) -> Result<Vec<sidecar::Sidecar>, StatusCode> {
    let relative = std::path::Path::new(path);
    let name = relative
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(StatusCode::NOT_FOUND)?;
    let own_folder = relative.parent().is_some_and(|p| !p.as_os_str().is_empty());
    let names = file::siblings(root, path).await?;
    Ok(sidecar::matching(name, &names, own_folder))
}

async fn extract(file: File, stream: u32) -> Result<Vec<u8>, StatusCode> {
    let mut command = hamster_transcode::subtitle_input(false, file).await?;
    command.args([
        "-nostdin",
        "-i",
        "fd:",
        "-map",
        &format!("0:{stream}"),
        "-f",
        "webvtt",
        "pipe:1",
    ]);
    let bytes = output(command, 4 * 1024 * 1024).await?;
    if !bytes.starts_with(b"WEBVTT") {
        return Err(INVALID);
    }
    Ok(bytes)
}
async fn index(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
) -> Result<Json<Vec<Track>>, StatusCode> {
    tracks(&pool, &kind, id, &user, &local).await.map(Json)
}

#[derive(Deserialize)]
struct Season {
    season: i32,
}

/// Languages with full subtitles for each file of a season, so that a list of
/// episodes needs one request. Files not reached in time are left out.
async fn season(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
    Path(show): Path<Uuid>,
    Query(query): Query<Season>,
) -> Result<Json<HashMap<Uuid, Vec<String>>>, StatusCode> {
    let files = sqlx::query_scalar::<_, Uuid>(
        "SELECT DISTINCT f.id FROM episodes e JOIN episode_files f
            ON f.tv_show_id=e.tv_show_id AND (f.episode_id=e.id OR f.id=e.episode_file_id)
         WHERE e.tv_show_id=$1 AND e.season_number=$2 LIMIT 500",
    )
    .bind(show)
    .bind(query.season)
    .fetch_all(&pool)
    .await
    .map_err(db_error)?;
    let mut found = HashMap::new();
    let _ = timeout(Duration::from_secs(20), async {
        for id in files {
            if let Ok(tracks) = tracks(&pool, "episode", id, &user, &local).await {
                let mut languages: Vec<_> = tracks
                    .into_iter()
                    .filter(|t| !t.forced)
                    .map(|t| t.language)
                    .collect();
                languages.dedup();
                found.insert(id, languages);
            }
        }
    })
    .await;
    Ok(Json(found))
}

enum Choice {
    Embedded(u32),
    Sidecar(String),
    Added(Uuid),
}
fn choice(track: &str) -> Result<Choice, StatusCode> {
    if let Some(name) = track.strip_prefix("sidecar:") {
        return Ok(Choice::Sidecar(name.to_owned()));
    }
    if let Some(id) = track.strip_prefix("added:") {
        return Uuid::parse_str(id)
            .map(Choice::Added)
            .map_err(|_| StatusCode::NOT_FOUND);
    }
    track
        .parse()
        .map(Choice::Embedded)
        .map_err(|_| StatusCode::NOT_FOUND)
}

async fn vtt(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
    Path((kind, id, track)): Path<(String, Uuid, String)>,
) -> Result<Response, StatusCode> {
    let bytes = match choice(&track)? {
        Choice::Embedded(stream) => {
            let _slot = WORKERS
                .try_acquire()
                .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
            let (media, _) = Kind::video(&kind)?.lookup(&pool, id).await?;
            if !load::<Extraction>(&pool, "rustSubtitleExtraction")
                .await?
                .enabled
            {
                return Err(StatusCode::FORBIDDEN);
            }
            extract(media.file, stream).await?
        }
        Choice::Sidecar(name) => {
            let (root, path, _) = Kind::video(&kind)?.locate(&pool, id).await?;
            // Only names found next to this video are opened, never a path from the client.
            let known = sidecars(&root, &path)
                .await?
                .into_iter()
                .find(|s| s.name == name)
                .ok_or(StatusCode::NOT_FOUND)?;
            let beside = std::path::Path::new(&path).with_file_name(&known.name);
            let media = file::open(root, beside.to_string_lossy().into_owned()).await?;
            let mut bytes = Vec::new();
            timeout(
                hamster_storage::PATIENCE,
                media
                    .file
                    .take(text::MAX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes),
            )
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
            .map_err(|_| INVALID)?;
            text::webvtt(&bytes, &known.language)
                .map_err(|_| INVALID)?
                .into_bytes()
        }
        Choice::Added(added) => sqlx::query_scalar::<_, String>(
            "SELECT content FROM downloaded_subtitles WHERE id=$1 AND file_id=$2 AND kind=$3 AND added_by=$4",
        )
        .bind(added)
        .bind(id)
        .bind(&kind)
        .bind(owner(&user, &local))
        .fetch_optional(&pool)
        .await
        .map_err(db_error)?
        .ok_or(StatusCode::NOT_FOUND)?
        .into_bytes(),
    };
    Ok((
        [
            (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

/// Take back a download. Other tracks belong to the library and stay.
async fn remove(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
    Path((kind, id, track)): Path<(String, Uuid, String)>,
) -> Result<StatusCode, StatusCode> {
    let Choice::Added(added) = choice(&track)? else {
        return Err(StatusCode::FORBIDDEN);
    };
    let mut tx = pool.begin().await.map_err(db_error)?;
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM downloaded_subtitles WHERE id=$1 AND file_id=$2 AND kind=$3 AND added_by=$4 FOR UPDATE",
    )
    .bind(added)
    .bind(id)
    .bind(&kind)
    .bind(owner(&user, &local))
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?
    .ok_or(StatusCode::NOT_FOUND)?;
    for sql in [
        "DELETE FROM subtitle_timings WHERE file_id=$1 AND track='added:' || $2::text",
        "DELETE FROM downloaded_subtitles WHERE file_id=$1 AND id=$2",
    ] {
        sqlx::query(sql)
            .bind(id)
            .bind(added)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
    }
    tx.commit().await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Timing {
    offset: i32,
}
/// Ten minutes either way.
const MAX_OFFSET: i32 = 600_000;

async fn timing(
    Extension(user): Extension<User>,
    local: Local,
    State(pool): State<PgPool>,
    Path((kind, id, track)): Path<(String, Uuid, String)>,
    Json(change): Json<Timing>,
) -> Result<StatusCode, StatusCode> {
    if !(-MAX_OFFSET..=MAX_OFFSET).contains(&change.offset) {
        return Err(INVALID);
    }
    // Only tracks this file really has get a row.
    if !tracks(&pool, &kind, id, &user, &local)
        .await?
        .iter()
        .any(|t| t.id == track)
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let sql = if change.offset == 0 {
        "DELETE FROM subtitle_timings WHERE user_id=$1 AND kind=$2 AND file_id=$3 AND track=$4 AND $5=0"
    } else {
        "INSERT INTO subtitle_timings(user_id,kind,file_id,track,offset_ms) VALUES($1,$2,$3,$4,$5)
         ON CONFLICT(user_id,file_id,track) DO UPDATE SET offset_ms=excluded.offset_ms"
    };
    sqlx::query(sql)
        .bind(user.id)
        .bind(&kind)
        .bind(id)
        .bind(&track)
        .bind(change.offset)
        .execute(&pool)
        .await
        .map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferred_languages_lead_and_the_limit_spares_added_files() {
        let track = |id: &str, source, language: &str, forced| Track {
            id: id.into(),
            source,
            language: language.into(),
            forced,
            ..Track::default()
        };
        let arranged = arrange(
            vec![
                track("1", "embedded", "en", false),
                track("2", "embedded", "de", true),
                track("3", "embedded", "de", false),
                track("added:x", "added", "fr", false),
            ],
            &Policy {
                enabled: true,
                max_tracks: 2,
                // Saved before languages had one spelling.
                keep_languages: vec!["ger".into()],
            },
        );
        let ids: Vec<_> = arranged.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["3", "2", "added:x"]);
    }
    #[tokio::test]
    #[ignore = "requires FFmpeg and ffprobe"]
    async fn text_track_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("en.srt");
        let video = dir.path().join("sample.mkv");
        std::fs::write(&sub, "1\n00:00:00,000 --> 00:00:01,000\nOpen the gate\n\n").unwrap();
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=64x64:d=1",
                    "-i"
                ])
                .arg(sub)
                .args(["-metadata:s:s:0", "language=eng", "-c:s", "srt"])
                .arg(&video)
                .status()
                .await
                .unwrap()
                .success()
        );
        assert_eq!(
            streams(File::open(&video).await.unwrap()).await.unwrap(),
            vec![Track {
                id: "1".into(),
                source: "embedded",
                index: Some(1),
                language: "en".into(),
                ..Track::default()
            }]
        );
        let bytes = extract(File::open(&video).await.unwrap(), 1).await.unwrap();
        assert!(String::from_utf8(bytes).unwrap().contains("Open the gate"));
        assert!(extract(File::open(&video).await.unwrap(), 0).await.is_err());
    }
}

#[cfg(test)]
mod library_tests;
