//! Authenticated playback and downloads. All public IDs refer to file records
//! except album artwork and playlists. Only the database chooses paths.
mod chapters;
mod cover;
mod epub;
pub mod file;
mod hls;
mod music;
pub mod pages;
pub use music::COVERS;
mod settings;
mod subtitles;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .merge(chapters::router())
        .merge(hls::router())
        .merge(settings::router())
        .merge(subtitles::router())
        .route("/playback/{kind}/{id}", get(stream))
        .route("/playback/{kind}/{id}/info", get(info))
        .route("/playback/info/{id}", get(music::track))
        .route("/playback/album/{id}/playlist", get(music::playlist))
        .route("/playback/artwork/{id}", get(music::artwork))
        .route("/playback/artwork/{section}/{id}", get(cover::serve))
        .route("/playback/book/{id}/pages", get(pages::count))
        .route("/playback/book/{id}/pages/{number}", get(pages::page))
        .route("/playback/book/{id}/epub", get(epub::structure))
        .route("/playback/book/{id}/epub/text/{*path}", get(epub::text))
        .route("/playback/book/{id}/epub/image/{*path}", get(epub::image))
        .route("/files/{kind}/{id}/download", get(download))
}

fn db_error(err: sqlx::Error) -> StatusCode {
    tracing::error!(%err, "media lookup failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Clone, Copy)]
enum Kind {
    Movie,
    Episode,
    Track,
    Book,
}

impl Kind {
    fn video(kind: &str) -> Result<Self, StatusCode> {
        match kind {
            "movie" => Ok(Self::Movie),
            "episode" => Ok(Self::Episode),
            _ => Err(StatusCode::NOT_FOUND),
        }
    }

    async fn lookup(self, db: &PgPool, id: Uuid) -> Result<(file::Media, Value), StatusCode> {
        let (root, path, metadata) = self.locate(db, id).await?;
        Ok((file::open(root, path).await?, metadata))
    }

    /// Library folder, path below it and stored media details of a file.
    async fn locate(self, db: &PgPool, id: Uuid) -> Result<(String, String, Value), StatusCode> {
        let sql = match self {
            Self::Movie => {
                "SELECT r.path, f.relative_path, f.media_info
                FROM movie_files f JOIN movies m ON m.id = f.movie_id
                JOIN root_folders r ON r.id = m.root_folder_id WHERE f.id = $1"
            }
            Self::Episode => {
                "SELECT r.path, f.relative_path, f.media_info
                FROM episode_files f JOIN tv_shows t ON t.id = f.tv_show_id
                JOIN root_folders r ON r.id = t.root_folder_id WHERE f.id = $1"
            }
            Self::Track => {
                "SELECT r.path, f.relative_path, f.media_info
                FROM track_files f JOIN albums a ON a.id = f.album_id
                JOIN artists ar ON ar.id = a.artist_id
                JOIN root_folders r ON r.id = ar.root_folder_id WHERE f.id = $1"
            }
            Self::Book => {
                "SELECT r.path, f.relative_path, NULL::json
                FROM book_files f JOIN books b ON b.id = f.book_id
                JOIN authors a ON a.id = b.author_id
                JOIN root_folders r ON r.id = a.root_folder_id WHERE f.id = $1"
            }
        };
        let (root, path, metadata) = sqlx::query_as::<_, (String, String, Option<Value>)>(sql)
            .bind(id)
            .fetch_optional(db)
            .await
            .map_err(db_error)?
            .ok_or(StatusCode::NOT_FOUND)?;
        let mut metadata = metadata.unwrap_or_default();
        hamster_catalog::decode_legacy(&mut metadata);
        Ok((root, path, metadata))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Options {
    transcode: u8,
    start: f64,
}

async fn stream(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
    Query(query): Query<Options>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let audio = matches!(kind.as_str(), "stream" | "audiobook");
    let kind = if kind == "audiobook" {
        Kind::Book
    } else if audio {
        Kind::Track
    } else {
        Kind::video(&kind)?
    };
    if query.transcode > 1 || !query.start.is_finite() || query.start < 0.0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (media, _) = kind.lookup(&pool, id).await?;
    if audio && !media.mime.starts_with("audio/") {
        return Err(StatusCode::NOT_FOUND);
    }
    if query.transcode == 1 {
        if method == Method::HEAD {
            let mime = if audio { "audio/mpeg" } else { "video/mp4" };
            return Ok((
                [
                    (header::CONTENT_TYPE, mime),
                    (header::ACCEPT_RANGES, "none"),
                ],
                (),
            )
                .into_response());
        }
        if audio {
            return hamster_transcode::stream(media.file, true, query.start).await;
        }
        return hamster_transcode::configured(
            media.file,
            false,
            query.start,
            settings::load(&pool).await?.video(),
            false,
        )
        .await;
    }
    media.serve(headers, method == Method::HEAD, false).await
}

async fn download(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let kind = match kind.as_str() {
        "movies" => Kind::Movie,
        "episodes" => Kind::Episode,
        "tracks" => Kind::Track,
        "books" => Kind::Book,
        _ => return Err(StatusCode::NOT_FOUND),
    };
    let (media, _) = kind.lookup(&pool, id).await?;
    media.serve(headers, method == Method::HEAD, true).await
}

async fn info(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path((kind, id)): Path<(String, Uuid)>,
) -> Result<Json<Value>, StatusCode> {
    let (media, meta) = Kind::video(&kind)?.lookup(&pool, id).await?;
    let mut duration = meta["duration"].as_f64().filter(|d| *d > 0.0);
    let text = |key: &str| {
        meta[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let mut video = text("codec").or_else(|| text("videoCodec"));
    let mut audio = text("audioCodec");
    if duration.is_none() || video.is_none() {
        // Older and unscanned files have no stored codecs. Ask the file itself.
        if let Ok(probe) = hamster_transcode::streams(media.file).await
            && let Ok(probe) = serde_json::from_slice::<Value>(&probe)
        {
            let duration_text = probe["format"]["duration"].as_str().unwrap_or_default();
            duration = duration.or(duration_text.parse().ok().filter(|d: &f64| *d > 0.0));
            let first = |kind: &str| {
                probe["streams"].as_array()?.iter().find_map(|s| {
                    (s["codec_type"] == kind)
                        .then(|| s["codec_name"].as_str().map(str::to_owned))?
                })
            };
            if video.is_none() {
                video = first("video");
                audio = first("audio");
            }
        }
    }
    let codecs = video.as_deref().map(|video| {
        std::iter::once(browser_codec(video))
            .chain(audio.as_deref().map(browser_codec))
            .collect::<Vec<_>>()
    });
    let codec = audio.unwrap_or_default().to_ascii_lowercase();
    let reason = match codec.as_str() {
        "ac3" | "eac3" | "dts" | "dts-hd" | "truehd" | "mlp" | "dca" => {
            Some(format!("Audio codec '{codec}' may require transcoding"))
        }
        _ if !matches!(media.mime, "video/mp4" | "video/webm" | "video/ogg") => {
            Some("Container may require transcoding".to_owned())
        }
        _ => None,
    };
    let mut url = format!("/api/v1/playback/{kind}/{id}");
    if reason.is_some() {
        url.push_str("?transcode=1");
    }
    Ok(Json(
        json!({"needsTranscode":reason.is_some(),"transcodeReason":reason,
        "duration":duration.unwrap_or_default(),"audioCodec":meta["audioCodec"],"playbackUrl":url,
        "container":media.mime,"codecs":codecs}),
    ))
}

/// RFC 6381 names for `canPlayType`. A browser answers "" for names it does not
/// know, so codecs without a browser name pass through and select transcoding.
fn browser_codec(ffprobe: &str) -> String {
    let name = ffprobe.to_ascii_lowercase();
    match name.as_str() {
        "h264" | "avc" | "avc1" => "avc1.640028",
        "hevc" | "h265" => "hvc1.1.6.L120.90",
        "av1" => "av01.0.08M.08",
        "vp9" => "vp09.00.40.08",
        "vp8" => "vp8",
        "theora" => "theora",
        "mpeg4" => "mp4v.20.9",
        "aac" => "mp4a.40.2",
        "mp3" => "mp4a.6B",
        "opus" => "opus",
        "vorbis" => "vorbis",
        "flac" => "flac",
        "alac" => "alac",
        "ac3" => "ac-3",
        "eac3" => "ec-3",
        "dts" | "dca" => "dtsc",
        "truehd" | "mlp" => "mlpa",
        _ => {
            return name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
        }
    }
    .to_owned()
}

#[cfg(test)]
mod tests;
