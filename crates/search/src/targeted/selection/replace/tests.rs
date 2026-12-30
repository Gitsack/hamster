use super::*;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type Calls = Arc<Mutex<Vec<String>>>;
struct Fixture {
    pool: PgPool,
    user: User,
    movie: Uuid,
    /// Commands the mocked SABnzbd received.
    calls: Calls,
    down: Arc<AtomicBool>,
    /// The answer to a removal that changes nothing, instead of doing it.
    ignores: Arc<Mutex<Option<bool>>>,
    server: tokio::task::JoinHandle<()>,
}

/// One movie, one mocked indexer with three usable releases and one mocked SABnzbd.
async fn fixture(pool: &PgPool) -> Result<Fixture, sqlx::Error> {
    let calls = Calls::default();
    let down = Arc::new(AtomicBool::new(false));
    let ignores = Arc::new(Mutex::new(None));
    let (seen, broken, ignore) = (calls.clone(), down.clone(), ignores.clone());
    let jobs = pool.clone();
    let mock = Router::new()
        .route("/api", get(move |Query(q): Query<HashMap<String, String>>| {
            let (seen, broken, ignore) = (seen.clone(), broken.clone(), ignore.clone());
            let jobs = jobs.clone();
            async move {
                if q.contains_key("t") {
                    return Ok(r#"<rss><channel>
 <item><title>River.2024.1080p.WEB-ONE</title><enclosure length="123" url="/file"/></item>
 <item><title>River.2024.1080p.WEB-TWO</title><enclosure length="123" url="/file"/></item>
 <item><title>River.2024.German.Directors.Edition.1080p</title><enclosure length="123" url="/file"/></item>
 </channel></rss>"#.to_owned());
                }
                if broken.load(Ordering::Relaxed) {
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                let gone = |id: &str| seen.lock().unwrap().iter().any(|c| c.ends_with(&format!(" {id} done")));
                if !q.contains_key("name") {
                    // It lists every job it was given and did not remove.
                    let rows: Vec<(String, String)> = sqlx::query_as("SELECT external_id,status FROM downloads WHERE external_id LIKE 'nzo%'")
                        .fetch_all(&jobs).await.unwrap();
                    let slots = |failed: bool| rows.iter()
                        .filter(|(id, status)| (status == "failed") == failed && !gone(id))
                        .map(|(id, _)| json!({"nzo_id":id,"status":if failed {"Failed"} else {"Downloading"}}))
                        .collect::<Vec<_>>();
                    return Ok(json!({"queue":{"slots":slots(false)},"history":{"slots":slots(true)}}).to_string());
                }
                assert_eq!(q["del_files"], "0");
                let answer = *ignore.lock().unwrap();
                seen.lock().unwrap().push(format!("{} {} {}{}", q["mode"], q["name"], q["value"],
                    if answer.is_none() { " done" } else { "" }));
                Ok(json!({"status":answer.unwrap_or(true)}).to_string())
            }
        }).post(|| async {
            Json(json!({"status":true,"nzo_ids":[format!("job-{}",Uuid::new_v4())]}))
        }))
        .route("/file", get(|| async { "<nzb/>" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    sqlx::query(
        "INSERT INTO indexers(name,type,settings,created_at) VALUES('Source','newznab',$1,now())",
    )
    .bind(json!({"baseUrl":format!("http://{addr}"),"apiKey":"private"}))
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO download_clients(name,type,settings,created_at) VALUES('Basement','sabnzbd',$1,now())")
        .bind(json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"private"})).execute(pool).await?;
    let user = User {
        id: Uuid::new_v4(),
        email: String::new(),
        full_name: None,
        is_admin: true,
    };
    sqlx::query("INSERT INTO users(id,email,password,is_admin,created_at) VALUES($1,'admin@test','none',true,now())")
        .bind(user.id).execute(pool).await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('HD','movies',5,'[{\"id\":5,\"allowed\":true}]',now())")
        .execute(pool).await?;
    let movie = sqlx::query_scalar("INSERT INTO movies(title,year,quality_profile_id,requested,created_at) SELECT 'River',2024,id,true,now() FROM quality_profiles RETURNING id")
        .fetch_one(pool).await?;
    Ok(Fixture {
        pool: pool.clone(),
        user,
        movie,
        calls,
        down,
        ignores,
        server,
    })
}

fn external(title: &str) -> String {
    format!("nzo_{}", title.replace(['.', '-'], "_"))
}

impl Fixture {
    async fn download(&self, title: &str, status: &str, error: &str, info: Value) -> Uuid {
        sqlx::query_scalar("INSERT INTO downloads(title,status,error_message,nzb_info,movie_id,media_type,external_id,download_client_id,created_at,completed_at)
            SELECT $1,$2,nullif($3,''),$4,$5,'movies',$6,id,now(),now()-interval '1 hour' FROM download_clients RETURNING id")
            .bind(title).bind(status).bind(error).bind(info).bind(self.movie).bind(external(title))
            .fetch_one(&self.pool).await.unwrap()
    }
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM {sql}"))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
    async fn go(&self, id: Uuid) -> Result<Value, Error> {
        replace_download(&self.pool, &self.user, id, false).await
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_failed_download_is_blocked_and_replaced_once() -> Result<(), sqlx::Error> {
    let (pool, _serial) = automation::temporary_library().await?;
    let f = fixture(&pool).await?;
    let id = f
        .download(
            "River.2024.1080p.WEB-ONE",
            "failed",
            "Repair failed",
            json!({}),
        )
        .await;

    // Two clicks at once: one replaces the release, the other changes nothing.
    let (a, b) = tokio::join!(f.go(id), f.go(id));
    let (done, refused) = if a.is_ok() { (a, b) } else { (b, a) };
    assert_eq!(refused.unwrap_err().0, StatusCode::CONFLICT);
    let done = done.unwrap();
    assert_eq!(done["outcome"], "grabbed", "{done}");
    assert_eq!(done["release"]["title"], "River.2024.1080p.WEB-TWO");
    let message = done["message"].as_str().unwrap();
    assert!(
        message.contains("removed from Basement") && message.contains("WEB-TWO"),
        "{message}"
    );
    assert_eq!(
        f.calls(),
        [format!(
            "history delete {} done",
            external("River.2024.1080p.WEB-ONE")
        )]
    );
    assert_eq!(f.count("blacklisted_releases WHERE title='River.2024.1080p.WEB-ONE' AND reason='Repair failed' AND indexer='Unknown' AND expires_at>now()+interval '80 days'").await, 1);
    assert_eq!(f.count("downloads WHERE status='queued'").await, 1);
    // The old failure leaves the list, and History ties the new download to it.
    assert_eq!(f.count("downloads WHERE status='failed' AND nzb_info @> '{\"archivedFailure\":true}' AND NOT nzb_info ? 'replacing'").await, 1);
    assert_eq!(f.count("history h JOIN downloads d ON d.id=h.download_id WHERE h.event_type='grabbed' AND d.status='queued' AND h.data->>'replaces'='River.2024.1080p.WEB-ONE' AND h.data->>'reason'='Repair failed' AND h.data->>'indexer'='Source'").await, 1);
    assert_eq!(f.go(id).await.unwrap_err().0, StatusCode::CONFLICT);

    // The second release fails too. The third needs a person to confirm it is the same film.
    let second: Uuid = sqlx::query_scalar("UPDATE downloads SET status='failed',error_message='missing articles',completed_at=now() WHERE status='queued' RETURNING id")
        .fetch_one(&pool).await?;
    let none = f.go(second).await.unwrap();
    assert_eq!(none["outcome"], "none", "{none}");
    let message = none["message"].as_str().unwrap();
    assert!(
        message.contains("Basement no longer had it")
            && message.contains("No other release qualifies")
            && message.ends_with("You can choose a release yourself or look again later."),
        "{message}"
    );
    assert_eq!(f.count("blacklisted_releases").await, 2);
    assert_eq!(f.count("history WHERE event_type='download_failed' AND data @> '{\"retry\":true}' AND data->>'reason'='missing articles'").await, 1);
    // It stays in the list, so the operator can look again. Blocking twice adds no row.
    assert_eq!(f.go(second).await.unwrap()["outcome"], "none");
    assert_eq!(f.count("blacklisted_releases").await, 2);
    f.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_stalled_download_leaves_the_client_before_anything_else_happens()
-> Result<(), sqlx::Error> {
    let (pool, _serial) = automation::temporary_library().await?;
    let f = fixture(&pool).await?;
    let stalled =
        json!({"stalled":true,"idle":{"seconds":7260,"at":0},"hint":"No peer is sending data."});
    let id = f
        .download("River.2024.1080p.WEB-ONE", "downloading", "", json!({}))
        .await;
    // A transfer that moves, waits or is paused cannot be replaced.
    assert_eq!(f.go(id).await.unwrap_err().0, StatusCode::CONFLICT);
    sqlx::query("UPDATE downloads SET nzb_info=$1")
        .bind(&stalled)
        .execute(&pool)
        .await?;

    // Without the client's confirmation the job could still finish, so nothing changes.
    f.down.store(true, Ordering::Relaxed);
    assert_eq!(f.go(id).await.unwrap_err().0, StatusCode::BAD_GATEWAY);
    assert_eq!(
        f.count("downloads WHERE status='downloading' AND NOT nzb_info ? 'replacing'")
            .await,
        1
    );
    assert_eq!(f.count("blacklisted_releases").await, 0);
    assert_eq!(f.count("history").await, 0);

    // The film already has a file: it stays, and the new copy waits for a review.
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,quality,size_bytes,created_at) VALUES($1,'River/film.mkv','Web 720p',400,now())")
        .bind(f.movie).execute(&pool).await?;
    f.down.store(false, Ordering::Relaxed);
    let done = f.go(id).await.unwrap();
    assert_eq!(done["outcome"], "grabbed", "{done}");
    assert!(
        done["message"]
            .as_str()
            .unwrap()
            .contains("current file stays")
    );
    assert_eq!(
        f.calls(),
        [format!(
            "queue delete {} done",
            external("River.2024.1080p.WEB-ONE")
        )]
    );
    assert_eq!(
        f.count("movie_files WHERE relative_path='River/film.mkv' AND size_bytes=400")
            .await,
        1
    );
    assert_eq!(
        f.count("downloads WHERE status='queued' AND nzb_info @> '{\"manualImportOnly\":true}'")
            .await,
        1
    );
    let reason: String =
        sqlx::query_scalar("SELECT error_message FROM downloads WHERE status='failed'")
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        reason,
        "Stalled: no progress for 2 hours. No peer is sending data."
    );
    assert_eq!(
        f.count("blacklisted_releases WHERE failure_type='stalled'")
            .await,
        1
    );
    f.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn automatic_retries_wait_stop_and_ignore_client_problems() -> Result<(), sqlx::Error> {
    let (pool, _serial) = automation::temporary_library().await?;
    let f = fixture(&pool).await?;
    let id = f
        .download(
            "River.2024.1080p.WEB-ONE",
            "failed",
            "Unpacking failed, write error or disk is full?",
            json!({}),
        )
        .await;
    let retry = || retry_next(&pool);
    let configure = |auto_retry, max_attempts, delay_minutes| {
        save(
            State(pool.clone()),
            Extension(f.user.clone()),
            Json(Change {
                stall_minutes: 120,
                auto_retry,
                max_attempts,
                delay_minutes,
            }),
        )
    };
    let fault = async |text: &str| {
        sqlx::query("UPDATE downloads SET error_message=$1 WHERE status='failed'")
            .bind(text)
            .execute(&pool)
            .await
            .unwrap();
    };
    fault("Repair failed").await;
    assert_eq!(
        show(State(pool.clone())).await.unwrap().0["autoRetry"],
        false
    );
    assert_eq!(retry().await.unwrap(), None);
    assert!(configure(true, 0, 30).await.is_err());
    assert!(configure(true, 2, 1).await.is_err());
    let _ = configure(true, 1, 30).await.unwrap();
    // It failed an hour ago, before retries were switched on.
    assert_eq!(retry().await.unwrap(), None);
    sqlx::query("UPDATE app_settings SET value=value||'{\"enabledAt\":0}'")
        .execute(&pool)
        .await?;
    // Another release does not empty a disk or fix a connection.
    for text in [
        "Unpacking failed, write error or disk is full?",
        "Unpacking failed, input/output error",
        "Download timed out",
        "SABnzbd marked this download as failed without giving a reason.",
    ] {
        fault(text).await;
        assert_eq!(retry().await.unwrap(), None, "{text}");
    }
    fault("Repair failed").await;
    sqlx::query("UPDATE downloads SET completed_at=now()-interval '10 minutes'")
        .execute(&pool)
        .await?;
    assert_eq!(retry().await.unwrap(), None);
    sqlx::query("UPDATE downloads SET completed_at=now()-interval '1 hour'")
        .execute(&pool)
        .await?;
    // An attempt that never finished may have sent something. Leave it to a person.
    sqlx::query("UPDATE downloads SET nzb_info='{\"replacing\":1}' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await?;
    assert_eq!(retry().await.unwrap(), None);
    sqlx::query("UPDATE downloads SET nzb_info='{}' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await?;
    let done = retry().await.unwrap().unwrap();
    assert_eq!(done["outcome"], "grabbed", "{done}");
    assert_eq!(
        f.count("history WHERE data @> '{\"automatic\":true}' AND data->>'reason'='Repair failed'")
            .await,
        1
    );

    sqlx::query("UPDATE downloads SET status='failed',error_message='Repair failed',completed_at=now()-interval '1 hour' WHERE status='queued'")
        .execute(&pool).await?;
    // The last attempt is too recent, then the single allowed attempt is used up.
    let _ = configure(true, 5, 30).await.unwrap();
    assert_eq!(retry().await.unwrap(), None);
    sqlx::query("UPDATE history SET created_at=now()-interval '2 hours'")
        .execute(&pool)
        .await?;
    let _ = configure(true, 1, 30).await.unwrap();
    assert_eq!(retry().await.unwrap(), None);
    let _ = configure(true, 2, 30).await.unwrap();
    assert_eq!(retry().await.unwrap().unwrap()["outcome"], "none");
    assert_eq!(
        f.count("history WHERE data @> '{\"automatic\":true}'")
            .await,
        2
    );
    f.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn nothing_is_started_until_the_client_confirms_the_stop() -> Result<(), sqlx::Error> {
    let (pool, _serial) = automation::temporary_library().await?;
    let f = fixture(&pool).await?;
    let _ = save(
        State(pool.clone()),
        Extension(f.user.clone()),
        Json(Change {
            stall_minutes: 120,
            auto_retry: true,
            max_attempts: 3,
            delay_minutes: 30,
        }),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE app_settings SET value=value||'{\"enabledAt\":0}'")
        .execute(&pool)
        .await?;
    let id = f
        .download(
            "River.2024.1080p.WEB-ONE",
            "failed",
            "Repair failed",
            json!({}),
        )
        .await;
    let untouched = async || {
        assert_eq!(f.count("downloads").await, 1);
        assert_eq!(f.count("blacklisted_releases").await, 0);
        assert_eq!(f.count("history").await, 0);
    };
    let (failed, stalled) = (
        ("failed", json!({})),
        ("downloading", json!({"stalled":true})),
    );
    // HTTP 200 that refuses, HTTP 200 that lies, and no answer at all.
    for ((status, info), trouble) in [
        (&failed, Some(false)),
        (&failed, None),
        (&stalled, Some(true)),
        (&stalled, None),
    ] {
        *f.ignores.lock().unwrap() = trouble;
        f.down.store(trouble.is_none(), Ordering::Relaxed);
        let reset = async || {
            sqlx::query("UPDATE downloads SET status=$1,nzb_info=$2")
                .bind(status)
                .bind(info)
                .execute(&pool)
                .await
                .unwrap();
        };
        reset().await;
        let (code, Json(body)) = f.go(id).await.unwrap_err();
        assert_eq!(code, StatusCode::BAD_GATEWAY, "{status} {trouble:?} {body}");
        untouched().await;
        assert_eq!(
            f.count("downloads WHERE nzb_info ?| array['replacing','recovery']")
                .await,
            0
        );

        // An automatic attempt leaves its reason on the row and waits before the next.
        assert!(retry_next(&pool).await.is_err());
        untouched().await;
        assert_eq!(
                f.count("downloads WHERE nzb_info->'recovery'->>'outcome'='kept' AND nzb_info->'recovery'->>'message' LIKE '%Basement did not%' AND NOT nzb_info ? 'replacing'").await,
                1
            );
        assert_eq!(retry_next(&pool).await.unwrap(), None);
    }
    // Once the client does its part, the waiting attempt goes through.
    *f.ignores.lock().unwrap() = None;
    f.down.store(false, Ordering::Relaxed);
    sqlx::query("UPDATE downloads SET nzb_info=jsonb_set(nzb_info,'{recovery,at}','1')")
        .execute(&pool)
        .await?;
    let done = retry_next(&pool).await.unwrap().unwrap();
    assert_eq!(done["outcome"], "grabbed", "{done}");
    assert_eq!(f.count("downloads WHERE status='queued'").await, 1);
    f.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn pause_stops_automatic_replacement_only() -> Result<(), sqlx::Error> {
    let (pool, _serial) = automation::temporary_library().await?;
    let f = fixture(&pool).await?;
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES($1,$2,now())")
        .bind(recovery::CONFIG)
        .bind(json!({"autoRetry":true,"maxAttempts":3,"delayMinutes":30,"stallMinutes":120,"owner":f.user.id,"enabledAt":0}))
        .execute(&pool).await?;
    let id = f
        .download(
            "River.2024.1080p.WEB-ONE",
            "failed",
            "Repair failed",
            json!({}),
        )
        .await;
    let config = Recovery::load(&pool).await?;
    assert_eq!(recovery::due(&pool, &config).await?, Some(id));
    sqlx::query(
        "INSERT INTO app_settings(key,value,created_at) VALUES('retryPause:'||$1::text,'{}',now())",
    )
    .bind(f.movie)
    .execute(&pool)
    .await?;
    assert_eq!(retry_next(&pool).await.unwrap(), None);
    // Paused after the schedule picked it.
    assert_eq!(
        replace_download(&pool, &f.user, id, true).await.unwrap()["outcome"],
        "paused"
    );
    assert_eq!(
        (
            f.count("blacklisted_releases").await,
            f.count("downloads WHERE nzb_info ? 'replacing'").await
        ),
        (0, 0)
    );
    // Neither is a stalled download replaced. Its job stays in the client.
    sqlx::query("UPDATE downloads SET status='downloading',completed_at=NULL,nzb_info='{\"stalled\":true,\"idle\":{\"seconds\":7260,\"at\":0}}'")
        .execute(&pool)
        .await?;
    assert_eq!(retry_next(&pool).await.unwrap(), None);
    assert_eq!(
        replace_download(&pool, &f.user, id, true).await.unwrap()["outcome"],
        "paused"
    );
    assert_eq!(f.calls(), Vec::<String>::new());
    assert_eq!(f.count("downloads WHERE status='downloading' AND nzb_info @> '{\"stalled\":true}' AND NOT nzb_info ? 'replacing'").await, 1);
    // The button in Activity still works.
    assert_eq!(f.go(id).await.unwrap()["outcome"], "grabbed");
    assert_eq!(f.calls().len(), 1);
    // It also stops a stalled download when there is nothing to replace it with. The pause
    // outlasts both, so the schedule still leaves the title alone.
    sqlx::query("DELETE FROM downloads WHERE status='queued'")
        .execute(&pool)
        .await?;
    let last = f
        .download(
            "River.2024.1080p.WEB-TWO",
            "downloading",
            "",
            json!({"stalled":true,"idle":{"seconds":7260,"at":0}}),
        )
        .await;
    let done = f.go(last).await.unwrap();
    assert_eq!(done["outcome"], "none", "{done}");
    assert!(
        done["message"]
            .as_str()
            .unwrap()
            .starts_with("Release blocked and removed from Basement. No other release")
    );
    assert_eq!(f.calls().len(), 2);
    assert_eq!(f.count("downloads WHERE status<>'failed'").await, 0);
    assert_eq!(
        f.count("app_settings WHERE key LIKE 'retryPause:%'").await,
        1
    );
    sqlx::query("UPDATE downloads SET completed_at=now()-interval '1 hour'")
        .execute(&pool)
        .await?;
    assert_eq!(retry_next(&pool).await.unwrap(), None);
    // Without the pause, the same stall is replaced.
    sqlx::raw_sql("DELETE FROM downloads; DELETE FROM history; DELETE FROM blacklisted_releases; DELETE FROM app_settings WHERE key LIKE 'retryPause:%'").execute(&pool).await?;
    f.calls.lock().unwrap().clear();
    f.download(
        "River.2024.1080p.WEB-TWO",
        "downloading",
        "",
        json!({"stalled":true,"idle":{"seconds":7260,"at":0}}),
    )
    .await;
    assert_eq!(
        retry_next(&pool).await.unwrap().unwrap()["outcome"],
        "grabbed"
    );
    f.server.abort();
    Ok(())
}

#[test]
fn an_unavailable_search_says_that_nothing_was_sent() {
    for (why, said) in [
        (
            NO_INDEXER,
            "No indexer is set up, so nothing was sent. Add one, then look again.",
        ),
        (
            SILENT,
            "No indexer answered, so nothing was sent. Check your indexers, then look again.",
        ),
        (
            "The search did not finish.",
            "The search did not finish, so nothing was sent. You can look again.",
        ),
        (
            "Basement is offline. Start it first.",
            "Nothing was sent: Basement is offline. Start it first. You can look again.",
        ),
    ] {
        assert_eq!(unsent(why), said);
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn looking_again_after_the_indexer_returns_sends_one_release_and_keeps_the_pause()
-> Result<(), sqlx::Error> {
    let (pool, _serial) = automation::temporary_library().await?;
    let f = fixture(&pool).await?;
    sqlx::query(
        "INSERT INTO app_settings(key,value,created_at) VALUES('retryPause:'||$1::text,'{}',now())",
    )
    .bind(f.movie)
    .execute(&pool)
    .await?;
    let id = f
        .download(
            "River.2024.1080p.WEB-ONE",
            "downloading",
            "",
            json!({"stalled":true,"idle":{"seconds":7260,"at":0}}),
        )
        .await;
    sqlx::query("UPDATE indexers SET enabled=false")
        .execute(&pool)
        .await?;
    let none = f.go(id).await.unwrap();
    assert_eq!(none["outcome"], "unavailable", "{none}");
    assert_eq!(
        none["message"],
        "Release blocked and removed from Basement. No indexer is set up, so nothing was sent. Add one, then look again."
    );
    assert_eq!(f.count("downloads WHERE status<>'failed'").await, 0);

    // Two presses at once, one from the explanation and one from the row.
    sqlx::query("UPDATE indexers SET enabled=true")
        .execute(&pool)
        .await?;
    let (a, b) = tokio::join!(f.go(id), f.go(id));
    let (done, refused) = if a.is_ok() { (a, b) } else { (b, a) };
    assert_eq!(done.unwrap()["outcome"], "grabbed");
    assert_eq!(refused.unwrap_err().0, StatusCode::CONFLICT);
    assert_eq!(f.count("downloads WHERE status='queued'").await, 1);
    assert_eq!(f.calls().len(), 1);
    assert_eq!(
        f.count("app_settings WHERE key LIKE 'retryPause:%'").await,
        1
    );
    f.server.abort();
    Ok(())
}
