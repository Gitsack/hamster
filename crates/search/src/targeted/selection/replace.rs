//! Replaces a bad release: block it, take it out of the client and grab the next best one.
//! `block_release` and `grab_next` also work without a download, for example after someone
//! reports a bad file. Nothing here reads or changes library files.
use super::*;
use hamster_jobs::recovery::{self, Claim, Recovery, Removal};

pub(crate) fn router() -> Router<PgPool> {
    Router::new()
        .route("/queue/{id}/replace", post(replace))
        .route("/automation/recovery", get(show).put(save))
}

/// The one library item a release belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Subject {
    Movie(Uuid),
    Episode { show: Uuid, id: Uuid },
    Album(Uuid),
    Book(Uuid),
}
impl Subject {
    fn scope(self) -> Scope {
        let (section, id, episode) = match self {
            Self::Movie(id) => (Section::Movies, id, None),
            Self::Episode { show, id } => (Section::Tvshows, show, Some(id)),
            Self::Album(id) => (Section::Albums, id, None),
            Self::Book(id) => (Section::Books, id, None),
        };
        Scope {
            item: Target { section, id },
            episode,
        }
    }
    fn item(self) -> Uuid {
        match self {
            Self::Movie(id) | Self::Album(id) | Self::Book(id) | Self::Episode { id, .. } => id,
        }
    }
    fn of(claim: &Claim) -> Option<Self> {
        claim
            .movie_id
            .map(Self::Movie)
            .or_else(|| {
                Some(Self::Episode {
                    show: claim.tv_show_id?,
                    id: claim.episode_id?,
                })
            })
            .or(claim.album_id.map(Self::Album))
            .or(claim.book_id.map(Self::Book))
    }
}

/// How long a blocked release stays blocked. Administrators can lift it in Review.
const BLOCK_DAYS: i32 = 90;

/// Every search and grab skips a blocked title. Blocking it again only extends the block.
pub async fn block_release(
    conn: &mut PgConnection,
    subject: Option<Subject>,
    title: &str,
    indexer: Option<&str>,
    failure_type: &str,
    reason: &str,
) -> Result<(), sqlx::Error> {
    let (movie, episode, album, book) = match subject {
        Some(Subject::Movie(id)) => (Some(id), None, None, None),
        Some(Subject::Episode { id, .. }) => (None, Some(id), None, None),
        Some(Subject::Album(id)) => (None, None, Some(id), None),
        Some(Subject::Book(id)) => (None, None, None, Some(id)),
        None => (None, None, None, None),
    };
    sqlx::query(
        "WITH extended AS (UPDATE blacklisted_releases SET expires_at=greatest(expires_at,now()+make_interval(days=>$9)),updated_at=now()
           WHERE lower(title)=lower($1) RETURNING 1)
         INSERT INTO blacklisted_releases(guid,indexer,title,failure_type,reason,movie_id,episode_id,album_id,book_id,blacklisted_at,expires_at,created_at)
         SELECT '',$2,$1,$3,$4,$5,$6,$7,$8,now(),now()+make_interval(days=>$9),now() WHERE NOT EXISTS(SELECT FROM extended)",
    )
    .bind(title)
    .bind(indexer.unwrap_or("Unknown"))
    .bind(failure_type)
    .bind(reason)
    .bind(movie)
    .bind(episode)
    .bind(album)
    .bind(book)
    .bind(BLOCK_DAYS)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug)]
pub enum Next {
    Grabbed {
        download: Uuid,
        title: String,
        indexer: String,
        client: String,
        /// The item has a file, so the new copy waits in Imports.
        review: bool,
    },
    /// Indexers answered, but nothing qualifies.
    None(String),
    /// The search or grab did not finish.
    Unavailable(String),
    /// The client may or may not have the release. Never send another one unasked.
    Unconfirmed(String),
}

/// Grabs the best release that passes the profile, blocklist, failure history and title
/// checks of an unattended search, because nobody previews this one.
pub async fn grab_next(pool: &PgPool, user: &User, subject: Subject) -> Next {
    match find_and_send(pool, user, subject).await {
        Ok(next) => next,
        Err((code, Json(body))) => {
            let text = body["error"]
                .as_str()
                .unwrap_or("The search did not finish.")
                .to_owned();
            if code.is_server_error() {
                Next::Unconfirmed(text)
            } else {
                Next::Unavailable(text)
            }
        }
    }
}

async fn find_and_send(pool: &PgPool, user: &User, subject: Subject) -> Result<Next, Error> {
    let scope = subject.scope();
    let review = check_file(&mut *pool.acquire().await.map_err(db)?, scope, true)
        .await
        .is_ok();
    let route = Route {
        id: scope.item.id,
        episode: scope.episode,
        number: None,
        requested: false,
    };
    let ask = async |confirm_token| {
        let req = Request {
            automation: None,
            unattended: true,
            skip_paused: false,
            download_client_id: None,
            quality_profile_id: None,
            confirm_token,
        };
        let section = scope.item.section;
        run(pool.clone(), user.clone(), section, route, req, review).await
    };
    // Nothing was sent yet, so a server error here is never an uncertain handoff.
    let found = match ask(None).await {
        Ok((_, Json(found))) => found,
        Err((_, Json(body))) => {
            return Ok(Next::Unavailable(
                body["error"]
                    .as_str()
                    .unwrap_or("The search did not finish.")
                    .into(),
            ));
        }
    };
    if found["found"] != true {
        return Ok(nothing(&found));
    }
    let token = serde_json::from_value(found["confirmToken"].clone()).map_err(|_| stale())?;
    let (_, Json(sent)) = ask(Some(token)).await?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    Ok(Next::Grabbed {
        download: serde_json::from_value(sent["id"].clone()).map_err(|_| stale())?,
        title: text(&sent["title"]),
        indexer: text(&found["release"]["indexer"]),
        client: text(&found["client"]["name"]),
        review,
    })
}

const NO_INDEXER: &str = "No indexer is set up.";
const SILENT: &str = "No indexer answered.";

/// Nothing was sent, and why. Ends with what the person can do in Activity.
fn unsent(why: &str) -> String {
    let step = match why {
        NO_INDEXER => "Add one, then look again.",
        SILENT => "Check your indexers, then look again.",
        _ => "You can look again.",
    };
    let why = why.trim_end_matches('.');
    if why.contains(". ") {
        format!("Nothing was sent: {why}. {step}")
    } else {
        format!("{why}, so nothing was sent. {step}")
    }
}

fn nothing(found: &Value) -> Next {
    let silent = found["skippedIndexers"].as_array().map_or(0, Vec::len) as u64;
    match found["sources"].as_u64() {
        Some(0) => return Next::Unavailable(NO_INDEXER.into()),
        Some(sources) if sources == silent => {
            return Next::Unavailable(SILENT.into());
        }
        _ => {}
    }
    let skipped = found["skipped"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(reason, n)| format!("{n} × {}", reason.to_lowercase()))
        .collect::<Vec<_>>();
    Next::None(if skipped.is_empty() {
        "The indexers offer no other release.".into()
    } else {
        format!("No other release qualifies ({}).", skipped.join(", "))
    })
}

async fn replace(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, Error> {
    if !user.is_admin {
        return Err(error(StatusCode::FORBIDDEN, "Administrator required"));
    }
    // Finish what was started even if the browser disconnects.
    tokio::spawn(async move { replace_download(&pool, &user, id, false).await })
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Check Activity before trying again.",
            )
        })?
        .map(Json)
}

/// Blocks the release of a failed or stalled download, removes it from its client and
/// grabs the next best one. One attempt at a time per download.
pub async fn replace_download(
    pool: &PgPool,
    user: &User,
    id: Uuid,
    automatic: bool,
) -> Result<Value, Error> {
    let mut claim = recovery::claim(pool, id).await?;
    // The same order as in a scheduled check: claim first, then look for a pause.
    if automatic && let Some(item) = Subject::of(&claim).map(Subject::item) {
        let paused = automation::pause::active(pool, item).await;
        if !matches!(paused, Ok(false)) {
            recovery::release(pool, id).await;
            return paused.map(|_| json!({"outcome":"paused"}));
        }
    }
    let result = attempt(pool, user, &mut claim, automatic).await;
    if let Err((_, Json(body))) = &result {
        // Nobody sees the error of an automatic attempt, so leave it on the row.
        let state = json!({"outcome":"kept","message":body["error"],"automatic":true,"at":now()});
        if !automatic || recovery::settle(pool, id, state, false).await.is_err() {
            recovery::release(pool, id).await;
        }
    }
    result
}

async fn attempt(
    pool: &PgPool,
    user: &User,
    claim: &mut Claim,
    automatic: bool,
) -> Result<Value, Error> {
    let kind = if claim.stalled { "stalled" } else { "failed" };
    let removal = recovery::withdraw(pool, claim, automatic).await?;
    let reason = claim
        .reason
        .clone()
        .unwrap_or_else(|| "No failure reason was recorded.".into());
    let subject = Subject::of(claim);
    block_release(
        &mut *pool.acquire().await.map_err(db)?,
        subject,
        &claim.title,
        claim.indexer.as_deref(),
        kind,
        &reason,
    )
    .await
    .map_err(db)?;
    let next = match subject {
        Some(subject) => grab_next(pool, user, subject).await,
        None => Next::None(
            "This download is not linked to a single title, so pick a replacement yourself.".into(),
        ),
    };
    let client = claim.client.as_deref().unwrap_or("the client");
    let blocked = match removal {
        Removal::Removed => format!("Release blocked and removed from {client}."),
        Removal::Paused => {
            format!("Release blocked and paused in {client}. Don't resume it there.")
        }
        Removal::Kept => {
            format!("Release blocked. The failed job stays in the history of {client}.")
        }
        Removal::Missing => format!("Release blocked. {client} no longer had it."),
        Removal::Unchecked => {
            "Release blocked. Its download client is no longer set up, so an old job may remain there."
                .into()
        }
        Removal::Nothing => "Release blocked.".into(),
    };
    let (outcome, message) = match &next {
        Next::Grabbed { title, review, .. } => (
            "grabbed",
            format!(
                "{blocked} Now getting {title}.{}",
                if *review {
                    " Your current file stays. Review the new copy in Imports."
                } else {
                    ""
                }
            ),
        ),
        Next::None(why) if subject.is_none() => ("none", format!("{blocked} {why}")),
        Next::None(why) => (
            "none",
            format!("{blocked} {why} You can choose a release yourself or look again later."),
        ),
        Next::Unavailable(why) => ("unavailable", format!("{blocked} {}", unsent(why))),
        Next::Unconfirmed(why) => (
            "unconfirmed",
            format!("{blocked} The replacement is uncertain: {why}"),
        ),
    };
    record(pool, claim, &next, &message, &reason, automatic)
        .await
        .map_err(db)?;
    let state = json!({"outcome":outcome,"message":message,"automatic":automatic,"at":now()});
    recovery::settle(pool, claim.id, state, outcome == "grabbed")
        .await
        .map_err(db)?;
    let grabbed = match next {
        Next::Grabbed {
            download, title, ..
        } => json!({"id":download,"title":title}),
        _ => Value::Null,
    };
    Ok(json!({"outcome":outcome,"message":message,"release":grabbed}))
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// One History entry per attempt, on the new download when there is one.
async fn record(
    pool: &PgPool,
    claim: &Claim,
    next: &Next,
    message: &str,
    reason: &str,
    automatic: bool,
) -> Result<(), sqlx::Error> {
    let (event, download, data) = match next {
        Next::Grabbed {
            download,
            indexer,
            client,
            ..
        } => (
            "grabbed",
            *download,
            json!({"indexer":indexer,"client":client,"replaces":claim.title,"reason":reason,"automatic":automatic}),
        ),
        _ => (
            "download_failed",
            claim.id,
            json!({"retry":true,"error":message,"reason":reason,"automatic":automatic}),
        ),
    };
    sqlx::query("INSERT INTO history(event_type,source_title,download_id,movie_id,tv_show_id,episode_id,album_id,book_id,data,created_at)
        SELECT $1,title,id,movie_id,tv_show_id,episode_id,album_id,book_id,$3,now() FROM downloads WHERE id=$2")
        .bind(event).bind(download).bind(data).execute(pool).await?;
    Ok(())
}

async fn show(State(pool): State<PgPool>) -> Result<Json<Value>, Error> {
    Ok(Json(public(&Recovery::load(&pool).await.map_err(db)?)))
}
fn public(config: &Recovery) -> Value {
    json!({"stallMinutes":config.stall_minutes,"autoRetry":config.auto_retry,
        "maxAttempts":config.max_attempts,"delayMinutes":config.delay_minutes})
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    stall_minutes: u32,
    auto_retry: bool,
    max_attempts: u32,
    delay_minutes: u32,
}
async fn save(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(change): Json<Change>,
) -> Result<Json<Value>, Error> {
    if !(change.stall_minutes == 0 || (15..=10080).contains(&change.stall_minutes))
        || !(1..=10).contains(&change.max_attempts)
        || !(5..=1440).contains(&change.delay_minutes)
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Use 15 minutes to 7 days for stalls, 1 to 10 attempts and a wait of 5 minutes to 24 hours.",
        ));
    }
    let old = Recovery::load(&pool).await.map_err(db)?;
    let config = Recovery {
        stall_minutes: change.stall_minutes,
        auto_retry: change.auto_retry,
        max_attempts: change.max_attempts,
        delay_minutes: change.delay_minutes,
        owner: change.auto_retry.then_some(user.id),
        // Only failures from now on. Switching it on must not work through old ones.
        enabled_at: change
            .auto_retry
            .then(|| old.enabled_at.unwrap_or_else(now)),
    };
    sqlx::query("INSERT INTO app_settings(key,value,created_at,updated_at) VALUES($1,$2,now(),now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()")
        .bind(recovery::CONFIG).bind(json!(config)).execute(&pool).await.map_err(db)?;
    Ok(Json(public(&config)))
}

/// At most one automatic attempt per call. The caller runs once a minute.
pub(crate) async fn retry_next(pool: &PgPool) -> Result<Option<Value>, Error> {
    let config = Recovery::load(pool).await.map_err(db)?;
    let Some(id) = recovery::due(pool, &config).await.map_err(db)? else {
        return Ok(None);
    };
    let owner = sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE id=$1 AND is_admin")
        .bind(config.owner)
        .fetch_optional(pool)
        .await
        .map_err(db)?;
    let Some(owner) = owner else {
        return Ok(None);
    };
    let user = User {
        id: owner,
        full_name: None,
        email: String::new(),
        is_admin: true,
    };
    replace_download(pool, &user, id, true).await.map(Some)
}

#[cfg(test)]
mod tests;
