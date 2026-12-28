use super::*;
use sqlx::postgres::PgPoolOptions;

#[test]
fn legacy_provider_keys_are_scoped() {
    let input: Input = serde_json::from_value(
        json!({"tmdbId":123,"openlibraryId":"OL45W","musicbrainzId":"invalid"}),
    )
    .unwrap();
    assert_eq!(input.source(Movies).unwrap().as_deref(), Some("123"));
    assert_eq!(
        input.source(Books).unwrap().as_deref(),
        Some("/works/OL45W")
    );
    assert!(input.source(Authors).is_err());
    assert!(input.source(Albums).is_err());
    assert!(serde_json::from_value::<Removal>(json!({"confirm":true,"deleteFiles":true})).is_err());
    let _ = super::super::router();
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn aliases_and_guarded_removals() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp,pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "root_folders",
        "quality_profiles",
        "movies",
        "movie_files",
        "tv_shows",
        "seasons",
        "episodes",
        "episode_files",
        "albums",
        "artists",
        "tracks",
        "track_files",
        "releases",
        "books",
        "book_files",
        "authors",
        "media_versions",
        "media_tags",
        "downloads",
        "history",
        "blacklisted_releases",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    let root:Uuid=sqlx::query_scalar("INSERT INTO root_folders(name,path,created_at) VALUES('Library','/test',now()) RETURNING id").fetch_one(&pool).await?;
    let post = |kind, mut data: Value| {
        data["rootFolderId"] = json!(root);
        create(
            Extension(kind),
            State(pool.clone()),
            None,
            Json(serde_json::from_value(data).unwrap()),
        )
    };
    let delete = |kind, id, confirm| {
        remove(
            Extension(kind),
            State(pool.clone()),
            Path(id),
            Json(Removal { confirm }),
        )
    };
    let id = |result: (StatusCode, Json<Value>)| {
        assert_eq!(result.0, StatusCode::CREATED);
        serde_json::from_value::<Uuid>(result.1.0["id"].clone()).unwrap()
    };
    let movie = id(post(
        Movies,
        json!({"title":"A test","tmdbId":"123","monitored":false}),
    )
    .await
    .unwrap());
    assert_eq!(
        delete(Movies, movie, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE movies SET requested=false")
        .execute(&pool)
        .await?;
    assert_eq!(
        delete(Movies, movie, false).await.unwrap_err().0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for stmt in [
        "INSERT INTO downloads(movie_id,title,created_at) VALUES($1,'A test',now())",
        "INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'clip.mp4',64,now())",
    ] {
        sqlx::query(stmt).bind(movie).execute(&pool).await?;
        assert_eq!(
            delete(Movies, movie, true).await.unwrap_err().0,
            StatusCode::CONFLICT
        );
        sqlx::raw_sql("DELETE FROM downloads; DELETE FROM movie_files")
            .execute(&pool)
            .await?;
    }
    let show=id(post(Tvshows,json!({"title":"Series","entries":["Pilot","Next"],"selectedEpisodes":{"1":[2]},"requested":false})).await.unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, i32>("SELECT episode_number FROM episodes WHERE requested")
            .fetch_all(&pool)
            .await?,
        vec![2]
    );
    assert_eq!(
        delete(Tvshows, show, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    let empty = id(post(Tvshows, json!({"title":"Empty","requested":false}))
        .await
        .unwrap());
    let artist_key = Uuid::new_v4();
    let artist = id(
        post(Artists, json!({"name":"Artist","musicbrainzId":artist_key}))
            .await
            .unwrap(),
    );
    let album = id(post(
        Albums,
        json!({"title":"Album","artistMusicbrainzId":artist_key,"requested":false}),
    )
    .await
    .unwrap());
    let author = id(
        post(Authors, json!({"name":"Author","openlibraryId":"OL12A"}))
            .await
            .unwrap(),
    );
    let book = id(post(
        Books,
        json!({"title":"Book","authorId":author,"openlibraryId":"OL34W","requested":false}),
    )
    .await
    .unwrap());
    assert_eq!(
        delete(Artists, artist, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        delete(Authors, author, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        post(Books, json!({"openlibraryId":"OL34W"}))
            .await
            .unwrap()
            .0,
        StatusCode::OK
    );
    assert_eq!(
        delete(Books, book, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE books SET requested=false")
        .execute(&pool)
        .await?;
    for (kind, key) in [
        (Movies, movie),
        (Tvshows, empty),
        (Albums, album),
        (Artists, artist),
        (Books, book),
        (Authors, author),
    ] {
        assert_eq!(delete(kind, key, true).await.unwrap().0["removed"], true);
        assert_eq!(
            delete(kind, key, true).await.unwrap_err().0,
            StatusCode::NOT_FOUND
        );
    }
    pool.close().await;
    Ok(())
}
