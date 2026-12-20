//! On-demand VOD. Sessions hold a file ID and timing metadata, never an open
//! file, transcoder process, or directory of unbounded segment files.
use super::*;
use hamster_transcode::{SEGMENT_SECONDS, Video};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use tokio::time::Instant;
const TTL: Duration = Duration::from_secs(30 * 60);
const STEP: f64 = SEGMENT_SECONDS as f64;

#[derive(Clone, Copy)]
struct Session {
    owner: Uuid,
    kind: Kind,
    file: Uuid,
    length: f64,
    video: Video,
    used: Instant,
}
impl Session {
    fn count(self) -> u32 {
        (self.length / STEP).ceil() as u32
    }
    fn manifest(self) -> String {
        let mut text = format!(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{SEGMENT_SECONDS}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n"
        );
        for i in 0..self.count() {
            let length = (self.length - i as f64 * STEP).min(STEP);
            text.push_str(&format!("#EXTINF:{length:.6},\n{i}.ts\n"));
        }
        text.push_str("#EXT-X-ENDLIST\n");
        text
    }
}
#[derive(Clone, Default)]
struct Sessions(Arc<Mutex<HashMap<Uuid, Session>>>, Arc<OnceLock<()>>);
impl Sessions {
    fn insert(&self, s: Session) -> Result<Uuid, StatusCode> {
        let mut map = self
            .0
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        map.retain(|_, s| s.used.elapsed() < TTL);
        if map.len() >= 256 || map.values().filter(|v| v.owner == s.owner).count() >= 8 {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let id = Uuid::new_v4();
        map.insert(id, s);
        self.1.get_or_init(|| {
            let weak = Arc::downgrade(&self.0);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    let Some(shared) = weak.upgrade() else { break };
                    let Ok(mut map) = shared.lock() else { break };
                    map.retain(|_, s| s.used.elapsed() < TTL);
                }
            });
        });
        Ok(id)
    }
    fn access(&self, id: Uuid, owner: Uuid, remove: bool) -> Result<Session, StatusCode> {
        let mut map = self
            .0
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let s = map
            .get_mut(&id)
            .filter(|s| s.owner == owner)
            .ok_or(StatusCode::NOT_FOUND)?;
        if s.used.elapsed() >= TTL {
            map.remove(&id);
            return Err(StatusCode::NOT_FOUND);
        }
        s.used = Instant::now();
        let value = *s;
        if remove {
            map.remove(&id);
        }
        Ok(value)
    }
}
pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/playback/hls", axum::routing::post(create))
        .route("/playback/hls/{session}", axum::routing::delete(cleanup))
        .route("/playback/hls/{session}/{part}", get(part))
        .layer(Extension(Sessions::default()))
}
#[derive(Deserialize)]
struct Start {
    kind: String,
    id: Uuid,
}
async fn create(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Extension(sessions): Extension<Sessions>,
    Json(data): Json<Start>,
) -> Result<Json<Value>, StatusCode> {
    let cfg = settings::load(&pool).await?;
    if !cfg.hls_enabled {
        return Err(StatusCode::FORBIDDEN);
    }
    let kind = Kind::video(&data.kind)?;
    let (media, _) = kind.lookup(&pool, data.id).await?;
    let length = hamster_transcode::duration(media.file).await?;
    if !(0.01..=86400.0).contains(&length) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let id = sessions.insert(Session {
        owner: user.id,
        kind,
        file: data.id,
        length,
        video: cfg.video(),
        used: Instant::now(),
    })?;
    Ok(Json(
        json!({"sessionId":id,"duration":length,"playbackUrl":format!("/api/v1/playback/hls/{id}/master.m3u8")}),
    ))
}
async fn cleanup(
    Extension(user): Extension<User>,
    Extension(sessions): Extension<Sessions>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    sessions.access(id, user.id, true)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn part(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Extension(sessions): Extension<Sessions>,
    Path((id, name)): Path<(Uuid, String)>,
    method: Method,
) -> Result<Response, StatusCode> {
    let session = sessions.access(id, user.id, false)?;
    if name == "master.m3u8" {
        return Ok((
            [
                (header::CONTENT_TYPE, "application/vnd.apple.mpegurl"),
                (header::CACHE_CONTROL, "private, no-store"),
            ],
            session.manifest(),
        )
            .into_response());
    }
    let index = name
        .strip_suffix(".ts")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|i| *i < session.count())
        .ok_or(StatusCode::NOT_FOUND)?;
    if method == Method::HEAD {
        return Ok(([(header::CONTENT_TYPE, "video/mp2t")], ()).into_response());
    }
    let (media, _) = session.kind.lookup(&pool, session.file).await?;
    hamster_transcode::configured(media.file, false, index as f64 * STEP, session.video, true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session() -> Session {
        Session {
            owner: Uuid::new_v4(),
            kind: Kind::Movie,
            file: Uuid::new_v4(),
            length: 13.75,
            video: Video::default(),
            used: Instant::now(),
        }
    }
    #[tokio::test]
    async fn owner_only_and_expiry() {
        let sessions = Sessions::default();
        let s = session();
        let id = sessions.insert(s).unwrap();
        assert!(sessions.access(id, Uuid::new_v4(), true).is_err());
        assert!(sessions.access(id, s.owner, false).is_ok());
        sessions.access(id, s.owner, true).unwrap();
        assert!(sessions.access(id, s.owner, false).is_err());
        let stale = sessions
            .insert(Session {
                used: Instant::now() - TTL,
                ..s
            })
            .unwrap();
        assert!(sessions.access(stale, s.owner, false).is_err());
        assert!(sessions.0.lock().unwrap().is_empty());
    }
    #[tokio::test(start_paused = true)]
    async fn idle_sessions_are_removed_without_more_requests() {
        let sessions = Sessions::default();
        sessions.insert(session()).unwrap();
        tokio::task::yield_now().await;
        tokio::time::advance(TTL + Duration::from_secs(60)).await;
        tokio::task::yield_now().await;
        assert!(sessions.0.lock().unwrap().is_empty());
    }
    #[test]
    fn exact_playlist_end() {
        let text = session().manifest();
        assert_eq!(text.matches("#EXTINF").count(), 3);
        assert!(text.ends_with("#EXTINF:1.750000,\n2.ts\n#EXT-X-ENDLIST\n"));
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database and FFmpeg 7+"]
async fn read_the_last_video_segment() {
    use tokio::process::Command;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source.mkv");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:duration=8",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=8",
                "-threads",
                "1",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac"
            ])
            .arg(&source)
            .status()
            .await
            .unwrap()
            .success()
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql("SET search_path TO pg_temp,pg_catalog;
        CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
        CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
        CREATE TEMP TABLE movie_files (LIKE public.movie_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE app_settings (LIKE public.app_settings INCLUDING DEFAULTS INCLUDING INDEXES);").execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO root_folders(name,path,created_at) VALUES('Local',$1,now())")
        .bind(temp.path().to_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO movies(title,sort_title,root_folder_id,created_at) SELECT 'Fixture','Fixture',id,now() FROM root_folders").execute(&pool).await.unwrap();
    let file: Uuid = sqlx::query_scalar(
        "INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at)
        SELECT id,'source.mkv',12345,now() FROM movies RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let user = User {
        id: Uuid::new_v4(),
        email: "example@localhost".into(),
        full_name: None,
        is_admin: false,
    };
    let sessions = Sessions::default();
    let Json(info) = create(
        State(pool.clone()),
        Extension(user.clone()),
        Extension(sessions.clone()),
        Json(Start {
            kind: "movie".into(),
            id: file,
        }),
    )
    .await
    .unwrap();
    let id = serde_json::from_value(info["sessionId"].clone()).unwrap();
    let request = |name: &str| {
        part(
            State(pool.clone()),
            Extension(user.clone()),
            Extension(sessions.clone()),
            Path((id, name.into())),
            Method::GET,
        )
    };
    assert_eq!(request("2.ts").await.unwrap_err(), StatusCode::NOT_FOUND);
    let response = request("1.ts").await.unwrap();
    assert_eq!(response.headers()["content-type"], "video/mp2t");
    let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(bytes[0], 0x47);
    assert_eq!(bytes.len() % 188, 0);
    let segment = temp.path().join("segment.ts");
    std::fs::write(&segment, bytes).unwrap();
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=start_time,duration",
            "-of",
            "json",
        ])
        .arg(&segment)
        .output()
        .await
        .unwrap();
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    for (field, expected) in [("start_time", 6.0), ("duration", 2.0)] {
        let measured = data["format"][field]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((measured - expected).abs() < 0.2, "{field}: {measured}");
    }
    let _ = cleanup(
        Extension(user.clone()),
        Extension(sessions.clone()),
        Path(id),
    )
    .await
    .unwrap();
    assert_eq!(
        request("master.m3u8").await.unwrap_err(),
        StatusCode::NOT_FOUND
    );
}
