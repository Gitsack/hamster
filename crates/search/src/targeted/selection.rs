//! Two-step best match. Preview and confirmation use the same endpoint.
//! Selection never follows a redirect, edits files, or enqueues a whole batch.
use super::*;
pub(crate) mod automation;
pub(crate) mod replace;
use sqlx::PgConnection;
use std::collections::HashSet;
type Reply = Result<(StatusCode, Json<Value>), Error>;

#[derive(Deserialize, Clone, Copy, PartialEq)]
pub(crate) struct Route {
    id: Uuid,
    episode: Option<Uuid>,
    number: Option<i32>,
    #[serde(skip)]
    requested: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    #[serde(skip)]
    automation: Option<automation::Check>,
    /// Nobody previews the match, so apply the automation's stricter checks.
    #[serde(skip)]
    unattended: bool,
    download_client_id: Option<Uuid>,
    quality_profile_id: Option<Uuid>,
    confirm_token: Option<Uuid>,
    /// Search indexers with this text. Results are still checked against the library item.
    #[serde(default)]
    q: Option<String>,
}
pub(crate) struct Plan {
    automation: Option<automation::Check>,
    route: Route,
    pub(crate) redownload: bool,
    client: Uuid,
    profile_override: Option<Uuid>,
    profile_id: Uuid,
    score: i64,
    query: String,
}
pub(crate) async fn search(
    Extension(section): Extension<Section>,
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(route): Path<Route>,
    Json(req): Json<Request>,
) -> Reply {
    run(pool, user, section, route, req, false).await
}
pub(crate) async fn redownload(
    Extension(section): Extension<Section>,
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(route): Path<Route>,
    Json(req): Json<Request>,
) -> Reply {
    run(pool, user, section, route, req, true).await
}
fn stale() -> Error {
    error(
        StatusCode::CONFLICT,
        "Preview changed. Find a new match before confirming.",
    )
}
fn unsuitable() -> Error {
    error(
        StatusCode::BAD_REQUEST,
        "Choose a quality profile for this media type or assign one in the library.",
    )
}
async fn run(
    pool: PgPool,
    user: User,
    section: Section,
    route: Route,
    req: Request,
    redownload: bool,
) -> Reply {
    if !user.is_admin {
        return Err(error(StatusCode::FORBIDDEN, "Administrator required"));
    }
    if let Some(token) = req.confirm_token {
        if req.quality_profile_id.is_some() || req.download_client_id.is_some() || req.q.is_some() {
            return Err(stale());
        }
        let slot = GRABS
            .try_acquire()
            .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "Queue busy"))?;
        let ticket = claim(token, user.id)
            .ok_or_else(|| error(StatusCode::GONE, "Preview expired or already used"))?;
        let plan = ticket.plan.as_ref().ok_or_else(stale)?;
        let scope = ticket.scope.ok_or_else(stale)?;
        if plan.automation != req.automation
            || plan.route != route
            || plan.redownload != redownload
            || scope.item.section != section
            || ticket.rejected
        {
            return Err(stale());
        }
        let mut ctx = Context::load(&pool, scope, plan.profile_override).await?;
        if ctx.query != plan.query || ensure_profile(&ctx)? != plan.profile_id {
            return Err(stale());
        }
        let row = ctx.score(&provider::Hit {
            title: ticket.title.clone(),
            size: ticket.size,
            provider: String::new(),
            url: None,
            torrent: ticket.torrent,
            stats: Default::default(),
        });
        if row["accepted"] != true || row["score"] != plan.score {
            return Err(stale());
        }
        let client = plan.client;
        let (status, Json(mut result)) =
            send_ticket(pool, ticket, client, Some(scope.item), slot).await?;
        result["found"] = json!(true);
        result["grabbed"] = json!(true);
        return Ok((status, Json(result)));
    }

    let item = Target {
        section,
        id: route.id,
    };
    let episode = if section == Section::Tvshows && route.episode.is_none() {
        // Pick one episode, with one explicit confirmation. No fan-out to every
        // monitored item on a series or season.
        let next=sqlx::query_scalar("SELECT e.id FROM episodes e WHERE e.tv_show_id=$1
 AND ($2::integer IS NULL OR e.season_number=$2)
 AND (CASE WHEN $3 THEN e.has_file ELSE e.requested AND NOT e.has_file END)
 AND NOT EXISTS(SELECT FROM downloads d WHERE d.episode_id=e.id AND d.status IN ('queued','downloading','paused','importing'))
 ORDER BY e.season_number,e.episode_number,e.id LIMIT 1").bind(route.id).bind(route.number).bind(redownload).fetch_optional(&pool).await.map_err(db)?;
        Some(next.ok_or_else(||error(StatusCode::NOT_FOUND,"No eligible episode. Choose an episode directly or check requests and active downloads."))?)
    } else {
        route.episode
    };
    let scope = Scope { item, episode };
    let ctx = Context::load(&pool, scope, req.quality_profile_id).await?;
    let profile_id = ensure_profile(&ctx)?;
    let mut tx = pool.begin().await.map_err(db)?;
    scope.lock_target(&mut tx).await?;
    check_file(&mut tx, scope, redownload).await?;
    tx.commit().await.map_err(db)?;
    let guard = if let Some(check) = &req.automation {
        Some(automation::Guard::load(&pool, &ctx, check).await?)
    } else if req.unattended {
        Some(automation::Guard::missing(&pool, &ctx).await?)
    } else {
        None
    };
    let query = ctx.query.clone();
    let queries = req.q.clone().map_or_else(|| ctx.queries(), |q| vec![q]);
    let Json(mut data) = run_search(user.clone(), pool.clone(), queries, Some(ctx)).await?;
    let results = data["results"]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default();
    let names: Vec<_> = results
        .iter()
        .filter_map(|row| row["title"].as_str())
        .collect();
    // The browser only ever receives the chosen token. The rest just take up room.
    let tokens: HashSet<Uuid> = results
        .iter()
        .filter_map(|row| row["token"].as_str()?.parse().ok())
        .collect();
    let blocked = unavailable(&mut *pool.acquire().await.map_err(db)?, scope, &names).await?;
    let clients = data["clients"].as_array().ok_or_else(stale)?;
    let considered = results.len();
    // `skipped` counts what was passed over before the match. The review covers every result.
    let mut skipped = std::collections::BTreeMap::new();
    let mut review = Review::default();
    let mut chosen: Option<(Value, Value)> = None;
    for row in results {
        let title = row["title"].as_str().unwrap_or_default();
        let client = clients.iter().find(|c| {
            c["protocol"] == row["protocol"]
                && req.download_client_id.is_none_or(|id| c["id"] == json!(id))
        });
        const PASSED_OVER: &str = "Blocked, unavailable or already downloaded";
        let guarded = guard.as_ref().and_then(|g| g.rejection(&query, &row));
        let problem = if let Some(reason) = guarded {
            Some((reason, reason))
        } else if row["accepted"] != true {
            let reason = row["rejections"][0].as_str();
            Some((PASSED_OVER, reason.unwrap_or("Rejected by the profile")))
        } else if row["token"].is_null() {
            Some((PASSED_OVER, "No download link that Hamster can use"))
        } else if blocked.contains(title) {
            let reason = "Blocked, in the queue or already downloaded";
            Some((PASSED_OVER, reason))
        } else if client.is_none() {
            Some(("No compatible client", "No compatible download client"))
        } else {
            None
        };
        if let Some((key, reason)) = problem {
            if chosen.is_none() {
                *skipped.entry(key).or_insert(0) += 1;
            }
            let reason = reason.to_owned();
            review.reject(row, reason);
        } else {
            review.eligible += 1;
            if chosen.is_none() {
                chosen = Some((row, client.cloned().unwrap_or_default()));
            } else if review.runner_up.is_none() {
                review.runner_up = Some(without_token(row));
            }
        }
    }
    let mut reply = json!({"skipped":skipped,"grabbed":false,"considered":considered,"eligible":review.eligible,
        "sources":data["sources"],"skippedIndexers":data["skippedIndexers"],"profile":data["profile"],
        "episodeId":episode,"reasons":review.reasons()});
    if let Some((mut row, client)) = chosen {
        let client_id = serde_json::from_value(client["id"].clone()).map_err(|_| stale())?;
        let token: Uuid = serde_json::from_value(row["token"].take()).map_err(|_| stale())?;
        let plan = Plan {
            automation: req.automation,
            route,
            redownload,
            client: client_id,
            profile_override: req.quality_profile_id,
            profile_id,
            query,
            score: row["score"].as_i64().ok_or_else(stale)?,
        };
        let mut tickets = CACHE.lock().map_err(|_| stale())?;
        let ticket = tickets
            .iter_mut()
            .find(|t| t.token == token && t.user == user.id && t.scope == Some(scope))
            .ok_or_else(stale)?;
        ticket.plan = Some(plan);
        tickets.retain(|t| t.token == token || !tokens.contains(&t.token));
        drop(tickets);
        reply["found"] = json!(true);
        reply["confirmToken"] = json!(token);
        reply["release"] = row;
        reply["client"] = client;
        reply["runnerUp"] = json!(review.runner_up);
        return Ok((StatusCode::OK, Json(reply)));
    }
    CACHE
        .lock()
        .map_err(|_| stale())?
        .retain(|t| !tokens.contains(&t.token));
    reply["found"] = json!(false);
    reply["closest"] = json!(review.closest());
    reply["message"] =
        json!("No eligible match. Check profile rules, available clients and download history.");
    Ok((StatusCode::OK, Json(reply)))
}
/// Tokens of releases that were not chosen are dropped, so never show them.
fn without_token(mut row: Value) -> Value {
    row["token"] = Value::Null;
    row
}
/// Why the other results did not win, for the person who reads the preview.
#[derive(Default)]
struct Review {
    eligible: usize,
    runner_up: Option<Value>,
    rejected: Vec<(String, Value)>,
}
impl Review {
    fn reject(&mut self, row: Value, reason: String) {
        self.rejected.push((reason, row));
    }
    /// The most common reasons first.
    fn reasons(&self) -> Vec<Value> {
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        for (reason, _) in &self.rejected {
            *counts.entry(reason).or_default() += 1;
        }
        let mut counts = counts.into_iter().collect::<Vec<_>>();
        counts.sort_by_key(|(_, n)| Reverse(*n));
        counts
            .into_iter()
            .take(6)
            .map(|(reason, count)| json!({"reason":reason,"count":count}))
            .collect()
    }
    /// Releases of the right title that break the fewest rules.
    fn closest(mut self) -> Vec<Value> {
        self.rejected.retain(|(_, row)| row["mismatch"] != true);
        self.rejected.sort_by_key(|(_, row)| {
            (
                row["rejections"].as_array().map_or(0, Vec::len),
                Reverse(row["score"].as_i64().unwrap_or_default()),
            )
        });
        self.rejected
            .into_iter()
            .take(3)
            .map(|(reason, row)| {
                let mut row = without_token(row);
                row["reason"] = json!(reason);
                row
            })
            .collect()
    }
}
fn ensure_profile(ctx: &Context) -> Result<Uuid, Error> {
    if ctx.profile["mediaType"]
        .as_str()
        .is_some_and(|media| media != ctx.scope.item.section.media_type())
    {
        return Err(unsuitable());
    }
    ctx.profile_id.ok_or_else(unsuitable)
}
fn target_column(scope: Scope) -> (&'static str, Uuid) {
    match scope.item.section {
        Section::Tvshows => (
            "episode_id",
            scope.episode.expect("selection resolves a single episode"),
        ),
        Section::Movies => ("movie_id", scope.item.id),
        Section::Books => ("book_id", scope.item.id),
        Section::Albums => ("album_id", scope.item.id),
    }
}
pub(super) async fn has_file(conn: &mut PgConnection, scope: Scope) -> Result<bool, Error> {
    let (_, id) = target_column(scope);
    let sql = match scope.item.section {
        Section::Tvshows => {
            "SELECT COALESCE(has_file,false) OR EXISTS(SELECT FROM episode_files WHERE episode_id=$1) FROM episodes WHERE id=$1"
        }
        Section::Movies => {
            "SELECT COALESCE(has_file,false) OR EXISTS(SELECT FROM movie_files WHERE movie_id=$1) FROM movies WHERE id=$1"
        }
        Section::Books => {
            "SELECT COALESCE(has_file,false) OR EXISTS(SELECT FROM book_files WHERE book_id=$1) FROM books WHERE id=$1"
        }
        Section::Albums => {
            "SELECT EXISTS(SELECT FROM track_files WHERE album_id=$1) FROM albums WHERE id=$1"
        }
    };
    sqlx::query_scalar::<_, bool>(sql)
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(db)?
        .ok_or_else(missing)
}
async fn check_file(conn: &mut PgConnection, scope: Scope, redownload: bool) -> Result<(), Error> {
    let has = has_file(conn, scope).await?;
    if has != redownload {
        return Err(error(
            StatusCode::CONFLICT,
            if has {
                "This item has a file. Preview a new copy instead."
            } else {
                "No file recorded. Preview a missing item instead."
            },
        ));
    }
    Ok(())
}
async fn unavailable(
    conn: &mut PgConnection,
    scope: Scope,
    titles: &[&str],
) -> Result<HashSet<String>, Error> {
    let (field, id) = target_column(scope);
    let sql=format!("SELECT candidate FROM unnest($1::text[]) candidate WHERE
 EXISTS(SELECT FROM blacklisted_releases WHERE lower(title)=lower(candidate) AND expires_at>clock_timestamp()) OR
 EXISTS(SELECT FROM downloads WHERE lower(title)=lower(candidate) AND (status IN ('queued','downloading','paused','importing') OR (status='completed' AND {field}=$2)))");
    Ok(sqlx::query_scalar::<_, String>(&sql)
        .bind(titles)
        .bind(id)
        .fetch_all(conn)
        .await
        .map_err(db)?
        .into_iter()
        .collect())
}
impl Plan {
    pub(crate) async fn recheck(
        &self,
        conn: &mut PgConnection,
        scope: Scope,
        title: &str,
    ) -> Result<(), Error> {
        check_file(conn, scope, self.redownload).await?;
        if let Some(check) = &self.automation {
            check.recheck(conn, scope, title).await?;
        } else if self.route.requested {
            let item_id = scope.episode.unwrap_or(scope.item.id);
            let existing = sqlx::query_scalar::<_, bool>(&format!(
                "{REQUESTED} SELECT EXISTS(SELECT FROM eligible WHERE item_id=$1 AND parent_id=$2)"
            ))
            .bind(item_id)
            .bind(scope.item.id)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?;
            if !existing {
                return Err(stale());
            }
        }
        if !unavailable(conn, scope, &[title]).await?.is_empty() {
            return Err(stale());
        }
        Ok(())
    }
}

// The manual status route lists missing library requests, never
// private watchlist entries. Exclude an active transfer before searching.
const REQUESTED: &str = include_str!("requested.sql");
static REQUEST_LOCK: Semaphore = Semaphore::const_new(1);
/// The queue checks one requested title at a time. Wait for a turn, but not forever.
async fn turn() -> Result<tokio::sync::SemaphorePermit<'static>, Error> {
    tokio::time::timeout(Duration::from_secs(20), REQUEST_LOCK.acquire())
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| {
            error(
                StatusCode::TOO_MANY_REQUESTS,
                "Another title is being checked. Try again shortly.",
            )
        })
}
#[derive(Default, Deserialize)]
pub(crate) struct Page {
    page: Option<i64>,
}
pub(crate) async fn requested_status(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Query(page): Query<Page>,
) -> Result<Json<Value>, Error> {
    if !user.is_admin {
        return Err(error(StatusCode::FORBIDDEN, "Administrator required"));
    }
    let page = page.page.unwrap_or(1).clamp(1, 1000000);
    let (total,items)=sqlx::query_as::<_,(i64,Value)>(&format!("{REQUESTED}
 SELECT (SELECT count(*) FROM eligible),COALESCE(jsonb_agg(jsonb_build_object('id',item_id,'section',section,'title',title,'hasProfile',profile_id IS NOT NULL) ORDER BY created_at,item_id),'[]'::jsonb)
 FROM (SELECT * FROM eligible ORDER BY created_at,item_id LIMIT 50 OFFSET $1) batch"))
 .bind((page-1)*50).fetch_one(&pool).await.map_err(db)?;
    Ok(Json(
        json!({"running":REQUEST_LOCK.available_permits()==0,"intervalMinutes":null,"total":total,"items":items,"page":page,"lastPage":((total+49)/50).max(1)}),
    ))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Requested {
    item_id: Option<Uuid>,
    quality_profile_id: Option<Uuid>,
    download_client_id: Option<Uuid>,
    confirm_token: Option<Uuid>,
}
pub(crate) async fn search_requested(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(req): Json<Requested>,
) -> Reply {
    if !user.is_admin {
        return Err(error(StatusCode::FORBIDDEN, "Administrator required"));
    }
    let _slot = turn().await?;
    let (section, route) = if let Some(token) = req.confirm_token {
        if req.item_id.is_some() {
            return Err(stale());
        }
        let tickets = CACHE.lock().map_err(|_| stale())?;
        let ticket = tickets
            .iter()
            .find(|t| t.user == user.id && t.token == token)
            .ok_or_else(|| error(StatusCode::GONE, "Preview expired or already used"))?;
        let route = ticket
            .plan
            .as_ref()
            .filter(|p| p.route.requested)
            .ok_or_else(stale)?
            .route;
        (ticket.scope.ok_or_else(stale)?.item.section, route)
    } else {
        let selected=sqlx::query_as::<_,(String,Uuid,Uuid)>(&format!("{REQUESTED}
 SELECT section,parent_id,item_id FROM eligible WHERE ($1::uuid IS NULL OR item_id=$1) AND ($1 IS NOT NULL OR $2 OR profile_id IS NOT NULL) ORDER BY created_at,item_id LIMIT 1"))
 .bind(req.item_id).bind(req.quality_profile_id.is_some()).fetch_optional(&pool).await.map_err(db)?;
        let Some((kind, id, item)) = selected else {
            return Ok((
                StatusCode::OK,
                Json(
                    json!({"found":false,"grabbed":false,"message":"No eligible requests. Check the requested item and its assigned quality profile."}),
                ),
            ));
        };
        let section = match kind.as_str() {
            "tvshows" => Section::Tvshows,
            "albums" => Section::Albums,
            "movies" => Section::Movies,
            "books" => Section::Books,
            _ => return Err(stale()),
        };
        (
            section,
            Route {
                id,
                episode: (section == Section::Tvshows).then_some(item),
                number: None,
                requested: true,
            },
        )
    };
    run(
        pool,
        user,
        section,
        route,
        Request {
            automation: None,
            unattended: false,
            quality_profile_id: req.quality_profile_id,
            download_client_id: req.download_client_id,
            confirm_token: req.confirm_token,
            q: None,
        },
        false,
    )
    .await
}
