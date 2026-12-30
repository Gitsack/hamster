//! Opt-in background search. Settings, leases and one latest decision per title
//! survive server restarts. Only opaque, short-lived tickets can be dispatched.
use super::*;
use hamster_jobs::recovery::{self, STORAGE};
use serde::Serialize;
pub(super) mod pause;
#[cfg(test)]
mod pause_tests;
#[cfg(test)]
mod storage_tests;
mod wanted;

const CONFIG: &str = "searchAutomation";
const CANDIDATES: &str = concat!(
    include_str!("../requested.sql"),
    include_str!("candidates.sql"),
    include_str!("next.sql")
);
const UNANSWERED: &str = "No indexer answered. Check them in Settings.";
const LIBRARIES: [(&str, &str); 4] = [
    ("movies", "movies"),
    ("tvshows", "tv"),
    ("albums", "music"),
    ("books", "books"),
];
/// Only video qualities have an order to compare against a cutoff.
const UPGRADABLE: [&str; 2] = ["movies", "tvshows"];
type Response = Result<Json<Value>, Error>;

pub(crate) fn router() -> Router<PgPool> {
    Router::new()
        .route("/automation", get(status).put(configure))
        .route("/automation/preview", post(preview))
        .route("/automation/confirm", post(confirm))
        .route("/automation/reset", post(reset))
        .merge(pause::router())
        .merge(wanted::router())
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Manual,
    Assisted,
    Automatic,
}

#[derive(Serialize, Deserialize, Clone, Copy, Default)]
#[serde(deny_unknown_fields)]
struct Rule {
    mode: Mode,
    upgrades: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    revision: Uuid,
    owner: Uuid,
    rules: std::collections::BTreeMap<String, Rule>,
}

impl Settings {
    fn rule(&self, section: &str) -> Rule {
        self.rules.get(section).copied().unwrap_or_default()
    }
    /// An administrator asked for this title, so look at every library. The saved
    /// modes still decide whether a match may be sent without a confirmation.
    fn on_request(self, user: Uuid) -> Self {
        let rule = |section: &str| Rule {
            mode: Mode::Assisted,
            upgrades: UPGRADABLE.contains(&section),
        };
        Self {
            revision: self.revision,
            owner: user,
            rules: LIBRARIES
                .iter()
                .map(|(section, _)| (section.to_string(), rule(section)))
                .collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    revision: Uuid,
    rules: std::collections::BTreeMap<String, Rule>,
    confirm_automatic: bool,
}

async fn settings(conn: &mut PgConnection) -> Result<Settings, Error> {
    let raw = sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key=$1")
        .bind(CONFIG)
        .fetch_optional(conn)
        .await
        .map_err(db)?;
    raw.map(|v| {
        serde_json::from_value(v)
            .map_err(|_| error(StatusCode::CONFLICT, "Cannot read automation settings"))
    })
    .unwrap_or_else(|| Ok(Settings::default()))
}

async fn configure(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(change): Json<Change>,
) -> Response {
    if change.rules.len() != 4
        || LIBRARIES
            .iter()
            .any(|(s, _)| !change.rules.contains_key(*s))
        || change.rules.iter().any(|(k, r)| {
            (r.mode == Mode::Automatic && !change.confirm_automatic)
                || (r.upgrades && (r.mode == Mode::Manual || !UPGRADABLE.contains(&k.as_str())))
        })
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Check the library modes and confirm automatic downloads.",
        ));
    }
    let config = Settings {
        revision: Uuid::new_v4(),
        owner: user.id,
        rules: change.rules,
    };
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('hamster.searchAutomation', 2))")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    if settings(&mut tx).await?.revision != change.revision {
        return Err(error(
            StatusCode::CONFLICT,
            "Another administrator changed these rules. Refresh to review them.",
        ));
    }
    sqlx::query("INSERT INTO app_settings(key,value,created_at,updated_at) VALUES($1,$2,now(),now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()")
   .bind(CONFIG).bind(json!(config)).execute(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({"revision":config.revision,"rules":config.rules}),
    ))
}

async fn status(State(pool): State<PgPool>) -> Response {
    let config = settings(&mut *pool.acquire().await.map_err(db)?).await?;
    let attempts = sqlx::query_scalar::<_, Value>(
        "SELECT (value-'attempt') || jsonb_build_object('checkedAt',updated_at)
  FROM app_settings WHERE key LIKE 'searchAttempt:%'
  ORDER BY (value->>'phase' IN ('hold','sending')) DESC, updated_at DESC LIMIT 50",
    )
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    let monitor = hamster_jobs::monitor_status();
    Ok(Json(
        json!({"revision":config.revision,"rules":config.rules,"attempts":attempts,"paused":monitor["paused"]}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Item {
    item_id: Uuid,
}

async fn reset(State(pool): State<PgPool>, Json(item): Json<Item>) -> Response {
    let changed=sqlx::query("DELETE FROM app_settings WHERE key=$1 AND
   (value->>'phase'='hold' OR (value->>'phase'='sending' AND updated_at < now() - interval '15 minutes'))")
   .bind(key(item.item_id)).execute(&pool).await.map_err(db)?;
    if changed.rows_affected() != 1 {
        return Err(error(
            StatusCode::CONFLICT,
            "Still sending or already cleared. Check the client before retrying.",
        ));
    }
    Ok(Json(json!({"cleared":true})))
}

type Candidate = (
    String,
    Uuid,
    Uuid,
    String,
    Uuid,
    Option<Uuid>,
    Option<String>,
    Option<i32>,
);

#[derive(Clone, PartialEq)]
pub(super) struct Check {
    revision: Uuid,
    attempt: Uuid,
    /// The administrator who asked for this title, whatever the library mode.
    on_request: Option<Uuid>,
    row: Candidate,
}

fn key(id: Uuid) -> String {
    format!("searchAttempt:{id}")
}

async fn candidate(
    conn: &mut PgConnection,
    config: &Settings,
    id: Option<Uuid>,
    attempt: Option<Uuid>,
) -> Result<Option<Candidate>, Error> {
    let enabled: Option<Value> =
        sqlx::query_scalar("SELECT value FROM app_settings WHERE key='enabledMediaTypes'")
            .fetch_optional(&mut *conn)
            .await
            .map_err(db)?;
    let enabled = enabled.map(decode);
    let mut sections = Vec::new();
    let mut upgrades = Vec::new();
    for (section, media) in LIBRARIES {
        let rule = config.rule(section);
        if rule.mode != Mode::Manual
            && enabled
                .as_ref()
                .is_none_or(|v| v.as_array().is_some_and(|a| a.iter().any(|m| m == media)))
        {
            sections.push(section);
            if rule.upgrades {
                upgrades.push(section)
            }
        }
    }
    if sections.is_empty() {
        return Ok(None);
    }
    sqlx::query_as(CANDIDATES)
        .bind(sections)
        .bind(upgrades)
        .bind(id)
        .bind(attempt.map(|a| a.to_string()))
        .bind(STORAGE)
        .fetch_optional(conn)
        .await
        .map_err(db)
}

/// Releases that failed by themselves. After a storage error the same release is still
/// the best one.
async fn failed_titles(conn: &mut PgConnection, scope: Scope) -> Result<HashSet<String>, Error> {
    let (field, id) = target_column(scope);
    let rows = sqlx::query_scalar::<_, String>(&format!(
        "SELECT DISTINCT title FROM downloads WHERE status='failed' AND {field}=$1
    AND coalesce(error_message,'') !~* $2
    AND coalesce(updated_at,created_at)>now()-interval '30 days'"
    ))
    .bind(id)
    .bind(STORAGE)
    .fetch_all(conn)
    .await
    .map_err(db)?;
    Ok(rows.iter().map(|s| normalize(s)).collect())
}

/// Before a title goes to the same client again after a storage error, makes sure that its
/// old job neither runs, nor is paused, nor blocks the new one. Returns whether the release
/// is the same.
async fn make_way(pool: &PgPool, item: Uuid, client: Uuid, title: &str) -> Result<bool, Error> {
    let failed = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id,title FROM downloads WHERE status='failed' AND download_client_id=$2 AND external_id IS NOT NULL
    AND coalesce(episode_id,movie_id,album_id,book_id)=$1 AND error_message ~* $3
    ORDER BY coalesce(updated_at,created_at) DESC",
    )
    .bind(item)
    .bind(client)
    .bind(STORAGE)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let same = failed
        .iter()
        .find(|(_, name)| normalize(name) == normalize(title));
    let Some((id, _)) = same.or(failed.first()) else {
        return Ok(false);
    };
    let again = same.is_some();
    // Nothing was sent yet, so no error here is an uncertain handoff.
    recovery::make_way(pool, *id, again)
        .await
        .map(|()| again)
        .map_err(|(_, body)| (StatusCode::CONFLICT, body))
}

impl Check {
    fn item_id(&self) -> Uuid {
        self.row.2
    }
    fn upgrade(&self) -> bool {
        self.row.5.is_some()
    }
    fn route(&self) -> Route {
        Route {
            id: self.row.1,
            episode: (self.row.0 == "tvshows").then_some(self.item_id()),
            number: None,
            requested: !self.upgrade(),
        }
    }
    fn section(&self) -> Result<Section, Error> {
        serde_json::from_value(json!(self.row.0)).map_err(|_| stale())
    }
    fn log(&self, phase: &str, data: &Value) -> Value {
        json!({"attempt":self.attempt,"itemId":self.item_id(),"parentId":self.row.1,"section":self.row.0,
      "title":self.row.3,"upgrade":self.upgrade(),"phase":phase,"release":data["release"]["title"],
      "score":data["release"]["score"],"quality":data["release"]["quality"]["name"],"client":data["client"]["name"],
      "profile":data["profile"],"skipped":data["skipped"],"skippedIndexers":data["skippedIndexers"],"message":data["message"]})
    }
    async fn save(&self, pool: &PgPool, phase: &str, data: &Value) -> Result<(), Error> {
        let rows=sqlx::query("UPDATE app_settings SET value=$2,updated_at=now() WHERE key=$1 AND value->>'attempt'=$3")
        .bind(key(self.item_id())).bind(self.log(phase,data)).bind(self.attempt.to_string())
        .execute(pool).await.map_err(db)?;
        if rows.rows_affected() != 1 {
            return Err(stale());
        }
        Ok(())
    }
    // Called with the release and target locks held, immediately before dispatch.
    pub(super) async fn recheck(
        &self,
        conn: &mut PgConnection,
        scope: Scope,
        title: &str,
    ) -> Result<(), Error> {
        let mut config = settings(conn).await?;
        if let Some(user) = self.on_request {
            config = config.on_request(user);
        }
        if config.revision != self.revision
            || !sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM app_settings s JOIN users u ON u.id=$3 AND u.is_admin
        WHERE s.key=$1 AND s.value->>'attempt'=$2 AND s.value->>'phase'='sending' FOR SHARE)",
            )
            .bind(key(self.item_id()))
            .bind(self.attempt.to_string())
            .bind(config.owner)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?
            || candidate(conn, &config, Some(self.item_id()), Some(self.attempt))
                .await?
                .as_ref()
                != Some(&self.row)
            || failed_titles(conn, scope)
                .await?
                .contains(&normalize(title))
        {
            return Err(stale());
        }
        Ok(())
    }
}

// Only exact normalized catalog identities qualify. Prefer manual review over
// guessing when an alias, sequel, pack, year or episode marker is ambiguous.
fn identifies(query: &str, title: &str, section: Section) -> bool {
    let normalized = normalize(title);
    let query = normalize(query);
    let Some(rest) = normalized.strip_prefix(&(query + " ")) else {
        return false;
    };
    let next = rest.split_whitespace().next().unwrap_or_default();
    match section {
        Section::Tvshows | Section::Movies => {
            matches!(
                next,
                "1080p"
                    | "720p"
                    | "2160p"
                    | "uhd"
                    | "4k"
                    | "bluray"
                    | "blu"
                    | "web"
                    | "webdl"
                    | "webrip"
                    | "hdtv"
                    | "dvd"
                    | "proper"
                    | "repack"
                    | "amzn"
                    | "nf"
                    | "atvp"
                    | "dsnp"
                    | "remux"
            ) && !rest.split_whitespace().any(|s| {
                s.strip_prefix('s')
                    .is_some_and(|num| num.starts_with(|c: char| c.is_ascii_digit()))
                    || matches!(s, "pack" | "collection" | "complete" | "extras")
            })
        }
        Section::Albums => {
            matches!(
                next,
                "flac"
                    | "alac"
                    | "wav"
                    | "mp3"
                    | "aac"
                    | "ogg"
                    | "web"
                    | "cd"
                    | "vinyl"
                    | "lossless"
            ) || next
                .parse::<u16>()
                .is_ok_and(|n| (1900..=2100).contains(&n))
        }
        Section::Books => matches!(next, "epub" | "pdf" | "mobi" | "azw3" | "cbz" | "cbr"),
    }
}

pub(super) struct Guard {
    identity: Option<Identity>,
    section: Section,
    failed: HashSet<String>,
    upgrade: Option<(i64, usize)>,
    order: Vec<u64>,
}

const VIDEO: [&str; 9] = [
    "Bluray 2160p",
    "Bluray 1080p",
    "Bluray 720p",
    "Web 2160p",
    "Web 1080p",
    "Web 720p",
    "HDTV 1080p",
    "HDTV 720p",
    "DVD",
];
fn quality_order(items: &Value) -> Vec<u64> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["id"].as_u64())
        .collect()
}
/// The position of a file's quality, when the profile places it after the cutoff.
fn below_cutoff(order: &[u64], quality: &Value, cutoff: i32) -> Option<usize> {
    let stop = order.iter().position(|&id| id == cutoff as u64)?;
    rank_of(order, quality).filter(|&rank| rank > stop)
}
fn rank_of(order: &[u64], quality: &Value) -> Option<usize> {
    let id = VIDEO.iter().position(|&s| quality == s)? as u64 + 1;
    order.iter().position(|&i| i == id)
}

impl Guard {
    /// The checks for a title without a file to compare against.
    pub(super) async fn missing(pool: &PgPool, ctx: &Context) -> Result<Self, Error> {
        Ok(Self {
            identity: ctx.identity.clone(),
            section: ctx.scope.item.section,
            failed: failed_titles(&mut *pool.acquire().await.map_err(db)?, ctx.scope).await?,
            upgrade: None,
            order: Vec::new(),
        })
    }
    pub(super) async fn load(pool: &PgPool, ctx: &Context, check: &Check) -> Result<Self, Error> {
        if ctx.profile_id != Some(check.row.4) {
            return Err(stale());
        }
        let section = ctx.scope.item.section;
        let order = quality_order(&ctx.profile["items"]);
        let upgrade = if let (Some(baseline), Some(cutoff)) = (&check.row.6, check.row.7) {
            let current = hamster_formats::evaluate_release(
                baseline,
                section.media_type(),
                0,
                &ctx.profile,
                &ctx.formats,
            );
            match below_cutoff(&order, &current["quality"]["name"], cutoff) {
                Some(rank) => Some((current["score"].as_i64().ok_or_else(stale)?, rank)),
                None => {
                    return Err(error(
                        StatusCode::CONFLICT,
                        "Already at cutoff or current quality is unknown.",
                    ));
                }
            }
        } else {
            None
        };
        let failed = failed_titles(&mut *pool.acquire().await.map_err(db)?, ctx.scope).await?;
        Ok(Self {
            identity: ctx.identity.clone(),
            section,
            failed,
            upgrade,
            order,
        })
    }
    pub(super) fn rejection(&self, query: &str, row: &Value) -> Option<&'static str> {
        let name = row["title"].as_str().unwrap_or_default();
        if self.failed.contains(&normalize(name)) {
            return Some("Failed recently");
        }
        if row["accepted"] != true {
            return Some("Profile or title mismatch");
        }
        // Shows also use the standard numbering. Other formats need their own match.
        let named = self.identity.as_ref().is_some_and(|i| i.matches(name));
        if !named
            && (!matches!(self.identity, None | Some(Identity::Anime(_)))
                || !identifies(query, name, self.section))
        {
            return Some("Identity needs review");
        }
        // Issues and audiobooks rarely name a file format.
        let format = matches!(
            self.identity,
            Some(Identity::Issue { .. } | Identity::Audiobook { .. })
        );
        if (row["quality"]["name"].is_null() && !format)
            || row["quality"]["isJunkSource"] == true
            || !row["size"].as_i64().is_some_and(|s| s > 0)
        {
            return Some("Unknown quality, unsafe source or missing size");
        }
        if let Some((score, rank)) = self.upgrade
            && (rank_of(&self.order, &row["quality"]["name"]).is_none_or(|r| r >= rank)
                || row["score"].as_i64().is_none_or(|s| s <= score))
        {
            return Some("No improvement over existing file");
        }
        None
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Inspect {
    item_id: Option<Uuid>,
}

async fn preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(req): Json<Inspect>,
) -> Response {
    inspect(&pool, Trigger::Preview(user), req.item_id).await
}

#[derive(Clone)]
enum Trigger {
    /// The background loop, limited to libraries with automation on.
    Schedule,
    /// Automation settings, also limited to those libraries.
    Preview(User),
    /// One title from the Missing page. Shows a match for confirmation.
    Search(User),
    /// Several titles from the Missing page. Follows the library mode.
    Batch(User),
}

async fn inspect(pool: &PgPool, trigger: Trigger, item: Option<Uuid>) -> Response {
    let scheduled = matches!(trigger, Trigger::Schedule);
    let mut tx = pool.begin().await.map_err(db)?;
    if matches!(trigger, Trigger::Search(_) | Trigger::Batch(_)) {
        // Held only while a title is chosen. Wait instead of dropping the request.
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended('hamster.searchAutomation', 2))",
        )
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    } else if !sqlx::query_scalar::<_, bool>(
        "SELECT pg_try_advisory_xact_lock(hashtextextended('hamster.searchAutomation', 2))",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?
    {
        return Err(error(StatusCode::CONFLICT, "Another check is starting."));
    }
    let mut config = settings(&mut tx).await?;
    let rules = config.rules.clone();
    let (actor, on_request) = match trigger.clone() {
        Trigger::Schedule => (None, None),
        Trigger::Preview(user) => (Some(user), None),
        Trigger::Search(user) | Trigger::Batch(user) => {
            config = config.on_request(user.id);
            let id = user.id;
            (Some(user), Some(id))
        }
    };
    let none = || {
        Ok(Json(
            json!({"found":false,"message":"No eligible title. Check requests, library modes and quality profiles, or wait for the next retry."}),
        ))
    };
    if config.rules.values().all(|r| r.mode == Mode::Manual) {
        return none();
    }
    if scheduled && sqlx::query_scalar::<_,bool>(
    "SELECT EXISTS(SELECT FROM app_settings WHERE key LIKE 'searchAttempt:%' AND updated_at > now()-interval '55 seconds')")
    .fetch_one(&mut *tx).await.map_err(db)? {return none()}
    let Some(row) = candidate(&mut tx, &config, item, None).await? else {
        return none();
    };
    let rule = rules.get(&row.0).copied().unwrap_or_default();
    let unattended = rule.mode == Mode::Automatic
        && (row.5.is_none() || rule.upgrades)
        && matches!(trigger, Trigger::Schedule | Trigger::Batch(_));
    let check = Check {
        on_request,
        revision: config.revision,
        attempt: Uuid::new_v4(),
        row,
    };
    let user = if let Some(user) = actor {
        user
    } else {
        let owner = sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE id=$1 AND is_admin")
            .bind(config.owner)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?
            .ok_or_else(stale)?;
        User {
            id: owner,
            full_name: None,
            email: String::new(),
            is_admin: true,
        }
    };
    let checked = sqlx::query(
        "INSERT INTO app_settings(key,value,created_at,updated_at) VALUES($1,$2,now(),now())
 ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()
 WHERE app_settings.value->>'phase' NOT IN ('sending','hold') AND
  (app_settings.value->>'phase'<>'checking' OR app_settings.updated_at<now()-interval '5 minutes')",
    )
    .bind(key(check.item_id()))
    .bind(check.log("checking", &Value::Null))
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if checked.rows_affected() != 1 {
        return Err(error(StatusCode::CONFLICT, "Already checking this title."));
    }
    tx.commit().await.map_err(db)?;

    let req = Request {
        quality_profile_id: None,
        download_client_id: None,
        confirm_token: None,
        unattended: false,
        skip_paused: false,
        automation: Some(check.clone()),
    };
    let result = run(
        pool.clone(),
        user.clone(),
        check.section()?,
        check.route(),
        req,
        check.upgrade(),
    )
    .await;
    let mut data = match result {
        Ok((_, Json(data))) => data,
        Err((_, Json(reason))) => json!({"found":false,"message":reason["error"]}),
    };
    if data["found"] == false
        && data["sources"].as_u64().is_some_and(|sources| {
            sources == data["skippedIndexers"].as_array().map_or(0, Vec::len) as u64
        })
    {
        data = json!({"found":false,"message":UNANSWERED});
    }
    data["title"] = json!(check.row.3);
    data["upgrade"] = json!(check.upgrade());
    check
        .save(
            pool,
            if data["found"] == true {
                "suggested"
            } else {
                "skipped"
            },
            &data,
        )
        .await?;
    if unattended && data["found"] == true {
        let token = serde_json::from_value(data["confirmToken"].clone()).map_err(|_| stale())?;
        if hamster_jobs::monitor_status()["paused"] != true {
            return dispatch_checked(pool, user, token, true).await;
        }
    }
    Ok(Json(data))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Confirm {
    confirm_token: Uuid,
}

async fn confirm(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(req): Json<Confirm>,
) -> Response {
    dispatch_checked(&pool, user, req.confirm_token, false).await
}

async fn dispatch_checked(pool: &PgPool, user: User, token: Uuid, unattended: bool) -> Response {
    let (check, client, title) = CACHE
        .lock()
        .map_err(|_| stale())?
        .iter()
        .find(|t| t.token == token && t.user == user.id && t.live())
        .and_then(|t| {
            let plan = t.plan.as_ref()?;
            Some((plan.automation.clone()?, plan.client, t.title.clone()))
        })
        .ok_or_else(stale)?;
    // Persist intent before network I/O. A crash or uncertain handoff must never
    // trigger another automatic send. Only an administrator can release the hold.
    let changed = sqlx::query_scalar::<_, Value>(
        "UPDATE app_settings SET value=value||'{\"phase\":\"sending\"}'::jsonb,updated_at=now()
  WHERE key=$1 AND value->>'attempt'=$2 AND value->>'phase'='suggested'
  AND coalesce((SELECT value->>'revision' FROM app_settings WHERE key=$3),$5)=$4 RETURNING value",
    )
    .bind(key(check.item_id()))
    .bind(check.attempt.to_string())
    .bind(CONFIG)
    .bind(check.revision.to_string())
    .bind(Uuid::nil().to_string())
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(stale)?;
    // Looked up after 'sending' is stored. A pause is stored before it looks for 'sending',
    // so one of the two always sees the other.
    if unattended && pause::active(pool, check.item_id()).await? {
        let data = json!({"found":false,"paused":true,"message":pause::SKIPPED});
        check.save(pool, "skipped", &data).await?;
        return Ok(Json(data));
    }
    let req = Request {
        quality_profile_id: None,
        download_client_id: None,
        confirm_token: Some(token),
        unattended: false,
        skip_paused: false,
        automation: Some(check.clone()),
    };
    let section = check.section()?;
    let result = match make_way(pool, check.item_id(), client, &title).await {
        Ok(again) => {
            if let Ok(mut tickets) = CACHE.lock()
                && let Some(ticket) = tickets.iter_mut().find(|t| t.token == token)
                && let Some(plan) = ticket.plan.as_mut()
            {
                plan.again = again;
            }
            let upgrade = check.upgrade();
            run(pool.clone(), user, section, check.route(), req, upgrade).await
        }
        Err(e) => Err(e),
    };
    let (phase, msg) = match &result {
        Ok(_) => ("queued", Value::Null),
        Err((code, Json(reason))) if code.is_client_error() => ("skipped", reason["error"].clone()),
        Err((_, Json(reason))) => ("hold", reason["error"].clone()),
    };
    let mut log = changed;
    log["phase"] = json!(phase);
    log["message"] = msg;
    sqlx::query(
        "UPDATE app_settings SET value=$2,updated_at=now() WHERE key=$1 AND value->>'attempt'=$3",
    )
    .bind(key(check.item_id()))
    .bind(log)
    .bind(check.attempt.to_string())
    .execute(pool)
    .await
    .map_err(db)?;
    result.map(|(_, data)| data)
}

/// Spawn only alongside the writable download monitor.
pub async fn run_automation(pool: PgPool) {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        if pool.is_closed() {
            return;
        }
        if let Err(e) = pause::sweep(&pool).await {
            eprintln!("Hamster could not clear old retry pauses ({e})");
        }
        if hamster_jobs::monitor_status()["paused"] == true {
            continue;
        }
        if let Err((code, _)) = replace::retry_next(&pool).await {
            eprintln!("Hamster could not retry a download ({code})");
        }
        if let Err((code, _)) = inspect(&pool, Trigger::Schedule, None).await {
            eprintln!("Hamster automation check did not finish ({code})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_unambiguous_identity() {
        assert!(identifies(
            "River 2024",
            "River.2024.1080p.WEB",
            Section::Movies
        ));
        assert!(!identifies(
            "River 2024",
            "River.2024.Part.Two.WEB.1080p",
            Section::Movies
        ));
        assert!(!identifies(
            "River 2024",
            "River.1999.1080p.WEB",
            Section::Movies
        ));
        assert!(!identifies(
            "River S01E02",
            "River.S01E02-E03.720p.WEB",
            Section::Tvshows
        ));
        assert!(identifies(
            "River S01E02",
            "River.S01E02.720p.WEB",
            Section::Tvshows
        ));
        assert!(!identifies(
            "Jane Doe River",
            "John Smith River.epub",
            Section::Books
        ));
        assert!(identifies(
            "John Smith River",
            "John.Smith.River.epub",
            Section::Books
        ));
        assert!(identifies(
            "Jane Doe River",
            "Jane-Doe_River_FLAC",
            Section::Albums
        ));
    }
}

/// Empty copies of the tables a check touches, visible to one connection. Keep
/// the guard: checks share a database lock, a queue and the current run.
#[cfg(test)]
pub(super) async fn temporary_library() -> Result<(PgPool, impl Drop), sqlx::Error> {
    let serial = crate::SERIAL.lock().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql("SET search_path TO pg_temp,pg_catalog;")
        .execute(&pool)
        .await?;
    for table in [
        "app_settings",
        "users",
        "movies",
        "movie_files",
        "episodes",
        "episode_files",
        "tv_shows",
        "books",
        "authors",
        "book_files",
        "albums",
        "artists",
        "tracks",
        "track_files",
        "quality_profiles",
        "quality_profile_custom_formats",
        "custom_formats",
        "indexers",
        "prowlarr_configs",
        "downloads",
        "download_clients",
        "history",
        "blacklisted_releases",
        "webhooks",
        "webhook_history",
        "notification_providers",
        "notification_history",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING ALL)"
        ))
        .execute(&pool)
        .await?;
    }
    Ok((pool, serial))
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn scheduler_respects_consent_history_and_upgrade_cutoff() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    let mock=Router::new().route("/api",get(||async{r#"<rss><channel>
 <item><title>River.2024.1080p.WEB</title><enclosure length="123" url="/file?apikey=private"/></item>
 <item><title>River.2024.720p.WEB</title><enclosure length="123" url="/file?apikey=private"/></item>
 <item><title>River.2024.1080p.WEB-x265</title><enclosure length="123" url="/file?apikey=private"/></item>
 </channel></rss>"#}).post(||async{Json(json!({"status":true,"nzo_ids":["receipt"]}))})).route("/file",get(||async{"<nzb/>"}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    sqlx::query(
        "INSERT INTO indexers(name,type,settings,created_at) VALUES('Source','newznab',$1,now())",
    )
    .bind(json!({"baseUrl":format!("http://{addr}"),"apiKey":"private"}))
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO download_clients(name,type,settings,created_at) VALUES('Client','sabnzbd',$1,now())").bind(json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"private"})).execute(&pool).await?;
    let user = User {
        id: Uuid::new_v4(),
        email: String::new(),
        full_name: None,
        is_admin: true,
    };
    sqlx::query("INSERT INTO users(id,email,password,is_admin,created_at) VALUES($1,'admin@test','none',true,now())").bind(user.id).execute(&pool).await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('HD','movies',5,'[{\"id\":5,\"allowed\":true},{\"id\":6,\"allowed\":true}]',now());
 INSERT INTO movies(title,year,quality_profile_id,requested,created_at) SELECT 'River',2024,id,true,now() FROM quality_profiles;").execute(&pool).await?;
    let schedule = || inspect(&pool, Trigger::Schedule, None);
    assert_eq!(schedule().await.unwrap().0["found"], false);
    let save = |revision, mode, confirm_automatic| {
        configure(
            State(pool.clone()),
            Extension(user.clone()),
            Json(Change {
                revision,
                rules: LIBRARIES
                    .iter()
                    .map(|(key, _)| {
                        (
                            key.to_string(),
                            if *key == "movies" {
                                Rule {
                                    mode,
                                    upgrades: true,
                                }
                            } else {
                                Rule::default()
                            },
                        )
                    })
                    .collect(),
                confirm_automatic,
            }),
        )
    };
    assert!(save(Uuid::nil(), Mode::Automatic, false).await.is_err());
    let saved = save(Uuid::nil(), Mode::Assisted, false).await.unwrap().0;
    let first = schedule().await.unwrap().0;
    assert_eq!(first["found"], true, "{first}");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM downloads")
            .fetch_one(&pool)
            .await?,
        0
    );
    let token = serde_json::from_value(first["confirmToken"].clone()).unwrap();
    let _ = save(
        serde_json::from_value(saved["revision"].clone()).unwrap(),
        Mode::Automatic,
        true,
    )
    .await
    .unwrap();
    assert!(
        dispatch_checked(&pool, user.clone(), token, false)
            .await
            .is_err()
    );
    let age = || {
        sqlx::query("UPDATE app_settings SET updated_at=now()-interval '2 days' WHERE key LIKE 'searchAttempt:%'").execute(&pool)
    };
    age().await?;
    let grabbed = schedule().await.unwrap().0;
    assert_eq!(grabbed["grabbed"], true, "{grabbed}");
    assert_eq!(schedule().await.unwrap().0["found"], false);
    sqlx::query("UPDATE downloads SET status='failed'")
        .execute(&pool)
        .await?;
    age().await?;
    let retry = schedule().await.unwrap().0;
    assert_eq!(retry["grabbed"], true, "{retry}");
    assert_ne!(retry["title"], grabbed["title"]);
    sqlx::raw_sql("UPDATE downloads SET status='failed',updated_at=now()-interval '31 days';
 UPDATE movies SET has_file=true,requested=false,monitored=true;
 INSERT INTO movie_files(movie_id,relative_path,quality,size_bytes,created_at) SELECT id,'file.mkv','Web 1080p',400,now() FROM movies;").execute(&pool).await?;
    age().await?;
    let skipped = schedule().await.unwrap().0;
    assert_eq!(skipped["found"], false, "{skipped}");
    sqlx::query("UPDATE movie_files SET quality='Web 720p'")
        .execute(&pool)
        .await?;
    age().await?;
    let upgrade = schedule().await.unwrap().0;
    assert_eq!(upgrade["grabbed"], true, "{upgrade}");
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT nzb_info->>'manualImportOnly' FROM downloads WHERE status='queued'"
        )
        .fetch_one(&pool)
        .await?,
        "true"
    );
    assert!(
        !status(State(pool.clone()))
            .await
            .unwrap()
            .0
            .to_string()
            .contains("private")
    );
    task.abort();
    Ok(())
}
