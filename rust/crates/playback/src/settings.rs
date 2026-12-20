use super::*;
use hamster_transcode::{Height, Speed, Video};
use serde::Serialize;
use std::{process::Stdio, time::Duration};

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/settings/playback", get(read).put(save))
        .route("/settings/playback/retest", axum::routing::post(test))
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Settings {
    pub hls_enabled: bool,
    max_height: u16,
    encoder_preset: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            hls_enabled: true,
            max_height: 1080,
            encoder_preset: "balanced".into(),
        }
    }
}
impl Settings {
    pub fn video(&self) -> Video {
        Video {
            height: match self.max_height {
                480 => Height::Sd,
                720 => Height::Hd,
                _ => Height::FullHd,
            },
            speed: match self.encoder_preset.as_str() {
                "quality" => Speed::Quality,
                "fast" => Speed::Fast,
                _ => Speed::Balanced,
            },
        }
    }
    fn valid(&self) -> bool {
        matches!(self.max_height, 480 | 720 | 1080)
            && matches!(
                self.encoder_preset.as_str(),
                "quality" | "balanced" | "fast"
            )
    }
}
pub(super) async fn load(pool: &PgPool) -> Result<Settings, StatusCode> {
    // Leave the existing hardware-specific Adonis settings untouched.
    let row =
        sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key='rustPlayback'")
            .fetch_optional(pool)
            .await
            .map_err(db_error)?;
    Ok(row
        .and_then(|v| serde_json::from_value::<Settings>(v).ok())
        .filter(Settings::valid)
        .unwrap_or_default())
}
async fn read(_: Extension<User>, State(pool): State<PgPool>) -> Result<Json<Value>, StatusCode> {
    Ok(Json(
        json!({"transcoding":load(&pool).await?,"encoder":"libx264","availableHardwareAccel":[]}),
    ))
}
#[derive(Deserialize)]
struct Change {
    transcoding: Settings,
}
async fn save(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(change): Json<Change>,
) -> Result<Json<Value>, StatusCode> {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    if !change.transcoding.valid() {
        return Err(StatusCode::BAD_REQUEST);
    }
    sqlx::query(
        "INSERT INTO app_settings(key,value,created_at) VALUES('rustPlayback',$1,now())
        ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()",
    )
    .bind(json!(change.transcoding))
    .execute(&pool)
    .await
    .map_err(db_error)?;
    read(Extension(user), State(pool)).await
}
async fn test(Extension(user): Extension<User>) -> Result<Json<Value>, StatusCode> {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    static TEST: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _slot = TEST
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        tokio::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "color=size=64x64:duration=0.25",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=0.25",
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-c:a",
                "aac",
                "-f",
                "mpegts",
                "pipe:1",
            ])
            .kill_on_drop(true)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    )
    .await;
    Ok(Json(
        json!({"success":matches!(result,Ok(Ok(s)) if s.success())}),
    ))
}
