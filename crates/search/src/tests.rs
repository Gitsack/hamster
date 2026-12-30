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
    let mut hits = src.search("A & B", Default::default()).await.unwrap();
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
    let _serial = SERIAL.lock().await;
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
        .route("/api/v2/torrents/add",post(|body:axum::body::Bytes|async move{
            // Version 5.2 and later answer with counts.
            let has=|text:&str|String::from_utf8_lossy(&body).contains(text);
            if has("new-accepts"){r#"{"added_torrent_ids":["qbit-id"],"failure_count":0,"pending_count":0,"success_count":1}"#}
            else if has("new-refuses"){r#"{"added_torrent_ids":[],"failure_count":1,"pending_count":0,"success_count":0}"#}
            else if has("old-refuses"){"Fails."}else{"Ok."}
        }))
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
    for (answer, accepted) in [
        ("new-accepts", true),
        ("new-refuses", false),
        ("old-refuses", false),
    ] {
        let mut config = config.clone();
        config["category"] = json!(answer);
        let receipt = handoff::send("qbittorrent", config, b"d1:ae".to_vec(), "Title").await;
        assert_eq!(receipt.is_ok(), accepted, "{answer}");
    }
    task.abort();
}

/// Age a chosen match by ten minutes, then run plain searches until the cache
/// has overflowed. Only the match may survive its search and the flood.
fn outlast_other_results(owner: Uuid, token: &Value) {
    let token: Uuid = serde_json::from_value(token.clone()).unwrap();
    let ago = |minutes: u64| Instant::now() - Duration::from_secs(minutes * 60);
    let flood = User {
        id: Uuid::new_v4(),
        full_name: None,
        email: String::new(),
        is_admin: true,
    };
    let mut plain = Vec::new();
    {
        let mut tickets = CACHE.lock().unwrap();
        // This test also lists releases on their own, so look at the last search.
        let last = tickets.back_mut().unwrap();
        assert_eq!((last.token, last.user), (token, owner));
        last.created = ago(10);
    }
    for _ in 0..TICKETS / 500 + 1 {
        let hits = (0..500)
            .map(|n| provider::Hit {
                title: format!("Other {n}"),
                size: None,
                provider: String::new(),
                url: Some("http://127.0.0.1/file".parse().unwrap()),
                torrent: false,
                stats: Default::default(),
            })
            .collect();
        let groups = vec![(0, Uuid::nil(), String::new(), Ok(hits))];
        let Json(data) = finish_search(flood.clone(), None, vec![], 1, groups).unwrap();
        for row in data["results"].as_array().unwrap() {
            plain.push(serde_json::from_value::<Uuid>(row["token"].clone()).unwrap());
        }
    }
    assert!(plain.len() > TICKETS);
    let mut tickets = CACHE.lock().unwrap();
    assert_eq!(tickets.len(), TICKETS);
    assert!(tickets.iter().any(|t| t.token == token));
    assert!(tickets.iter().all(|t| t.token != plain[0]));
    // Plain results still expire after five minutes, and matches after an hour.
    let result = tickets.back_mut().unwrap();
    result.created = ago(6);
    assert!(!result.live());
    let chosen = tickets.iter_mut().find(|t| t.token == token).unwrap();
    chosen.created = ago(61);
    assert!(!chosen.live());
    chosen.created = ago(10);
    tickets.retain(|t| t.user != flood.id);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn targeted_routes_bind_tickets_and_require_manual_confirmation() -> Result<(), sqlx::Error> {
    let _serial = SERIAL.lock().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql("SET search_path TO pg_temp,pg_catalog;")
        .execute(&pool)
        .await?;
    for table in [
        "indexers",
        "prowlarr_configs",
        "download_clients",
        "webhooks",
        "webhook_history",
        "blacklisted_releases",
        "downloads",
        "movies",
        "tv_shows",
        "seasons",
        "episodes",
        "episode_files",
        "book_files",
        "movie_files",
        "track_files",
        "books",
        "authors",
        "albums",
        "artists",
        "quality_profiles",
        "custom_formats",
        "quality_profile_custom_formats",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING ALL)"
        ))
        .execute(&pool)
        .await?;
    }
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('HD','tv',5,'[{\"id\":5,\"allowed\":true}]',now());
 INSERT INTO custom_formats(name,specifications,created_at) VALUES('HEVC','[{\"implementation\":\"codec\",\"value\":\"x265\"}]',now());
 INSERT INTO quality_profile_custom_formats(quality_profile_id,custom_format_id,score,created_at) SELECT p.id,f.id,30,now() FROM quality_profiles p CROSS JOIN custom_formats f;
 INSERT INTO tv_shows(title,quality_profile_id,created_at) SELECT 'North',id,now() FROM quality_profiles;
 INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,created_at) SELECT id,gen_random_uuid(),1,2,now() FROM tv_shows;
 INSERT INTO movies(title,year,created_at) VALUES('North',2026,now());
 INSERT INTO authors(name,created_at) VALUES('Author',now());
 INSERT INTO books(author_id,title,created_at) SELECT id,'North',now() FROM authors;
 INSERT INTO artists(name,created_at) VALUES('Artist',now());
 INSERT INTO albums(artist_id,title,created_at) SELECT id,'North',now() FROM artists;").execute(&pool).await?;
    let asked = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    let mock=Router::new().route("/api",get(move|Query(v):Query<std::collections::HashMap<String,String>>|async move{
        assert_eq!(v["extended"], "1");
        log.lock().unwrap().push(v["q"].clone());
        r#"<rss><channel>
 <item><title>North.S01E01.1080p.WEB</title><enclosure length="123" url="/file?apikey=private"/></item>
 <item><title>North.S01E01-E03.1080p.WEB.x265</title><enclosure length="123" url="/file?apikey=private"/></item>
 <item><title>North.S01E02E03.1080p.WEB.x265</title><enclosure length="123" url="/file?apikey=private"/></item>
 <item><title>North.S01E02.1080p.WEB.x265</title><enclosure length="123" url="/file?apikey=private"/><attr name="grabs" value="1204"/></item>
 </channel></rss>"#}).post(|body:Bytes|async move{let id=if String::from_utf8_lossy(&body).contains("S01E01"){"SAB-1"}else{"SAB-2"};Json(json!({"status":true,"nzo_ids":[id]}))})).route("/file",get(||async{"<nzb/>"}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_task = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    sqlx::query(
        "INSERT INTO indexers(name,type,settings,created_at) VALUES('Test','newznab',$1,now())",
    )
    .bind(json!({"baseUrl":format!("http://{addr}"),"apiKey":"private"}))
    .execute(&pool)
    .await?;
    let client:Uuid=sqlx::query_scalar("INSERT INTO download_clients(name,type,settings,created_at) VALUES('Test','sabnzbd',$1,now()) RETURNING id").bind(json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"test"})).fetch_one(&pool).await?;
    let user = User {
        id: Uuid::new_v4(),
        email: "test@example.invalid".into(),
        is_admin: true,
        full_name: None,
    };
    let owner = user.id;
    let app = router().layer(Extension(user)).with_state(pool.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let api = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = provider::http().unwrap();
    for (section, table) in [
        ("albums", "albums"),
        ("books", "books"),
        ("movies", "movies"),
        ("tvshows", "tv_shows"),
    ] {
        let id: Uuid = sqlx::query_scalar(&format!("SELECT id FROM {table}"))
            .fetch_one(&pool)
            .await?;
        let data: Value = http
            .get(format!("{base}/{section}/{id}/releases"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(data.as_array().unwrap().len(), 4);
        if section == "tvshows" {
            // For the entire show every release counts, however many episodes it holds.
            assert!(
                data.as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["accepted"] == true)
            );
        }
        assert!(data[0]["score"].is_number());
        assert!(!data.to_string().contains("private"));
    }
    let (show, episode): (Uuid, Uuid) = sqlx::query_as("SELECT tv_show_id,id FROM episodes")
        .fetch_one(&pool)
        .await?;
    let path = format!("{base}/tvshows/{show}/episodes/{episode}");
    let bad = format!(
        "{base}/tvshows/{}/episodes/{episode}/releases",
        Uuid::new_v4()
    );
    assert_eq!(
        http.get(bad).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let immediate = format!("{path}/search");
    let best = |url: String, body: Value| http.post(url).json(&body).send();
    let preview = || async {
        best(immediate.clone(), json!({}))
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let selected = preview().await;
    assert_eq!(selected["found"], true, "{selected}");
    assert_eq!(selected["grabbed"], false);
    assert_eq!(selected["release"]["score"], 1025);
    assert_eq!(selected["client"]["id"], json!(client));
    assert!(selected["release"]["token"].is_null());
    assert_eq!(selected["release"]["grabs"], 1204);
    assert_eq!(selected["considered"], 4);
    assert_eq!(selected["eligible"], 1);
    assert!(selected["runnerUp"].is_null());
    let other = json!([{"reason":"Contains several episodes","count":2},
        {"reason":"Expected episode number missing","count":1}]);
    assert_eq!(selected["reasons"], other);
    let movie: Uuid = sqlx::query_scalar("SELECT id FROM movies")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        best(format!("{base}/movies/{movie}/search"), json!({}))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        best(format!("{path}/redownload"), json!({}))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    sqlx::query("INSERT INTO blacklisted_releases(guid,indexer,title,reason,failure_type,blacklisted_at,expires_at,created_at)
        VALUES ('test','Test','north.s01e02.1080p.web.x265','test','manual',now(),now()+interval '1 hour',now())")
        .execute(&pool).await?;
    // Without a match, say why and name the closest release without a usable token.
    let nothing = preview().await;
    assert_eq!(nothing["found"], false);
    assert_eq!(nothing["considered"], 4);
    let closest = nothing["closest"].as_array().unwrap();
    assert_eq!(closest.len(), 3);
    assert!(
        closest[1..]
            .iter()
            .all(|r| r["reason"] == "Contains several episodes")
    );
    assert_eq!(
        nothing["closest"][0]["title"],
        "North.S01E02.1080p.WEB.x265"
    );
    assert!(nothing["closest"][0]["token"].is_null());
    assert_eq!(
        nothing["closest"][0]["reason"],
        "Blocked, in the queue or already downloaded"
    );
    let confirmation = json!({"confirmToken":selected["confirmToken"]});
    assert_eq!(
        best(immediate.clone(), confirmation.clone())
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        best(immediate.clone(), confirmation)
            .await
            .unwrap()
            .status(),
        StatusCode::GONE
    );
    sqlx::raw_sql(
        "UPDATE blacklisted_releases SET expires_at=now()-interval '1 minute';
    UPDATE episodes SET requested=true;",
    )
    .execute(&pool)
    .await?;
    // An edited search text changes the query, never the checks. It cannot accompany a
    // confirmation.
    let spelled = best(immediate.clone(), json!({"q":"Other spelling"}))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(spelled["release"]["title"], selected["release"]["title"]);
    assert_eq!(asked.lock().unwrap().last().unwrap(), "Other spelling");
    let mixed = json!({"q":"x","confirmToken":spelled["confirmToken"]});
    assert_eq!(
        best(immediate.clone(), mixed).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    let show_search = format!("{base}/tvshows/{show}/search");
    let scoped = best(show_search.clone(), json!({}))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(scoped["episodeId"], json!(episode));
    sqlx::query("UPDATE quality_profile_custom_formats SET score=-1")
        .execute(&pool)
        .await?;
    assert_eq!(
        best(show_search, json!({"confirmToken":scoped["confirmToken"]}))
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE quality_profile_custom_formats SET score=30")
        .execute(&pool)
        .await?;
    let fetch = || async {
        http.get(format!("{path}/releases?includeClients=true"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let data = fetch().await;
    assert_eq!(data["profile"], "HD");
    assert_eq!(data["hasFile"], false);
    assert_eq!(data["results"][0]["grabs"], 1204);
    assert!(data["results"][1]["grabs"].is_null());
    let rows = &data["results"];
    assert_eq!(rows[0]["score"], 1025);
    assert_eq!(rows[0]["accepted"], true);
    assert_eq!(rows[1]["accepted"], false);
    let send = |url: String, row: &Value, allow: bool| {
        http.post(url)
            .json(&json!({"token":row["token"],"downloadClientId":client,"overrideProfile":allow}))
            .send()
    };
    let download = format!("{path}/download");
    assert_eq!(
        send(format!("{base}/tvshows/{show}/download"), &rows[0], true)
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(download.clone(), &rows[1], false)
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM downloads")
            .fetch_one(&pool)
            .await?,
        0
    );
    let data = fetch().await;
    let rows = &data["results"];
    assert_eq!(
        send(download.clone(), &rows[0], false)
            .await
            .unwrap()
            .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        send(download.clone(), &rows[0], false)
            .await
            .unwrap()
            .status(),
        StatusCode::GONE
    );
    assert_eq!(
        send(download, &rows[1], true).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    let record: (Uuid, Uuid, String) =
        sqlx::query_as("SELECT tv_show_id,episode_id,external_id FROM downloads")
            .fetch_one(&pool)
            .await?;
    assert_eq!(record, (show, episode, "SAB-2".into()));
    sqlx::raw_sql("UPDATE downloads SET status='completed';UPDATE episodes SET has_file=true;")
        .execute(&pool)
        .await?;
    let season = format!("{base}/tvshows/{show}/season/1/redownload");
    let copy = || async {
        best(season.clone(), json!({"downloadClientId":client}))
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    assert_eq!(copy().await["found"], false);
    sqlx::query("UPDATE downloads SET title='Earlier release'")
        .execute(&pool)
        .await?;
    let again = copy().await;
    assert_eq!(again["found"], true);
    let receipt = best(
        season.clone(),
        json!({"confirmToken":again["confirmToken"]}),
    )
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(receipt["grabbed"], true);
    assert!(sqlx::query_scalar::<_,bool>("SELECT has_file AND nzb_info->>'manualImportOnly'='true' FROM episodes e JOIN downloads d ON e.id=d.episode_id WHERE d.status='queued'").fetch_one(&pool).await?);
    let missing:Uuid=sqlx::query_scalar("INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,created_at) VALUES($1,gen_random_uuid(),1,1,now()) RETURNING id").bind(show).fetch_one(&pool).await?;
    let profile: Uuid = sqlx::query_scalar("SELECT id FROM quality_profiles")
        .fetch_one(&pool)
        .await?;
    let status = || async {
        http.get(format!("{base}/queue/requested-status"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    assert_eq!(status().await["total"], 0);
    sqlx::query("UPDATE episodes SET requested=true WHERE id=$1")
        .bind(missing)
        .execute(&pool)
        .await?;
    let queue = format!("{base}/queue/search-requested");
    let requested = status().await;
    assert_eq!(requested["total"], 1);
    assert_eq!(requested["items"][0]["id"], json!(missing));
    let selected = best(queue.clone(), json!({}))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(selected["found"], true);
    assert_eq!(selected["grabbed"], false);
    sqlx::query("UPDATE episodes SET requested=false WHERE id=$1")
        .bind(missing)
        .execute(&pool)
        .await?;
    assert_eq!(
        best(
            queue.clone(),
            json!({"confirmToken":selected["confirmToken"]})
        )
        .await
        .unwrap()
        .status(),
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE tv_shows SET quality_profile_id=NULL")
        .execute(&pool)
        .await?;
    let path = format!("{base}/tvshows/{show}/episodes/{missing}/search");
    let plan = best(
        path.clone(),
        json!({"qualityProfileId":profile,"downloadClientId":client}),
    )
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(plan["found"], true);
    assert_eq!(plan["release"]["title"], "North.S01E01.1080p.WEB");
    // A long bulk run: later searches overflow the cache, and the first match is
    // confirmed well after plain results expired.
    outlast_other_results(owner, &plan["confirmToken"]);
    assert_eq!(
        best(path, json!({"confirmToken":plan["confirmToken"]}))
            .await
            .unwrap()
            .status(),
        StatusCode::CREATED
    );
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT nzb_info='{}'::jsonb FROM downloads WHERE episode_id=$1"
        )
        .bind(missing)
        .fetch_one(&pool)
        .await?
    );
    sqlx::query("UPDATE downloads SET status='failed' WHERE episode_id=$1")
        .bind(missing)
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE episodes SET requested=true WHERE id=$1")
        .bind(missing)
        .execute(&pool)
        .await?;
    let selected = best(
        queue.clone(),
        json!({"itemId":missing,"qualityProfileId":profile}),
    )
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json::<Value>()
    .await
    .unwrap();
    assert_eq!(selected["found"], true);
    assert_eq!(
        best(queue, json!({"confirmToken":selected["confirmToken"]}))
            .await
            .unwrap()
            .status(),
        StatusCode::CREATED
    );
    assert_eq!(status().await["total"], 0);
    // A range stays available for this episode, but only for someone who accepts the warning.
    sqlx::query("UPDATE downloads SET status='failed' WHERE episode_id=$1")
        .bind(missing)
        .execute(&pool)
        .await?;
    let path = format!("{base}/tvshows/{show}/episodes/{missing}");
    for allow in [false, true] {
        let rows: Vec<Value> = http
            .get(format!("{path}/releases"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let range = rows
            .iter()
            .find(|r| r["title"].as_str().unwrap().contains("E01-E03"))
            .unwrap();
        assert_eq!(range["accepted"], false);
        assert_eq!(range["rejections"][0], "Contains several episodes");
        let sent = send(format!("{path}/download"), range, allow)
            .await
            .unwrap();
        let expected = if allow {
            StatusCode::CREATED
        } else {
            StatusCode::CONFLICT
        };
        assert_eq!(sent.status(), expected);
    }
    api.abort();
    mock_task.abort();
    Ok(())
}
