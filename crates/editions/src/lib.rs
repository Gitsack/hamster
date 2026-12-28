//! Comics, manga, magazines, audiobooks and music videos.
//!
//! A series is an author row with its own kind and an issue is a book row.
//! Audiobooks are books beside their ebook. Music videos are movies. Requests,
//! downloads, imports and playback therefore work as for any other title.
mod covers;
mod providers;
mod refresh;
mod store;

pub use refresh::run;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use hamster_titles::{Issue, Series};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;

fn problem(code: StatusCode, message: &str) -> Error {
    (code, Json(json!({"error":message})))
}
fn bad(message: &str) -> Error {
    problem(StatusCode::UNPROCESSABLE_ENTITY, message)
}
fn duplicate() -> Error {
    problem(StatusCode::CONFLICT, "Already in your library.")
}
fn missing() -> Error {
    problem(StatusCode::NOT_FOUND, "Series not found.")
}
type Requester = Option<Extension<hamster_auth::User>>;

/// API clients and older pages may omit the profile. Never store null when one fits.
async fn profile(
    conn: &mut sqlx::PgConnection,
    media: &str,
    chosen: Option<Uuid>,
    user: Requester,
) -> Result<Option<Uuid>, Error> {
    match chosen {
        Some(id) => Ok(Some(id)),
        None => hamster_formats::default_profile(conn, media, user.map(|u| u.id))
            .await
            .map_err(db),
    }
}

fn db(e: sqlx::Error) -> Error {
    if e.as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        return duplicate();
    }
    tracing::error!(%e, "editions database error");
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not save this title.",
    )
}

/// Covers are readable by every signed-in user.
pub fn router() -> Router<PgPool> {
    Router::new().route(
        "/playback/artwork/mangadex/{manga}/{file}",
        get(covers::mangadex),
    )
}

pub fn admin_router() -> Router<PgPool> {
    Router::new()
        .route("/editions/search", get(search))
        .route("/editions/series", post(add_series))
        .route("/editions/series/{id}", delete(remove_series))
        .route("/editions/series/{id}/issues", post(add_issues))
        .route("/editions/series/{id}/refresh", post(refresh_series))
        .route("/editions/audiobooks", post(add_audiobook))
        .route("/editions/music-videos", post(add_video))
}

fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 255 && !s.chars().any(char::is_control)
}
fn trimmed(value: Option<String>) -> Option<String> {
    value.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}
/// Only covers of the providers used here end up in the library.
fn image(value: Option<String>) -> Result<Option<String>, Error> {
    const HOSTS: [&str; 5] = [
        "https://comicvine.gamespot.com/a/uploads/",
        "https://m.media-amazon.com/images/",
        "https://images-na.ssl-images-amazon.com/images/",
        "https://coverartarchive.org/release/",
        covers::PREFIX,
    ];
    match trimmed(value) {
        Some(url)
            if !valid(&url)
                || url.contains("..")
                || !HOSTS.iter().any(|host| url.starts_with(host)) =>
        {
            Err(bad("Invalid cover URL."))
        }
        url => Ok(url),
    }
}

#[derive(Deserialize)]
struct Search {
    kind: String,
    q: String,
    #[serde(default)]
    region: String,
}
async fn search(State(pool): State<PgPool>, Query(s): Query<Search>) -> Reply {
    let q = s.q.trim();
    if q.is_empty() || q.len() > 256 {
        return Err(bad("Enter a short search term."));
    }
    let rows = match s.kind.as_str() {
        "comic" => providers::comicvine::search(&pool, q).await?,
        "manga" => providers::mangadex::search(q).await?,
        "audiobook" => providers::audible::search(q, &s.region).await?,
        "musicvideo" => providers::musicbrainz::search(q).await?,
        _ => return Err(bad("No online search for this library.")),
    };
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewSeries {
    kind: String,
    title: String,
    provider_id: Option<String>,
    image: Option<String>,
    overview: Option<String>,
    root_folder_id: Uuid,
    quality_profile_id: Option<Uuid>,
    /// Entries such as "1-12, 15" or "2026-12".
    #[serde(default)]
    issues: String,
    /// Request every listed issue for download.
    #[serde(default)]
    requested: bool,
}

fn issue_list(kind: Series, raw: &str) -> Result<Vec<Issue>, Error> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    Issue::parse_list(kind, raw).ok_or_else(|| {
        bad(match kind {
            Series::Magazine => {
                "Enter issues such as 2026-12, 2026-12-24, 52/2026 or 1-12, at most 500."
            }
            Series::Manga => "Enter volumes such as 1-12 or chapters such as c1100, at most 500.",
            Series::Comic => "Enter issues such as 1-12 or volumes such as v1, at most 500.",
        })
    })
}

async fn add_series(
    State(pool): State<PgPool>,
    user: Requester,
    Json(input): Json<NewSeries>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let kind = Series::parse(&input.kind).ok_or_else(|| bad("Unknown series type."))?;
    let title = input.title.trim();
    if !valid(title) {
        return Err(bad("Enter a title with at most 255 characters."));
    }
    let provider = trimmed(input.provider_id);
    if let Some(id) = &provider {
        providers::check(kind, id)?;
    }
    let image = image(input.image)?;
    let extra = issue_list(kind, &input.issues)?;
    // Load everything before opening the transaction.
    let mut list = match &provider {
        Some(id) => providers::issues(&pool, id).await?,
        None => Vec::new(),
    };
    for issue in extra {
        if !list.iter().any(|entry| entry.issue == issue) {
            list.push(issue.into());
        }
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let chosen = profile(&mut tx, "books", input.quality_profile_id, user).await?;
    let id = store::series(
        &mut tx,
        &store::NewSeries {
            kind,
            title,
            provider: provider.as_deref(),
            image: image.as_deref(),
            overview: input.overview.as_deref(),
            root: input.root_folder_id,
            profile: chosen,
        },
    )
    .await?;
    let count = store::issues(&mut tx, id, kind, title, &list, input.requested, false).await?;
    tx.commit().await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(json!({"id":id,"issues":count}))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoreIssues {
    issues: String,
    #[serde(default)]
    requested: bool,
}
async fn add_issues(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(input): Json<MoreIssues>,
) -> Reply {
    let mut tx = pool.begin().await.map_err(db)?;
    let series = store::find(&mut tx, id).await?;
    let list = issue_list(series.kind, &input.issues)?
        .into_iter()
        .map(Into::into)
        .collect::<Vec<_>>();
    if list.is_empty() {
        return Err(bad("Enter at least one issue."));
    }
    let count = store::issues(
        &mut tx,
        id,
        series.kind,
        &series.title,
        &list,
        input.requested,
        input.requested,
    )
    .await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":id,"added":count})))
}

async fn refresh_series(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let added = refresh::series(&pool, id).await?;
    Ok(Json(json!({"id":id,"added":added})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Removal {
    confirm: bool,
}
async fn remove_series(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(input): Json<Removal>,
) -> Reply {
    if !input.confirm {
        return Err(bad("Confirm removal first."));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    store::remove(&mut tx, id).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":id,"removed":true})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Audiobook {
    /// An existing ebook supplies the title and author.
    book_id: Option<Uuid>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author: String,
    narrator: Option<String>,
    duration_minutes: Option<i32>,
    year: Option<i32>,
    image: Option<String>,
    overview: Option<String>,
    root_folder_id: Option<Uuid>,
    quality_profile_id: Option<Uuid>,
}
async fn add_audiobook(
    State(pool): State<PgPool>,
    user: Requester,
    Json(mut input): Json<Audiobook>,
) -> Result<(StatusCode, Json<Value>), Error> {
    input.title = input.title.trim().to_owned();
    input.author = input.author.trim().to_owned();
    input.narrator = trimmed(input.narrator.take());
    input.image = image(input.image.take())?;
    if input.book_id.is_none() && (!valid(&input.title) || !valid(&input.author)) {
        return Err(bad("Enter a title and an author."));
    }
    if input.narrator.as_deref().is_some_and(|s| !valid(s))
        || input
            .duration_minutes
            .is_some_and(|n| !(1..=100_000).contains(&n))
        || input.year.is_some_and(|y| !(1000..=9999).contains(&y))
    {
        return Err(bad("Check the narrator, length and year."));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    input.quality_profile_id = profile(&mut tx, "books", input.quality_profile_id, user).await?;
    let id = store::audiobook(&mut tx, &input).await?;
    tx.commit().await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(json!({"id":id}))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MusicVideo {
    title: String,
    artist: String,
    year: Option<i32>,
    runtime: Option<i32>,
    image: Option<String>,
    provider_id: Option<Uuid>,
    root_folder_id: Uuid,
    quality_profile_id: Option<Uuid>,
}
async fn add_video(
    State(pool): State<PgPool>,
    user: Requester,
    Json(mut input): Json<MusicVideo>,
) -> Result<(StatusCode, Json<Value>), Error> {
    input.title = input.title.trim().to_owned();
    input.artist = input.artist.trim().to_owned();
    input.image = image(input.image.take())?;
    if !valid(&input.artist)
        || !valid(&input.title)
        || !valid(&format!("{} - {}", input.artist, input.title))
        || input.year.is_some_and(|y| !(1870..=9999).contains(&y))
        || input.runtime.is_some_and(|n| !(0..=1440).contains(&n))
    {
        return Err(bad("Enter an artist, a title and an optional year."));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    input.quality_profile_id = profile(&mut tx, "movies", input.quality_profile_id, user).await?;
    let id = store::video(&mut tx, &input).await?;
    tx.commit().await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(json!({"id":id}))))
}

#[cfg(test)]
mod tests;
