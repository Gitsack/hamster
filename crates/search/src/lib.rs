//! Mount behind the administrator and write guards. Release URLs and API keys
//! stay server-side; the browser can only submit a short-lived opaque ticket.
mod handoff;
mod issues;
mod management;
mod provider;
mod targeted;
pub use targeted::selection::automation::run_automation;
pub use targeted::selection::replace::{Next, Subject, block_release, grab_next, replace_download};
use targeted::{Context, Scope};

use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, task::JoinSet};
use uuid::Uuid;

type Error = (StatusCode, Json<Value>);
fn error(code: StatusCode, text: &str) -> Error {
    (code, Json(json!({"error":text})))
}
fn db(_: sqlx::Error) -> Error {
    error(StatusCode::INTERNAL_SERVER_ERROR, "Database unavailable")
}
fn decode(value: Value) -> Value {
    if let Some(raw) = value.as_str() {
        serde_json::from_str(raw).unwrap_or_default()
    } else {
        value
    }
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .merge(management::router())
        .merge(targeted::selection::automation::router())
        .merge(targeted::router())
        .merge(targeted::selection::replace::router())
        .merge(issues::router())
        .route("/indexers/search", get(search))
        .route("/queue/grab", post(grab))
}

struct Ticket {
    scope: Option<Scope>,
    rejected: bool,
    plan: Option<targeted::selection::Plan>,
    token: Uuid,
    user: Uuid,
    created: Instant,
    source: Uuid,
    url: reqwest::Url,
    title: String,
    size: Option<i64>,
    torrent: bool,
}

impl Ticket {
    /// A bulk search shows its matches only after every title was checked, so a
    /// chosen match outlives plain results. Confirming it checks the title, its
    /// profile and the release again.
    fn live(&self) -> bool {
        let minutes = if self.plan.is_some() { 60 } else { 5 };
        self.created.elapsed() < Duration::from_secs(minutes * 60)
    }
}

const TICKETS: usize = 4096;
static CACHE: Mutex<VecDeque<Ticket>> = Mutex::new(VecDeque::new());
/// Tests that keep tickets take turns, because one of them fills the cache.
#[cfg(test)]
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static SEARCHES: Semaphore = Semaphore::const_new(2);
static GRABS: Semaphore = Semaphore::const_new(2);

fn claim(token: Uuid, user: Uuid) -> Option<Ticket> {
    let mut tickets = CACHE.lock().ok()?;
    let pos = tickets
        .iter()
        .position(|t| t.token == token && t.user == user)?;
    tickets.remove(pos).filter(Ticket::live)
}

#[derive(Deserialize)]
struct Search {
    #[serde(alias = "query")]
    q: String,
}

async fn search(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Query(search): Query<Search>,
) -> Result<Json<Value>, Error> {
    run_search(user, pool, vec![search.q], None).await
}

async fn run_search(
    user: User,
    pool: PgPool,
    queries: Vec<String>,
    context: Option<Context>,
) -> Result<Json<Value>, Error> {
    // Wait briefly, so a passing search never becomes a title's recorded outcome.
    let slot = tokio::time::timeout(Duration::from_secs(10), SEARCHES.acquire())
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| error(StatusCode::TOO_MANY_REQUESTS, "Search busy"))?;
    let sources = provider::sources(&pool).await?;
    let clients=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'name',name,'type',type,'protocol',
        CASE WHEN type IN ('sabnzbd','nzbget') THEN 'usenet' ELSE 'torrent' END)
        FROM download_clients WHERE enabled AND type IN ('sabnzbd','nzbget','qbittorrent','transmission','deluge') ORDER BY priority,name")
        .fetch_all(&pool).await.map_err(db)?;
    let count = sources.len();
    let categories = context.as_ref().map(|c| c.categories).unwrap_or_default();
    let groups = query_sources(sources, queries, categories).await?;
    // Keep regex parsing and scoring off the HTTP executor. Acquire the shared
    // ticket cache only after scoring all hits.
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        finish_search(user, context, clients, count, groups)
    })
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Search unavailable"))?
}

/// Ask every source at once. Keep their configured order in the result.
async fn query_sources(
    sources: Vec<provider::Source>,
    queries: Vec<String>,
    categories: provider::Categories,
) -> Result<Vec<Group>, Error> {
    let queries = queries
        .iter()
        .map(|q| q.trim().to_owned())
        .collect::<Vec<_>>();
    if queries.is_empty() || queries.iter().any(|q| q.is_empty() || q.len() > 256) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Enter a shorter, nonempty query",
        ));
    }
    let mut tasks = JoinSet::new();
    for (priority, src) in sources.into_iter().enumerate() {
        let q = queries.clone();
        tasks.spawn(async move {
            let hits = src.search_all(&q, categories).await;
            (priority, src.id, src.name, hits)
        });
    }
    let mut groups = Vec::new();
    while let Some(Ok(group)) = tasks.join_next().await {
        groups.push(group)
    }
    groups.sort_by_key(|g| g.0);
    Ok(groups)
}

type Group = (usize, Uuid, String, Result<Vec<provider::Hit>, ()>);
fn finish_search(
    user: User,
    mut context: Option<Context>,
    clients: Vec<Value>,
    count: usize,
    groups: Vec<Group>,
) -> Result<Json<Value>, Error> {
    let mut results = Vec::new();
    let mut skipped = Vec::new();
    let mut pending = Vec::new();
    for (_, source, name, hits) in groups {
        let Ok(hits) = hits else {
            skipped.push(name);
            continue;
        };
        for hit in hits.into_iter().take(500 - results.len()) {
            let mut row = context
                .as_mut()
                .map(|ctx| ctx.score(&hit))
                .unwrap_or_else(|| json!({"title":hit.title}));
            let token = hit.url.map(|url| {
                let token = Uuid::new_v4();
                pending.push(Ticket {
                    scope: context.as_ref().map(|ctx| ctx.scope),
                    rejected: row["accepted"] == false,
                    plan: None,
                    token,
                    user: user.id,
                    created: Instant::now(),
                    source,
                    url,
                    title: hit.title.clone(),
                    size: hit.size,
                    torrent: hit.torrent,
                });
                token
            });
            row["token"] = json!(token);
            row["size"] = json!(hit.size);
            row["indexer"] = json!(hit.provider);
            row["grabs"] = json!(hit.stats.grabs);
            row["seeders"] = json!(hit.stats.seeders);
            row["published"] = json!(hit.stats.published);
            row["protocol"] = json!(if hit.torrent { "torrent" } else { "usenet" });
            results.push(row);
        }
    }
    if context.is_some() {
        targeted::rank(&mut results)
    }
    let mut tickets = CACHE
        .lock()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Search unavailable"))?;
    tickets.retain(Ticket::live);
    for t in pending {
        if tickets.len() >= TICKETS {
            // Plain results go first, so a large search never drops a chosen match.
            let oldest = tickets.iter().position(|t| t.plan.is_none()).unwrap_or(0);
            tickets.remove(oldest);
        }
        tickets.push_back(t);
    }
    drop(tickets);
    Ok(Json(
        json!({"results":results,"skippedIndexers":skipped,"clients":clients,"sources":count,"profile":context.as_ref().map(|c|&c.profile["name"])}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Grab {
    token: Uuid,
    download_client_id: Uuid,
    target: Option<Target>,
}
#[derive(Deserialize, Clone, Copy, PartialEq)]
struct Target {
    section: Section,
    id: Uuid,
}
#[derive(Deserialize, PartialEq, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum Section {
    Movies,
    Tvshows,
    Albums,
    Books,
}
impl Section {
    fn media_type(self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Tvshows => "tv",
            Self::Albums => "music",
            Self::Books => "books",
        }
    }
}

async fn grab(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(req): Json<Grab>,
) -> Result<(StatusCode, Json<Value>), Error> {
    dispatch(user, pool, req, None, false).await
}
async fn dispatch(
    user: User,
    pool: PgPool,
    req: Grab,
    scope: Option<Scope>,
    override_profile: bool,
) -> Result<(StatusCode, Json<Value>), Error> {
    let slot = GRABS
        .try_acquire()
        .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "Queue busy"))?;
    let ticket = claim(req.token, user.id).ok_or_else(|| {
        error(
            StatusCode::GONE,
            "Result expired or already used. Search again.",
        )
    })?;
    if ticket.scope != scope || ticket.plan.is_some() {
        return Err(error(
            StatusCode::CONFLICT,
            "Result belongs to another search. Search again.",
        ));
    }
    if ticket.rejected && !override_profile {
        return Err(error(
            StatusCode::CONFLICT,
            "Review the rejected release and explicitly override its warnings.",
        ));
    }
    send_ticket(pool, ticket, req.download_client_id, req.target, slot).await
}
async fn send_ticket(
    pool: PgPool,
    ticket: Ticket,
    client: Uuid,
    target: Option<Target>,
    slot: tokio::sync::SemaphorePermit<'static>,
) -> Result<(StatusCode, Json<Value>), Error> {
    // Finish recording the client ID even if the submitting browser disconnects.
    tokio::spawn(async move {
        let _slot = slot;
        enqueue(pool, ticket, client, target).await
    })
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Check the queue before retrying",
        )
    })?
}

async fn enqueue(
    pool: PgPool,
    t: Ticket,
    client: Uuid,
    target: Option<Target>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let source = provider::sources(&pool)
        .await?
        .into_iter()
        .find(|s| s.id == t.source)
        .ok_or_else(|| error(StatusCode::GONE, "Indexer no longer active"))?;
    let (kind, settings) = sqlx::query_as::<_, (String, Value)>(
        "SELECT type,settings FROM download_clients WHERE id=$1 AND enabled",
    )
    .bind(client)
    .fetch_optional(&pool)
    .await
    .map_err(db)?
    .ok_or_else(|| error(StatusCode::BAD_REQUEST, "Client unavailable"))?;
    if !handoff::supports(&kind, t.torrent) {
        return Err(error(StatusCode::BAD_REQUEST, "Incompatible client"));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(lower($1), 0))")
        .bind(&t.title)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let blocked: bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM blacklisted_releases WHERE lower(title)=lower($1) AND expires_at>clock_timestamp())")
        .bind(&t.title).fetch_one(&mut *tx).await.map_err(db)?;
    if blocked {
        return Err(error(
            StatusCode::CONFLICT,
            "Release blocked by the blacklist. Review the matching title before retrying.",
        ));
    }
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM downloads WHERE lower(title)=lower($1) AND status IN ('queued','downloading','paused','importing'))")
        .bind(&t.title).fetch_one(&mut *tx).await.map_err(db)?;
    if exists {
        return Err(error(StatusCode::CONFLICT, "Already in the queue"));
    }
    if let Some(scope) = t.scope {
        scope.lock_target(&mut tx).await?;
        if let Some(plan) = &t.plan {
            plan.recheck(&mut tx, scope, &t.title).await?;
        }
    }
    // Insert before external I/O so a stale target FK fails before dispatch.
    let link = |section| {
        target
            .as_ref()
            .filter(|t| t.section == section)
            .map(|t| t.id)
    };
    let id:Uuid=sqlx::query_scalar("INSERT INTO downloads(download_client_id,title,size_bytes,remaining_bytes,indexer_id,status,created_at,updated_at,
            media_type,movie_id,tv_show_id,album_id,book_id,episode_id,nzb_info)
        VALUES ($1,$2,$3,$3,$4,'queued',now(),now(),$5,$6,$7,$8,$9,$10,$11) RETURNING id")
        .bind(client).bind(&t.title).bind(t.size).bind((!source.prowlarr).then_some(source.id))
        .bind(target.as_ref().map(|t|t.section.media_type())).bind(link(Section::Movies)).bind(link(Section::Tvshows))
        .bind(link(Section::Albums)).bind(link(Section::Books)).bind(t.scope.and_then(|scope|scope.episode))
.bind(if t.plan.as_ref().is_some_and(|p|p.redownload){json!({"manualImportOnly":true})}else{json!({})})
        .fetch_one(&mut *tx).await.map_err(|e|if e.as_database_error().is_some_and(|e|e.is_foreign_key_violation()){
            error(StatusCode::CONFLICT,"Library item or client no longer exists")
        }else{db(e)})?;
    let data = source.download(t.url, t.torrent).await.map_err(|_| {
        error(
            StatusCode::BAD_GATEWAY,
            "Could not retrieve a valid release from the indexer",
        )
    })?;
    let verify = || {
        error(
            StatusCode::BAD_GATEWAY,
            "Handoff unconfirmed. Check the client before trying again.",
        )
    };
    let external = handoff::send(&kind, decode(settings), data, &t.title)
        .await
        .map_err(|_| verify())?;
    sqlx::query("UPDATE downloads SET external_id=$1 WHERE id=$2")
        .bind(external)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| verify())?;
    tx.commit().await.map_err(|_| verify())?;
    let data =
        json!({"id":id,"title":t.title,"mediaType":target.as_ref().map(|t|t.section.media_type())});
    tokio::spawn(async move {
        hamster_integrations::emit(&pool, "grab", data).await;
    });
    Ok((
        StatusCode::CREATED,
        Json(json!({"id":id,"status":"queued","title":t.title})),
    ))
}

#[cfg(test)]
mod tests;
