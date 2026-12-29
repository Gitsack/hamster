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
    // Someone else's transfer stays private until this member asks for the title too.
    sqlx::query("INSERT INTO downloads(title,status,progress,movie_id,created_at) VALUES('Film.1080p','downloading',43,$1,now())")
        .bind(id)
        .execute(&pool)
        .await?;
    let saved = get(a, "/me/watchlist").await["items"][0].clone();
    assert_eq!(
        (&saved["status"], &saved["progress"]),
        (&json!("saved"), &Value::Null)
    );
    let target = "/me/requests/movie/42";
    call(&pool, b, "PUT", target, 404).await;
    call(&pool, a, "PUT", target, 204).await;
    let mine = get(a, "/me/requests").await["items"][0].clone();
    assert_eq!(mine["status"], "downloading");
    assert_eq!(mine["progress"].as_f64(), Some(43.));
    sqlx::query("DELETE FROM downloads").execute(&pool).await?;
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
    // Declining answers everyone who asked for that season and nothing else.
    let decline = async |admin: bool, season: i32| {
        let body = json!({"mediaType":"tv","externalId":"123","season":season});
        router()
            .with_state(pool.clone())
            .layer(Extension(User {
                id: a,
                email: "a@example.invalid".into(),
                full_name: None,
                is_admin: admin,
            }))
            .oneshot(
                Request::post("/requests/decline")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    };
    assert_eq!(decline(false, 2).await, 403);
    assert_eq!(decline(true, 1).await, 409);
    assert_eq!(
        get(a, "/me/requests").await["items"][0]["status"],
        "pending"
    );
    assert_eq!(decline(true, 2).await, 204);
    assert_eq!(decline(true, 2).await, 409);
    for user in [a, b] {
        let mine = get(user, "/me/requests").await;
        assert_eq!(mine["items"][0]["status"], "declined");
        assert_eq!(mine["items"][0]["season"], 2);
    }
    let review = get(admin, "/requests/pending").await["items"].to_string();
    assert!(!review.contains("Skyline"), "{review}");
    // Asking again is a new request.
    for user in [a, b] {
        call(&pool, user, "DELETE", "/me/requests/tv/123", 204).await;
        let options = Some(Options {
            season: Some(2),
            share: false,
        });
        move_item(pool.clone(), user, "tv".into(), "123".into(), options)
            .await
            .unwrap();
    }
    assert_eq!(
        get(a, "/me/requests").await["items"][0]["status"],
        "pending"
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

#[test]
fn library_status_prefers_transfers_then_coverage() {
    use status::label;
    assert_eq!(label(1, 1, true, true), "downloading");
    assert_eq!(label(3, 3, false, false), "available");
    assert_eq!(label(1, 3, true, false), "partial");
    assert_eq!(label(0, 3, true, false), "requested");
    assert_eq!(label(0, 0, false, false), "missing");
}

async fn lookup(pool: &PgPool, user: Uuid, section: &str, ids: &[&str]) -> Value {
    let url = format!(
        "/me/library/status?section={section}&ids={}",
        ids.join(",").replace('/', "%2F")
    );
    call(pool, user, "GET", &url, 200).await
}

#[tokio::test]
async fn library_status_rejects_oversized_batches() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://localhost/no_database")
        .unwrap();
    let many = vec!["1"; 101].join(",");
    for query in [
        "section=games&ids=1".to_owned(),
        format!("section=movies&ids={many}"),
        "section=movies&ids=1,,2".to_owned(),
    ] {
        call(
            &pool,
            Uuid::nil(),
            "GET",
            &format!("/me/library/status?{query}"),
            422,
        )
        .await;
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn library_status_covers_a_page_in_one_query() -> Result<(), sqlx::Error> {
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
        "movies",
        "tv_shows",
        "seasons",
        "episodes",
        "books",
        "authors",
        "albums",
        "artists",
        "tracks",
        "downloads",
        "users",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    let movie = |tmdb: &str, file: bool, requested: bool| {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO movies(tmdb_id,title,has_file,requested,created_at) VALUES($1,'Film',$2,$3,now()) RETURNING id",
        )
        .bind(tmdb.to_owned())
        .bind(file)
        .bind(requested)
        .fetch_one(&pool)
    };
    let owned = movie("1", true, false).await?;
    movie("2", false, true).await?;
    movie("3", false, false).await?;
    let fetching = movie("4", false, true).await?;
    let transfer: Uuid = sqlx::query_scalar(
        "INSERT INTO downloads(title,status,movie_id,created_at) VALUES('Film','downloading',$1,now()) RETURNING id",
    )
    .bind(fetching)
    .fetch_one(&pool)
    .await?;
    sqlx::query("INSERT INTO downloads(title,status,movie_id,created_at) VALUES('Old','completed',$1,now())")
        .bind(owned)
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,created_at)
        VALUES($1,'movie','5','requested','Wish',now())")
        .bind(Uuid::new_v4())
        .execute(&pool)
        .await?;
    let generic: Uuid = sqlx::query_scalar(
        "INSERT INTO quality_profiles(name,cutoff,created_at) VALUES('Any',0,now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let film: Uuid = sqlx::query_scalar("INSERT INTO quality_profiles(name,cutoff,media_type,created_at) VALUES('HD',0,'movies',now()) RETURNING id")
        .fetch_one(&pool)
        .await?;
    let root: Uuid = sqlx::query_scalar("INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Films','/films','movies',now()) RETURNING id")
        .fetch_one(&pool)
        .await?;
    let page = lookup(
        &pool,
        Uuid::nil(),
        "movies",
        &["1", "2", "3", "4", "5", "6"],
    )
    .await;
    let items = &page["items"];
    assert_eq!(items["1"]["status"], "available");
    assert_eq!(items["1"]["libraryId"], json!(owned));
    assert_eq!(items["1"]["downloadId"], Value::Null);
    assert_eq!(items["2"]["status"], "requested");
    assert_eq!(items["3"]["status"], "missing");
    assert_eq!(items["4"]["status"], "downloading");
    assert_eq!(items["4"]["downloadId"], json!(transfer));
    // A household request for a title nobody added yet.
    assert_eq!(items["5"]["status"], "requested");
    assert_eq!(items["5"]["libraryId"], Value::Null);
    assert!(items.get("6").is_none(), "{page}");
    assert_eq!(
        page["defaults"],
        json!({"rootFolderId":root,"qualityProfileId":film})
    );
    // The admin's saved default wins over the most specific profile.
    sqlx::query("INSERT INTO user_settings(user_id,default_quality_profile_id,created_at) VALUES($1,$2,now())")
        .bind(Uuid::nil())
        .bind(generic)
        .execute(&pool)
        .await?;
    let page = lookup(&pool, Uuid::nil(), "movies", &["1"]).await;
    assert_eq!(page["defaults"]["qualityProfileId"], json!(generic));
    let member = lookup(&pool, Uuid::new_v4(), "movies", &["1"]).await;
    assert_eq!(member["defaults"], Value::Null);
    members_only_see_their_own_requests(&pool).await?;

    let show: Uuid = sqlx::query_scalar(
        "INSERT INTO tv_shows(title,tmdb_id,created_at) VALUES('Skyline','10',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query("WITH s AS (INSERT INTO seasons(tv_show_id,season_number,created_at) VALUES($1,1,now()) RETURNING id)
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,has_file,air_date,created_at)
        SELECT $1,s.id,1,n,n=1,current_date - 7 + n*30,now() FROM s, generate_series(1,3) n")
        .bind(show)
        .execute(&pool)
        .await?;
    // Episode 1 is on disk and aired, episode 2 and 3 have not aired yet.
    let tv = lookup(&pool, Uuid::nil(), "tvshows", &["10"]).await;
    assert_eq!(tv["items"]["10"]["status"], "available", "{tv}");
    sqlx::query("UPDATE episodes SET air_date=current_date - 1")
        .execute(&pool)
        .await?;
    let tv = lookup(&pool, Uuid::nil(), "tvshows", &["10"]).await;
    assert_eq!(tv["items"]["10"]["status"], "partial");
    assert_eq!(tv["items"]["10"]["files"], 1);
    assert_eq!(tv["items"]["10"]["total"], 3);

    let author: Uuid = sqlx::query_scalar(
        "INSERT INTO authors(name,openlibrary_id,created_at) VALUES('Ann','/authors/OL1A',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO books(author_id,title,openlibrary_id,has_file,requested,created_at)
        VALUES($1,'One','/works/OL1W',true,false,now()),($1,'Two','/works/OL2W',false,true,now())",
    )
    .bind(author)
    .execute(&pool)
    .await?;
    let books = lookup(&pool, Uuid::nil(), "books", &["/works/OL1W", "/works/OL2W"]).await;
    assert_eq!(books["items"]["/works/OL1W"]["status"], "available");
    assert_eq!(books["items"]["/works/OL2W"]["status"], "requested");
    let authors = lookup(&pool, Uuid::nil(), "authors", &["/authors/OL1A"]).await;
    assert_eq!(authors["items"]["/authors/OL1A"]["status"], "partial");
    pool.close().await;
    Ok(())
}

async fn members_only_see_their_own_requests(pool: &PgPool) -> Result<(), sqlx::Error> {
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let album: Uuid = sqlx::query_scalar(
        "INSERT INTO albums(title,artist_id,musicbrainz_release_group_id,created_at)
        VALUES('Encore',gen_random_uuid(),'0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20',now()) RETURNING id",
    )
    .fetch_one(pool)
    .await?;
    sqlx::query("INSERT INTO users(id,email,password,created_at) VALUES($1,'a@example.invalid','',now()),($2,'b@example.invalid','',now())")
        .bind(a).bind(b).execute(pool).await?;
    // Movie 3 is in the library without a file, movie 7 is unknown. The album request
    // was made from its library page, so it carries the local ID.
    sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,created_at) VALUES
        ($1,'movie','3','requested','Film',now()),($1,'movie','7','requested','Wish',now()),
        ($1,'movie','4','requested','Film',now()),($1,'movie','8','interested','Saved',now()),
        ($1,'album',$2,'requested','Encore',now())")
        .bind(a).bind(album.to_string()).execute(pool).await?;
    let ids = ["2", "3", "4", "5", "7", "8"];
    let mine = lookup(pool, a, "movies", &ids).await["items"].clone();
    let state = |items: &Value, id: &str| {
        (
            items[id]["status"].as_str().unwrap_or("-").to_owned(),
            items[id]["request"].as_str().unwrap_or("-").to_owned(),
        )
    };
    let is = |status: &str, request: &str| (status.to_owned(), request.to_owned());
    assert_eq!(state(&mine, "2"), is("requested", "-"));
    assert_eq!(state(&mine, "3"), is("requested", "pending"));
    assert_eq!(state(&mine, "4"), is("downloading", "approved"));
    assert!(mine["4"]["downloadId"].is_string());
    assert_eq!(state(&mine, "7"), is("requested", "pending"));
    // Saving is private and is not a request. Somebody else's request stays private too.
    assert!(mine.get("5").is_none() && mine.get("8").is_none(), "{mine}");
    let theirs = lookup(pool, b, "movies", &ids).await["items"].clone();
    assert_eq!(state(&theirs, "3"), is("missing", "-"));
    assert_eq!(state(&theirs, "4"), is("downloading", "-"));
    assert_eq!(theirs["4"]["downloadId"], Value::Null);
    assert!(theirs.get("7").is_none(), "{theirs}");
    // A film that is not out yet keeps the request of each member to themselves.
    sqlx::raw_sql(
        "INSERT INTO movies(tmdb_id,title,release_date,year,requested,has_file,created_at) VALUES
            ('20','Tomorrow',current_date+1,NULL,false,false,now()),
            ('21','Year only',NULL,extract(year FROM current_date)::int+1,true,false,now()),
            ('22','Today',current_date,NULL,false,false,now()),
            ('23','Early copy',current_date+1,NULL,true,true,now())",
    )
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,created_at) VALUES
        ($1,'movie','20','requested','Tomorrow',now()),($1,'movie','22','requested','Today',now()),
        ($1,'movie','23','requested','Early copy',now())")
        .bind(a).execute(pool).await?;
    let soon = ["20", "21", "22", "23"];
    let mine = lookup(pool, a, "movies", &soon).await["items"].clone();
    let theirs = lookup(pool, b, "movies", &soon).await["items"].clone();
    assert_eq!(state(&mine, "20"), is("requested", "pending"));
    assert_eq!(state(&theirs, "20"), is("missing", "-"));
    assert_eq!(state(&mine, "22"), is("requested", "pending"));
    assert_eq!(state(&theirs, "22"), is("missing", "-"));
    assert_eq!(state(&mine, "23"), is("available", "approved"));
    assert_eq!(state(&theirs, "23"), is("available", "-"));
    for items in [&mine, &theirs] {
        assert!(items["20"]["upcoming"]["releaseDate"].is_string());
        assert_eq!(state(items, "21"), is("requested", "-"));
        assert_eq!(items["21"]["upcoming"]["releaseDate"], Value::Null);
        assert!(items["21"]["upcoming"]["year"].is_number());
        assert!(items["22"].get("upcoming").is_none(), "{items}");
        assert!(items["23"].get("upcoming").is_none(), "{items}");
    }
    // Administrators keep seeing every request, without the personal field.
    let admin = lookup(pool, Uuid::nil(), "movies", &ids).await["items"].clone();
    assert_eq!(admin["7"]["status"], "requested");
    assert!(admin["7"].get("request").is_none(), "{admin}");
    let key = "0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20";
    let albums = lookup(pool, a, "albums", &[key]).await["items"].clone();
    assert_eq!(state(&albums, key), is("requested", "pending"));
    sqlx::query(include_str!("decline.sql"))
        .bind("movie")
        .bind("7")
        .bind(None::<i32>)
        .execute(pool)
        .await?;
    let mine = lookup(pool, a, "movies", &["7"]).await["items"].clone();
    assert_eq!(state(&mine, "7"), is("missing", "declined"));
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn missing_titles_stay_grouped_and_ordered() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "movies",
        "tv_shows",
        "episodes",
        "books",
        "authors",
        "albums",
        "artists",
        "track_files",
        "downloads",
        "app_settings",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    // Two shows share a title. Episode 10 sorts before 2 as text, and one season
    // is longer than a page.
    sqlx::raw_sql("
        INSERT INTO tv_shows(title,created_at) VALUES('Skyline',now()),('Skyline',now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,requested,air_date,created_at)
            SELECT id,id,2,n,'Part',true,'2020-01-01',now() FROM tv_shows,generate_series(1,12) n;
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,requested,air_date,created_at)
            SELECT id,id,1,n,'Part',true,'2020-01-01',now() FROM tv_shows,generate_series(1,18) n;
        INSERT INTO artists(name,created_at) VALUES('The Atlas',now());
        INSERT INTO albums(artist_id,title,requested,created_at) SELECT id,t,true,now() FROM artists,unnest(ARRAY['Zenith','Aurora']) t;
        INSERT INTO artists(name,created_at) VALUES('Aardvark',now());
        INSERT INTO albums(artist_id,title,requested,created_at) SELECT id,'Nocturne',true,now() FROM artists WHERE name='Aardvark';
        INSERT INTO movies(title,year,requested,created_at) VALUES('Mist',2020,true,now());
        INSERT INTO downloads(title,status,movie_id,created_at) SELECT 'Mist',  'downloading',id,now() FROM movies;
        UPDATE episodes SET last_search_at='2024-05-01' WHERE season_number=1 AND episode_number=1;
        INSERT INTO app_settings(key,value,created_at,updated_at) SELECT 'searchAttempt:'||id,
            '{\"attempt\":\"private\",\"phase\":\"skipped\",\"skipped\":{}}',now(),now() FROM albums WHERE title='Aurora';
        INSERT INTO app_settings(key,value,created_at,updated_at) SELECT 'searchAttempt:'||id,
            '{\"phase\":\"checking\"}',now(),now()-interval '1 hour' FROM albums WHERE title='Zenith';
    ")
    .execute(&pool)
    .await?;
    let page = |user: Uuid, offset: u32| {
        let pool = pool.clone();
        async move {
            let url = format!(
                "/missing?sections=movies,tvshows,albums,books&q=&sort=Media%20Type&offset={offset}"
            );
            call(&pool, user, "GET", &url, 200).await
        }
    };
    let first = page(Uuid::nil(), 0).await;
    let second = page(Uuid::nil(), 50).await;
    assert_eq!(first["total"], 64);
    let rows: Vec<Value> = [&first, &second]
        .iter()
        .flat_map(|page| page["items"].as_array().unwrap().clone())
        .collect();
    let names: Vec<_> = rows[..4].iter().map(|row| row["title"].clone()).collect();
    assert_eq!(names, ["Aurora", "Zenith", "Nocturne", "Mist"]);
    assert_eq!(rows[0]["groupTitle"], "The Atlas");
    assert_eq!(rows[0]["groupTotal"], 2);
    // Each show is one uninterrupted run, in season and episode order.
    for show in [&rows[4..34], &rows[34..]] {
        let order: Vec<_> = show.iter().map(|row| row["subtitle"].clone()).collect();
        let expected: Vec<_> = (1..=18)
            .map(|n| format!("S1 E{n} · Part"))
            .chain((1..=12).map(|n| format!("S2 E{n} · Part")))
            .collect();
        assert_eq!(order, expected);
        assert!(show.iter().all(|row| row["groupId"] == show[0]["groupId"]));
        // Totals count the whole group, even when a page ends inside it.
        assert!(show.iter().all(|row| row["groupTotal"] == 30));
        assert_eq!(show[0]["seasonTotal"], 18);
        assert_eq!(show[29]["seasonTotal"], 12);
    }
    assert_ne!(rows[4]["groupId"], rows[34]["groupId"]);
    assert_ne!(rows[4]["itemId"], rows[5]["itemId"]);
    assert_eq!(rows[3]["downloading"], true);
    assert_eq!(rows[4]["downloading"], false);
    // Search records, the older episode timestamp, and an abandoned check.
    assert_eq!(rows[0]["search"]["phase"], "skipped");
    assert!(rows[0]["search"]["checkedAt"].is_string());
    assert!(!first.to_string().contains("private"));
    assert_eq!(rows[1]["search"], Value::Null);
    assert!(
        rows[4]["search"]["checkedAt"]
            .as_str()
            .unwrap()
            .starts_with("2024-0")
    );
    let member = page(Uuid::new_v4(), 0).await;
    assert_eq!(member["total"], 64);
    assert!(
        member["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["search"].is_null())
    );
    Ok(())
}
