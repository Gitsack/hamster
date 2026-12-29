//! "Something is wrong with this": anyone can report a problem with a title,
//! administrators answer it. Members only ever see their own reports.
use crate::{personal::problem, watched::or_empty};
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

const TEXT: usize = 500;
type Error = (StatusCode, Json<Value>);

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/reports", post(create))
        .route("/me/reports", get(mine))
}

/// Mounted behind the administrator check in main.rs.
pub fn admin_router() -> Router<PgPool> {
    Router::new()
        .route("/reports", get(inbox))
        .route("/reports/count", get(count))
        .route("/reports/resolve", post(resolve))
        .route("/reports/reopen", post(reopen))
}

pub async fn has_table(conn: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT to_regclass('public.problem_reports') IS NOT NULL")
        .fetch_one(conn)
        .await
}

fn refuse(status: StatusCode, message: &str) -> Error {
    (status, Json(json!({"error": message})))
}
fn db(error: sqlx::Error) -> Error {
    refuse(problem(error), "Reports are unavailable. Try again.")
}

/// The words used in notifications. The client has its own, suited to the media type.
fn reason(section: &str, reason: &str) -> Option<&'static str> {
    let video = matches!(section, "movies" | "tvshows");
    let file = video || matches!(section, "albums" | "books");
    Some(match reason {
        "wont_play" if section == "books" => "Will not open or play",
        "wont_play" if file => "Will not play",
        "audio" if video => "Wrong or missing audio",
        "subtitles" if video => "Bad or missing subtitles",
        "quality" if file => "Poor quality",
        "wrong_item" if file => "Wrong content",
        "missing" if section != "movies" => "Something is missing",
        "details" => "Wrong title or cover",
        "other" => "Something else",
        _ => return None,
    })
}

/// A file as the player knows it, for reporting what is playing right now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Playing {
    kind: String,
    id: Uuid,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct New {
    section: Option<String>,
    id: Option<Uuid>,
    /// An episode of the show or a track of the album.
    part_id: Option<Uuid>,
    playing: Option<Playing>,
    reason: String,
    note: Option<String>,
}

type Place = (String, Uuid, Option<Uuid>);

async fn from_file(conn: &mut PgConnection, file: &Playing) -> Result<Option<Place>, sqlx::Error> {
    let sql = match file.kind.as_str() {
        "movie" => "SELECT 'movies',movie_id,NULL::uuid FROM movie_files WHERE id=$1",
        // A double episode is one file. Its first episode stands for both.
        "episode" => {
            "SELECT 'tvshows',e.tv_show_id,e.id FROM episode_files f JOIN episodes e ON e.tv_show_id=f.tv_show_id
             AND (e.id=f.episode_id OR e.episode_file_id=f.id) WHERE f.id=$1
             ORDER BY e.season_number,e.episode_number LIMIT 1"
        }
        "stream" => {
            "SELECT 'albums',f.album_id,t.id FROM track_files f LEFT JOIN tracks t ON t.album_id=f.album_id
             AND (t.id=f.track_id OR t.track_file_id=f.id) WHERE f.id=$1
             ORDER BY t.disc_number,t.track_number LIMIT 1"
        }
        "audiobook" | "book" => "SELECT 'books',book_id,NULL::uuid FROM book_files WHERE id=$1",
        _ => return Ok(None),
    };
    sqlx::query_as(sql).bind(file.id).fetch_optional(conn).await
}

/// The title and, for a part, its own name. None when either is not in the library.
async fn names(
    conn: &mut PgConnection,
    (section, id, part): &Place,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    let title = match section.as_str() {
        "movies" => "SELECT title::text FROM movies WHERE id=$1",
        "tvshows" => "SELECT title::text FROM tv_shows WHERE id=$1",
        "albums" => "SELECT title::text FROM albums WHERE id=$1",
        "artists" => "SELECT name::text FROM artists WHERE id=$1",
        "books" => "SELECT title::text FROM books WHERE id=$1",
        "authors" => "SELECT name::text FROM authors WHERE id=$1",
        _ => return Ok(None),
    };
    let title = sqlx::query_scalar::<_, String>(title)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
    let (Some(title), Some(part)) = (&title, part) else {
        return Ok(title.map(|title| (title, None)));
    };
    let sql = match section.as_str() {
        "tvshows" => {
            "SELECT concat_ws(' · ', 'S'||lpad(season_number::text,greatest(2,length(season_number::text)),'0')
                ||'E'||lpad(episode_number::text,greatest(2,length(episode_number::text)),'0'), nullif(title,''))
             FROM episodes WHERE id=$1 AND tv_show_id=$2"
        }
        "albums" => "SELECT title::text FROM tracks WHERE id=$1 AND album_id=$2",
        _ => return Ok(None),
    };
    let name = sqlx::query_scalar::<_, String>(sql)
        .bind(part)
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(name.map(|name| (title.clone(), Some(name))))
}

fn text(value: Option<String>, what: &str) -> Result<Option<String>, Error> {
    let value = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    if value.as_ref().is_some_and(|v| v.chars().count() > TEXT) {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            &format!("Keep the {what} under {TEXT} characters."),
        ));
    }
    Ok(value)
}

async fn create(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(new): Json<New>,
) -> Result<Json<Value>, Error> {
    let note = text(new.note, "note")?;
    let gone = || {
        refuse(
            StatusCode::NOT_FOUND,
            "This title is no longer in the library.",
        )
    };
    let mut conn = pool.acquire().await.map_err(db)?;
    let place = match (new.playing, new.section, new.id) {
        (Some(file), None, None) => from_file(&mut conn, &file).await.map_err(db)?,
        (None, Some(section), Some(id)) => Some((section, id, new.part_id)),
        _ => None,
    }
    .ok_or_else(gone)?;
    let label = reason(&place.0, &new.reason)
        .ok_or_else(|| refuse(StatusCode::UNPROCESSABLE_ENTITY, "Choose what is wrong."))?;
    let (title, part) = names(&mut conn, &place)
        .await
        .map_err(db)?
        .ok_or_else(gone)?;
    let (section, item, part_id) = place;
    let (id, added) = sqlx::query_as::<_, (Uuid, bool)>(
        "INSERT INTO problem_reports(user_id,section,item_id,part_id,title,part_title,reason,note)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8)
         ON CONFLICT (user_id,item_id,(coalesce(part_id,item_id)),reason) WHERE resolved_at IS NULL
         DO UPDATE SET note=coalesce(excluded.note,problem_reports.note)
         RETURNING id,xmax=0",
    )
    .bind(user.id)
    .bind(&section)
    .bind(item)
    .bind(part_id)
    .bind(&title)
    .bind(&part)
    .bind(&new.reason)
    .bind(note)
    .fetch_one(&mut *conn)
    .await
    .map_err(db)?;
    drop(conn);
    // Repeating yourself does not alert anyone twice.
    if added {
        let media = match section.as_str() {
            "movies" => "movies",
            "tvshows" => "tv",
            "albums" | "artists" => "music",
            _ => "books",
        };
        let name = part.map_or(title.clone(), |part| format!("{title} · {part}"));
        // Names and notes stay in Hamster.
        let data = json!({"id":item,"title":name,"mediaType":media,"detail":label});
        tokio::spawn(async move {
            hamster_integrations::emit(&pool, "problem.reported", data).await;
        });
    }
    Ok(Json(json!({"id":id,"merged":!added})))
}

async fn list(
    pool: &PgPool,
    user: Option<Uuid>,
    resolved: Option<bool>,
) -> Result<Json<Value>, StatusCode> {
    or_empty(
        sqlx::query_scalar(include_str!("reports-list.sql"))
            .bind(user)
            .bind(resolved)
            .fetch_one(pool)
            .await,
        json!({"items": [], "total": 0}),
    )
}

async fn mine(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
) -> Result<Json<Value>, StatusCode> {
    list(&pool, Some(user.id), None).await
}

#[derive(Deserialize)]
struct Filter {
    #[serde(default)]
    resolved: bool,
}
async fn inbox(
    State(pool): State<PgPool>,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, StatusCode> {
    list(&pool, None, Some(filter.resolved)).await
}

/// Several people reporting the same episode are one problem to fix.
async fn count(State(pool): State<PgPool>) -> Result<Json<Value>, StatusCode> {
    or_empty(
        sqlx::query_scalar(
            "SELECT jsonb_build_object('open',count(DISTINCT (item_id,coalesce(part_id,item_id))))
             FROM problem_reports WHERE resolved_at IS NULL",
        )
        .fetch_one(&pool)
        .await,
        json!({"open": 0}),
    )
}

/// The exact reports on screen, so one that arrived meanwhile stays open.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    ids: Vec<Uuid>,
    reply: Option<String>,
}
fn changed(rows: u64) -> Result<Json<Value>, Error> {
    if rows == 0 {
        return Err(refuse(
            StatusCode::CONFLICT,
            "This report changed. Refresh and try again.",
        ));
    }
    Ok(Json(json!({"count": rows})))
}

async fn resolve(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(answer): Json<Answer>,
) -> Result<Json<Value>, Error> {
    let reply = text(answer.reply, "reply")?;
    let done = sqlx::query(
        "UPDATE problem_reports SET resolved_at=now(),resolved_by=$2,reply=$3
         WHERE id=ANY($1) AND resolved_at IS NULL",
    )
    .bind(&answer.ids)
    .bind(user.id)
    .bind(reply)
    .execute(&pool)
    .await
    .map_err(db)?;
    changed(done.rows_affected())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reopen {
    ids: Vec<Uuid>,
}
/// Skips a report its author has made again since. The reply is kept.
async fn reopen(
    State(pool): State<PgPool>,
    Json(input): Json<Reopen>,
) -> Result<Json<Value>, Error> {
    let done = sqlx::query(
        "UPDATE problem_reports r SET resolved_at=NULL,resolved_by=NULL
         WHERE id=ANY($1) AND resolved_at IS NOT NULL AND NOT EXISTS (
            SELECT FROM problem_reports o WHERE o.resolved_at IS NULL AND o.user_id=r.user_id
            AND o.item_id=r.item_id AND o.part_id IS NOT DISTINCT FROM r.part_id AND o.reason=r.reason)",
    )
    .bind(&input.ids)
    .execute(&pool)
    .await;
    match done {
        Ok(done) => changed(done.rows_affected()),
        // Two resolved copies of one report cannot both be open.
        Err(e)
            if e.as_database_error()
                .is_some_and(|e| e.is_unique_violation()) =>
        {
            changed(0)
        }
        Err(e) => Err(db(e)),
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod tests;
