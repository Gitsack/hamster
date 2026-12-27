//! MangaDex answers hotlinked covers with a placeholder and asks applications
//! to relay them. The path never contains a host, so nothing else is reachable.
use super::*;
use axum::{
    http::{HeaderName, header},
    response::IntoResponse,
};

pub(super) const PREFIX: &str = "/api/v1/playback/artwork/mangadex/";

pub(super) fn name(file: &str) -> bool {
    file.rsplit_once('.').is_some_and(|(id, extension)| {
        Uuid::parse_str(id).is_ok() && matches!(extension, "jpg" | "jpeg" | "png" | "gif" | "webp")
    })
}

pub(super) async fn mangadex(
    Path((manga, file)): Path<(Uuid, String)>,
) -> Result<impl IntoResponse, StatusCode> {
    if !name(&file) {
        return Err(StatusCode::NOT_FOUND);
    }
    let bytes = providers::mangadex::cover(manga, &file)
        .await
        .ok_or(StatusCode::BAD_GATEWAY)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=2592000"),
            (HeaderName::from_static("x-content-type-options"), "nosniff"),
        ],
        bytes,
    ))
}
