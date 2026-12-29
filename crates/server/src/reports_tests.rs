use super::*;

async fn setup() -> (PgPool, Vec<Uuid>) {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    for table in [
        "users",
        "movies",
        "movie_files",
        "tv_shows",
        "episodes",
        "episode_files",
        "artists",
        "albums",
        "tracks",
        "track_files",
        "authors",
        "books",
        "book_files",
        "problem_reports",
    ] {
        sqlx::raw_sql(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING ALL)"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO users(email,full_name,password,is_admin,created_at) VALUES
            ('a@test','Ada','x',true,now()),('b@test',NULL,'x',false,now()),('c@test','Cleo','x',false,now());
        INSERT INTO movies(title,created_at) VALUES ('Silver River',now());
        INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'a.mkv',1,now() FROM movies;
        INSERT INTO tv_shows(title,created_at) VALUES ('Skyline',now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,created_at)
            SELECT id,gen_random_uuid(),1,n,CASE n WHEN 1 THEN 'Pilot' END,now() FROM tv_shows, generate_series(1,2) n;
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
            SELECT id,tv_show_id,'e2',1,now() FROM episodes WHERE episode_number=2;
        INSERT INTO artists(name,created_at) VALUES ('Daybreak',now());
        INSERT INTO albums(artist_id,title,created_at) SELECT id,'Coastline',now() FROM artists;
        INSERT INTO tracks(album_id,title,track_number,created_at) SELECT id,'Open Sea',1,now() FROM albums;
        INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at) SELECT album_id,id,'t.flac',1,now() FROM tracks;
        INSERT INTO authors(name,created_at) VALUES ('Eli Cole',now());
        INSERT INTO books(author_id,title,created_at) SELECT id,'The Orchard',now() FROM authors;
        INSERT INTO book_files(book_id,relative_path,size_bytes,created_at) SELECT id,'b.cbz',1,now() FROM books;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let users = sqlx::query_scalar("SELECT id FROM users ORDER BY email")
        .fetch_all(&pool)
        .await
        .unwrap();
    (pool, users)
}

async fn id(pool: &PgPool, sql: &str) -> Uuid {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn report(pool: &PgPool, user: Uuid, body: Value) -> Result<Value, StatusCode> {
    let user = User {
        id: user,
        email: String::new(),
        is_admin: false,
        full_name: None,
    };
    create(
        State(pool.clone()),
        Extension(user),
        Json(serde_json::from_value(body).unwrap()),
    )
    .await
    .map(|Json(v)| v)
    .map_err(|(status, _)| status)
}

fn as_user(id: Uuid) -> Extension<User> {
    Extension(User {
        id,
        email: String::new(),
        is_admin: true,
        full_name: None,
    })
}

#[test]
fn reasons_fit_the_media_type() {
    assert!(reason("movies", "subtitles").is_some());
    assert!(reason("albums", "subtitles").is_none());
    assert!(reason("books", "audio").is_none());
    assert!(reason("artists", "wont_play").is_none());
    assert!(reason("movies", "missing").is_none());
    assert_ne!(reason("books", "wont_play"), reason("movies", "wont_play"));
    for section in ["movies", "tvshows", "albums", "artists", "books", "authors"] {
        assert!(reason(section, "details").is_some() && reason(section, "other").is_some());
        assert!(reason(section, "bogus").is_none());
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn members_only_see_their_own_reports() {
    let (pool, users) = setup().await;
    let state = || State(pool.clone());
    let movie = id(&pool, "SELECT id FROM movies").await;
    let body =
        |note: Option<&str>| json!({"section":"movies","id":movie,"reason":"audio","note":note});
    let first = report(&pool, users[1], body(Some("  German only  ")))
        .await
        .unwrap();
    assert_eq!(first["merged"], false);
    // The same person again: one report, and an empty note keeps the old one.
    let again = report(&pool, users[1], body(Some(" "))).await.unwrap();
    assert_eq!(
        (&again["id"], &again["merged"]),
        (&first["id"], &json!(true))
    );
    let other = report(&pool, users[2], body(Some("Out of sync")))
        .await
        .unwrap();
    assert_eq!(other["merged"], false);

    // Two people, one problem.
    assert_eq!(count(state()).await.unwrap().0["open"], 1);
    let all = inbox(state(), Query(Filter { resolved: false }))
        .await
        .unwrap()
        .0;
    assert_eq!(all["total"], 2);
    assert_eq!(all["items"][0]["reporter"], "Cleo");
    assert_eq!(all["items"][1]["reporter"], "b@test");
    assert_eq!(all["items"][1]["note"], "German only");
    assert_eq!(all["items"][1]["inLibrary"], true);

    let ids = vec![serde_json::from_value(first["id"].clone()).unwrap()];
    let answer = |reply: &str| {
        Json(Answer {
            ids: ids.clone(),
            reply: Some(reply.into()),
        })
    };
    let _ = resolve(state(), as_user(users[0]), answer("New copy is in."))
        .await
        .unwrap();
    let twice = resolve(state(), as_user(users[0]), answer("Again")).await;
    assert_eq!(twice.unwrap_err().0, StatusCode::CONFLICT);
    let long = resolve(state(), as_user(users[0]), answer(&"x".repeat(501))).await;
    assert_eq!(long.unwrap_err().0, StatusCode::UNPROCESSABLE_ENTITY);

    let own = mine(state(), as_user(users[1])).await.unwrap().0;
    assert_eq!(own["total"], 1);
    assert_eq!(own["items"][0]["reply"], "New copy is in.");
    assert!(own["items"][0].get("reporter").is_none());
    assert!(own["items"][0].get("resolvedBy").is_none());
    let theirs = mine(state(), as_user(users[2])).await.unwrap().0;
    assert_eq!(theirs["total"], 1);
    assert_eq!(theirs["items"][0]["id"], other["id"]);
    assert_eq!(theirs["items"][0]["resolvedAt"], Value::Null);
    assert!(!theirs.to_string().contains("New copy"));
    assert_eq!(
        mine(state(), as_user(users[0])).await.unwrap().0["total"],
        0
    );

    let done = inbox(state(), Query(Filter { resolved: true }))
        .await
        .unwrap()
        .0;
    assert_eq!(done["total"], 1);
    assert_eq!(done["items"][0]["resolvedBy"], "Ada");

    let again = || reopen(state(), Json(Reopen { ids: ids.clone() }));
    let _ = again().await.unwrap();
    assert_eq!(again().await.unwrap_err().0, StatusCode::CONFLICT);
    let _ = resolve(state(), as_user(users[0]), answer(""))
        .await
        .unwrap();
    // It came back, so the old report must not reopen beside the new one.
    let fresh = report(&pool, users[1], body(None)).await.unwrap();
    assert_eq!(fresh["merged"], false);
    assert_eq!(again().await.unwrap_err().0, StatusCode::CONFLICT);

    // The report outlives its title.
    sqlx::query("DELETE FROM movies")
        .execute(&pool)
        .await
        .unwrap();
    let left = inbox(state(), Query(Filter { resolved: false }))
        .await
        .unwrap()
        .0;
    assert_eq!(left["items"][0]["title"], "Silver River");
    assert_eq!(left["items"][0]["inLibrary"], false);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn reports_point_at_episodes_tracks_and_playing_files() {
    let (pool, users) = setup().await;
    let show = id(&pool, "SELECT id FROM tv_shows").await;
    let pilot = id(&pool, "SELECT id FROM episodes WHERE episode_number=1").await;
    let album = id(&pool, "SELECT id FROM albums").await;
    let track = id(&pool, "SELECT id FROM tracks").await;
    let send = |body: Value| report(&pool, users[1], body);
    send(json!({"section":"tvshows","id":show,"reason":"quality"}))
        .await
        .unwrap();
    send(json!({"section":"tvshows","id":show,"partId":pilot,"reason":"quality"}))
        .await
        .unwrap();
    send(json!({"section":"albums","id":album,"partId":track,"reason":"wont_play"}))
        .await
        .unwrap();
    for (kind, table) in [
        ("movie", "movie_files"),
        ("episode", "episode_files"),
        ("stream", "track_files"),
        ("book", "book_files"),
    ] {
        let file = id(&pool, &format!("SELECT id FROM {table}")).await;
        send(json!({"playing":{"kind":kind,"id":file},"reason":"other"}))
            .await
            .unwrap();
    }
    for (body, status) in [
        (
            json!({"section":"albums","id":album,"partId":pilot,"reason":"other"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"section":"tvshows","id":album,"reason":"other"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"section":"users","id":users[0],"reason":"other"}),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({"section":"albums","id":album,"reason":"subtitles"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"playing":{"kind":"movie","id":show},"reason":"other"}),
            StatusCode::NOT_FOUND,
        ),
        (json!({"reason":"other"}), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(send(body.clone()).await, Err(status), "{body}");
    }
    let rows = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT title,part_title FROM problem_reports ORDER BY created_at,id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let rows: Vec<_> = rows
        .iter()
        .map(|(t, p)| (t.as_str(), p.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Skyline", None),
            ("Skyline", Some("S01E01 · Pilot")),
            ("Coastline", Some("Open Sea")),
            ("Silver River", None),
            ("Skyline", Some("S01E02")),
            ("Coastline", Some("Open Sea")),
            ("The Orchard", None),
        ]
    );
}
