use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

#[test]
fn validate_targets() {
    for (kind, id) in [
        ("movie", ""),
        ("tv", "  "),
        ("other", "23"),
        ("album", &"x".repeat(65)),
    ] {
        assert!(
            Target {
                media_type: kind.into(),
                external_id: id.into()
            }
            .validate()
            .is_err()
        );
    }
}

async fn call(pool: &PgPool, user: Uuid, method: &str, url: &str, body: Value) -> Value {
    let response = router()
        .with_state(pool.clone())
        .layer(Extension(User {
            id: user,
            email: "a@example.invalid".into(),
            full_name: None,
            is_admin: false,
        }))
        .oneshot(
            Request::builder()
                .method(method)
                .uri(url)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    assert!(status.is_success(), "{method} {url} {status} {bytes:?}");
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn account_isolation_and_undo() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "app_settings",
        "movies",
        "user_settings",
        "quality_profiles",
        "root_folders",
        "for_you_pools",
        "recommendation_feedback",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    for user in [a, b] {
        sqlx::query(
            "INSERT INTO for_you_pools(user_id,mode,media_type,cards,built_at)
            VALUES($1,'for-you','movie',$2,now())",
        )
        .bind(user)
        .bind(json!([{"key":"movie:9","mediaType":"movie","externalId":"9","title":user}]))
        .execute(&pool)
        .await?;
    }
    let get = |user, path| call(&pool, user, "GET", path, Value::Null);
    assert_eq!(get(a, "/for-you").await["cards"][0]["title"], json!(a));
    let path = "/watchlist/movie/9";
    call(&pool, a, "PUT", path, json!({"title":"Nine"})).await;
    assert_eq!(get(a, path).await["saved"], true);
    assert_eq!(get(b, path).await["saved"], false);
    assert_eq!(get(a, "/for-you").await["cards"], json!([]));
    assert_eq!(get(b, "/for-you").await["stale"], false);
    call(&pool, b, "DELETE", path, Value::Null).await;
    assert_eq!(get(a, "/watchlist").await["items"][0]["title"], "Nine");
    call(
        &pool,
        a,
        "POST",
        "/for-you/feedback",
        json!({"action":"skipped","mediaType":"movie","externalId":"9","title":"Nine"}),
    )
    .await;
    assert_eq!(get(a, path).await["saved"], false);
    call(&pool, a, "DELETE", path, Value::Null).await;
    assert_eq!(
        get(a, "/for-you/lists/skipped").await["items"][0]["title"],
        "Nine"
    );
    call(&pool, a, "DELETE", "/for-you/feedback/movie/9", Value::Null).await;
    assert_eq!(get(a, "/for-you").await["cards"][0]["title"], json!(a));
    call(
        &pool,
        a,
        "PUT",
        "/for-you/preferences",
        json!({"mode":"classics","types":["movie"]}),
    )
    .await;
    assert_eq!(get(a, "/for-you").await["mode"], "classics");
    assert_eq!(get(b, "/for-you").await["mode"], "for-you");
    // A fake provider is injected; the test cannot contact a metadata service.
    let Json(report) = refresh::rebuild(&pool, a, None, async |kind, mode, seed, _| {
        assert_eq!((kind, mode, seed), ("movie", "classics", None));
        Ok(vec![
            json!({"key":"movie:8","mediaType":"movie","externalId":"8","title":"Eight"}),
        ])
    })
    .await
    .unwrap();
    assert_eq!(report["updated"], json!(["movie"]));
    assert_eq!(get(a, "/for-you").await["cards"][0]["title"], "Eight");
    assert_eq!(get(b, "/for-you").await["cards"][0]["title"], json!(b));
    assert!(
        refresh::rebuild(&pool, a, None, async |_, _, _, _| Err(bad()))
            .await
            .is_err()
    );
    assert_eq!(get(a, "/for-you").await["cards"][0]["title"], "Eight");
    pool.close().await;
    Ok(())
}
