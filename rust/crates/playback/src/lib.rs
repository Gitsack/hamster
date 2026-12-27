//! Authenticated playback and downloads. All public IDs refer to file records
//! except album artwork and playlists. Only the database chooses paths.
mod cover;
pub mod file;
mod hls;
mod music;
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
        .merge(hls::router())
        .merge(settings::router())
        .merge(subtitles::router())
        .route("/playback/{kind}/{id}", get(stream))
        .route("/playback/{kind}/{id}/info", get(info))
        .route("/playback/info/{id}", get(music::track))
        .route("/playback/album/{id}/playlist", get(music::playlist))
        .route("/playback/artwork/{id}", get(music::artwork))
        .route("/playback/artwork/{section}/{id}", get(cover::serve))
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
        Ok((file::open(root, path).await?, metadata))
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
    let duration = match meta["duration"].as_f64().filter(|d| *d > 0.0) {
        Some(duration) => duration,
        None => hamster_transcode::duration(media.file)
            .await
            .unwrap_or_default(),
    };
    let codec = meta["audioCodec"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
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
        "duration":duration,"audioCodec":meta["audioCodec"],"playbackUrl":url}),
    ))
}

#[cfg(test)]
mod tests;
