use super::*;
use axum::{http::HeaderMap, response::Redirect};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

async fn mock() -> (u16, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let calls = hits.clone();
    let app = Router::new()
        .route(
            "/hook",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["authorization"], "secret");
                let report = body["eventType"] == "problem.reported";
                assert!(report || body["eventType"] == "grab");
                assert_eq!(body["media"].get("detail").is_some(), report);
                assert_eq!(body["media"]["title"], "Example");
                assert!(body["media"].get("credential").is_none());
                StatusCode::NO_CONTENT
            }),
        )
        .route(
            "/notify",
            post(|Json(body): Json<Value>| async move {
                assert!(
                    [
                        "Hamster · grab · Example",
                        "Hamster · problem.reported · Example · Poor quality"
                    ]
                    .contains(&body["content"].as_str().unwrap())
                );
                StatusCode::OK
            }),
        )
        .route(
            "/redirect",
            post(|| async { Redirect::temporary("/capture") }),
        )
        .route(
            "/capture",
            post(move || async move {
                calls.fetch_add(1, Ordering::Relaxed);
                StatusCode::OK
            }),
        )
        .route(
            "/System/Info",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["x-emby-token"], "secret");
                Json(json!({"ServerName":"Local"}))
            }),
        )
        .route(
            "/Library/Refresh",
            post(|headers: HeaderMap| async move {
                assert_eq!(headers["x-emby-token"], "secret");
                StatusCode::NO_CONTENT
            }),
        )
        .route(
            "/library/sections",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["x-plex-token"], "secret");
                Json(json!({"MediaContainer":{"Directory":[{"key":"7"}]}}))
            }),
        )
        .route(
            "/library/sections/7/refresh",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["x-plex-token"], "secret");
                StatusCode::OK
            }),
        );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    (
        port,
        hits,
        tokio::spawn(async move { axum::serve(socket, app).await.unwrap() }),
    )
}

#[tokio::test]
async fn server_refresh_and_redirect_safety() {
    let (port, hits, task) = mock().await;
    for kind in ["plex", "jellyfin", "emby"] {
        let row = json!({"type":kind,"host":"127.0.0.1","port":port,"api_key":"secret","library_sections":[]});
        for refresh in [false, true] {
            assert!(delivery::server(&row, refresh).await.is_ok())
        }
    }
    let row = json!({"url":format!("http://127.0.0.1:{port}/redirect"),"method":"POST","headers":{"Authorization":"secret"}});
    assert_eq!(
        delivery::dispatch(Webhook, &row, "test", &json!({}))
            .await
            .unwrap(),
        StatusCode::TEMPORARY_REDIRECT
    );
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert!(delivery::headers(&json!({"Host":"other"})).is_err());
    assert!(delivery::url("http://user:password@localhost").is_err());
    task.abort();
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn masked_updates_and_local_history() -> Result<(), sqlx::Error> {
    let (port, _, task) = mock().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql("SET search_path TO pg_temp,pg_catalog;
        CREATE TEMP TABLE webhooks (LIKE public.webhooks INCLUDING DEFAULTS);
        CREATE TEMP TABLE webhook_history (LIKE public.webhook_history INCLUDING DEFAULTS);
        CREATE TEMP TABLE notification_providers (LIKE public.notification_providers INCLUDING DEFAULTS);
        CREATE TEMP TABLE notification_history (LIKE public.notification_history INCLUDING DEFAULTS);
        CREATE TEMP TABLE media_server_configs (LIKE public.media_server_configs INCLUDING DEFAULTS);").execute(&pool).await?;
    let base = format!("http://127.0.0.1:{port}");
    for (kind, record) in [
        (
            Server,
            json!({"name":"Local","type":"plex","host":"127.0.0.1","port":port,"apiKey":"secret"}),
        ),
        (
            Webhook,
            json!({"name":"Hook","url":format!("{base}/hook?key=secret"),"headers":{"Authorization":"secret"},"enabled":true,"events":["grab"]}),
        ),
        (
            Notification,
            json!({"type":"discord","name":"Message","settings":{"webhookUrl":format!("{base}/notify?key=secret")},"enabled":true,"events":["grab"]}),
        ),
    ] {
        let Json(saved) = store::save(&pool, kind, None, record).await.unwrap();
        assert!(!saved.to_string().contains("secret"));
        let id = serde_json::from_value(saved["id"].clone()).unwrap();
        let Json(updated) = store::save(&pool, kind, Some(id), json!({"name":"Updated"}))
            .await
            .unwrap();
        assert_eq!(updated["name"], "Updated");
        if kind == Server {
            assert!(
                store::save(&pool, kind, Some(id), json!({"host":"other"}))
                    .await
                    .is_err()
            );
            assert!(refresh(State(pool.clone()), Path(id)).await.is_ok());
        }
    }
    broadcast(
        &pool,
        "grab",
        json!({"mediaType":"movies","title":"Example","credential":"secret"}),
    )
    .await;
    broadcast(
        &pool,
        "delete",
        json!({"mediaType":"movies","title":"Example"}),
    )
    .await;
    // Existing connections stay silent about reports until someone picks the event.
    let report = json!({"mediaType":"tv","title":"Example","detail":"Poor quality"});
    broadcast(&pool, "problem.reported", report.clone()).await;
    for kind in [Webhook, Notification] {
        let Json(list) = store::list(State(pool.clone()), Extension(kind))
            .await
            .unwrap();
        let id = serde_json::from_value(list[0]["id"].clone()).unwrap();
        let events = json!({"events":["grab","problem.reported"]});
        let Json(saved) = store::save(&pool, kind, Some(id), events.clone())
            .await
            .unwrap();
        assert_eq!(saved["events"], events["events"]);
        assert_eq!(
            log(&pool, kind, None)
                .await
                .unwrap()
                .0
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    broadcast(&pool, "problem.reported", report).await;
    for kind in [Webhook, Notification] {
        let Json(rows) = log(&pool, kind, None).await.unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert!(
            rows.as_array()
                .unwrap()
                .iter()
                .all(|r| r["success"] == true)
        );
        assert!(!rows.to_string().contains("secret"));
        assert!(clear_log(&pool, kind, None, json!({})).await.is_err());
        assert_eq!(
            clear_log(
                &pool,
                kind,
                Some(Uuid::new_v4()),
                json!({"confirm":"clear-history"})
            )
            .await
            .unwrap()
            .0["deleted"],
            0
        );
        assert_eq!(
            clear_log(&pool, kind, None, json!({"confirm":"clear-history"}))
                .await
                .unwrap()
                .0["deleted"],
            2
        );
        assert_eq!(log(&pool, kind, None).await.unwrap().0, json!([]));
    }
    task.abort();
    Ok(())
}
