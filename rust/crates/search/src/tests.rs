use super::*;
use axum::{body::Bytes, response::Redirect};

async fn server() -> (String, tokio::task::JoinHandle<()>) {
    let mock=Router::new()
        .route("/api",get(||async{r#"<rss><channel><item><title>A &amp; B</title><enclosure length="123" url="/file?apikey=private"/></item></channel></rss>"#})
           .post(|body:Bytes|async move{
               let data=String::from_utf8_lossy(&body);
               assert!(data.contains("addfile")&&data.contains("<nzb/>")&&data.contains("client-key"));
               assert!(!data.contains("private"));
               Json(json!({"status":true,"nzo_ids":["SAB-1"]}))
           }))
        .route("/hook",post(|Json(event):Json<Value>|async move{
            assert_eq!(event["eventType"],"grab");
            assert_eq!(event["media"]["title"],"A & B");
            assert_eq!(event["media"]["mediaType"],"movies");
            assert!(event["media"]["id"].is_string());
            StatusCode::NO_CONTENT
        }))
        .route("/file",get(||async{"<nzb/>"}))
        .route("/redirect",get(||async{Redirect::temporary("/file")}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (
        base,
        tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() }),
    )
}

#[tokio::test]
async fn offline_search_download_and_upload() {
    let (base, task) = server().await;
    let src = provider::Source {
        id: Uuid::new_v4(),
        name: "Test".into(),
        prowlarr: false,
        cfg: json!({"baseUrl":base,"apiKey":"private"}),
    };
    let mut hits = src.search("A & B").await.unwrap();
    let hit = hits.pop().unwrap();
    assert_eq!(hit.title, "A & B");
    assert_eq!(hit.size, Some(123));
    let url = hit.url.unwrap();
    assert!(
        src.download(url.join("redirect").unwrap(), false)
            .await
            .is_err()
    );
    let bytes = src.download(url.clone(), false).await.unwrap();
    let client = json!({"host":"127.0.0.1","port":url.port(),"apiKey":"client-key"});
    let id = handoff::send("sabnzbd", client, bytes, &hit.title)
        .await
        .unwrap();
    assert_eq!(id, "SAB-1");
    task.abort();
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn roundtrip() -> Result<(), sqlx::Error> {
    let (base, task) = server().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql(
        "SET search_path TO pg_temp,pg_catalog;
        CREATE TEMP TABLE indexers (LIKE public.indexers INCLUDING DEFAULTS);
        CREATE TEMP TABLE prowlarr_configs (LIKE public.prowlarr_configs INCLUDING DEFAULTS);
        CREATE TEMP TABLE download_clients (LIKE public.download_clients INCLUDING DEFAULTS);
        CREATE TEMP TABLE webhooks (LIKE public.webhooks INCLUDING DEFAULTS);
        CREATE TEMP TABLE webhook_history (LIKE public.webhook_history INCLUDING DEFAULTS);
        CREATE TEMP TABLE blacklisted_releases (LIKE public.blacklisted_releases INCLUDING DEFAULTS);
        CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING DEFAULTS);",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO indexers(name,type,settings,created_at) VALUES ('Test','newznab',$1,now())",
    )
    .bind(json!({"baseUrl":base,"apiKey":"private"}))
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO webhooks(name,url,events,created_at) VALUES ('Test',$1,'[]',now())")
        .bind(format!("{base}/hook"))
        .execute(&pool)
        .await?;
    let client:Uuid=sqlx::query_scalar("INSERT INTO download_clients(name,type,settings,created_at) VALUES ('Test','sabnzbd',$1,now()) RETURNING id")
        .bind(json!({"host":"127.0.0.1","port":reqwest::Url::parse(&base).unwrap().port(),"apiKey":"client-key"})).fetch_one(&pool).await?;
    let user = User {
        id: Uuid::new_v4(),
        full_name: None,
        email: "test@example.invalid".into(),
        is_admin: true,
    };
    let Json(result) = search(
        Extension(user.clone()),
        State(pool.clone()),
        Query(Search { q: "Test".into() }),
    )
    .await
    .unwrap();
    assert!(!result.to_string().contains("private"));
    assert!(!result.to_string().contains("client-key"));
    let token = serde_json::from_value(result["results"][0]["token"].clone()).unwrap();
    assert!(claim(token, Uuid::new_v4()).is_none());
    sqlx::query("INSERT INTO blacklisted_releases(guid,indexer,title,reason,failure_type,blacklisted_at,expires_at,created_at)
        VALUES ('test','Test','A & B','test','manual',now(),now()+interval '1 hour',now())")
        .execute(&pool).await?;
    let (status, Json(reason)) = grab(
        Extension(user.clone()),
        State(pool.clone()),
        Json(Grab {
            token,
            download_client_id: client,
            target: None,
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(reason["error"].as_str().unwrap().contains("blacklist"));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM downloads")
            .fetch_one(&pool)
            .await?,
        0
    );
    sqlx::query("UPDATE blacklisted_releases SET expires_at=now()-interval '1 minute'")
        .execute(&pool)
        .await?;
    let Json(result) = search(
        Extension(user.clone()),
        State(pool.clone()),
        Query(Search { q: "Test".into() }),
    )
    .await
    .unwrap();
    let token = serde_json::from_value(result["results"][0]["token"].clone()).unwrap();
    let movie = Uuid::new_v4();
    let (status, _) = grab(
        Extension(user.clone()),
        State(pool.clone()),
        Json(Grab {
            token,
            download_client_id: client,
            target: Some(Target {
                section: Section::Movies,
                id: movie,
            }),
        }),
    )
    .await
    .unwrap();
    assert_eq!(status, StatusCode::CREATED);
    assert!(claim(token, user.id).is_none());
    let id: String = sqlx::query_scalar("SELECT external_id FROM downloads WHERE status='queued'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(id, "SAB-1");
    let linked: Uuid =
        sqlx::query_scalar("SELECT movie_id FROM downloads WHERE media_type='movies'")
            .fetch_one(&pool)
            .await?;
    assert_eq!(movie, linked);
    if std::env::var("HAMSTER_NOTIFICATIONS").as_deref() == Ok("true") {
        for _ in 0..100 {
            if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM webhook_history)")
                .fetch_one(&pool)
                .await?
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM webhook_history WHERE event_type='grab' AND success",
        )
        .fetch_one(&pool)
        .await?;
        assert_eq!(count, 1);
    }
    task.abort();
    Ok(())
}

#[tokio::test]
async fn client_receipts_from_local_servers() {
    use axum::http::HeaderMap;
    let mock=Router::new()
        .route("/jsonrpc",post(|Json(v):Json<Value>|async move{
            assert_eq!(v["method"],"append");
            assert_eq!(v["params"][1],"PG56Yi8+");
            Json(json!({"result":15}))
        }))
        .route("/json",post(|Json(v):Json<Value>|async move{
            let result=if v["method"]=="auth.login"{json!(true)}else{assert_eq!(v["method"],"core.add_torrent_file");json!("deluge-id")};
            ([("set-cookie","sid=test")],Json(json!({"result":result})))
        }))
        .route("/transmission/rpc",post(|headers:HeaderMap,Json(v):Json<Value>|async move{
            assert_eq!(v["method"],"torrent-add");
            if headers.get("x-transmission-session-id").is_none(){
                return (StatusCode::CONFLICT,[("x-transmission-session-id","123")],Json(json!({})));
            }
            (StatusCode::OK,[("x-transmission-session-id","123")],Json(json!({"result":"success","arguments":{"torrent-added":{"hashString":"transmission-id"}}})))
        }))
        .route("/api/v2/auth/login",post(||async{([("set-cookie","sid=test")],"Ok.")}))
        .route("/api/v2/torrents/add",post(||async{"Ok."}))
        .route("/api/v2/torrents/info",get(|Query(v):Query<std::collections::HashMap<String,String>>|async move{
            Json(json!([{"hash":"qbit-id","tags":v["tag"]}]))
        }))
        .route("/api/v2/torrents/deleteTags",post(||async{"Ok."}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = json!({"host":"127.0.0.1","port":listener.local_addr().unwrap().port()});
    let task = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    for (kind, expected) in [
        ("nzbget", "15"),
        ("deluge", "deluge-id"),
        ("transmission", "transmission-id"),
        ("qbittorrent", "qbit-id"),
    ] {
        let receipt = handoff::send(kind, config.clone(), b"<nzb/>".to_vec(), "Title")
            .await
            .unwrap();
        assert_eq!(receipt, expected);
    }
    task.abort();
}
