//! Chapters embedded in audiobooks and videos, and the episode that comes next.
use super::*;
use std::{collections::HashMap, sync::Mutex, time::SystemTime};
use tokio::{fs::File, sync::Semaphore};

static WORKERS: Semaphore = Semaphore::const_new(2);
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Chapter {
    title: String,
    start: f64,
    end: f64,
}

/// Probing a long audiobook on a network share takes a moment, and a file rarely
/// changes. A new size or modification time reads it again.
type Version = (u64, Option<SystemTime>);
#[derive(Default)]
struct Cache(HashMap<Uuid, (Version, Vec<Chapter>)>);
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
const CACHED_FILES: usize = 500;

impl Cache {
    fn get(&self, id: Uuid, version: Version) -> Option<Vec<Chapter>> {
        let (known, chapters) = self.0.get(&id)?;
        (*known == version).then(|| chapters.clone())
    }
    fn put(&mut self, id: Uuid, version: Version, chapters: Vec<Chapter>) {
        if self.0.len() >= CACHED_FILES {
            self.0.clear();
        }
        self.0.insert(id, (version, chapters));
    }
}

fn cache<T>(run: impl FnOnce(&mut Cache) -> T) -> T {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    run(guard.get_or_insert_default())
}

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/playback/{kind}/{id}/chapters", get(index))
        .route("/playback/episode/{id}/next", get(next))
}

async fn read(file: File) -> Result<Vec<Chapter>, StatusCode> {
    let mut command = hamster_transcode::subtitle_input(true, file).await?;
    command.args([
        "-show_entries",
        "chapter=start_time,end_time:chapter_tags=title",
        "-of",
        "json",
        "fd:",
    ]);
    let bytes = subtitles::output(command, 1024 * 1024).await?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    Ok(parse(&data))
}

fn parse(probe: &Value) -> Vec<Chapter> {
    let seconds = |value: &Value| {
        let number = value.as_str()?.parse::<f64>().ok()?;
        (number.is_finite() && number >= 0.0).then_some(number)
    };
    let mut chapters: Vec<_> = probe["chapters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chapter| {
            let start = seconds(&chapter["start_time"])?;
            let end = seconds(&chapter["end_time"]).filter(|end| *end > start)?;
            let title = chapter["tags"]["title"].as_str().unwrap_or_default();
            Some(Chapter {
                title: title.trim().chars().take(200).collect(),
                start,
                end,
            })
        })
        .collect();
    chapters.sort_by(|a, b| a.start.total_cmp(&b.start));
    for (index, chapter) in chapters.iter_mut().enumerate() {
        if chapter.title.is_empty() {
            chapter.title = format!("Chapter {}", index + 1);
        }
    }
    chapters
}

async fn index(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
) -> Result<Json<Vec<Chapter>>, StatusCode> {
    let audio = kind == "audiobook";
    let kind = if audio {
        Kind::Book
    } else {
        Kind::video(&kind)?
    };
    let (media, _) = kind.lookup(&pool, id).await?;
    if audio && !media.mime.starts_with("audio/") {
        return Err(StatusCode::NOT_FOUND);
    }
    let version = (media.len, media.modified);
    if let Some(known) = cache(|c| c.get(id, version)) {
        return Ok(Json(known));
    }
    let _slot = WORKERS
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let chapters = read(media.file).await?;
    cache(|c| c.put(id, version, chapters.clone()));
    Ok(Json(chapters))
}

/// `null` after the last episode with a file.
async fn next(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Option<Value>>, StatusCode> {
    sqlx::query_scalar(include_str!("next.sql"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map(Json)
        .map_err(db_error)
}

#[cfg(test)]
mod tests;
