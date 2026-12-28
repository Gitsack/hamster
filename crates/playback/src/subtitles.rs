//! Text subtitles extracted on demand. No changes to the source file.
use super::*;
use std::time::Duration;
use tokio::{fs::File, io::AsyncReadExt, process::Command, sync::Semaphore, time::timeout};
static WORKERS: Semaphore = Semaphore::const_new(2);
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
        .route("/playback/{kind}/{id}/subtitles", get(index))
        .route("/playback/{kind}/{id}/subtitles/{stream}", get(vtt))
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
    if !(1..=100).contains(&v.max_tracks)
        || v.keep_languages.len() > 100
        || v.keep_languages
            .iter()
            .any(|l| !(2..=3).contains(&l.len()) || !l.bytes().all(|b| b.is_ascii_alphabetic()))
    {
        return Err(INVALID);
    }
    for l in &mut v.keep_languages {
        l.make_ascii_lowercase()
    }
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
fn prune(mut tracks: Vec<Value>, policy: Policy) -> Vec<Value> {
    if policy.enabled {
        tracks.sort_by_key(|s| {
            policy
                .keep_languages
                .iter()
                .position(|l| {
                    s["language"]
                        .as_str()
                        .is_some_and(|lang| lang.eq_ignore_ascii_case(l))
                })
                .unwrap_or(usize::MAX)
        });
        tracks.truncate(policy.max_tracks)
    }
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
async fn streams(file: File) -> Result<Vec<Value>, StatusCode> {
    let mut command = hamster_transcode::subtitle_input(true, file).await?;
    command.args([
        "-select_streams",
        "s",
        "-show_entries",
        "stream=index,codec_name:stream_tags=language",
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
            let code = s["tags"]["language"]
                .as_str()
                .filter(|l| {
                    l.len() <= 12 && l.bytes().all(|c| c.is_ascii_alphabetic() || c == b'-')
                })
                .unwrap_or("und");
            Some(json!({"index":s["index"].as_u64()?,"language":code}))
        })
        .take(100)
        .collect())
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
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let _slot = WORKERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let (media, _) = Kind::video(&kind)?.lookup(&pool, id).await?;
    if !load::<Extraction>(&pool, "rustSubtitleExtraction")
        .await?
        .enabled
    {
        return Ok(Json(vec![]));
    }
    Ok(Json(prune(
        streams(media.file).await?,
        load(&pool, "rustSubtitlePruning").await?,
    )))
}
async fn vtt(
    State(pool): State<PgPool>,
    Path((kind, id, stream)): Path<(String, Uuid, u32)>,
) -> Result<Response, StatusCode> {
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
    let bytes = extract(media.file, stream).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_priority() {
        let tracks = vec![json!({"language":"eng"}), json!({"language":"DEU"})];
        let filtered = prune(
            tracks,
            Policy {
                enabled: true,
                max_tracks: 1,
                keep_languages: vec!["deu".into()],
            },
        );
        assert_eq!(filtered, vec![json!({"language":"DEU"})]);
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
            vec![json!({"index":1,"language":"eng"})]
        );
        let bytes = extract(File::open(&video).await.unwrap(), 1).await.unwrap();
        assert!(String::from_utf8(bytes).unwrap().contains("Open the gate"));
        assert!(extract(File::open(&video).await.unwrap(), 0).await.is_err());
    }
}
