use super::*;
use client::Action;
use sqlx::postgres::PgPoolOptions;
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Polls share one lock and one list of unreachable clients, so these tests take turns.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn operator() -> Extension<User> {
    Extension(User {
        id: Uuid::nil(),
        full_name: None,
        email: String::new(),
        is_admin: true,
    })
}

#[test]
fn rejects_non_admin_and_caps_query_limits() {
    assert_eq!(
        admin(User {
            id: Uuid::nil(),
            full_name: None,
            email: String::new(),
            is_admin: false
        })
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    let query = Filter {
        page: Some(-1),
        limit: Some(500),
        ..Default::default()
    };
    assert_eq!((query.offset(), query.limit()), (0, 200));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn poll_and_change_tracked_downloads() {
    let _serial = SERIAL.lock().await;
    let cancelled = Arc::new(AtomicBool::new(false));
    let observed = cancelled.clone();
    let fixture=Router::new().route("/api",get(move |Query(q):Query<HashMap<String,String>>|{
        let cancelled=cancelled.clone();
        async move{
            assert_eq!(q["apikey"],"secret");
            if let Some(action)=q.get("name"){
                assert_eq!(q["value"],"SABnzbd_nzo_1");
                if action=="delete"{assert_eq!(q["del_files"],"0");cancelled.store(true,Ordering::Relaxed);}
                return Json(json!({"status":true}))
            }
            if q["mode"]=="queue"{
                Json(json!({"queue":{"slots":[{"nzo_id":"SABnzbd_nzo_1","status":"Downloading","percentage":"61.25","mbleft":"1.0","timeleft":"00:01:04"},{"nzo_id":"not_ours"}]}}))
            }else{
                Json(json!({"history":{"slots":[{"nzo_id":"finished","status":"Completed","storage":"/incoming/film.mkv"},{"nzo_id":"failed","status":"Failed"}]}}))
            }
        }
    }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(socket, fixture).await.unwrap() });
    // One session with shadow tables, no reads of actual clients.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING DEFAULTS);
        CREATE TEMP TABLE download_clients (LIKE public.download_clients INCLUDING DEFAULTS);
        CREATE TEMP TABLE history (LIKE public.history INCLUDING DEFAULTS);
        CREATE TEMP TABLE unmatched_files(status TEXT);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let client = Uuid::new_v4();
    sqlx::query("INSERT INTO download_clients(id,name,type,created_at) VALUES($1,'example','sabnzbd',now())")
        .bind(client).execute(&pool).await.unwrap();
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO downloads(id,title,external_id,download_client_id,created_at) VALUES($1,'Film','SABnzbd_nzo_1',$2,now()),(gen_random_uuid(),'Done','finished',$2,now()),(gen_random_uuid(),'Mistake','failed',$2,now())")
        .bind(id).bind(client).execute(&pool).await.unwrap();
    assert!(monitor::refresh(&pool).await.is_err());
    assert_eq!(
        counts(State(pool.clone()), operator()).await.unwrap().0["unreachable"],
        json!([{"name":"example","type":"sabnzbd"}])
    );
    sqlx::query("UPDATE download_clients SET settings=$1 WHERE id=$2")
        .bind(json!({"host":"127.0.0.1","port":port,"apiKey":"secret","remotePath":"/incoming","localPath":"/local"})).bind(client).execute(&pool).await.unwrap();
    monitor::refresh(&pool).await.unwrap();
    let rows = queue(State(pool.clone()), operator()).await.unwrap().0;
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["progress"], 61.25);
    assert_eq!(rows[0]["eta"], 64);
    assert_eq!(rows[0]["remaining"], "1048576");
    assert!(!rows.to_string().contains("secret"));
    let stats = counts(State(pool.clone()), operator()).await.unwrap().0;
    assert_eq!(stats["active"], 1);
    assert_eq!(stats["importing"], 1);
    assert_eq!(stats["failed"], 1);
    let importing = queue_history(
        State(pool.clone()),
        operator(),
        Query(Filter {
            status: Some("importing".into()),
            ..Default::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(importing["data"][0]["outputPath"], "/local/film.mkv");
    assert_eq!(stats["unreachable"], json!([]));
    let search = history(
        State(pool.clone()),
        operator(),
        Query(Filter {
            q: Some(" miST ".into()),
            ..Default::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(search["meta"]["total"], 1);
    assert_eq!(search["data"][0]["sourceTitle"], "Mistake");
    let history = history(
        State(pool.clone()),
        operator(),
        Query(Filter {
            limit: Some(1),
            ..Default::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(history["data"].as_array().unwrap().len(), 1);
    assert_eq!(history["meta"]["total"], 2);
    let totals = summary(State(pool.clone()), operator(), Query(Filter::default()))
        .await
        .unwrap()
        .0;
    assert_eq!(totals["summary"]["download_completed"], 1);
    let user = || {
        Extension(User {
            id: Uuid::nil(),
            full_name: None,
            email: String::new(),
            is_admin: true,
        })
    };
    let state = || State(pool.clone());
    let debug = maintenance::debug(state(), user()).await.unwrap().0;
    assert_eq!(debug["counts"]["active"], 1);
    for secret in [
        "secret",
        "/local",
        "Mistake",
        "Film",
        "SABnzbd_nzo_1",
        "example",
    ] {
        assert!(!debug.to_string().contains(secret));
    }
    let failure = sqlx::query_scalar("SELECT id FROM downloads WHERE status='failed'")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE downloads SET error_message='Disk full' WHERE id=$1")
        .bind(failure)
        .execute(&pool)
        .await
        .unwrap();
    for (term, expected) in [("mistaKE", 1), ("example", 1), (" disk FULL ", 1), ("%", 0)] {
        let matches = queue_history(
            state(),
            operator(),
            Query(Filter {
                status: Some("failed".into()),
                q: Some(term.into()),
                limit: Some(1),
                ..Filter::default()
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(matches["meta"]["total"], expected);
    }
    let archive = |restore| {
        maintenance::archive(
            state(),
            user(),
            Query(Filter::default()),
            Json(maintenance::Archive {
                ids: vec![failure, id],
                restore,
            }),
        )
    };
    assert_eq!(archive(false).await.unwrap().0["count"], 1);
    assert_eq!(counts(state(), operator()).await.unwrap().0["failed"], 0);
    assert_eq!(failed(state(), operator()).await.unwrap().0, json!([]));
    let archived = queue_history(
        state(),
        operator(),
        Query(Filter {
            status: Some("failed".into()),
            severity: Some("archived".into()),
            ..Filter::default()
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(archived["meta"]["total"], 1);
    assert_eq!(archive(true).await.unwrap().0["count"], 1);
    assert_eq!(counts(state(), operator()).await.unwrap().0["failed"], 1);
    let movie = Uuid::new_v4();
    sqlx::query("UPDATE downloads SET movie_id=$1 WHERE id=$2")
        .bind(movie)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let extra:Uuid=sqlx::query_scalar("INSERT INTO downloads(movie_id,download_client_id,title,progress,external_id,created_at) VALUES($1,$2,'Film',91,'other',now()) RETURNING id").bind(movie).bind(client).fetch_one(&pool).await.unwrap();
    let duplicates = |pause_id, keep_id| {
        maintenance::deduplicate(
            state(),
            user(),
            Json(maintenance::Choice { pause_id, keep_id }),
        )
    };
    assert_eq!(
        duplicates(None, None).await.unwrap().0["duplicates"][0]["pauseId"],
        json!(id)
    );
    assert_eq!(
        duplicates(Some(extra), Some(id)).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        duplicates(Some(id), Some(extra)).await.unwrap().0["paused"],
        1
    );
    assert!(!observed.load(Ordering::Relaxed));
    assert_eq!(
        queue(state(), operator())
            .await
            .unwrap()
            .0
            .as_array()
            .unwrap()
            .len(),
        2
    );
    sqlx::query("UPDATE downloads SET status='completed' WHERE id=$1")
        .bind(extra)
        .execute(&pool)
        .await
        .unwrap();
    for action in [Action::Resume, Action::Cancel] {
        assert_eq!(
            monitor::change(&pool, id, action).await.unwrap(),
            StatusCode::NO_CONTENT
        )
    }
    assert!(observed.load(Ordering::Relaxed));
    assert_eq!(queue(State(pool), operator()).await.unwrap().0, json!([]));
    server.abort();
}

#[tokio::test]
async fn poll_rpc_clients_and_reject_bulk_commands() {
    use axum::{http::HeaderMap, response::IntoResponse};
    use client::Remote;
    let fixture=Router::new()
        .route("/jsonrpc",post(|Json(body):Json<Value>|async move{
            let result=match body["method"].as_str().unwrap(){
                "listgroups"=>json!([{"NZBID":12,"FileSizeMB":20,"RemainingFileSizeMB":15,"Status":"DOWNLOADING"}]),
                "history"=>json!([{"NZBID":13,"Status":"SUCCESS/ALL","DestDir":"/done/nzb"}]),
                "editqueue"=>{assert_eq!(body["params"],json!(["GroupPause","",[12]]));json!(true)},
                _=>unreachable!()
            };
            Json(json!({"result":result}))
        }))
        .route("/transmission/rpc",post(|headers:HeaderMap,Json(body):Json<Value>|async move{
            if !headers.contains_key("x-transmission-session-id"){
                return (StatusCode::CONFLICT,[("x-transmission-session-id","session")]).into_response()
            }
            assert_eq!(headers["x-transmission-session-id"],"session");
            if body["method"]=="torrent-remove"{
                assert_eq!(body["arguments"]["delete-local-data"],false);
            }
            Json(json!({"result":"success","arguments":{"torrents":[{"hashString":"transmission","status":4,"percentDone":0.5,"eta":45,"leftUntilDone":550}]}})).into_response()
        }))
        .route("/json",post(|headers:HeaderMap,Json(body):Json<Value>|async move{
            if body["method"]=="auth.login"{
                return ([("set-cookie","_session=fixture; HttpOnly")],Json(json!({"result":true}))).into_response()
            }
            assert_eq!(headers["cookie"],"_session=fixture");
            match body["method"].as_str().unwrap() {
                "core.get_torrents_status"=>Json(json!({"result":{"deluge":{"name":"folder","state":"Seeding","save_path":"/done","progress":100}}})).into_response(),
                "core.remove_torrent"=>{assert_eq!(body["params"],json!(["deluge",false]));Json(json!({"result":true})).into_response()},
                _=>unreachable!()
            }
        }))
        .route("/api/v2/auth/login",post(||async{([("set-cookie","SID=fixture; HttpOnly")],"Ok.")}))
        .route("/api/v2/torrents/info",get(|headers:HeaderMap|async move{
            assert_eq!(headers["cookie"],"SID=fixture");
            Json(json!([{"hash":"qbittorrent","state":"stoppedDL","progress":0.75}]))
        }))
        .route("/api/v2/torrents/delete",post(|body:String|async move{
            assert!(body.contains("deleteFiles=false"));StatusCode::OK
        }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(socket, fixture).await.unwrap() });
    for (kind, status, progress) in [
        ("nzbget", "downloading", 25.),
        ("transmission", "downloading", 50.),
        ("deluge", "importing", 100.),
        ("qbittorrent", "paused", 75.),
    ] {
        let mut remote = Remote::new(kind, &json!({"host":"127.0.0.1","port":port})).unwrap();
        remote.login().await.unwrap();
        let updates = remote.updates().await.unwrap();
        assert_eq!(updates[0].status, status);
        assert_eq!(updates[0].progress, progress);
        assert!(remote.change("all", Action::Cancel).await.is_err());
        assert!(remote.change("a,b", Action::Cancel).await.is_err());
        if kind == "nzbget" {
            assert_eq!(updates[1].output.as_deref(), Some("/done/nzb"));
            assert!(remote.change("12", Action::Cancel).await.is_err());
            remote.change("12", Action::Pause).await.unwrap();
        } else {
            remote.change(&updates[0].id, Action::Cancel).await.unwrap();
        }
    }
    server.abort();
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn bulk_archive_routine_failures_in_one_request() {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING DEFAULTS);
        CREATE TEMP TABLE download_clients (LIKE public.download_clients INCLUDING DEFAULTS);
        CREATE TEMP TABLE unmatched_files(status TEXT);
        -- A retry loop: more rows than one page or one id-based archive request.
        INSERT INTO downloads(title,status,error_message,created_at,completed_at)
          SELECT 'Star.Trek.S01E01.1080p','failed','Download timed out',now(),now()
          FROM generate_series(1,250);
        INSERT INTO downloads(title,status,error_message,created_at,completed_at) VALUES
          ('Old.Release','failed','missing articles',now()-interval '40 days',now()-interval '40 days'),
          ('Needs.Look','failed','Unknown indexer response',now(),now()),
          ('Needs.Look.Too','failed','Unknown indexer response',now(),now()),
          ('Done','completed',NULL,now(),now());",
    )
    .execute(&pool)
    .await
    .unwrap();
    let state = || State(pool.clone());
    let admin = |is_admin| {
        Extension(User {
            id: Uuid::nil(),
            full_name: None,
            email: String::new(),
            is_admin,
        })
    };
    let bulk =
        |req: maintenance::ArchiveAll| maintenance::archive_all(state(), admin(true), Json(req));
    let stats = counts(state(), operator()).await.unwrap().0;
    assert_eq!(
        (stats["failed"].as_i64(), stats["failedRoutine"].as_i64()),
        (Some(2), Some(251))
    );

    let forbidden = maintenance::archive_all(state(), admin(false), Json(Default::default()));
    assert_eq!(forbidden.await.unwrap_err().0, StatusCode::FORBIDDEN);
    for bad in [
        maintenance::ArchiveAll {
            older_than_days: Some(0),
            ..Default::default()
        },
        maintenance::ArchiveAll {
            batch: Some(Uuid::new_v4()),
            ..Default::default()
        },
    ] {
        assert_eq!(bulk(bad).await.unwrap_err().0, StatusCode::BAD_REQUEST);
    }

    // Previews change nothing and honour the Failed view's search and an age limit.
    let preview = |q: Option<&str>, older_than_days| {
        bulk(maintenance::ArchiveAll {
            dry_run: true,
            q: q.map(Into::into),
            older_than_days,
            ..Default::default()
        })
    };
    let all = preview(None, None).await.unwrap().0;
    assert_eq!(
        (all["count"].as_i64(), &all["batch"]),
        (Some(251), &Value::Null)
    );
    assert_eq!(
        preview(Some(" old.REL "), None).await.unwrap().0["count"],
        1
    );
    assert_eq!(preview(None, Some(30)).await.unwrap().0["count"], 1);
    assert_eq!(counts(state(), operator()).await.unwrap().0["archived"], 0);

    // A failure that arrives after the preview is left for the next decision.
    sqlx::query("INSERT INTO downloads(title,status,error_message,created_at) VALUES('Late','failed','timed out',now()+interval '1 second')")
        .execute(&pool)
        .await
        .unwrap();
    let done = bulk(maintenance::ArchiveAll {
        before: all["before"].as_f64(),
        ..Default::default()
    })
    .await
    .unwrap()
    .0;
    assert_eq!(done["count"], 251);
    let batch: Uuid = serde_json::from_value(done["batch"].clone()).unwrap();
    let stats = counts(state(), operator()).await.unwrap().0;
    // Attention failures are never bulk archived.
    assert_eq!(
        (
            stats["failed"].as_i64(),
            stats["failedRoutine"].as_i64(),
            stats["archived"].as_i64()
        ),
        (Some(2), Some(1), Some(251))
    );

    // Undo restores exactly that batch, not failures archived one at a time.
    let attention: Uuid = sqlx::query_scalar("SELECT id FROM downloads WHERE title='Needs.Look'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let single = maintenance::archive(
        state(),
        admin(true),
        Query(Filter::default()),
        Json(maintenance::Archive {
            ids: vec![attention],
            restore: false,
        }),
    );
    assert_eq!(single.await.unwrap().0["count"], 1);
    let undo = bulk(maintenance::ArchiveAll {
        restore: true,
        batch: Some(batch),
        ..Default::default()
    });
    assert_eq!(undo.await.unwrap().0["count"], 251);
    let stats = counts(state(), operator()).await.unwrap().0;
    assert_eq!(
        (
            stats["failed"].as_i64(),
            stats["failedRoutine"].as_i64(),
            stats["archived"].as_i64()
        ),
        (Some(1), Some(252), Some(1))
    );
    let leftover: i64 =
        sqlx::query_scalar("SELECT count(*) FROM downloads WHERE nzb_info ? 'archiveBatch'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(leftover, 0);

    // Restoring everything archived is one request too.
    let restore = bulk(maintenance::ArchiveAll {
        restore: true,
        ..Default::default()
    });
    assert_eq!(restore.await.unwrap().0["count"], 1);
    assert_eq!(counts(state(), operator()).await.unwrap().0["archived"], 0);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn members_see_only_their_requests_without_internals() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    for table in [
        "downloads",
        "download_clients",
        "history",
        "unmatched_files",
        "users",
        "recommendation_feedback",
        "movies",
        "tv_shows",
        "episodes",
        "albums",
        "books",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS)"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "CREATE FUNCTION pg_temp.k(n int) RETURNS uuid LANGUAGE sql IMMUTABLE AS
           $$ SELECT ('00000000-0000-4000-8000-'||lpad(n::text,12,'0'))::uuid $$;
        INSERT INTO users(id,email,password,created_at) SELECT pg_temp.k(n),n||'@example.invalid','',now()
          FROM unnest(ARRAY[1,2,3]) n;
        INSERT INTO download_clients(id,name,type,created_at) VALUES(pg_temp.k(9),'Basement SAB','sabnzbd',now());
        INSERT INTO movies(id,tmdb_id,title,created_at) VALUES
          (pg_temp.k(10),'10','Harbor Lights',now()),(pg_temp.k(11),'11','Private Eyes',now()),(pg_temp.k(12),'12','Stalled',now());
        INSERT INTO tv_shows(id,tmdb_id,title,created_at) VALUES(pg_temp.k(20),'20','Skyline',now());
        INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,title,created_at) VALUES
          (pg_temp.k(21),pg_temp.k(20),pg_temp.k(20),1,1,'Pilot',now()),(pg_temp.k(22),pg_temp.k(20),pg_temp.k(20),2,1,'Return',now());
        INSERT INTO recommendation_feedback(id,user_id,media_type,external_id,action,created_at) VALUES
          (pg_temp.k(31),pg_temp.k(1),'movie','10','requested',now()),(pg_temp.k(32),pg_temp.k(1),'tv','20','requested',now()),
          (pg_temp.k(33),pg_temp.k(1),'movie','12','requested',now()),
          -- Saving is private and is not a request.
          (pg_temp.k(34),pg_temp.k(1),'movie','11','interested',now()),
          (pg_temp.k(35),pg_temp.k(2),'movie','11','requested',now());
        UPDATE users u SET preferences=jsonb_build_object('requestNotes',jsonb_build_object(f.id::text,
          jsonb_build_object('stamp',extract(epoch from f.created_at)::text,'season',2)))
          FROM recommendation_feedback f WHERE f.user_id=u.id AND f.media_type='tv';
        INSERT INTO downloads(id,title,status,progress,movie_id,tv_show_id,episode_id,external_id,output_path,error_message,download_client_id,created_at,updated_at) VALUES
          (pg_temp.k(41),'Harbor.Lights.1080p-GRP','downloading',43,pg_temp.k(10),NULL,NULL,'nzo_1','/downloads/a',NULL,pg_temp.k(9),now(),now()),
          (pg_temp.k(42),'Private.Eyes.1080p-GRP','downloading',10,pg_temp.k(11),NULL,NULL,'nzo_2','/downloads/b',NULL,pg_temp.k(9),now(),now()),
          (pg_temp.k(43),'Skyline.S01E01-GRP','queued',0,NULL,pg_temp.k(20),pg_temp.k(21),'nzo_3',NULL,NULL,pg_temp.k(9),now(),now()),
          (pg_temp.k(44),'Skyline.S02E01-GRP','queued',0,NULL,pg_temp.k(20),pg_temp.k(22),'nzo_4',NULL,NULL,pg_temp.k(9),now(),now()),
          (pg_temp.k(45),'Stalled-GRP','failed',0,pg_temp.k(12),NULL,NULL,'nzo_5','/downloads/c','Basement SAB: disk full at /downloads',pg_temp.k(9),now(),now()),
          (pg_temp.k(46),'Private.Eyes.Old-GRP','failed',0,pg_temp.k(11),NULL,NULL,'nzo_6',NULL,'disk full',pg_temp.k(9),now(),now()),
          (pg_temp.k(47),'Private.Eyes.Stuck-GRP','importing',100,pg_temp.k(11),NULL,NULL,'nzo_7',NULL,NULL,pg_temp.k(9),now(),now()-interval '1 hour');
        UPDATE downloads SET nzb_info='{\"stalled\":true,\"idle\":{\"seconds\":7200,\"at\":1},\"hint\":\"Basement hint\",\"recovery\":{\"message\":\"removed from Basement SAB\"}}'
          WHERE id=pg_temp.k(41);
        INSERT INTO unmatched_files(root_folder_id,relative_path,file_name,media_type,status,created_at)
          VALUES(pg_temp.k(9),'x/unknown.mkv','unknown.mkv','movies','pending',now());
        INSERT INTO history(event_type,source_title,download_id,movie_id,data,created_at) VALUES
          ('grabbed','Harbor.Lights.1080p-GRP',pg_temp.k(41),pg_temp.k(10),'{\"indexer\":\"Secret indexer\"}',now()),
          ('grabbed','Private.Eyes.1080p-GRP',pg_temp.k(42),pg_temp.k(11),'{\"indexer\":\"Secret indexer\"}',now()),
          ('import_completed','Harbor.Lights.1080p-GRP',pg_temp.k(41),pg_temp.k(10),'{\"filesImported\":2}',now()),
          ('download_failed','Stalled-GRP',pg_temp.k(45),pg_temp.k(12),'{\"error\":\"Basement SAB: disk full\"}',now()),
          ('download_failed','Stalled-GRP',pg_temp.k(45),pg_temp.k(12),'{}',now());",
    )
    .execute(&pool)
    .await
    .unwrap();
    let get = async |user: u128, path: &str| -> Value {
        let id = Uuid::from_u128(0x4000_8000_0000_0000_0000 | user);
        let response = router()
            .with_state(pool.clone())
            .layer(Extension(User {
                id,
                full_name: None,
                email: String::new(),
                is_admin: user == 3,
            }))
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    };
    let titles = |rows: &Value| -> Vec<String> {
        let mut titles: Vec<_> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["title"].as_str().unwrap().to_owned())
            .collect();
        titles.sort();
        titles
    };
    // The operator still sees everything.
    let all = get(3, "/queue").await;
    assert_eq!(all.as_array().unwrap().len(), 4);
    assert_eq!(all[0]["downloadClient"], "Basement SAB");
    let stats = get(3, "/activity/counts").await;
    assert_eq!(
        (&stats["active"], &stats["unmatchedPending"]),
        (&json!(4), &json!(1))
    );

    // A member sees the title they asked for and only the season they asked for.
    let mine = get(1, "/queue").await;
    assert_eq!(titles(&mine), ["Harbor Lights", "Skyline"]);
    for row in mine.as_array().unwrap() {
        assert!(row.get("downloadClient").is_none(), "{row}");
        if row["title"] == "Skyline" {
            assert_eq!(row["media"]["seasonNumber"], 2);
        } else {
            assert_eq!(row["progress"].as_f64(), Some(43.));
            assert_eq!(row["stalled"], true);
        }
    }
    assert_eq!(titles(&get(2, "/queue").await), ["Private Eyes"]);
    let stats = get(1, "/activity/counts").await;
    for (key, count) in [
        ("active", 2),
        ("failed", 1),
        ("importing", 0),
        ("stuckImporting", 0),
        ("unmatchedPending", 0),
    ] {
        assert_eq!(stats[key], count, "{key}");
    }
    assert_eq!(stats["unreachable"], json!([]));
    assert_eq!(get(1, "/history").await["meta"]["total"], 4);
    assert_eq!(
        get(1, "/history/summary").await["summary"],
        json!({"grabbed":1,"import_completed":1,"download_failed":2})
    );
    // A member learns that a request failed. The reason may name a client or a path, so only
    // an operator reads it, whether the event or the download recorded it.
    let failures = "/history?eventType=download_failed";
    for (user, reasons) in [
        (1, [None, None]),
        (
            3,
            [
                Some("Basement SAB: disk full"),
                Some("Basement SAB: disk full at /downloads"),
            ],
        ),
    ] {
        let events = get(user, failures).await["data"].clone();
        let mut found: Vec<_> = events
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                assert_eq!(e["media"]["movieTitle"], "Stalled");
                e["errorMessage"].as_str()
            })
            .collect();
        found.sort();
        assert_eq!(found, reasons, "user {user}");
    }
    // Searching must not confirm a client or release name either.
    for q in ["basement", "GRP", "private"] {
        let path = format!("/queue/history?status=failed&q={q}");
        assert_eq!(get(1, &path).await["meta"]["total"], 0, "{q}");
    }

    for path in [
        "/queue",
        "/queue/completed",
        "/queue/failed",
        "/queue/history?status=failed",
        "/queue/history?status=importing",
        "/activity/counts",
        "/history",
    ] {
        let body = get(1, path).await.to_string();
        for secret in [
            "Basement",
            "sabnzbd",
            "GRP",
            "nzo_",
            "/downloads",
            "Private",
            "disk full",
            "indexer",
        ] {
            assert!(!body.contains(secret), "{path} leaked {secret}: {body}");
        }
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn unusable_releases_need_attention_and_history_shares_their_reason() {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING DEFAULTS);
        CREATE TEMP TABLE download_clients (LIKE public.download_clients INCLUDING DEFAULTS);
        CREATE TEMP TABLE history (LIKE public.history INCLUDING DEFAULTS);
        CREATE TEMP TABLE movie_files (LIKE public.movie_files INCLUDING DEFAULTS);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let fail = async |message: &str| -> Uuid {
        sqlx::query_scalar(
            "INSERT INTO downloads(title,status,error_message,created_at)
             VALUES('Film.2160p','failed',$1,now()) RETURNING id",
        )
        .bind(message)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let mut expected = HashMap::new();
    for (message, severity) in [
        ("Unpack failed: CRC error in film.r03", "error"),
        ("Unpacking failed, archive requires a password", "error"),
        ("Archive is password protected", "error"),
        ("Aborted, encryption detected", "error"),
        (
            "Repair failed, not enough repair blocks (12 short)",
            "error",
        ),
        ("PAR2 verification failed: missing articles", "error"),
        ("Extraction failed: archive is corrupt", "error"),
        ("Aborted, cannot be completed", "warning"),
        ("missing articles", "warning"),
        ("Download timed out", "warning"),
        ("Too many missing articles to finish.", "warning"),
        ("Download failed - Not on your server(s)", "warning"),
        (
            "Fetch failed. NZBGet could not load the NZB file.",
            "warning",
        ),
        ("Repair failed. The download is damaged.", "error"),
        ("The archive requires a password.", "error"),
        ("NZBGet ran out of disk space.", "error"),
        (
            "The downloaded files are missing from the client's folder.",
            "error",
        ),
        (
            "Deluge marked this download as failed without giving a reason.",
            "error",
        ),
        ("Stalled: no progress for 2 hours.", "error"),
    ] {
        expected.insert(json!(fail(message).await), (message, severity));
    }
    // A later grab filled the gap, so this failure no longer needs a decision.
    let resolved = fail("Unpack failed: CRC error").await;
    expected.insert(json!(resolved), ("Unpack failed: CRC error", "info"));
    sqlx::query("UPDATE downloads SET movie_id=gen_random_uuid() WHERE id=$1")
        .bind(resolved)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at)
         SELECT movie_id,'film.mkv',1,now() FROM downloads WHERE id=$1",
    )
    .bind(resolved)
    .execute(&pool)
    .await
    .unwrap();
    let rows = failed(State(pool.clone()), operator()).await.unwrap().0;
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), expected.len());
    for row in rows {
        let (message, severity) = expected[&row["id"]];
        assert_eq!(row["severity"], severity, "{message}");
    }
    let stats = counts(State(pool.clone()), operator()).await.unwrap().0;
    assert_eq!(
        (stats["failed"].as_i64(), stats["failedRoutine"].as_i64()),
        (Some(13), Some(7))
    );

    let linked = fail("Unpack failed: CRC error").await;
    sqlx::query(
        "INSERT INTO history(event_type,source_title,download_id,data,created_at) VALUES
         ('download_failed','fallback',$1,'{}',now()),
         ('import_failed','own reason',$1,'{\"error\":\"Disk full\"}',now()),
         ('import_failed','empty reason',$1,'{\"error\":\"\"}',now()),
         ('grabbed','not a failure',$1,NULL,now()),
         ('download_failed','download removed',gen_random_uuid(),NULL,now())",
    )
    .bind(linked)
    .execute(&pool)
    .await
    .unwrap();
    let events = history(State(pool), operator(), Query(Filter::default()))
        .await
        .unwrap()
        .0;
    assert_eq!(events["meta"]["total"], 5);
    let reasons: HashMap<_, _> = events["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["sourceTitle"].as_str().unwrap(), &e["errorMessage"]))
        .collect();
    assert_eq!(reasons["fallback"], "Unpack failed: CRC error");
    assert_eq!(reasons["own reason"], "Disk full");
    assert_eq!(reasons["empty reason"], "Unpack failed: CRC error");
    assert_eq!(reasons["not a failure"], &Value::Null);
    assert_eq!(reasons["download removed"], &Value::Null);
}

/// Rows every node of an `EXPLAIN (ANALYZE, FORMAT JSON)` plan read, including discarded ones.
fn rows_read(plan: &Value) -> f64 {
    let number = |key: &str| plan[key].as_f64().unwrap_or(0.);
    let own = number("Actual Rows")
        + number("Rows Removed by Filter")
        + number("Rows Removed by Join Filter");
    let children = plan["Plans"].as_array().into_iter().flatten();
    own * number("Actual Loops") + children.map(rows_read).sum::<f64>()
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn member_queries_do_not_compare_every_download_with_every_request() {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    for table in [
        "downloads",
        "history",
        "users",
        "recommendation_feedback",
        "movies",
        "tv_shows",
        "episodes",
        "albums",
        "books",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    // 3000 downloads and 200 requests, spread evenly over the four kinds. Most are finished.
    sqlx::raw_sql(
        "CREATE FUNCTION pg_temp.k(n int) RETURNS uuid LANGUAGE sql IMMUTABLE AS
           $$ SELECT ('00000000-0000-4000-8000-'||lpad(n::text,12,'0'))::uuid $$;
        INSERT INTO users(id,email,password,created_at) VALUES(pg_temp.k(1),'a@example.invalid','',now());
        INSERT INTO movies(id,tmdb_id,title,created_at) SELECT pg_temp.k(10000+n),n::text,'Title '||n,now() FROM generate_series(1,750) n;
        INSERT INTO tv_shows(id,tmdb_id,title,created_at) SELECT pg_temp.k(20000+n),n::text,'Title '||n,now() FROM generate_series(1,750) n;
        INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,created_at)
          SELECT pg_temp.k(30000+n),pg_temp.k(20000+n),pg_temp.k(1),1,1,now() FROM generate_series(1,750) n;
        INSERT INTO albums(id,artist_id,title,created_at) SELECT pg_temp.k(40000+n),pg_temp.k(1),'Title '||n,now() FROM generate_series(1,750) n;
        INSERT INTO books(id,author_id,title,created_at) SELECT pg_temp.k(50000+n),pg_temp.k(1),'Title '||n,now() FROM generate_series(1,750) n;
        INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,created_at)
          SELECT pg_temp.k(1),kind,CASE kind WHEN 'album' THEN pg_temp.k(40000+n)::text WHEN 'book' THEN pg_temp.k(50000+n)::text ELSE n::text END,'requested',now()
          FROM generate_series(1,50) n,unnest(ARRAY['movie','tv','album','book']) kind;
        INSERT INTO downloads(title,status,movie_id,episode_id,album_id,book_id,created_at)
          SELECT 'Release',CASE WHEN n=1 THEN 'downloading' ELSE 'completed' END,
            CASE kind WHEN 1 THEN pg_temp.k(10000+n) END,CASE kind WHEN 2 THEN pg_temp.k(30000+n) END,
            CASE kind WHEN 3 THEN pg_temp.k(40000+n) END,CASE kind WHEN 4 THEN pg_temp.k(50000+n) END,now()
          FROM generate_series(1,750) n,generate_series(1,4) kind;
        INSERT INTO history(event_type,download_id,movie_id,episode_id,album_id,book_id,created_at)
          SELECT 'grabbed',id,movie_id,episode_id,album_id,book_id,now() FROM downloads;
        ANALYZE;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let member = User {
        id: Uuid::from_u128(0x4000_8000_0000_0000_0001),
        full_name: None,
        email: String::new(),
        is_admin: false,
    };
    let active = "ARRAY['queued','downloading','paused']";
    let done = "ARRAY['completed','failed']";
    let list = include_str!("history.sql");
    let finder = include_str!("../../server/src/finder.sql");
    let events = |q| {
        [
            "ARRAY[]::text[]",
            "NULL",
            "NULL",
            "NULL",
            "NULL",
            "NULL",
            "50",
            "0",
            q,
            // Artist, author and season.
            "NULL",
            "NULL",
            "NULL",
        ]
    };
    for (name, sql, binds) in [
        (
            "queue",
            ROWS,
            &[active, "'all'", "true", "NULL", "NULL", "''"][..],
        ),
        (
            "completed",
            ROWS,
            &[done, "'all'", "false", "50", "0", "''"],
        ),
        ("counts", COUNTS, &["ARRAY[]::uuid[]"]),
        ("history", list, &events("''")),
        ("history search", list, &events("'title 1'")),
        ("summary", SUMMARY, &["7"]),
        ("header search", finder, &["'title 1'"]),
    ] {
        // The member's ID follows the query's own parameters.
        let position = if name.starts_with("history") { 13 } else { 10 };
        let mut sql = scoped(sql, &member, position)
            .replace(&format!("${position}"), &format!("'{}'::uuid", member.id));
        // Highest first, so $1 never replaces the start of $10.
        for (i, value) in binds.iter().enumerate().rev() {
            sql = sql.replace(&format!("${}", i + 1), value);
        }
        let plan: Value = sqlx::query_scalar(&format!("EXPLAIN (ANALYZE, FORMAT JSON) {sql}"))
            .fetch_one(&pool)
            .await
            .unwrap();
        // Comparing each download with each request alone reads 600,000 rows.
        let read = rows_read(&plan[0]["Plan"]);
        assert!(read > 3000. && read < 200_000., "{name} read {read} rows");
        println!("{name} read {read} rows");
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn history_scopes_to_artist_author_and_season() {
    // One session with shadow tables, so the fixture never touches real rows.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE TEMP TABLE history (LIKE public.history INCLUDING DEFAULTS);
        CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
        CREATE TEMP TABLE tv_shows (LIKE public.tv_shows INCLUDING DEFAULTS);
        CREATE TEMP TABLE episodes (LIKE public.episodes INCLUDING DEFAULTS);
        CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
        CREATE TEMP TABLE books (LIKE public.books INCLUDING DEFAULTS);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let [show, other_show, s1e1, s2e1, other_ep] = [(); 5].map(|_| Uuid::new_v4());
    let [artist, album, other_album, author, book, other_book] = [(); 6].map(|_| Uuid::new_v4());
    sqlx::query(
        "INSERT INTO tv_shows(id,title,created_at) VALUES($1,'Show',now()),($2,'Other show',now())",
    )
    .bind(show)
    .bind(other_show)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,title,created_at)
         VALUES($1,$4,gen_random_uuid(),1,1,'Pilot',now()),($2,$4,gen_random_uuid(),2,1,'Return',now()),
               ($3,$5,gen_random_uuid(),1,1,'Elsewhere',now())",
    )
    .bind(s1e1).bind(s2e1).bind(other_ep).bind(show).bind(other_show)
    .execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO albums(id,artist_id,title,created_at) VALUES($1,$3,'Record',now()),($2,gen_random_uuid(),'Not theirs',now())")
        .bind(album).bind(other_album).bind(artist).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO books(id,author_id,title,created_at) VALUES($1,$3,'Novel',now()),($2,gen_random_uuid(),'Not theirs',now())")
        .bind(book).bind(other_book).bind(author).execute(&pool).await.unwrap();
    // Season 1 carries the show; season 2 is a legacy row with only the episode.
    sqlx::query(
        "INSERT INTO history(event_type,source_title,tv_show_id,episode_id,album_id,artist_id,book_id,created_at) VALUES
         ('grabbed','Show.S01E01',$1,$2,NULL,NULL,NULL,now()),
         ('import_failed','Show.S02E01',NULL,$3,NULL,NULL,NULL,now()),
         ('grabbed','Other.S01E01',$4,$5,NULL,NULL,NULL,now()),
         ('grabbed','Record',NULL,NULL,$6,NULL,NULL,now()),
         ('grabbed','Discography',NULL,NULL,NULL,$7,NULL,now()),
         ('grabbed','Not theirs',NULL,NULL,$8,NULL,NULL,now()),
         ('download_failed','Novel',NULL,NULL,NULL,NULL,$9,now()),
         ('grabbed','Not theirs',NULL,NULL,NULL,NULL,$10,now())",
    )
    .bind(show).bind(s1e1).bind(s2e1).bind(other_show).bind(other_ep)
    .bind(album).bind(artist).bind(other_album).bind(book).bind(other_book)
    .execute(&pool).await.unwrap();
    let titles = |filter: Filter| {
        let pool = pool.clone();
        async move {
            let page = history(State(pool), operator(), Query(filter))
                .await
                .unwrap()
                .0;
            let mut titles: Vec<String> = page["data"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["sourceTitle"].as_str().unwrap().to_owned())
                .collect();
            titles.sort();
            assert_eq!(page["meta"]["total"], titles.len());
            titles
        }
    };
    assert_eq!(
        titles(Filter {
            tv_show_id: Some(show),
            ..Default::default()
        })
        .await,
        ["Show.S01E01", "Show.S02E01"]
    );
    assert_eq!(
        titles(Filter {
            tv_show_id: Some(show),
            season_number: Some(2),
            ..Default::default()
        })
        .await,
        ["Show.S02E01"]
    );
    assert_eq!(
        titles(Filter {
            artist_id: Some(artist),
            ..Default::default()
        })
        .await,
        ["Discography", "Record"]
    );
    assert_eq!(
        titles(Filter {
            author_id: Some(author),
            ..Default::default()
        })
        .await,
        ["Novel"]
    );
    assert_eq!(
        titles(Filter {
            author_id: Some(author),
            event_type: Some("grabbed".into()),
            ..Default::default()
        })
        .await,
        Vec::<String>::new()
    );
    let orphan = history(
        State(pool.clone()),
        operator(),
        Query(Filter {
            season_number: Some(1),
            ..Default::default()
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(orphan.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn every_client_explains_failures_and_says_what_is_moving() {
    use axum::{http::HeaderMap, response::IntoResponse};
    use client::Remote;
    let fixture = Router::new()
        .route("/api", get(|Query(q): Query<HashMap<String, String>>| async move {
            Json(if q["mode"] == "queue" {
                json!({"queue":{"paused":false,"slots":[
                    {"nzo_id":"paused-first","status":"Paused"},{"nzo_id":"moving","status":"Downloading"},
                    {"nzo_id":"next in line","status":"Downloading"},{"nzo_id":"waiting","status":"Queued"},
                    {"nzo_id":"checking","status":"Verifying"},{"nzo_id":"paused","status":"Paused"}]}})
            } else {
                json!({"history":{"slots":[
                    {"nzo_id":"bad","status":"Failed","fail_message":"Fetch http://idx/api?apikey=k failed, key client-key"},
                    {"nzo_id":"silent","status":"Failed","fail_message":""},
                    {"nzo_id":"unpacking","status":"Extracting"}]}})
            })
        }))
        .route("/jsonrpc", post(|Json(body): Json<Value>| async move {
            Json(json!({"result":if body["method"] == "listgroups" {
                json!([{"NZBID":1,"Status":"DOWNLOADING"},{"NZBID":2,"Status":"UNPACKING"},
                    {"NZBID":3,"Status":"PAUSED"},{"NZBID":4,"Status":"QUEUED"},
                    {"NZBID":9,"Status":"DOWNLOADING","ActiveDownloads":4,"RemainingSizeHi":0,"RemainingSizeLo":9,
                     "PausedSizeHi":0,"PausedSizeLo":9}])
            } else {
                json!([{"NZBID":5,"Status":"FAILURE/HEALTH"},{"NZBID":6,"Status":"WARNING/PASSWORD"},
                    {"NZBID":7,"Status":"FAILURE/NEW_CODE"},{"NZBID":8,"Status":"DELETED"},
                    {"NZBID":10,"Status":"WARNING/HEALTH"},{"NZBID":11,"Status":"WARNING/SCRIPT"}])
            }}))
        }))
        .route("/transmission/rpc", post(|| async {
            Json(json!({"result":"success","arguments":{"torrents":[
                {"hashString":"a","status":4,"percentDone":0.5,"error":2,"errorString":"Unregistered torrent"},
                {"hashString":"b","status":4,"percentDone":0.5,"error":3,"errorString":"No data found!"},
                {"hashString":"c","status":3,"percentDone":0.5},{"hashString":"d","status":0,"percentDone":0.5},
                {"hashString":"e","status":4,"percentDone":0.5,"error":3,"errorString":""}]}}))
        }))
        .route("/json", post(|Json(body): Json<Value>| async move {
            if body["method"] == "auth.login" {
                return ([("set-cookie", "s=1")], Json(json!({"result":true}))).into_response();
            }
            Json(json!({"result":{
                "a":{"state":"Downloading","message":"OK","tracker_status":"Error: http://t/secret/announce refused"},
                "b":{"state":"Error","message":"Permission denied"},
                "c":{"state":"Checking"},"d":{"state":"Error","message":"OK"}}}))
            .into_response()
        }))
        .route("/api/v2/auth/login", post(|| async { ([("set-cookie", "SID=1")], "Ok.") }))
        .route("/api/v2/torrents/info", get(|_: HeaderMap| async {
            Json(json!([{"hash":"a","state":"stalledDL"},{"hash":"b","state":"missingFiles"},
                {"hash":"c","state":"queuedDL"},{"hash":"d","state":"checkingDL"},{"hash":"e","state":"error"},
                {"hash":"f","state":"stoppedDL"},{"hash":"g","state":"checkingResumeData"}]))
        }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(socket, fixture).await.unwrap() });
    let silent = "marked this download as failed without giving a reason.";
    for (kind, moving, reasons) in [
        (
            "sabnzbd",
            "moving",
            vec!["Fetch [address hidden] failed, key [hidden]", silent],
        ),
        (
            "nzbget",
            "1",
            vec![
                "Too many missing articles to finish.",
                "The archive requires a password.",
                "NZBGet reported the failure code NEW_CODE.",
                silent,
            ],
        ),
        ("transmission", "a", vec!["No data found!", silent]),
        ("deluge", "a", vec!["Permission denied", silent]),
        (
            "qbittorrent",
            "a",
            vec![
                "The downloaded files are missing from the client's folder.",
                silent,
            ],
        ),
    ] {
        let settings = json!({"host":"127.0.0.1","port":port,"apiKey":"client-key","password":"p"});
        let mut remote = Remote::new(kind, &settings).unwrap();
        remote.login().await.unwrap();
        let updates = remote.updates().await.unwrap();
        // Queued, paused, checking and post-processing jobs are never moving.
        let active: Vec<_> = updates.iter().filter(|u| u.moving).map(|u| &u.id).collect();
        assert_eq!(active, [moving], "{kind}");
        let failed: Vec<_> = updates
            .iter()
            .filter(|u| u.status == "failed")
            .map(|u| u.reason.as_deref().unwrap())
            .collect();
        assert_eq!(failed.len(), reasons.len(), "{kind}: {failed:?}");
        for (reason, expected) in failed.iter().zip(reasons) {
            assert!(reason.ends_with(expected), "{kind}: {reason}");
        }
        let status = |id: &str| updates.iter().find(|u| u.id == id).unwrap().status;
        if kind == "nzbget" {
            assert_eq!(
                (status("9"), status("10"), status("11")),
                ("paused", "importing", "importing")
            );
        }
        if kind == "qbittorrent" {
            assert_eq!(status("g"), "queued");
        }
        if kind == "deluge" {
            assert_eq!(
                updates.iter().find(|u| u.moving).unwrap().reason.as_deref(),
                Some("Error: [address hidden] refused")
            );
        }
    }
    server.abort();
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn stalls_are_flagged_from_watched_time_and_cleared_when_unsure() {
    let _serial = SERIAL.lock().await;
    let status = Arc::new(std::sync::Mutex::new("Downloading"));
    let shown = status.clone();
    let fixture = Router::new().route("/api", get(move |Query(q): Query<HashMap<String, String>>| {
        let status = *shown.lock().unwrap();
        async move {
            Json(if q["mode"] == "queue" {
                json!({"queue":{"slots":if status == "Gone" { json!([]) } else {
                    json!([{"nzo_id":"job","status":status,"percentage":"40","mbleft":"1.0"}]) }}})
            } else {
                json!({"history":{"slots":if status == "Gone" {
                    json!([{"nzo_id":"job","status":"Failed","fail_message":"Download failed - Not on your server(s)"}])
                } else { json!([]) }}})
            })
        }
    }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(socket, fixture).await.unwrap() });
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    for table in ["downloads", "download_clients", "history", "app_settings"] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS)"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    let client: Uuid = sqlx::query_scalar("INSERT INTO download_clients(name,type,settings,created_at) VALUES('SAB','sabnzbd',$1,now()) RETURNING id")
        .bind(json!({"host":"127.0.0.1","port":port,"apiKey":"k"})).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO downloads(title,external_id,download_client_id,status,nzb_info,created_at) VALUES('Film','job',$1,'downloading',NULL,now())")
        .bind(client).execute(&pool).await.unwrap();
    // Pretend the last poll saw the same bytes with 119 minutes already on the clock.
    let nearly = async || {
        sqlx::query("UPDATE downloads SET progress=40,remaining_bytes=1048576,nzb_info=jsonb_build_object('idle',
            jsonb_build_object('seconds',7170,'at',floor(extract(epoch FROM now()))::bigint-40))")
            .execute(&pool).await.unwrap();
    };
    let look = async || {
        let row = queue(State(pool.clone()), operator()).await.unwrap().0[0].clone();
        let count = counts(State(pool.clone()), operator()).await.unwrap().0["stalled"].clone();
        assert_eq!(count, json!(i32::from(row["stalled"] == true)));
        row
    };
    let set = |value| *status.lock().unwrap() = value;
    let poll = async || monitor::refresh(&pool).await;

    poll().await.unwrap();
    assert_eq!(look().await["stalled"], false);
    nearly().await;
    poll().await.unwrap();
    let row = look().await;
    assert_eq!(row["stalled"], true);
    assert!(row["idleSeconds"].as_i64().unwrap() >= 7200, "{row}");

    // Unreachable, disabled, paused, queued and post-processing downloads are not stalled.
    sqlx::query("UPDATE download_clients SET settings=settings||'{\"port\":1}'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(poll().await.is_err());
    assert_eq!(look().await["stalled"], false);
    sqlx::query(
        "UPDATE download_clients SET settings=settings||jsonb_build_object('port',$1::int)",
    )
    .bind(i32::from(port))
    .execute(&pool)
    .await
    .unwrap();
    nearly().await;
    poll().await.unwrap();
    assert_eq!(look().await["stalled"], true);
    sqlx::query("UPDATE download_clients SET enabled=false")
        .execute(&pool)
        .await
        .unwrap();
    poll().await.unwrap();
    assert_eq!(look().await["stalled"], false);
    sqlx::query("UPDATE download_clients SET enabled=true")
        .execute(&pool)
        .await
        .unwrap();
    for state in ["Paused", "Queued", "Verifying"] {
        set("Downloading");
        nearly().await;
        poll().await.unwrap();
        assert_eq!(look().await["stalled"], true);
        set(state);
        nearly().await;
        poll().await.unwrap();
        assert_eq!(look().await["stalled"], false, "{state}");
    }
    // Detection can be switched off.
    set("Downloading");
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('downloadRecovery','{\"stallMinutes\":0}',now())")
        .execute(&pool).await.unwrap();
    nearly().await;
    poll().await.unwrap();
    assert_eq!(look().await["stalled"], false);

    // A failure stores the client's own words, in the severity they had before.
    set("Gone");
    poll().await.unwrap();
    let row = failed(State(pool.clone()), operator()).await.unwrap().0[0].clone();
    assert_eq!(
        row["errorMessage"],
        "Download failed - Not on your server(s)"
    );
    assert_eq!(row["severity"], "warning");
    server.abort();
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
async fn rows_say_whether_automatic_retries_run() {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    for table in [
        "downloads",
        "movies",
        "tv_shows",
        "episodes",
        "app_settings",
        "download_clients",
        "history",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO movies(title,requested,has_file,created_at) VALUES('River',true,false,now()),('Arrived',true,true,now()),('Unasked',false,false,now());
        INSERT INTO tv_shows(title,created_at) VALUES('Skyline',now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,requested,created_at)
          SELECT id,id,1,1,'Pilot',true,now() FROM tv_shows;
        INSERT INTO downloads(title,status,error_message,movie_id,created_at,completed_at)
          SELECT title,'failed','Repair failed',id,now(),now() FROM movies;
        INSERT INTO downloads(title,status,nzb_info,episode_id,created_at)
          SELECT 'Skyline','downloading','{\"stalled\":true,\"idle\":{\"seconds\":7260,\"at\":0}}',id,now() FROM episodes;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let rows = async |user: Extension<User>| {
        let mut found = HashMap::new();
        for page in [
            queue(State(pool.clone()), user.clone()).await.unwrap().0,
            failed(State(pool.clone()), user).await.unwrap().0,
        ] {
            for row in page.as_array().unwrap() {
                found.insert(row["title"].as_str().unwrap().to_owned(), row.clone());
            }
        }
        found
    };
    let set = async |sql: &str| {
        sqlx::raw_sql(sql).execute(&pool).await.unwrap();
    };
    // Nothing retries by itself in Manual or Assisted, so there is nothing to pause.
    let mode = |mode: &str| {
        format!(
            "DELETE FROM app_settings WHERE key='searchAutomation';
             INSERT INTO app_settings(key,value,created_at) VALUES('searchAutomation','{{\"rules\":{{\"movies\":{{\"mode\":\"{mode}\"}},\"tvshows\":{{\"mode\":\"{mode}\"}}}}}}',now())"
        )
    };
    set(&mode("assisted")).await;
    assert!(
        rows(operator())
            .await
            .values()
            .all(|r| r["retries"].is_null())
    );
    // The schedule acts on failures of requested titles without a file, not on a running job.
    set(&mode("automatic")).await;
    let now = rows(operator()).await;
    assert_eq!(now.len(), 4);
    assert_eq!(now["River"]["retries"], json!({"paused":false}));
    for title in ["Arrived", "Unasked", "Skyline"] {
        assert!(now[title]["retries"].is_null(), "{title}");
    }
    // Automatic replacement also covers stalled and unrequested ones.
    set("INSERT INTO app_settings(key,value,created_at) VALUES('downloadRecovery','{\"autoRetry\":true}',now())").await;
    let now = rows(operator()).await;
    for title in ["River", "Unasked", "Skyline"] {
        assert_eq!(now[title]["retries"], json!({"paused":false}), "{title}");
    }
    assert!(now["Arrived"]["retries"].is_null());
    // A pause shows until it is resumed, also when nothing would retry right now.
    set("DELETE FROM app_settings;
        INSERT INTO app_settings(key,value,created_at) SELECT 'retryPause:'||id,'{\"by\":\"Sam\"}'::jsonb,now() FROM movies WHERE title='River'
          UNION ALL SELECT 'retryPause:'||id,'{\"by\":\"Sam\"}'::jsonb,now() FROM episodes").await;
    let now = rows(operator()).await;
    assert_eq!(now["River"]["retries"]["paused"], true);
    assert_eq!(now["River"]["retries"]["by"], "Sam");
    assert!(now["River"]["retries"]["running"].is_null());
    // The paused title's own job keeps running, and says so.
    assert_eq!(now["Skyline"]["retries"]["running"], "the download client");
    assert!(now["Unasked"]["retries"].is_null());
    // Members do not learn who paused what.
    let member = json!([{"title":"River","retries":{"paused":true,"by":"Sam"}}]);
    assert_eq!(for_member(member), json!([{"title":"River"}]));
}
