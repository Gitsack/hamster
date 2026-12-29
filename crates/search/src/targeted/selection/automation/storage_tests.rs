//! What Automatic does when the download client loses its disk.
use super::*;
use axum::body::Bytes;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const DISK: &str = "Unpacking failed, write error or disk is full?";
const ONE: &str = "River.2024.1080p.WEB-ONE";

#[derive(Default)]
struct Client {
    /// ID and state of each job, as SABnzbd names the state.
    jobs: Mutex<Vec<(String, &'static str)>>,
    sent: Mutex<usize>,
    down: AtomicBool,
}
impl Client {
    fn add(&self, id: String) {
        *self.sent.lock().unwrap() += 1;
        self.jobs.lock().unwrap().push((id, "Downloading"));
    }
    fn set(&self, state: &'static str) {
        self.jobs.lock().unwrap().last_mut().unwrap().1 = state;
    }
}

struct Lab {
    pool: PgPool,
    client: Arc<Client>,
    server: tokio::task::JoinHandle<()>,
}

/// One wanted movie, four usable releases and a client that behaves like the real one:
/// SABnzbd takes the same release twice, Transmission answers with its old job.
async fn lab(pool: &PgPool, kind: &str) -> Result<Lab, sqlx::Error> {
    let torrent = kind == "transmission";
    let client = Arc::new(Client::default());
    let (sab, add, rpc) = (client.clone(), client.clone(), client.clone());
    let list = move |q: Query<std::collections::HashMap<String, String>>| async move {
        if q.contains_key("t") {
            let mime = if torrent {
                "application/x-bittorrent"
            } else {
                "application/x-nzb"
            };
            let items: String = ["ONE", "TWO", "THREE", "FOUR"]
                .iter()
                .map(|n| format!("<item><title>River.2024.1080p.WEB-{n}</title><enclosure length=\"123\" type=\"{mime}\" url=\"/file/{n}\"/></item>"))
                .collect();
            return Ok(format!("<rss><channel>{items}</channel></rss>"));
        }
        if sab.down.load(Ordering::Relaxed) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        assert!(!q.contains_key("name"), "a usenet job must stay untouched");
        let jobs = sab.jobs.lock().unwrap().clone();
        let slots = |ended: bool| {
            jobs.iter()
                .filter(|(_, state)| matches!(*state, "Failed" | "Completed") == ended)
                .map(|(id, state)| json!({"nzo_id":id,"status":state}))
                .collect::<Vec<_>>()
        };
        Ok(json!({"queue":{"slots":slots(false)},"history":{"slots":slots(true)}}).to_string())
    };
    let transmission = move |body: Bytes| async move {
        if rpc.down.load(Ordering::Relaxed) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let body: Value = serde_json::from_slice(&body).unwrap();
        let args = &body["arguments"];
        let result = match body["method"].as_str().unwrap() {
            "torrent-get" => {
                let jobs = rpc.jobs.lock().unwrap();
                json!({"torrents":jobs.iter().map(|(id, state)| json!({"hashString":id,"name":"River",
                    "status":if *state == "Downloading" {4} else {0},"percentDone":0.5,"downloadDir":"/d",
                    "error":if *state == "Failed" {3} else {0},"errorString":"No space left on device"})).collect::<Vec<_>>()})
            }
            "torrent-remove" => {
                assert_eq!(args["delete-local-data"], false);
                rpc.jobs
                    .lock()
                    .unwrap()
                    .retain(|(id, _)| args["ids"][0] != json!(id));
                json!({})
            }
            "torrent-add" => {
                let hash: String = args["metainfo"]
                    .as_str()
                    .unwrap()
                    .bytes()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                if rpc.jobs.lock().unwrap().iter().any(|(id, _)| *id == hash) {
                    json!({"torrent-duplicate":{"hashString":hash}})
                } else {
                    rpc.add(hash.clone());
                    json!({"torrent-added":{"hashString":hash}})
                }
            }
            other => panic!("unexpected {other}"),
        };
        Ok(Json(json!({"result":"success","arguments":result})))
    };
    let mock = Router::new()
        .route(
            "/api",
            get(list).post(move || async move {
                let id = format!("nzo_{}", Uuid::new_v4().simple());
                add.add(id.clone());
                Json(json!({"status":true,"nzo_ids":[id]}))
            }),
        )
        .route("/transmission/rpc", post(transmission))
        .route(
            "/file/{name}",
            get(move |Path(name): Path<String>| async move {
                if torrent {
                    format!("d1:n{}:{name}e", name.len())
                } else {
                    "<nzb/>".into()
                }
            }),
        );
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
    async fn check(&self) -> Option<String> {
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
    fn sent(&self) -> usize {
        *self.client.sent.lock().unwrap()
    }
    /// The running download failed this long ago.
    async fn fail(&self, error: &str, minutes: i32) {
        self.client.set("Failed");
        let changed = sqlx::query("UPDATE downloads SET status='failed',error_message=$1,updated_at=now()-make_interval(mins=>$2) WHERE status='queued'")
            .bind(error).bind(minutes).execute(&self.pool).await.unwrap();
        assert_eq!(changed.rows_affected(), 1);
    }
    /// The latest failure was this long ago, and all others before it.
    async fn wait(&self, minutes: i32) {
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
    async fn attempt(&self) -> (String, Option<String>) {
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
    lab.fail(DISK, 0).await;
    // Far more than three storage errors never move on to another release.
    for wait in [30, 60, 120, 240, 360, 360] {
        for minutes in [0, wait - 1] {
            lab.wait(minutes).await;
            assert_eq!(lab.check().await, None, "{kind} after {minutes} of {wait}");
        }
        lab.wait(wait + 1).await;
        assert_eq!(lab.check().await.as_deref(), Some(ONE), "{kind} {wait}");
        assert_eq!(lab.check().await, None, "{kind} sent a duplicate");
        let running = |jobs: &[(String, &str)]| jobs.iter().filter(|j| j.1 != "Failed").count();
        assert_eq!(running(&lab.client.jobs.lock().unwrap()), 1);
        lab.fail(DISK, 0).await;
    }
    // Yesterday's outage no longer slows down the first retry.
    sqlx::query("UPDATE downloads SET updated_at=now()-interval '25 hours'")
        .execute(&pool)
        .await?;
    assert_eq!(lab.check().await.as_deref(), Some(ONE));
    lab.fail(DISK, 31).await;
    assert_eq!(lab.check().await.as_deref(), Some(ONE));
    lab.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_lost_disk_never_uses_up_releases() -> Result<(), sqlx::Error> {
    retries_the_same_release("sabnzbd").await?;
    // Without removing the dead job first, this would end in an uncertain handoff.
    retries_the_same_release("transmission").await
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
    for kind in ["sabnzbd", "transmission"] {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, kind).await?;
        assert_eq!(lab.check().await.as_deref(), Some(ONE));
        lab.fail(DISK, 31).await;
        // Someone resumed or paused it in the client, or the client does not answer.
        for (state, down) in [("Downloading", false), ("Paused", false), ("Failed", true)] {
            lab.client.set(state);
            lab.client.down.store(down, Ordering::Relaxed);
            assert_eq!(lab.check().await, None, "{kind} {state}");
            let (phase, message) = lab.attempt().await;
            // Not 'hold', which only an administrator can lift.
            assert_eq!(phase, "skipped", "{kind} {state} {message:?}");
            assert!(message.unwrap().contains("nothing was changed"));
        }
        lab.client.down.store(false, Ordering::Relaxed);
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
