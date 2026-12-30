//! Searches started from the Missing page, and its list of files below cutoff.
//! Each title goes through the same check, lease and record as a scheduled one.
use super::*;
use std::collections::HashMap;

/// Titles one run may search, however many the page shows.
const RUN_LIMIT: usize = 25;
/// Pause between two titles so a run never bursts an indexer.
const GAP: Duration = Duration::from_secs(3);
const PAGE: usize = 50;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/missing/cutoff", get(cutoff))
        .route("/missing/search", post(search))
        .route("/missing/search-all", get(progress).post(search_all))
}

#[derive(Deserialize)]
struct Filter {
    sections: String,
    q: String,
    sort: String,
    offset: u32,
}

async fn cutoff(State(pool): State<PgPool>, Query(filter): Query<Filter>) -> Response {
    if filter.q.len() > 800 || filter.sections.len() > 100 {
        return Err(error(StatusCode::BAD_REQUEST, "Enter a shorter query"));
    }
    let rows = sqlx::query_as::<_, (Uuid, Value, i32, String, Value)>(concat!(
        include_str!("../../requested.sql"),
        include_str!("../candidates.sql"),
        include_str!("cutoff.sql")
    ))
    .bind(filter.sections.split(',').collect::<Vec<_>>())
    .bind(UPGRADABLE)
    .bind(filter.q.trim())
    .bind(filter.sort)
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    let offset = filter.offset as usize;
    // Reading a quality from a file name runs many patterns. Do it off the
    // HTTP executor, and once per distinct name.
    tokio::task::spawn_blocking(move || Json(below(rows, offset)))
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "List unavailable"))
}

fn below(rows: Vec<(Uuid, Value, i32, String, Value)>, offset: usize) -> Value {
    let mut orders = HashMap::new();
    let mut names = HashMap::new();
    let mut items = Vec::new();
    for (profile, order, cutoff, file, mut item) in rows {
        let order = orders
            .entry(profile)
            .or_insert_with(|| quality_order(&decode(order)));
        let media = if item["section"] == "movies" {
            "movies"
        } else {
            "tv"
        };
        let name = names.entry((media, file)).or_insert_with_key(|(_, file)| {
            hamster_formats::evaluate_release(file, media, 0, &Value::Null, &[])["quality"]["name"]
                .take()
        });
        if below_cutoff(order, name, cutoff).is_some() {
            item["quality"] = name.clone();
            item["cutoff"] = json!(VIDEO.get((cutoff as usize).wrapping_sub(1)));
            items.push(item);
        }
    }
    let mut groups = HashMap::<String, usize>::new();
    let mut seasons = HashMap::<(String, Value), usize>::new();
    let season = |item: &Value| (item["groupId"].to_string(), item["season"].clone());
    for item in &items {
        *groups.entry(item["groupId"].to_string()).or_default() += 1;
        *seasons.entry(season(item)).or_default() += 1;
    }
    let total = items.len();
    let mut page = items
        .into_iter()
        .skip(offset)
        .take(PAGE)
        .collect::<Vec<_>>();
    for item in &mut page {
        item["groupTotal"] = json!(groups[&item["groupId"].to_string()]);
        item["seasonTotal"] = json!(seasons[&season(item)]);
    }
    json!({"total":total,"items":page})
}

async fn search(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(item): Json<Item>,
) -> Response {
    let _turn = turn().await?;
    let reason = sqlx::query_scalar::<_, String>(include_str!("ineligible.sql"))
        .bind(item.item_id)
        .bind(STORAGE)
        .fetch_optional(&pool)
        .await
        .map_err(db)?;
    let Json(mut result) = inspect(&pool, Trigger::Search(user), Some(item.item_id)).await?;
    // Nothing was checked, so say what the title still needs.
    if result["title"].is_null()
        && let Some(reason) = reason
    {
        result["message"] = json!(reason);
    }
    Ok(Json(result))
}

#[derive(Clone, Serialize)]
struct Run {
    running: bool,
    total: usize,
    done: usize,
    found: usize,
    sent: usize,
    /// Left out because their retries are paused.
    paused: usize,
    current: Option<Uuid>,
    message: Option<&'static str>,
}
impl Run {
    fn leave_out(&mut self) {
        self.total -= 1;
        self.paused += 1;
    }
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

fn update(change: impl FnOnce(&mut Run)) {
    if let Ok(mut run) = RUN.lock()
        && let Some(run) = run.as_mut()
    {
        change(run)
    }
}

/// Clears the running flag even if a check panics.
struct Finish;
impl Drop for Finish {
    fn drop(&mut self) {
        update(|run| {
            run.running = false;
            run.current = None;
        })
    }
}

async fn progress() -> Response {
    let run = RUN.lock().map_err(|_| stale())?.clone();
    Ok(Json(json!(run)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Visible {
    item_ids: Vec<Uuid>,
}

/// Eligible titles only, longest unchecked first, and how many of them are paused. A
/// second run continues where the first one stopped.
async fn select(conn: &mut PgConnection, visible: &[Uuid]) -> Result<(Vec<Uuid>, usize), Error> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(concat!(
        include_str!("../../requested.sql"),
        include_str!("../candidates.sql"),
        include_str!("visible.sql")
    ))
    .bind(visible)
    .bind(UPGRADABLE)
    .fetch_all(conn)
    .await
    .map_err(db)?;
    let paused = rows.iter().filter(|(_, paused)| *paused).count();
    let items = rows
        .iter()
        .filter(|(_, paused)| !paused)
        .map(|(id, _)| *id)
        .take(RUN_LIMIT)
        .collect();
    Ok((items, paused))
}

async fn search_all(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(visible): Json<Visible>,
) -> Response {
    if visible.item_ids.is_empty() || visible.item_ids.len() > 200 {
        return Err(error(StatusCode::BAD_REQUEST, "Choose 1 to 200 titles."));
    }
    let (items, paused) =
        select(&mut *pool.acquire().await.map_err(db)?, &visible.item_ids).await?;
    if items.is_empty() && paused > 0 {
        return Err(error(
            StatusCode::CONFLICT,
            &format!(
                "Nothing to search. {} paused. Search a title by itself, or resume its retries in Automation.",
                if paused == 1 {
                    "Retries of 1 title are".to_owned()
                } else {
                    format!("Retries of {paused} titles are")
                }
            ),
        ));
    }
    if items.is_empty() {
        return Err(error(
            StatusCode::CONFLICT,
            "Nothing to search. These titles are downloading, unreleased or need a quality profile.",
        ));
    }
    let started = Run {
        running: true,
        total: items.len(),
        done: 0,
        found: 0,
        sent: 0,
        paused,
        current: None,
        message: None,
    };
    {
        let mut run = RUN.lock().map_err(|_| stale())?;
        if run.as_ref().is_some_and(|run| run.running) {
            return Err(error(StatusCode::CONFLICT, "A search is already running."));
        }
        *run = Some(started.clone());
    }
    tokio::spawn(run_all(pool, user, items, GAP));
    Ok(Json(json!(started)))
}

async fn run_all(pool: PgPool, user: User, items: Vec<Uuid>, gap: Duration) {
    let _finish = Finish;
    for (i, &item) in items.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(gap).await;
        }
        // Paused since the run started.
        if pause::active(&pool, item).await.unwrap_or(false) {
            update(Run::leave_out);
            continue;
        }
        update(|run| run.current = Some(item));
        // Hold the queue for one title only, so a single search can go in between.
        let result = match REQUEST_LOCK.acquire().await {
            Ok(_turn) => inspect(&pool, Trigger::Batch(user.clone()), Some(item)).await,
            Err(_) => return,
        };
        let result = result.map(|Json(data)| data).unwrap_or_default();
        if result["paused"] == true {
            update(Run::leave_out);
            continue;
        }
        update(|run| {
            run.done += 1;
            run.found += usize::from(result["found"] == true);
            run.sent += usize::from(result["grabbed"] == true);
        });
        // Every source failed. Asking again for the next title only adds load.
        if result["message"] == UNANSWERED {
            update(|run| run.message = Some(UNANSWERED));
            return;
        }
    }
}

#[cfg(test)]
mod tests;
