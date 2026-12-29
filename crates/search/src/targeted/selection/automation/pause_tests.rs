//! "Pause retries" of one title, checked against the simulated clients of the storage tests.
use super::storage_tests::*;
use super::*;
use std::sync::atomic::Ordering;

async fn request(pool: &PgPool, method: reqwest::Method, id: Uuid) -> (u16, Value) {
    let user = User {
        id: Uuid::new_v4(),
        email: "admin@test".into(),
        full_name: None,
        is_admin: true,
    };
    let app = pause::router()
        .layer(Extension(user))
        .with_state(pool.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/automation/pauses/{id}",
        listener.local_addr().unwrap()
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let reply = reqwest::Client::new()
        .request(method, url)
        .send()
        .await
        .unwrap();
    let status = reply.status().as_u16();
    let body = reply.json().await.unwrap();
    server.abort();
    (status, body)
}

impl Lab {
    async fn movie(&self, title: &str) -> Uuid {
        sqlx::query_scalar("SELECT id FROM movies WHERE title=$1")
            .bind(title)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
    async fn pause_retries(&self) -> Value {
        let id = self.movie("River").await;
        let (status, body) = request(&self.pool, reqwest::Method::PUT, id).await;
        assert_eq!(status, 200);
        body
    }
    async fn resume_retries(&self) {
        let id = self.movie("River").await;
        assert_eq!(
            request(&self.pool, reqwest::Method::DELETE, id).await.0,
            200
        );
    }
    /// Many checks over several days, each as after a restart.
    async fn sends_nothing(&self, label: &str) {
        let (jobs, sent) = (self.client.jobs(), self.sent());
        for minutes in [31, 400, 2880, 14400] {
            self.wait(minutes).await;
            CACHE.lock().unwrap().clear();
            assert_eq!(self.check().await, None, "{label} after {minutes}");
        }
        assert_eq!((self.client.jobs(), self.sent()), (jobs, sent), "{label}");
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn pause_holds_for_every_client_release_and_restart() -> Result<(), sqlx::Error> {
    for kind in KINDS {
        let (pool, _serial) = temporary_library().await?;
        let lab = lab(&pool, kind).await?;
        assert_eq!(lab.check().await.as_deref(), Some(ONE));
        lab.lose_disk(kind, 31).await;
        let said = lab.pause_retries().await;
        assert_eq!(
            (&said["sending"], &said["running"]),
            (&json!(false), &Value::Null),
            "{said}"
        );
        lab.sends_nothing(kind).await;
        // The best release disappears: no alternative either.
        lab.client.gone.store(true, Ordering::Relaxed);
        lab.sends_nothing("alternative").await;
        // The failed client is switched off and another one could take over.
        sqlx::query("INSERT INTO download_clients(name,type,settings,priority,created_at) SELECT 'Attic',type,settings,2,now() FROM download_clients").execute(&pool).await?;
        sqlx::query("UPDATE download_clients SET enabled=false WHERE name='Basement'")
            .execute(&pool)
            .await?;
        lab.sends_nothing("second client").await;
        // Control: without the pause the other client gets the other release at once.
        // Torrent content differs, so the old job does not matter.
        lab.resume_retries().await;
        let next = lab.check().await;
        assert!(next.as_deref().is_some_and(|t| t != ONE), "{kind} {next:?}");
        let client: String = sqlx::query_scalar("SELECT c.name FROM downloads d JOIN download_clients c ON c.id=d.download_client_id WHERE d.status='queued'").fetch_one(&pool).await?;
        assert_eq!(client, "Attic");
        lab.server.abort();
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn pause_leaves_other_titles_manual_search_and_running_jobs_alone() -> Result<(), sqlx::Error>
{
    let (pool, _serial) = temporary_library().await?;
    let lab = lab(&pool, "sabnzbd").await?;
    lab.check().await.unwrap();
    // While a job runs, a pause does not touch it and says so.
    let jobs = lab.client.jobs();
    assert_eq!(lab.pause_retries().await["running"], "Basement");
    assert_eq!(lab.client.jobs(), jobs);
    lab.lose_disk("sabnzbd", 400).await;
    // Activity shows the state on the row, and offers nothing where nothing would retry.
    let row = async |mode: &str| {
        sqlx::query("UPDATE app_settings SET value=jsonb_set(value,'{rules,movies,mode}',to_jsonb($1::text)) WHERE key=$2").bind(mode).bind(CONFIG).execute(&pool).await.unwrap();
        let user = User {
            id: Uuid::new_v4(),
            email: String::new(),
            full_name: None,
            is_admin: true,
        };
        let app = hamster_jobs::router()
            .layer(Extension(user))
            .with_state(pool.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/queue/history?status=failed",
            listener.local_addr().unwrap()
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let data: Value = reqwest::get(url).await.unwrap().json().await.unwrap();
        server.abort();
        data["data"][0]["retries"].clone()
    };
    assert_eq!(row("automatic").await["by"], "admin@test");
    assert_eq!(row("assisted").await["paused"], true);
    lab.resume_retries().await;
    assert_eq!(row("assisted").await, Value::Null);
    assert_eq!(row("automatic").await, json!({"paused":false}));
    lab.pause_retries().await;
    // Another title is still picked by the schedule.
    sqlx::query("INSERT INTO movies(title,year,quality_profile_id,requested,created_at) SELECT 'Harbor',2023,id,true,now() FROM quality_profiles").execute(&pool).await?;
    let config = settings(&mut *pool.acquire().await?).await.unwrap();
    let picked = candidate(&mut *pool.acquire().await?, &config, None, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(picked.3, "Harbor 2023");
    sqlx::query("DELETE FROM movies WHERE title='Harbor'")
        .execute(&pool)
        .await?;
    // Clearing a hold is something else.
    let river = lab.movie("River").await;
    sqlx::query("UPDATE app_settings SET value=value||'{\"phase\":\"hold\"}' WHERE key LIKE 'searchAttempt:%'").execute(&pool).await?;
    let _ = reset(State(pool.clone()), Json(Item { item_id: river }))
        .await
        .unwrap();
    assert!(pause::active(&pool, river).await.unwrap());
    let admin = User {
        id: sqlx::query_scalar("SELECT id FROM users")
            .fetch_one(&pool)
            .await?,
        full_name: None,
        email: String::new(),
        is_admin: true,
    };
    // One search by hand finds and sends a release, see below. A bulk run is no decision
    // about this title.
    let batch = inspect(&pool, Trigger::Batch(admin.clone()), Some(river))
        .await
        .unwrap()
        .0;
    assert_eq!(
        (&batch["found"], &batch["message"]),
        (&json!(false), &json!(pause::SKIPPED))
    );
    // One search by hand finds and sends a release. The pause stays.
    let found = inspect(&pool, Trigger::Search(admin.clone()), Some(river))
        .await
        .unwrap()
        .0;
    let token = serde_json::from_value(found["confirmToken"].clone()).unwrap();
    let sent = dispatch_checked(&pool, admin, token, false)
        .await
        .unwrap()
        .0;
    assert_eq!(sent["grabbed"], true);
    lab.lose_disk("sabnzbd", 400).await;
    lab.sends_nothing("after a failed manual download").await;
    // It arrives: the pause ends, and a later request starts clean.
    assert_eq!(pause::sweep(&pool).await?, 0);
    sqlx::query("UPDATE movies SET has_file=true")
        .execute(&pool)
        .await?;
    assert_eq!(pause::sweep(&pool).await?, 1);
    assert_eq!(request(&pool, reqwest::Method::PUT, river).await.0, 409);
    lab.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn pause_during_a_check_wins_or_says_so() -> Result<(), sqlx::Error> {
    // Between the search and the send.
    let (pool, _serial) = temporary_library().await?;
    let lab = lab(&pool, "sabnzbd").await?;
    let river = lab.movie("River").await;
    let owner = User {
        id: sqlx::query_scalar("SELECT id FROM users")
            .fetch_one(&pool)
            .await?,
        full_name: None,
        email: String::new(),
        is_admin: true,
    };
    let found = inspect(&pool, Trigger::Preview(owner.clone()), Some(river))
        .await
        .unwrap()
        .0;
    let token = serde_json::from_value(found["confirmToken"].clone()).unwrap();
    assert_eq!(lab.pause_retries().await["sending"], false);
    let out = dispatch_checked(&pool, owner, token, true).await.unwrap().0;
    assert_eq!(out["message"], pause::SKIPPED);
    assert_eq!((lab.sent(), lab.attempt().await.0.as_str()), (0, "skipped"));
    // Already being sent: the answer admits it.
    sqlx::query("UPDATE app_settings SET value=value||'{\"phase\":\"sending\"}' WHERE key LIKE 'searchAttempt:%'").execute(&pool).await?;
    assert_eq!(lab.pause_retries().await["sending"], true);
    lab.server.abort();
    Ok(())
}

/// Pauses at every point of a scheduled check. Whatever the answer calls unsent stays unsent.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_pause_during_a_send_never_lies() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    let lab = lab(&pool, "sabnzbd").await?;
    let (mut stopped, mut admitted) = (0, 0);
    for round in 0..60 {
        let before = lab.sent();
        let sender = tokio::spawn({
            let pool = pool.clone();
            async move { inspect(&pool, Trigger::Schedule, None).await.is_ok() }
        });
        tokio::time::sleep(Duration::from_millis(round)).await;
        let said = lab.pause_retries().await;
        let known = lab.sent();
        sender.await.unwrap();
        let after = lab.sent();
        assert!(after - before <= 1);
        if after > known {
            // Sent after the pause was confirmed, so the answer must have said so.
            assert_eq!(said["sending"], true, "round {round}: {said}");
        }
        if said["sending"] == false && said["running"].is_null() {
            assert_eq!(after, before, "round {round}: {said}");
            stopped += 1;
        } else {
            admitted += 1;
        }
        // Nothing follows while it is paused.
        assert_eq!(lab.check().await, None);
        assert_eq!(lab.sent(), after);
        lab.resume_retries().await;
        lab.client.clear();
        sqlx::raw_sql(
            "DELETE FROM downloads; DELETE FROM app_settings WHERE key LIKE 'searchAttempt:%'",
        )
        .execute(&pool)
        .await?;
    }
    // The delays covered both outcomes.
    assert!(stopped > 0 && admitted > 0, "{stopped} {admitted}");
    lab.server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_pause_covers_one_episode_and_survives_archiving() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('HD','tv',5,'[{\"id\":5,\"allowed\":true}]',now());
        INSERT INTO tv_shows(title,quality_profile_id,created_at) SELECT 'Skyline',id,now() FROM quality_profiles;
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,requested,created_at)
            SELECT id,id,1,n,'Part',current_date-9,true,now()+n*interval '1 second' FROM tv_shows,generate_series(1,2) n;
        INSERT INTO downloads(title,status,error_message,episode_id,created_at,completed_at)
            SELECT 'Skyline.S01E01','failed','Repair failed',id,now(),now() FROM episodes WHERE episode_number=1;")
        .execute(&pool)
        .await?;
    let config = Settings {
        rules: [(
            "tvshows".to_owned(),
            Rule {
                mode: Mode::Automatic,
                upgrades: false,
            },
        )]
        .into(),
        ..Settings::default()
    };
    let episodes: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM episodes ORDER BY episode_number")
        .fetch_all(&pool)
        .await?;
    let show: Uuid = sqlx::query_scalar("SELECT id FROM tv_shows")
        .fetch_one(&pool)
        .await?;
    let next = async || {
        let mut conn = pool.acquire().await.unwrap();
        let row = candidate(&mut conn, &config, None, None).await.unwrap();
        row.map(|row| row.2)
    };
    assert_eq!(next().await, Some(episodes[0]));
    let (status, _) = request(&pool, reqwest::Method::PUT, episodes[0]).await;
    assert_eq!(status, 200);
    assert_eq!(next().await, Some(episodes[1]));
    assert!(!pause::only_paused(&pool, show, None).await.unwrap());
    // A show is no title of its own.
    assert_eq!(request(&pool, reqwest::Method::PUT, show).await.0, 409);
    // Archiving hides the failure, not the pause.
    sqlx::query("UPDATE downloads SET nzb_info='{\"archivedFailure\":true}'")
        .execute(&pool)
        .await?;
    let paused = pause::list(State(pool.clone())).await.unwrap().0;
    assert_eq!(paused[0]["itemId"], json!(episodes[0]), "{paused}");
    assert_eq!(paused[0]["parentId"], json!(show));
    assert_eq!(paused[0]["title"], "Skyline · S01E01 · Part");
    assert_eq!(paused[0]["by"], "admin@test");
    assert_eq!(
        request(&pool, reqwest::Method::PUT, episodes[1]).await.0,
        200
    );
    assert_eq!(next().await, None);
    assert!(pause::only_paused(&pool, show, None).await.unwrap());
    assert!(!pause::only_paused(&pool, show, Some(2)).await.unwrap());
    assert_eq!(
        request(&pool, reqwest::Method::DELETE, episodes[0]).await.0,
        200
    );
    assert_eq!(next().await, Some(episodes[0]));
    // Removing the show ends the other pause.
    sqlx::raw_sql("DELETE FROM episodes; DELETE FROM tv_shows")
        .execute(&pool)
        .await?;
    assert_eq!(pause::sweep(&pool).await?, 1);
    Ok(())
}
