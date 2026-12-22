use super::*;
use client::Action;
use sqlx::postgres::PgPoolOptions;
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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
        counts(State(pool.clone())).await.unwrap().0["unreachable"],
        json!([{"name":"example","type":"sabnzbd"}])
    );
    sqlx::query("UPDATE download_clients SET settings=$1 WHERE id=$2")
        .bind(json!({"host":"127.0.0.1","port":port,"apiKey":"secret","remotePath":"/incoming","localPath":"/local"})).bind(client).execute(&pool).await.unwrap();
    monitor::refresh(&pool).await.unwrap();
    let rows = queue(State(pool.clone())).await.unwrap().0;
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["progress"], 61.25);
    assert_eq!(rows[0]["eta"], 64);
    assert_eq!(rows[0]["remaining"], "1048576");
    assert!(!rows.to_string().contains("secret"));
    let stats = counts(State(pool.clone())).await.unwrap().0;
    assert_eq!(stats["active"], 1);
    assert_eq!(stats["importing"], 1);
    assert_eq!(stats["failed"], 1);
    let importing = queue_history(
        State(pool.clone()),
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
    let totals = summary(State(pool.clone()), Query(Filter::default()))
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
    assert_eq!(counts(state()).await.unwrap().0["failed"], 0);
    assert_eq!(failed(state()).await.unwrap().0, json!([]));
    let archived = queue_history(
        state(),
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
    assert_eq!(counts(state()).await.unwrap().0["failed"], 1);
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
    assert_eq!(queue(state()).await.unwrap().0.as_array().unwrap().len(), 2);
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
    assert_eq!(queue(State(pool)).await.unwrap().0, json!([]));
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
