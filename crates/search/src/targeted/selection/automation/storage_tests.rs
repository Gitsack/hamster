//! What Automatic does when the download client loses its disk.
use super::*;
use axum::body::Bytes;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const DISK: &str = "Unpacking failed, write error or disk is full?";
pub(super) const ONE: &str = "River.2024.1080p.WEB-ONE";

pub(super) const KINDS: [&str; 5] = ["sabnzbd", "nzbget", "transmission", "deluge", "qbittorrent"];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Job {
    id: String,
    /// What was sent: the same for the same release.
    content: String,
    name: String,
    /// Downloading, Checking, Paused, Failed, Completed or Skipped.
    state: &'static str,
    /// Stopped by a person. qBittorrent remembers this next to an error, across restarts.
    stopped: bool,
}

/// Follows the source code of each client where it decides about duplicates.
#[derive(Default)]
pub(super) struct Client {
    jobs: Mutex<Vec<Job>>,
    /// Downloads that really started.
    sent: Mutex<usize>,
    removed: Mutex<usize>,
    /// qBittorrent's log.
    log: Mutex<Vec<Value>>,
    down: AtomicBool,
    /// qBittorrent before 5.0 says "paused" instead of "stopped".
    old: AtomicBool,
    /// The indexer no longer lists the best release.
    pub(super) gone: AtomicBool,
}
impl Client {
    /// A client without any job.
    pub(super) fn clear(&self) {
        self.jobs.lock().unwrap().clear();
    }
    /// Someone presses pause or resume. A failed torrent stays failed when it is paused.
    fn press(&self, pause: bool) {
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs.last_mut().unwrap();
        job.stopped = pause;
        job.state = match (pause, job.state) {
            (true, "Failed") => "Failed",
            (true, _) => "Paused",
            (false, _) => "Downloading",
        };
    }
    pub(super) fn jobs(&self) -> Vec<Job> {
        self.jobs.lock().unwrap().clone()
    }
    fn add(&self, id: &str, content: &str, name: &str, state: &'static str) {
        *self.sent.lock().unwrap() += usize::from(state == "Downloading");
        self.jobs.lock().unwrap().push(Job {
            id: id.into(),
            content: content.into(),
            name: name.into(),
            state,
            stopped: false,
        });
    }
    /// A torrent client knows a torrent by its content.
    fn add_torrent(&self, content: &str) -> Option<String> {
        let id: String = content.bytes().map(|b| format!("{b:02x}")).collect();
        if self.jobs().iter().any(|job| job.id == id) {
            return None;
        }
        self.add(&id, content, "River", "Downloading");
        Some(id)
    }
    fn remove(&self, id: &str) {
        *self.removed.lock().unwrap() += 1;
        self.jobs.lock().unwrap().retain(|job| job.id != id);
    }
    fn set(&self, state: &'static str) {
        self.jobs.lock().unwrap().last_mut().unwrap().state = state;
    }
    fn now() -> u64 {
        std::time::UNIX_EPOCH.elapsed().unwrap().as_secs()
    }

    fn sabnzbd(&self) -> Value {
        let slots = |history: bool| {
            self.jobs()
                .iter()
                .filter(|j| matches!(j.state, "Failed" | "Completed" | "Checking") == history)
                .map(|j| {
                    json!({"nzo_id":j.id,"name":j.name,"filename":j.name,"fail_message":DISK,
                    "status":if j.state == "Checking" {"Extracting"} else {j.state}})
                })
                .collect::<Vec<_>>()
        };
        json!({"queue":{"slots":slots(false)},"history":{"slots":slots(true)}})
    }
    fn nzbget(&self, method: &str, params: &Value) -> Value {
        let list = |history: bool| {
            self.jobs()
                .iter()
                .filter(|j| matches!(j.state, "Failed" | "Completed" | "Skipped") == history)
                .map(|j| {
                    let status = match j.state {
                        "Failed" => "WARNING/SPACE",
                        "Completed" => "SUCCESS/ALL",
                        "Skipped" => "DELETED/COPY",
                        "Checking" => "VERIFYING",
                        "Paused" => "PAUSED",
                        _ => "DOWNLOADING",
                    };
                    json!({"NZBID":j.id.parse::<u64>().unwrap(),"NZBName":j.name,"Status":status})
                })
                .collect::<Vec<_>>()
        };
        match method {
            "listgroups" => json!(list(false)),
            "history" => json!(list(true)),
            "append" => {
                let (name, content) = (params[0].as_str().unwrap(), params[1].as_str().unwrap());
                let id = (self.jobs().len() + 1).to_string();
                // DupeCoordinator::NzbFound compares with failed jobs in the history as well.
                let known = self.jobs().iter().any(|job| job.content == content);
                let skip = known && params[8] != "FORCE";
                let state = if skip { "Skipped" } else { "Downloading" };
                self.add(&id, content, name.trim_end_matches(".nzb"), state);
                json!(id.parse::<u64>().unwrap())
            }
            other => panic!("NZBGet jobs must stay untouched: {other}"),
        }
    }
    fn transmission(&self, method: &str, args: &Value) -> Value {
        match method {
            "torrent-get" => json!({"torrents":self.jobs().iter().map(|j| {
                let status = match j.state { "Downloading" => 4, "Checking" => 2, "Completed" => 6, _ => 0 };
                json!({"hashString":j.id,"name":j.name,"status":status,"downloadDir":"/d",
                    "percentDone":if j.state == "Completed" {1.} else {0.5},
                    "error":if j.state == "Failed" {3} else {0},"errorString":"No space left on device"})
            }).collect::<Vec<_>>()}),
            "torrent-remove" => {
                assert_eq!(args["delete-local-data"], false);
                self.remove(args["ids"][0].as_str().unwrap());
                json!({})
            }
            "torrent-add" => match self.add_torrent(args["metainfo"].as_str().unwrap()) {
                Some(id) => json!({"torrent-added":{"hashString":id}}),
                None => json!({"torrent-duplicate":{"hashString":"old"}}),
            },
            "torrent-stop" | "torrent-start" => {
                self.press(method == "torrent-stop");
                json!({})
            }
            other => panic!("unexpected {other}"),
        }
    }
    /// Result and error.
    fn deluge(&self, method: &str, params: &Value) -> (Value, Value) {
        let result = match method {
            "auth.login" => json!(true),
            "core.get_torrents_status" => self
                .jobs()
                .iter()
                .map(|j| {
                    let state = match j.state {
                        "Failed" => "Error",
                        "Completed" => "Seeding",
                        other => other,
                    };
                    let row = json!({"name":j.name,"state":state,"is_finished":j.state == "Completed",
                        "progress":50.,"save_path":"/d","message":"Read-only file system"});
                    (j.id.clone(), row)
                })
                .collect::<serde_json::Map<_, _>>()
                .into(),
            "core.pause_torrent" | "core.resume_torrent" => {
                self.press(method == "core.pause_torrent");
                Value::Null
            }
            "core.remove_torrent" => {
                assert_eq!(params[1], false);
                self.remove(params[0].as_str().unwrap());
                json!(true)
            }
            "core.add_torrent_file" => match self.add_torrent(params[1].as_str().unwrap()) {
                Some(id) => json!(id),
                None => return (Value::Null, json!({"message":"Torrent already in session"})),
            },
            other => panic!("unexpected {other}"),
        };
        (result, Value::Null)
    }
    fn qbittorrent(&self, path: &str, query: &str, body: &str) -> Result<String, StatusCode> {
        let old = self.old.load(Ordering::Relaxed);
        let names = if old {
            ("pause", "resume", "filter=paused")
        } else {
            ("stop", "start", "filter=stopped")
        };
        // An unknown filter lists everything.
        let only_stopped = query.contains(names.2);
        Ok(match path {
            "app/webapiVersion" => if old { "2.9.3" } else { "2.11.4" }.into(),
            "auth/login" => "Ok.".into(),
            "torrents/info" => {
                json!(self.jobs().iter().filter(|j| !only_stopped || j.stopped).filter(|j| !query.contains("tag=") || self.jobs().last() == Some(*j)).map(|j| {
                let state = match j.state {
                    "Failed" => "error",
                    "Completed" => "stoppedUP",
                    "Paused" => "stoppedDL",
                    "Checking" => "checkingDL",
                    _ => "downloading",
                };
                json!({"hash":j.id,"name":j.name,"state":state,"added_on":Self::now()-60,
                    "progress":if j.state == "Completed" {1.} else {0.5},"tags":if self.jobs().last() == Some(j) {self.tag()} else {json!("")}})
            }).collect::<Vec<_>>())
                .to_string()
            }
            "torrents/add" => {
                let part = |name: &str| {
                    let (_, rest) = body.split_once(&format!("name=\"{name}\""))?;
                    rest.split_once("\r\n\r\n")?.1.split("\r\n").next()
                };
                *self.log.lock().unwrap() = vec![json!({"tag":part("tags")})];
                match self.add_torrent(part("torrents").unwrap()) {
                    Some(_) => "Ok.".into(),
                    None => "Fails.".into(),
                }
            }
            "torrents/delete" => {
                assert!(body.contains("deleteFiles=false"), "{body}");
                let id = body.split('&').find_map(|p| p.strip_prefix("hashes="));
                self.remove(id.unwrap());
                String::new()
            }
            "torrents/deleteTags" => String::new(),
            "log/main" => json!(*self.log.lock().unwrap()).to_string(),
            _ if path == format!("torrents/{}", names.0) => {
                self.press(true);
                String::new()
            }
            _ if path == format!("torrents/{}", names.1) => {
                self.press(false);
                String::new()
            }
            _ => return Err(StatusCode::NOT_FOUND),
        })
    }
    fn tag(&self) -> Value {
        let log = self.log.lock().unwrap();
        log.first().map(|v| v["tag"].clone()).unwrap_or_default()
    }
    fn log(&self, name: &str, age: u64, text: &str) {
        self.log.lock().unwrap().push(json!({"type":4,"timestamp":Self::now()-age,"message":format!(
            "File error alert. Torrent: \"{name}\". File: \"/d/a.mkv\". Reason: \"{name} file_write (/d/a.mkv) error: {text}\"")}));
    }
}

pub(super) struct Lab {
    pub(super) pool: PgPool,
    pub(super) client: Arc<Client>,
    pub(super) server: tokio::task::JoinHandle<()>,
}

/// One wanted movie, four usable releases and one download client.
pub(super) async fn lab(pool: &PgPool, kind: &str) -> Result<Lab, sqlx::Error> {
    let torrent = !matches!(kind, "sabnzbd" | "nzbget");
    let client = Arc::new(Client::default());
    let seen = client.clone();
    let serve = move |uri: axum::http::Uri, body: Bytes| async move {
        let (path, query) = (uri.path().to_owned(), uri.query().unwrap_or_default());
        let cookie = [("set-cookie", "SID=1; Path=/")];
        if let Some(name) = path.strip_prefix("/file/") {
            return Ok((
                cookie,
                if torrent {
                    format!("d1:n{}:{name}e", name.len())
                } else {
                    format!("<nzb><!--{name}--></nzb>")
                },
            ));
        }
        if path == "/api" && query.contains("t=search") {
            let mime = if torrent {
                "application/x-bittorrent"
            } else {
                "application/x-nzb"
            };
            let gone = usize::from(seen.gone.load(Ordering::Relaxed));
            let items: String = ["ONE", "TWO", "THREE", "FOUR"][gone..]
                .iter()
                .map(|n| format!("<item><title>River.2024.1080p.WEB-{n}</title><enclosure length=\"123\" type=\"{mime}\" url=\"/file/{n}\"/></item>"))
                .collect();
            return Ok((cookie, format!("<rss><channel>{items}</channel></rss>")));
        }
        if seen.down.load(Ordering::Relaxed) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        let call: Value = serde_json::from_slice(&body).unwrap_or_default();
        let method = call["method"].as_str().unwrap_or_default();
        let reply = match path.as_str() {
            "/api" if text.is_empty() => {
                assert!(!query.contains("name="), "a usenet job must stay untouched");
                seen.sabnzbd().to_string()
            }
            "/api" => {
                let id = format!("nzo_{}", Uuid::new_v4().simple());
                let name = text.split("filename=\"").nth(1).unwrap();
                let name = name.split(".nzb\"").next().unwrap();
                seen.add(&id, name, name, "Downloading");
                json!({"status":true,"nzo_ids":[id]}).to_string()
            }
            "/jsonrpc" => json!({"result":seen.nzbget(method, &call["params"])}).to_string(),
            "/transmission/rpc" => {
                json!({"result":"success","arguments":seen.transmission(method, &call["arguments"])})
                    .to_string()
            }
            "/json" => {
                let (result, error) = seen.deluge(method, &call["params"]);
                json!({"result":result,"error":error}).to_string()
            }
            path => seen.qbittorrent(path.strip_prefix("/api/v2/").unwrap(), query, &text)?,
        };
        Ok((cookie, reply))
    };
    let mock = Router::new().fallback(axum::routing::any(serve));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    sqlx::query(
        "INSERT INTO indexers(name,type,settings,created_at) VALUES('Source','newznab',$1,now())",
    )
    .bind(json!({"baseUrl":format!("http://127.0.0.1:{port}"),"apiKey":"private"}))
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO download_clients(name,type,settings,created_at) VALUES('Basement',$1,$2,now())")
        .bind(kind).bind(json!({"host":"127.0.0.1","port":port,"apiKey":"private"})).execute(pool).await?;
    let owner = Uuid::new_v4();
    sqlx::query("INSERT INTO users(id,email,password,is_admin,created_at) VALUES($1,'admin@test','none',true,now())")
        .bind(owner).execute(pool).await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('HD','movies',5,'[{\"id\":5,\"allowed\":true}]',now());
        INSERT INTO movies(title,year,quality_profile_id,requested,created_at) SELECT 'River',2024,id,true,now() FROM quality_profiles;")
        .execute(pool).await?;
    sqlx::query("INSERT INTO app_settings(key,value,created_at,updated_at) VALUES($1,$2,now(),now())")
        .bind(CONFIG)
        .bind(json!({"revision":Uuid::new_v4(),"owner":owner,"rules":{"movies":{"mode":"automatic","upgrades":false}}}))
        .execute(pool).await?;
    Ok(Lab {
        pool: pool.clone(),
        client,
        server,
    })
}

impl Lab {
    /// One scheduled check, long after the last one. Returns the release it sent.
    pub(super) async fn check(&self) -> Option<String> {
        sqlx::query("UPDATE app_settings SET updated_at=now()-interval '2 days' WHERE key LIKE 'searchAttempt:%'")
            .execute(&self.pool).await.unwrap();
        let before = self.sent();
        let found = inspect(&self.pool, Trigger::Schedule, None).await;
        let title = found.ok().filter(|r| r.0["grabbed"] == true)?.0["title"]
            .as_str()
            .map(str::to_owned);
        assert!(self.sent() > before);
        title
    }
    pub(super) fn sent(&self) -> usize {
        *self.client.sent.lock().unwrap()
    }
    /// The client ran out of storage, and the monitor saw it this long ago.
    pub(super) async fn lose_disk(&self, kind: &str, minutes: i32) {
        self.client.set("Failed");
        if kind == "qbittorrent" {
            self.client.log("River", 0, "No space left on device");
        }
        hamster_jobs::refresh_now(&self.pool).await.unwrap();
        assert_eq!(self.latest().await.0, "failed", "{kind}");
        self.wait(minutes).await;
    }
    /// Status and reason of the newest download.
    async fn latest(&self) -> (String, String) {
        sqlx::query_as("SELECT status,coalesce(error_message,'') FROM downloads ORDER BY created_at DESC LIMIT 1")
            .fetch_one(&self.pool).await.unwrap()
    }
    /// The running download failed this long ago.
    async fn fail(&self, error: &str, minutes: i32) {
        self.client.set("Failed");
        let changed = sqlx::query("UPDATE downloads SET status='failed',error_message=$1,updated_at=now()-make_interval(mins=>$2) WHERE status='queued'")
            .bind(error).bind(minutes).execute(&self.pool).await.unwrap();
        assert_eq!(changed.rows_affected(), 1);
    }
    /// The latest failure was this long ago, and all others before it.
    pub(super) async fn wait(&self, minutes: i32) {
        sqlx::query(
            "UPDATE downloads SET updated_at=least(updated_at,now()-make_interval(mins=>$1+1))",
        )
        .bind(minutes)
        .execute(&self.pool)
        .await
        .unwrap();
        sqlx::query("UPDATE downloads SET updated_at=now()-make_interval(mins=>$1) WHERE id=(SELECT id FROM downloads ORDER BY created_at DESC LIMIT 1)")
            .bind(minutes).execute(&self.pool).await.unwrap();
    }
    async fn poll(&self) -> (String, String) {
        hamster_jobs::refresh_now(&self.pool).await.unwrap();
        self.latest().await
    }
    /// Presses pause or resume in Hamster.
    async fn press(&self, action: &str) -> u16 {
        let user = User {
            id: Uuid::new_v4(),
            email: String::new(),
            full_name: None,
            is_admin: true,
        };
        let id: Uuid =
            sqlx::query_scalar("SELECT id FROM downloads ORDER BY created_at DESC LIMIT 1")
                .fetch_one(&self.pool)
                .await
                .unwrap();
        let app = hamster_jobs::router()
            .layer(Extension(user))
            .with_state(self.pool.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/queue/{id}/{action}",
            listener.local_addr().unwrap()
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let status = reqwest::Client::new()
            .post(url)
            .send()
            .await
            .unwrap()
            .status();
        server.abort();
        status.as_u16()
    }
    /// Many checks over two days send nothing and leave the torrent alone.
    async fn stays_paused(&self, label: &str) {
        let (jobs, sent) = (self.client.jobs(), self.sent());
        for minutes in [31, 400, 2880] {
            self.wait(minutes).await;
            // After a restart nothing is remembered but the database and the client's state.
            CACHE.lock().unwrap().clear();
            self.client.log.lock().unwrap().clear();
            assert_eq!(self.check().await, None, "{label} after {minutes}");
        }
        assert_eq!((self.client.jobs(), self.sent()), (jobs, sent), "{label}");
    }
    /// The next storage failure leads to a normal retry.
    async fn recovers(&self, kind: &str) {
        let sent = self.sent();
        // Longer than the wait after any number of failures.
        self.lose_disk(kind, 361).await;
        assert_eq!(self.check().await.as_deref(), Some(ONE), "{kind}");
        assert_eq!(self.sent(), sent + 1);
    }
    pub(super) async fn attempt(&self) -> (String, Option<String>) {
        sqlx::query_as("SELECT value->>'phase',value->>'message' FROM app_settings WHERE key LIKE 'searchAttempt:%'")
            .fetch_one(&self.pool).await.unwrap()
    }
}

async fn retries_the_same_release(kind: &str) -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    let lab = lab(&pool, kind).await?;
    assert_eq!(lab.check().await.as_deref(), Some(ONE), "{kind}");
    // Checks during the download send nothing.
    assert_eq!(lab.check().await, None);
    lab.lose_disk(kind, 0).await;
    // Far more than three storage errors never move on to another release.
    for wait in [30, 60, 120, 240, 360, 360] {
        for minutes in [0, wait - 1] {
            lab.wait(minutes).await;
            assert_eq!(lab.check().await, None, "{kind} after {minutes} of {wait}");
        }
        lab.wait(wait + 1).await;
        assert_eq!(lab.check().await.as_deref(), Some(ONE), "{kind} {wait}");
        assert_eq!(lab.check().await, None, "{kind} sent a duplicate");
        let jobs = lab.client.jobs();
        assert_eq!(jobs.iter().filter(|j| j.state != "Failed").count(), 1);
        lab.lose_disk(kind, 0).await;
    }
    // Yesterday's outage no longer slows down the first retry.
    sqlx::query("UPDATE downloads SET updated_at=now()-interval '25 hours'")
        .execute(&pool)
        .await?;
    assert_eq!(lab.check().await.as_deref(), Some(ONE));
    lab.lose_disk(kind, 31).await;
    assert_eq!(lab.check().await.as_deref(), Some(ONE));
    // Torrent clients keep one job. Usenet clients keep every failed one in their history.
    let torrent = !matches!(kind, "sabnzbd" | "nzbget");
    let (jobs, removed) = (lab.client.jobs().len(), *lab.client.removed.lock().unwrap());
    let expected = if torrent {
        (1, lab.sent() - 1)
    } else {
        (lab.sent(), 0)
    };
    assert_eq!((jobs, removed), expected, "{kind}");
    lab.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_lost_disk_never_uses_up_releases() -> Result<(), sqlx::Error> {
    for kind in KINDS {
        retries_the_same_release(kind).await?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn bad_releases_keep_their_rules() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    let lab = lab(&pool, "sabnzbd").await?;
    assert_eq!(lab.check().await.as_deref(), Some(ONE));
    lab.fail(DISK, 31).await;
    assert_eq!(lab.check().await.as_deref(), Some(ONE));
    // The same release turns out to be bad. The next one follows without the storage wait.
    lab.fail("Repair failed, not enough repair blocks", 0).await;
    sqlx::query("UPDATE downloads SET updated_at=now()-interval '31 minutes'")
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE downloads SET updated_at=now()-interval '2 hours' WHERE error_message=$1")
        .bind(DISK)
        .execute(&pool)
        .await?;
    let two = lab.check().await.unwrap();
    assert_ne!(two, ONE);
    lab.fail("Unpacking failed, CRC error", 0).await;
    let three = lab.check().await.unwrap();
    assert!(three != ONE && three != two);
    // An unexplained failure counts, as before. The third one stops the title for a day.
    sqlx::query("UPDATE downloads SET status='failed',error_message=NULL,updated_at=now() WHERE status='queued'")
        .execute(&pool).await?;
    assert_eq!(lab.check().await, None);
    let reason: String = sqlx::query_scalar(include_str!("ineligible.sql"))
        .bind(
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM movies")
                .fetch_one(&pool)
                .await?,
        )
        .bind(STORAGE)
        .fetch_one(&pool)
        .await?;
    assert!(reason.starts_with("Three downloads failed"), "{reason}");
    sqlx::query("UPDATE downloads SET updated_at=now()-interval '25 hours'")
        .execute(&pool)
        .await?;
    let four = lab.check().await.unwrap();
    assert!(![ONE, &two, &three].contains(&four.as_str()));
    lab.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn nothing_is_sent_while_the_old_job_may_run() -> Result<(), sqlx::Error> {
    for kind in KINDS {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, kind).await?;
        assert_eq!(lab.check().await.as_deref(), Some(ONE));
        lab.lose_disk(kind, 31).await;
        // Someone or the client itself moved on, or the client does not answer.
        for (state, down) in [
            ("Downloading", false),
            ("Checking", false),
            ("Paused", false),
            ("Completed", false),
            ("Failed", true),
        ] {
            lab.client.set(state);
            lab.client.down.store(down, Ordering::Relaxed);
            let before = lab.client.jobs();
            assert_eq!(lab.check().await, None, "{kind} {state}");
            assert_eq!(lab.client.jobs(), before, "{kind} {state}");
            let (phase, message) = lab.attempt().await;
            // Not 'hold', which only an administrator can lift.
            assert_eq!(phase, "skipped", "{kind} {state} {message:?}");
            assert!(message.unwrap().contains("nothing was changed"));
        }
        lab.client.down.store(false, Ordering::Relaxed);
        if matches!(kind, "sabnzbd" | "nzbget") {
            // Another copy of the release, while the failed job is still in the history.
            for state in ["Downloading", "Completed"] {
                lab.client.jobs.lock().unwrap().insert(
                    0,
                    Job {
                        id: "99".into(),
                        content: "copy".into(),
                        name: ONE.into(),
                        state,
                        stopped: false,
                    },
                );
                assert_eq!(lab.check().await, None, "{kind} copy {state}");
                lab.client.jobs.lock().unwrap().remove(0);
            }
        }
        assert_eq!((lab.sent(), *lab.client.removed.lock().unwrap()), (1, 0));
        let (a, b) = tokio::join!(lab.check(), inspect(&pool, Trigger::Schedule, None));
        // Either may win, but only one sends.
        let b = b.is_ok_and(|r| r.0["grabbed"] == true);
        assert!(a.is_some() != b, "{kind} {a:?} {b}");
        assert_eq!(lab.sent(), 2, "{kind}");
        lab.server.abort();
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn qbittorrent_errors_need_clear_evidence() -> Result<(), sqlx::Error> {
    const UNKNOWN: &str = "qBittorrent marked this download as failed without giving a reason.";
    // Log entries by torrent name, age in seconds and message, and the stored reason.
    let clear = "qBittorrent reported a file error: ";
    let cases = [
        (
            vec![("River", 5, "Input/output error")],
            format!("{clear}Input/output error"),
            true,
        ),
        (
            vec![("River", 5, "File name too long")],
            format!("{clear}File name too long"),
            false,
        ),
        (vec![], UNKNOWN.into(), false),
        // Before this torrent was added.
        (
            vec![("River", 120, "No space left on device")],
            UNKNOWN.into(),
            false,
        ),
        (
            vec![("Another", 5, "No space left on device")],
            UNKNOWN.into(),
            false,
        ),
    ];
    for (log, reason, same) in cases {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, "qbittorrent").await?;
        assert_eq!(lab.check().await.as_deref(), Some(ONE));
        lab.client.set("Failed");
        for (name, age, text) in log {
            lab.client.log(name, age, text);
        }
        hamster_jobs::refresh_now(&pool).await.unwrap();
        assert_eq!(lab.latest().await, ("failed".into(), reason.clone()));
        lab.wait(31).await;
        // Without evidence the failure counts against the release, as before.
        let next = lab.check().await.expect("some release follows");
        assert_eq!(next == ONE, same, "{reason}");
        assert_eq!(lab.sent(), 2);
        lab.server.abort();
    }
    // Two torrents with one name: the log cannot tell which one failed.
    let (pool, _serial) = temporary_library().await?;
    let lab = lab(&pool, "qbittorrent").await?;
    lab.check().await.unwrap();
    lab.client.set("Failed");
    lab.client.jobs.lock().unwrap().insert(
        0,
        Job {
            id: "99".into(),
            content: "other".into(),
            name: "River".into(),
            state: "Completed",
            stopped: false,
        },
    );
    lab.client.log("River", 5, "No space left on device");
    hamster_jobs::refresh_now(&pool).await.unwrap();
    assert_eq!(lab.latest().await.1, UNKNOWN);
    lab.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn only_storage_messages_count_as_storage_errors() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    let storage = [
        DISK,
        "NZBGet ran out of disk space.",
        "NZBGet could not move the files to their destination folder.",
        "No space left on device",
        "Couldn't save River.mkv: Permission denied (13)",
        "Read-only file system",
        "Input/output error",
        "Stale file handle",
        "Transport endpoint is not connected",
        "Unable to locate Download Folder!",
        "qBittorrent reported a file error: No space left on device",
        "No data found! Ensure your drives are connected or use \"Set Location\".",
        "The downloaded files are missing from the client's folder.",
    ];
    let other = [
        "Repair failed. The download is damaged.",
        "Unpacking failed, archive requires a password",
        "Too many missing articles to finish.",
        "Aborted, cannot be completed",
        "Unpacking failed, CRC error in Disk.1.of.2.rar",
        "No video files found in Outer.Space.2024",
        "Stalled: no progress for 2 hours. Permission denied",
        "qBittorrent reported a file error: File name too long",
        "qBittorrent reported a file error: No such file or directory",
        "Missing or invalid torrent data!",
        "qBittorrent marked this download as failed without giving a reason.",
    ];
    let all = storage
        .map(|t| (t, true))
        .into_iter()
        .chain(other.map(|t| (t, false)));
    for (text, expected) in all {
        let found: bool = sqlx::query_scalar("SELECT $1 ~* $2")
            .bind(text)
            .bind(STORAGE)
            .fetch_one(&pool)
            .await?;
        assert_eq!(found, expected, "{text}");
    }
    Ok(())
}

const TORRENTS: [(&str, bool); 4] = [
    ("transmission", false),
    ("deluge", false),
    ("qbittorrent", false),
    ("qbittorrent", true),
];

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_torrent_paused_in_hamster_stays_paused_when_it_fails() -> Result<(), sqlx::Error> {
    for (kind, old) in TORRENTS {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, kind).await?;
        lab.client.old.store(old, Ordering::Relaxed);
        lab.check().await.unwrap();
        assert_eq!(lab.press("pause").await, 204, "{kind}");
        // The client restarts without its disk.
        lab.client.set("Failed");
        for _ in 0..2 {
            let (status, reason) = lab.poll().await;
            assert_eq!(status, "paused", "{kind}");
            assert!(!reason.is_empty(), "{kind} hides the error");
        }
        lab.stays_paused(kind).await;
        assert_eq!(lab.poll().await.0, "paused");
        assert_eq!(lab.press("resume").await, 204, "{kind}");
        assert_eq!(lab.poll().await, ("downloading".into(), String::new()));
        lab.recovers(kind).await;
        // A failed download has nothing to pause in Hamster.
        lab.lose_disk(kind, 0).await;
        assert_eq!(lab.press("pause").await, 404, "{kind}");
        lab.server.abort();
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_torrent_paused_in_its_client_stays_paused_when_it_fails() -> Result<(), sqlx::Error> {
    for (kind, old) in TORRENTS {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, kind).await?;
        lab.client.old.store(old, Ordering::Relaxed);
        lab.check().await.unwrap();
        lab.client.press(true);
        assert_eq!(lab.poll().await.0, "paused");
        lab.client.set("Failed");
        assert_eq!(lab.poll().await.0, "paused", "{kind}");
        lab.stays_paused(kind).await;
        lab.client.press(false);
        assert_eq!(lab.poll().await.0, "downloading");
        lab.recovers(kind).await;

        // Resumed in the client, but it fails before Hamster sees it move.
        lab.client.press(true);
        lab.poll().await;
        lab.client.press(false);
        lab.client.set("Failed");
        lab.client.log("River", 0, "No space left on device");
        let status = lab.poll().await.0;
        if kind == "qbittorrent" {
            assert_eq!(status, "failed");
            lab.wait(361).await;
            assert_eq!(lab.check().await.as_deref(), Some(ONE));
        } else {
            // Looks as if it was never resumed. Resume in Hamster always counts.
            assert_eq!(status, "paused", "{kind}");
            assert_eq!(lab.press("resume").await, 204);
            lab.recovers(kind).await;
        }
        lab.server.abort();
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn pausing_a_failed_torrent_counts_where_the_client_shows_it() -> Result<(), sqlx::Error> {
    for (kind, old) in TORRENTS {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, kind).await?;
        lab.client.old.store(old, Ordering::Relaxed);
        lab.check().await.unwrap();
        lab.lose_disk(kind, 31).await;
        lab.client.press(true);
        if kind != "qbittorrent" {
            // The client ignores the pause or shows no trace of it. Assisted stops retries.
            let mode = async |mode: &str| {
                sqlx::query("UPDATE app_settings SET value=jsonb_set(value,'{rules,movies,mode}',to_jsonb($1::text)) WHERE key=$2")
                    .bind(mode).bind(CONFIG).execute(&pool).await.unwrap();
            };
            mode("assisted").await;
            lab.stays_paused(kind).await;
            mode("automatic").await;
            assert_eq!(lab.check().await.as_deref(), Some(ONE), "{kind}");
            lab.server.abort();
            continue;
        }
        lab.stays_paused(kind).await;
        assert!(lab.attempt().await.1.unwrap().contains("paused"));
        // Not even another release of the same title.
        lab.client.gone.store(true, Ordering::Relaxed);
        lab.stays_paused("another release").await;
        lab.client.gone.store(false, Ordering::Relaxed);
        lab.client.press(false);
        assert_eq!(lab.check().await, None, "it runs again");
        // It fails again without being paused.
        lab.client.set("Failed");
        assert_eq!(lab.check().await.as_deref(), Some(ONE));
        // Paused and failed between two polls.
        lab.client.press(true);
        lab.client.set("Failed");
        assert_eq!(lab.poll().await.0, "paused");
        lab.stays_paused(kind).await;
        lab.server.abort();
    }
    Ok(())
}
