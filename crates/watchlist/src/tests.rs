use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

async fn call(pool: &PgPool, user: Uuid, method: &str, url: &str, status: u16) -> Value {
    let response = router()
        .with_state(pool.clone())
        .layer(Extension(User {
            id: user,
            email: "a@example.invalid".into(),
            full_name: None,
            is_admin: user.is_nil(),
        }))
        .oneshot(
            Request::builder()
                .method(method)
                .uri(url)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), status, "{method} {url}");
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    }
}

#[tokio::test]
async fn non_admin_cannot_review_requests() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://localhost/no_database")
        .unwrap();
    call(&pool, Uuid::new_v4(), "GET", "/requests/pending", 403).await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn private_requests_and_shared_missing_titles() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "recommendation_feedback",
        "quality_profiles",
        "root_folders",
        "user_settings",
        "for_you_pools",
        "movies",
        "tv_shows",
        "episodes",
        "books",
        "authors",
        "albums",
        "artists",
        "track_files",
        "tracks",
        "users",
        "downloads",
        "seasons",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let admin = Uuid::nil();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO movies(tmdb_id,title,created_at) VALUES('42','Film',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,poster_url,created_at)
        VALUES($1,'movie','42','interested','Film','private',now()),($2,'book','/works/OL5W','interested','Book',NULL,now())")
        .bind(a).bind(b).execute(&pool).await?;
    let path = format!("/me/library/movies/{id}");
    let get = |user, path| call(&pool, user, "GET", path, 200);
    assert_eq!(get(a, &path).await["saved"], true);
    assert_eq!(get(b, &path).await["saved"], false);
    assert_eq!(get(a, "/me/watchlist").await["items"][0]["id"], json!(id));
    assert_eq!(get(admin, "/requests/pending").await["items"], json!([]));
    let target = "/me/requests/movie/42";
    call(&pool, b, "PUT", target, 404).await;
    call(&pool, a, "PUT", target, 204).await;
    call(&pool, b, "DELETE", target, 404).await;
    assert_eq!(get(a, &path).await["requested"], true);
    assert_eq!(get(b, "/me/requests").await["items"], json!([]));
    let review = get(admin, "/requests/pending").await;
    assert_eq!(review["items"][0]["votes"], 1);
    assert_eq!(review["items"][0]["posterUrl"], Value::Null);
    assert_eq!(get(a, "/movies/requested").await["meta"]["total"], 0);
    sqlx::query("UPDATE movies SET requested=true")
        .execute(&pool)
        .await?;
    assert_eq!(get(admin, "/requests/pending").await["items"], json!([]));
    assert_eq!(get(a, "/movies/requested").await["meta"]["total"], 1);
    call(&pool, a, "DELETE", target, 204).await;
    assert_eq!(get(a, &path).await["saved"], true);
    assert_eq!(get(a, "/movies/requested").await["meta"]["total"], 1);
    call(&pool, b, "PUT", "/me/requests/book/%2Fworks%2FOL5W", 204).await;
    for url in ["/tvshows/requested", "/albums/wanted", "/books/requested"] {
        assert_eq!(get(a, url).await["data"], json!([]));
    }
    let show: Uuid = sqlx::query_scalar(
        "INSERT INTO tv_shows(title,tmdb_id,created_at) VALUES('Skyline','123',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query("WITH seasons AS (INSERT INTO seasons(tv_show_id,season_number,created_at) VALUES($1,1,now()),($1,2,now()) RETURNING *)
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,created_at) SELECT $1,id,season_number,1,now() FROM seasons")
        .bind(show).execute(&pool).await?;
    sqlx::query(
        "INSERT INTO users(id,full_name,email,password,created_at) VALUES
        ($1,'Ada','ada@example.invalid','',now()),($2,'Private','b@example.invalid','',now())",
    )
    .bind(a)
    .bind(b)
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,created_at) VALUES
        ($1,'tv','123','interested','Skyline',now()),($2,'tv','123','interested','Skyline',now())").bind(a).bind(b).execute(&pool).await?;
    for user in [a, b] {
        move_item(
            pool.clone(),
            user,
            "tv".into(),
            "123".into(),
            Some(Options {
                season: Some(2),
                share: user == a,
            }),
        )
        .await
        .unwrap();
    }
    let review = get(admin, "/requests/pending").await;
    assert_eq!(review["items"][0]["season"], 2);
    assert_eq!(review["items"][0]["votes"], 2);
    assert_eq!(review["items"][0]["requesters"], json!(["Ada"]));
    assert_eq!(
        get(a, "/me/requests").await["items"][0]["requesters"],
        Value::Null
    );
    let approve = |admin: bool| {
        router().with_state(pool.clone()).layer(Extension(User{
        id:a,email:"a@example.invalid".into(),full_name:None,is_admin:admin,
    })).oneshot(Request::builder().method("POST").uri("/requests/approve").header("content-type","application/json")
    .body(Body::from(json!({"mediaType":"tv","externalId":"123","id":show,"title":"Skyline","season":2}).to_string())).unwrap())
    };
    assert_eq!(approve(false).await.unwrap().status(), 403);
    assert_eq!(approve(true).await.unwrap().status(), 200);
    let flags: Vec<bool> =
        sqlx::query_scalar("SELECT requested FROM episodes ORDER BY season_number")
            .fetch_all(&pool)
            .await?;
    assert_eq!(flags, [false, true]);
    assert_eq!(
        get(a, "/me/requests").await["items"][0]["status"],
        "requested"
    );
    for user in [a, b] {
        call(&pool, user, "DELETE", "/me/requests/tv/123", 204).await;
    }
    assert_eq!(approve(true).await.unwrap().status(), 409);
    approval::check_video_approval(&pool, admin).await?;
    approval::check_library_approval(&pool, admin).await?;
    pool.close().await;
    Ok(())
}
