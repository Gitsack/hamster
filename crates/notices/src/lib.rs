//! Answers to a person's own requests: "ready to watch", "season complete", "declined".
//! They are worked out from the library whenever they are read. Only what was already
//! announced is stored. Problems that need an administrator are not answers and never
//! appear here.
mod answer;
mod delivery;
mod devices;
mod push;
use answer::{Answer, Facts, Kind, Marks};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{Connection, PgConnection, PgPool};
use std::collections::BTreeMap;
use uuid::Uuid;

pub use delivery::run;
pub use devices::admin_router;

type Error = (StatusCode, Json<Value>);
fn refuse(status: StatusCode, message: &str) -> Error {
    (status, Json(json!({"error": message})))
}
fn db(error: sqlx::Error) -> Error {
    tracing::error!(%error, "request notices unavailable");
    refuse(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Notices are unavailable. Try again.",
    )
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/me/notices", get(mine))
        .route("/me/notices/read", post(read))
        .merge(devices::router())
}

/// What this crate needs in the schema, with the SQL that adds it. Either column
/// can be missing, and their SQL skips the one that is there.
const SCHEMA: [(&str, &str); 4] = [
    ("request_answers", include_str!("request-answers.sql")),
    ("push_devices", include_str!("push-devices.sql")),
    ("seasons.final_episode", include_str!("season-columns.sql")),
    (
        "seasons.guide_checked_at",
        include_str!("season-columns.sql"),
    ),
];

/// The tables and columns that a writable server still needs, for startup and `--check`.
/// Each is looked up by itself: one being there says nothing about the others.
pub async fn missing(conn: &mut PgConnection) -> Result<Vec<&'static str>, sqlx::Error> {
    let found: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::text FROM pg_class c WHERE c.oid IN
             (to_regclass('public.request_answers'),to_regclass('public.push_devices'))
         UNION ALL SELECT 'seasons.'||a.attname FROM pg_attribute a
             WHERE a.attrelid=to_regclass('public.seasons') AND a.attnum>0 AND NOT a.attisdropped",
    )
    .fetch_all(conn)
    .await?;
    Ok(SCHEMA
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !found.iter().any(|f| f == name))
        .collect())
}

/// Adds only what is missing and keeps the rows of what is there. Then records requests
/// that have no answer row, which needs the whole schema.
pub async fn migrate(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    let missing = missing(&mut *conn).await?;
    for (_, sql) in SCHEMA.iter().filter(|(name, _)| missing.contains(name)) {
        sqlx::raw_sql(sql).execute(&mut *conn).await?;
    }
    adopt(conn).await
}

const FACTS: &str = concat!(
    include_str!("../../watchlist/src/catalog.sql"),
    include_str!("facts.sql")
);

/// Of one person, one request, or everyone with a push device.
#[derive(Default)]
struct Scope {
    user: Option<Uuid>,
    request: Option<Uuid>,
    devices: bool,
}

async fn facts(conn: &mut PgConnection, scope: Scope) -> Result<Vec<Facts>, sqlx::Error> {
    // PostgreSQL overestimates this query in a large library and spends far longer compiling
    // it than running it. The setting ends with the rollback: of the transaction, or of the
    // savepoint when the caller has one open. A commit would pass it on to the caller's.
    let mut tx = conn.begin().await?;
    sqlx::query("SET LOCAL jit=off").execute(&mut *tx).await?;
    let rows = sqlx::query_scalar::<_, Value>(FACTS)
        .bind(scope.user)
        .bind(scope.request)
        .bind(scope.devices)
        .fetch_all(&mut *tx)
        .await;
    let ended = tx.rollback().await;
    let rows = rows?;
    ended?;
    rows.into_iter()
        .map(|row| serde_json::from_value(row).map_err(|e| sqlx::Error::Decode(Box::new(e))))
        .collect()
}

/// Call in the transaction that records a request. What is on disk now is no news later.
pub async fn asked(
    conn: &mut PgConnection,
    user: Uuid,
    kind: &str,
    external: &str,
) -> Result<(), sqlx::Error> {
    let request: Uuid = sqlx::query_scalar(
        "SELECT id FROM recommendation_feedback WHERE user_id=$1 AND media_type=$2 AND external_id=$3",
    )
    .bind(user)
    .bind(kind)
    .bind(external)
    .fetch_one(&mut *conn)
    .await?;
    let scope = Scope {
        request: Some(request),
        ..Scope::default()
    };
    let Some(fact) = facts(&mut *conn, scope).await?.pop() else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO request_answers(request_id,asked_at,had) SELECT id,created_at,$2 FROM recommendation_feedback WHERE id=$1
         ON CONFLICT(request_id) DO UPDATE SET asked_at=excluded.asked_at,had=excluded.had,
             reason=NULL,read='{}',sent='{}'",
    )
    .bind(request)
    .bind(json!(fact.had()))
    .execute(conn)
    .await?;
    Ok(())
}

/// Requests that no version with notices recorded, such as those from before the upgrade.
/// What is on disk or declined by then is old news. Runs with every migration.
async fn adopt(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    adopt_some(conn, None).await
}

/// The same for one title, before an answer to its requests is stored.
pub async fn adopt_title(
    conn: &mut PgConnection,
    kind: &str,
    external: &str,
) -> Result<(), sqlx::Error> {
    adopt_some(conn, Some((kind, external))).await
}

async fn adopt_some(
    conn: &mut PgConnection,
    title: Option<(&str, &str)>,
) -> Result<(), sqlx::Error> {
    let missing: Vec<Uuid> = sqlx::query_scalar(
        "SELECT f.id FROM recommendation_feedback f WHERE f.action='requested'
             AND ($1::text IS NULL OR (f.media_type=$1 AND f.external_id=$2))
             AND NOT EXISTS(SELECT FROM request_answers a WHERE a.request_id=f.id AND a.asked_at=f.created_at)",
    )
    .bind(title.map(|t| t.0))
    .bind(title.map(|t| t.1))
    .fetch_all(&mut *conn)
    .await?;
    let found = match missing.as_slice() {
        [] => return Ok(()),
        [one] => {
            let scope = Scope {
                request: Some(*one),
                ..Scope::default()
            };
            facts(&mut *conn, scope).await?
        }
        _ => facts(&mut *conn, Scope::default()).await?,
    };
    for fact in found.iter().filter(|f| missing.contains(&f.request)) {
        let read = fact.declined.then_some(("declined", 0));
        sqlx::query(
            "INSERT INTO request_answers(request_id,asked_at,had,read)
             SELECT id,created_at,$2,$3 FROM recommendation_feedback WHERE id=$1
             ON CONFLICT(request_id) DO UPDATE SET asked_at=excluded.asked_at,had=excluded.had,
                 read=excluded.read,reason=NULL,sent='{}'",
        )
        .bind(fact.request)
        .bind(json!(fact.had()))
        .bind(json!(BTreeMap::from_iter(read)))
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Rows of one title belong together: it can be requested by library and provider ID.
fn grouped(facts: Vec<Facts>) -> Vec<Vec<Facts>> {
    let mut groups: Vec<Vec<Facts>> = Vec::new();
    for fact in facts {
        let same = groups
            .iter_mut()
            .find(|g| g[0].user == fact.user && fact.item.is_some() && g[0].item == fact.item);
        match same {
            Some(group) => group.push(fact),
            None => groups.push(vec![fact]),
        }
    }
    groups
}

/// The unannounced answers of one title. Reading it on either row counts for both.
fn fresh(group: &[Facts], now: DateTime<Utc>, sent: bool) -> Vec<Answer> {
    let mut marks = Marks::new();
    for fact in group {
        for known in [Some(&fact.read), sent.then_some(&fact.sent)]
            .into_iter()
            .flatten()
        {
            for (key, n) in known {
                let mark = marks.entry(key.clone()).or_insert(*n);
                *mark = (*mark).max(*n);
            }
        }
    }
    let mut answers: Vec<Answer> = Vec::new();
    for fact in group {
        for answer in fact.fresh(now, &marks) {
            if !answers.iter().any(|a| a.key() == answer.key()) {
                answers.push(answer);
            }
        }
    }
    // Something to play is the better answer when another row of the title was declined.
    if answers.iter().any(|a| a.kind != Kind::Declined) {
        answers.retain(|a| a.kind != Kind::Declined);
    }
    answers.sort_by_key(|a| a.season);
    answers
}

fn marks(answers: &[Answer]) -> Marks {
    answers.iter().map(|a| (a.key(), a.present)).collect()
}

/// How a request is named in both directions, so a stale tab cannot clear a newer one.
fn stamp(fact: &Facts) -> String {
    fact.asked_at.timestamp_micros().to_string()
}

/// Files for the player, or the reader's file of a book.
fn play(fact: &Facts, answers: &[Answer]) -> Option<Value> {
    let mut play = fact.play(answers)?.clone();
    if play["kind"] == "book" {
        let files = play["files"].as_array()?;
        let readable = files.iter().find(|f| {
            f["path"].as_str().is_some_and(|p| {
                let p = p.to_lowercase();
                [".epub", ".pdf", ".cbz", ".cbr", ".cb7"]
                    .iter()
                    .any(|e| p.ends_with(e))
            })
        });
        let file = readable.or(files.first())?.clone();
        play = json!({"kind":"book","readable":readable.is_some(),"files":[file]});
    }
    let object = play.as_object_mut()?;
    object.remove("rank");
    for file in object.get_mut("files")?.as_array_mut()? {
        file.as_object_mut()?.remove("path");
    }
    Some(play)
}

fn notice(group: &[Facts], answers: &[Answer]) -> Value {
    let fact = &group[0];
    let top = answers.iter().map(|a| a.kind).max().unwrap_or(Kind::Ready);
    let declined = group.iter().find(|f| f.declined);
    json!({
        "id": fact.request,
        "requests": group.iter().map(|f| json!({"id":f.request,"askedAt":stamp(f),"marks":marks(answers)})).collect::<Vec<_>>(),
        "mediaType": fact.media_type,
        "title": fact.title,
        "art": fact.art,
        "section": fact.section,
        "item": fact.item,
        "answer": top.name(),
        "reason": declined.filter(|_| top == Kind::Declined).and_then(|f| f.reason.as_deref()),
        "seasons": answers.iter().filter(|a| a.season.is_some()).map(|a| json!({
            "season":a.season,"present":a.present,"total":a.total,"complete":a.kind==Kind::Complete
        })).collect::<Vec<_>>(),
        "play": if top == Kind::Declined { None } else { play(fact, answers) },
    })
}

async fn mine(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, Error> {
    let mut conn = pool.acquire().await.map_err(db)?;
    let scope = Scope {
        user: Some(user.id),
        ..Scope::default()
    };
    let facts = match facts(&mut conn, scope).await {
        Ok(facts) => facts,
        // A read-only server on a database that was not upgraded yet.
        Err(e)
            if e.as_database_error()
                .is_some_and(|e| e.code().as_deref() == Some("42P01")) =>
        {
            vec![]
        }
        Err(e) => return Err(db(e)),
    };
    // Cards on the Requests page keep the button and the reason after the notice is read.
    let requests: Map<_, _> = facts
        .iter()
        .filter_map(|f| {
            let play = play(f, &[]);
            let reason = f.reason.as_deref().filter(|_| f.declined);
            (play.is_some() || reason.is_some()).then(|| {
                let key = format!("{}/{}", f.media_type, f.external_id);
                (key, json!({"play":play,"reason":reason}))
            })
        })
        .collect();
    let now = Utc::now();
    let mut items: Vec<_> = grouped(facts)
        .into_iter()
        .filter_map(|group| {
            let answers = fresh(&group, now, false);
            let at = group.iter().map(|f| f.latest().unwrap_or(f.asked_at)).max();
            (!answers.is_empty()).then(|| (at, notice(&group, &answers)))
        })
        .collect();
    items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let items: Vec<_> = items.into_iter().map(|(_, item)| item).collect();
    Ok(Json(json!({"items":items,"requests":requests})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Read {
    requests: Vec<Seen>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Seen {
    id: Uuid,
    asked_at: String,
    marks: Marks,
}

fn valid(key: &str) -> bool {
    match key.split_once(':') {
        Some(("first" | "complete", n)) => {
            n.len() <= 5 && n.parse::<u16>().is_ok_and(|v| v.to_string() == n)
        }
        None => matches!(key, "ready" | "declined"),
        _ => false,
    }
}

/// Adds to what is stored and keeps the higher count, so repeats and stale tabs are safe.
/// Returns whether the request still exists as it was asked.
async fn mark(
    conn: &mut PgConnection,
    column: &str,
    user: Uuid,
    request: Uuid,
    asked: &str,
    marks: &Marks,
) -> Result<bool, sqlx::Error> {
    // A push is claimed by the first worker that gets here. Reading can be repeated.
    let claim = if column == "sent" {
        "AND NOT (a.sent ?& $5)"
    } else {
        "AND $5::text[] IS NOT NULL"
    };
    let keys: Vec<&str> = marks.keys().map(String::as_str).collect();
    let done = sqlx::query(&format!(
        "UPDATE request_answers a SET {column}=(
             SELECT coalesce(jsonb_object_agg(key,n),'{{}}') FROM (
                 SELECT key,max(value::bigint) AS n FROM (
                     SELECT * FROM jsonb_each_text(a.{column}) UNION ALL SELECT * FROM jsonb_each_text($4)
                 ) old GROUP BY key
             ) merged)
         FROM recommendation_feedback f
         WHERE f.id=a.request_id AND f.id=$1 AND f.user_id=$2 AND f.action='requested' AND f.created_at=a.asked_at
             AND (extract(epoch FROM a.asked_at)*1000000)::bigint::text=$3 {claim}"
    ))
    .bind(request)
    .bind(user)
    .bind(asked)
    .bind(json!(marks))
    .bind(keys)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

async fn read(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(input): Json<Read>,
) -> Result<StatusCode, Error> {
    if input.requests.len() > 2000
        || input.requests.iter().any(|r| {
            r.marks.len() > 200
                || r.marks
                    .iter()
                    .any(|(key, n)| !valid(key) || !(0..=100_000).contains(n))
        })
    {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Unknown notice. Reload and try again.",
        ));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    for r in &input.requests {
        // A request of someone else, or one that was replaced, is skipped without a hint.
        mark(&mut tx, "read", user.id, r.id, &r.asked_at, &r.marks)
            .await
            .map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
