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
        "request_answers",
        "push_devices",
        "movie_files",
        "episode_files",
        "book_files",
        "user_watched",
        "users",
        "tv_shows",
        "seasons",
        "episodes",
        "artists",
        "albums",
        "tracks",
        "track_files",
        "authors",
        "books",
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
    assert_eq!(get(a, "/for-you").await["counts"]["movie"], 1);
    let path = "/watchlist/movie/9";
    call(&pool, a, "PUT", path, json!({"title":"Nine"})).await;
    assert_eq!(get(a, path).await["saved"], true);
    assert_eq!(get(b, path).await["saved"], false);
    assert_eq!(get(a, "/for-you").await["cards"], json!([]));
    assert_eq!(get(a, "/for-you").await["counts"]["movie"], 0);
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
    let Json(report) = refresh::rebuild(&pool, a, None, async |_, kind, mode, seed, _| {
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
        refresh::rebuild(&pool, a, None, async |_, _, _, _, _| Err(bad()))
            .await
            .is_err()
    );
    assert_eq!(get(a, "/for-you").await["cards"][0]["title"], "Eight");
    // The movie after Nine must not jump ahead of TV when Nine is skipped.
    sqlx::query("UPDATE for_you_pools SET cards=cards||$2 WHERE user_id=$1")
        .bind(b)
        .bind(json!([{"mediaType":"movie","externalId":"10"}]))
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO for_you_pools(user_id,mode,media_type,cards,built_at) VALUES($1,'for-you','tv',$2,now())")
        .bind(b).bind(json!([{"mediaType":"tv","externalId":"11"}])).execute(&pool).await?;
    assert_eq!(get(b, "/for-you").await["cards"][1]["mediaType"], "tv");
    call(
        &pool,
        b,
        "POST",
        "/for-you/feedback",
        json!({"mediaType":"movie","externalId":"9","action":"skipped"}),
    )
    .await;
    assert_eq!(get(b, "/for-you").await["cards"][0]["mediaType"], "tv");
    let pick = json!({"mediaType":"movie","externalId":"9","action":"requested","title":"Nine"});
    call(&pool, a, "POST", "/for-you/feedback", pick.clone()).await;
    let conflict = record(
        &pool,
        a,
        serde_json::from_value(pick.clone()).unwrap(),
        "interested",
        serde_json::from_value(pick).unwrap(),
    )
    .await
    .unwrap_err();
    assert_eq!(conflict.0, StatusCode::CONFLICT);
    assert_eq!(
        get(a, "/for-you/lists/requested").await["items"][0]["title"],
        "Nine"
    );
    pool.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn streaming_preferences_and_similar_titles() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path=pg_temp,pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "users",
        "movies",
        "tv_shows",
        "episodes",
        "app_settings",
        "recommendation_feedback",
        "request_answers",
        "push_devices",
        "movie_files",
        "episode_files",
        "book_files",
        "user_watched",
        "for_you_pools",
        "seasons",
        "artists",
        "albums",
        "tracks",
        "track_files",
        "authors",
        "books",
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
        sqlx::query("INSERT INTO users(id,email,password,created_at) VALUES($1,$2,'test',now())")
            .bind(user)
            .bind(user.to_string())
            .execute(&pool)
            .await?;
    }
    call(
        &pool,
        a,
        "PUT",
        "/user/watch-providers",
        json!({"region":"AT","ids":[1,1,7]}),
    )
    .await;
    assert_eq!(
        call(&pool, a, "GET", "/user/watch-providers", Value::Null).await["ids"],
        json!([1, 7])
    );
    assert_eq!(
        call(&pool, b, "GET", "/user/watch-providers", Value::Null).await["ids"],
        json!([])
    );
    assert_eq!(
        call(
            &pool,
            b,
            "POST",
            "/watch-providers/batch",
            json!({"tmdbIds":[42],"type":"movie"})
        )
        .await["providers"],
        json!({})
    );
    assert_eq!(
        call(
            &pool,
            b,
            "GET",
            "/watch-providers/links?tmdbId=42&type=movie",
            Value::Null
        )
        .await["links"],
        json!([])
    );
    let local: Uuid = sqlx::query_scalar(
        "INSERT INTO movies(title,created_at) VALUES('Local',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        call(
            &pool,
            a,
            "GET",
            &format!("/movies/{local}/similar"),
            Value::Null
        )
        .await["results"],
        json!([])
    );
    call(
        &pool,
        a,
        "PUT",
        "/watchlist/movie/9",
        json!({"title":"Nine"}),
    )
    .await;
    let data = json!({"results":[{"title":"Nine","id":9,"release_date":"2025-01-03"}]});
    for (user, kind, saved) in [(a, "movie", true), (b, "movie", false), (a, "tv", false)] {
        let rows = video::enrich(&pool, user, kind, data.clone(), "Test", true)
            .await
            .unwrap();
        assert_eq!(rows[0]["saved"], saved);
    }
    call(&pool, b, "DELETE", "/for-you/lists/saved", Value::Null).await;
    assert_eq!(
        call(&pool, a, "GET", "/for-you/lists/saved", Value::Null).await["items"][0]["title"],
        "Nine"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn deck_requests_use_stored_cards_and_respect_roles() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path=pg_temp,pg_catalog")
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
        "request_answers",
        "push_devices",
        "movie_files",
        "episode_files",
        "book_files",
        "user_watched",
        "albums",
        "artists",
        "books",
        "authors",
        "users",
        "tv_shows",
        "seasons",
        "episodes",
        "tracks",
        "track_files",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    sqlx::raw_sql("INSERT INTO root_folders(name,path,created_at) VALUES('Library','/media',now());
        INSERT INTO quality_profiles(name,cutoff,created_at) VALUES('Default',1,now());
        INSERT INTO app_settings(key,value,created_at) VALUES('enabledMediaTypes','[\"movies\",\"books\",\"music\"]',now())").execute(&pool).await?;
    let album = Uuid::new_v4();
    sqlx::query("INSERT INTO albums(id,artist_id,title,created_at) VALUES($1,$1,'Tape',now())")
        .bind(album)
        .execute(&pool)
        .await?;
    for is_admin in [false, true] {
        let user = User {
            id: Uuid::new_v4(),
            email: "tester@example.invalid".into(),
            full_name: None,
            is_admin,
        };
        for (kind, external) in [
            ("movie", "12".to_string()),
            ("album", album.to_string()),
            ("book", "/works/OL1W".to_string()),
        ] {
            let cards = json!([{"key":"example","mediaType":kind,"externalId":external,"title":"Sky","subtitle":"Amy","year":2024,"genres":["Drama"]}]);
            sqlx::query("INSERT INTO for_you_pools(user_id,mode,media_type,cards,built_at) VALUES($1,'for-you',$2,$3,now())")
                .bind(user.id).bind(kind).bind(cards).execute(&pool).await?;
            let pick = || {
                request_card(
                    Extension(user.clone()),
                    State(pool.clone()),
                    Json(Pick {
                        target: Target {
                            media_type: kind.into(),
                            external_id: external.clone(),
                        },
                        mode: "for-you".into(),
                    }),
                )
            };
            let Json(reply) = pick().await.unwrap();
            assert_eq!(reply["id"].is_string(), is_admin);
            assert_eq!(pick().await.unwrap_err().0, StatusCode::CONFLICT);
        }
        let count:i64=sqlx::query_scalar("SELECT count(*) FROM recommendation_feedback WHERE user_id=$1 AND action='requested' AND title='Sky'").bind(user.id).fetch_one(&pool).await?;
        assert_eq!(count, 3);
        for table in ["movies", "albums", "books"] {
            let n: i64 =
                sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE requested"))
                    .fetch_one(&pool)
                    .await?;
            assert_eq!(n, i64::from(is_admin));
        }
    }
    let release = Uuid::new_v4();
    let artist = Uuid::new_v4();
    let defaults:Value=sqlx::query_scalar("SELECT jsonb_build_object('qualityProfileId',q.id,'rootFolderId',r.id) FROM root_folders r CROSS JOIN quality_profiles q").fetch_one(&pool).await?;
    let card = json!({"mediaType":"album","externalId":format!("new:{artist}"),"title":"Encore","subtitle":"Band","albumRef":{"artistMbid":artist,"releaseGroupMbid":release}});
    let plan = hamster_discovery::DeckRequest::prepare(&pool, &card, &defaults)
        .await
        .unwrap();
    let id = plan.apply(&mut *pool.acquire().await?).await.unwrap();
    let stored: Uuid =
        sqlx::query_scalar("SELECT musicbrainz_release_group_id FROM albums WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(stored, release);
    Ok(())
}
