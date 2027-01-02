use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use hamster_auth::LocalAccess;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

/// Points on the curve. Nothing is sent in these tests.
const KEY: &str =
    "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

const TABLES: [&str; 19] = [
    "users",
    "recommendation_feedback",
    "request_answers",
    "push_devices",
    "app_settings",
    "movies",
    "movie_files",
    "tv_shows",
    "seasons",
    "episodes",
    "episode_files",
    "user_watched",
    "artists",
    "albums",
    "tracks",
    "track_files",
    "authors",
    "books",
    "book_files",
];

struct App {
    pool: PgPool,
    router: Router,
}

async fn app() -> Result<App, sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&pool)
        .await?;
    for name in TABLES {
        sqlx::query(&format!("CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES INCLUDING GENERATED)"))
            .execute(&pool)
            .await?;
    }
    let router = router().merge(admin_router()).with_state(pool.clone());
    Ok(App { pool, router })
}

impl App {
    async fn user(&self, email: &str) -> User {
        let id = sqlx::query_scalar(
            "INSERT INTO users(email,password,created_at) VALUES($1,'hash',now()) RETURNING id",
        )
        .bind(email)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        User {
            id,
            email: email.into(),
            full_name: None,
            is_admin: false,
        }
    }
    async fn sql(&self, sql: &str) {
        sqlx::raw_sql(sql).execute(&self.pool).await.expect(sql);
    }
    async fn uuid(&self, sql: &str) -> Uuid {
        sqlx::query_scalar(sql)
            .fetch_one(&self.pool)
            .await
            .expect(sql)
    }
    /// Asks an hour ago, so that files have time to settle.
    async fn ask(&self, user: &User, kind: &str, external: &str, season: Option<i32>) -> Uuid {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,created_at)
             VALUES($1,$2,$3,'requested','Wish',now()-interval '3 hours')
             ON CONFLICT(user_id,media_type,external_id) DO UPDATE SET created_at=now()-interval '2 hours' RETURNING id",
        )
        .bind(user.id).bind(kind).bind(external).fetch_one(&self.pool).await.unwrap();
        if let Some(season) = season {
            sqlx::query("UPDATE users u SET preferences=jsonb_build_object('requestNotes',jsonb_build_object(f.id::text,
                jsonb_build_object('stamp',extract(epoch from f.created_at)::text,'season',$2::integer))) FROM recommendation_feedback f WHERE f.id=$1 AND u.id=f.user_id")
                .bind(id).bind(season).execute(&self.pool).await.unwrap();
        }
        let mut conn = self.pool.acquire().await.unwrap();
        asked(&mut conn, user.id, kind, external).await.unwrap();
        id
    }
    async fn call(&self, user: &User, method: &str, url: &str, body: Value, status: u16) -> Value {
        self.send(user, false, method, url, body, status).await
    }
    async fn send(
        &self,
        user: &User,
        local: bool,
        method: &str,
        url: &str,
        body: Value,
        status: u16,
    ) -> Value {
        let mut request = Request::builder()
            .method(method)
            .uri(url)
            .header("content-type", "application/json")
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        request.extensions_mut().insert(user.clone());
        if local {
            request.extensions_mut().insert(LocalAccess);
        }
        let reply = self.router.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), status, "{method} {url}");
        let bytes = to_bytes(reply.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }
    async fn unread(&self, user: &User) -> Vec<Value> {
        self.call(user, "GET", "/me/notices", Value::Null, 200)
            .await["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    async fn read(&self, user: &User, notice: &Value) {
        let body = json!({"requests": notice["requests"]});
        self.call(user, "POST", "/me/notices/read", body, 204).await;
    }
    async fn pushes(&self, user: &User) -> usize {
        let mut conn = self.pool.acquire().await.unwrap();
        delivery::due(&mut conn, user.id).await.unwrap()
    }
    /// Files of a season, imported some minutes ago.
    async fn import(&self, show: Uuid, episodes: std::ops::RangeInclusive<i32>, minutes: i32) {
        sqlx::query("WITH f AS (INSERT INTO episode_files(tv_show_id,episode_id,relative_path,size_bytes,date_added,created_at)
            SELECT e.tv_show_id,e.id,e.id::text,1,now()-make_interval(mins=>$4),now() FROM episodes e
            WHERE e.tv_show_id=$1 AND e.season_number=2 AND e.episode_number BETWEEN $2 AND $3 RETURNING id,episode_id)
            UPDATE episodes e SET has_file=true,episode_file_id=f.id FROM f WHERE e.id=f.episode_id")
            .bind(show).bind(episodes.start()).bind(episodes.end()).bind(minutes)
            .execute(&self.pool).await.unwrap();
    }
    async fn resume(&self, user: &User, episode: i32, at: &str) {
        sqlx::query("UPDATE users u SET preferences=jsonb_set(coalesce(preferences,'{}'),'{resume}',coalesce(preferences->'resume','[]')
            || jsonb_build_array(jsonb_build_object('id',e.episode_file_id,'at',$3::text,'start',60)))
            FROM episodes e WHERE u.id=$1 AND e.season_number=2 AND e.episode_number=$2")
            .bind(user.id).bind(episode).bind(at).execute(&self.pool).await.unwrap();
    }
    async fn show(&self, episodes: i32) -> Uuid {
        let show = self
            .uuid("INSERT INTO tv_shows(title,tmdb_id,created_at) VALUES('Harbor Watch','77',now()) RETURNING id")
            .await;
        for season in [1, 2] {
            sqlx::query("WITH s AS (INSERT INTO seasons(tv_show_id,season_number,created_at) VALUES($1,$2,now()) RETURNING id)
                INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,created_at)
                SELECT $1,s.id,$2,n,'Part '||n,now() FROM s,generate_series(1,$3) n")
                .bind(show).bind(season).bind(episodes).execute(&self.pool).await.unwrap();
        }
        show
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn notices_are_private_and_read_everywhere() -> Result<(), sqlx::Error> {
    let app = app().await?;
    let (ann, ben) = (
        app.user("a@example.test").await,
        app.user("b@example.test").await,
    );
    let film = app
        .uuid("INSERT INTO movies(title,tmdb_id,year,created_at) VALUES('Paper Moons','9',2024,now()) RETURNING id")
        .await;
    app.ask(&ann, "movie", "9", None).await;
    app.ask(&ben, "movie", "9", None).await;
    assert!(app.unread(&ann).await.is_empty());
    app.sql("WITH f AS (INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'a.mkv',1,now() FROM movies)
        UPDATE movies SET has_file=true").await;
    let [notice] = &app.unread(&ann).await[..] else {
        panic!("one notice");
    };
    assert_eq!(notice["title"], "Paper Moons");
    assert_eq!(notice["answer"], "ready");
    assert_eq!(notice["item"], film.to_string());
    assert_eq!(notice["play"]["kind"], "movie");
    let text = notice.to_string();
    assert!(
        !text.contains("a.mkv")
            && !text.contains(&ben.id.to_string())
            && !text.contains("example.test")
    );

    // Someone else's request cannot be cleared, and nothing says that it exists.
    app.read(&ben, notice).await;
    assert_eq!(app.unread(&ann).await.len(), 1);
    app.read(&ann, notice).await;
    app.read(&ann, notice).await;
    assert!(app.unread(&ann).await.is_empty());
    assert_eq!(app.unread(&ben).await.len(), 1);
    // The card keeps its button.
    let list = app.call(&ann, "GET", "/me/notices", Value::Null, 200).await;
    assert_eq!(list["requests"]["movie/9"]["play"]["kind"], "movie");

    // Removed and added again, or a better file: nothing.
    app.sql("DELETE FROM movie_files; UPDATE movies SET has_file=false")
        .await;
    assert!(app.unread(&ann).await.is_empty());
    app.sql("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'b.mkv',1,now() FROM movies; UPDATE movies SET has_file=true").await;
    assert!(app.unread(&ann).await.is_empty());

    // A new request starts over, and an old tab cannot answer it.
    app.sql("UPDATE movies SET has_file=false").await;
    app.ask(&ann, "movie", "9", None).await;
    app.sql("UPDATE movies SET has_file=true").await;
    app.read(&ann, notice).await;
    assert_eq!(app.unread(&ann).await.len(), 1);
    for marks in [
        json!({"other":1}),
        json!({"first:-1":1}),
        json!({"ready":-1}),
    ] {
        let body = json!({"requests":[{"id":Uuid::nil(),"askedAt":"0","marks":marks}]});
        app.call(&ann, "POST", "/me/notices/read", body, 422).await;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn seasons_from_the_first_episode_to_a_reimport() -> Result<(), sqlx::Error> {
    let app = app().await?;
    let ann = app.user("a@example.test").await;
    let show = app.show(4).await;
    app.import(show, 1..=1, 600).await;
    app.ask(&ann, "tv", "77", Some(2)).await;
    assert!(app.unread(&ann).await.is_empty(), "episode 1 was here");
    app.import(show, 2..=2, 2).await;
    assert!(app.unread(&ann).await.is_empty(), "the batch may go on");
    app.sql("UPDATE episode_files SET date_added=now()-interval '30 minutes' WHERE date_added>now()-interval '5 minutes'").await;
    let first = app.unread(&ann).await.remove(0);
    assert_eq!(first["answer"], "first");
    assert_eq!(
        first["seasons"],
        json!([{"season":2,"present":2,"total":4,"complete":false}])
    );
    assert_eq!(
        (&first["play"]["season"], &first["play"]["episode"]),
        (&json!(2), &json!(1))
    );
    // Play follows what was seen, then a position in the middle of an episode.
    sqlx::query("INSERT INTO user_watched(user_id,kind,item_id) SELECT $1,'episode',id FROM episodes WHERE season_number=2 AND episode_number=1")
        .bind(ann.id).execute(&app.pool).await?;
    assert_eq!(app.unread(&ann).await[0]["play"]["episode"], 2);

    app.read(&ann, &first).await;
    app.import(show, 3..=4, 1).await;
    app.sql("UPDATE seasons SET guide_checked_at=now()").await;
    assert!(app.unread(&ann).await.is_empty(), "no proof of an ending");
    app.sql("UPDATE seasons SET final_episode=4 WHERE season_number=2")
        .await;
    // An old tab repeats the first notice.
    app.read(&ann, &first).await;
    let done = app.unread(&ann).await.remove(0);
    assert_eq!(done["answer"], "complete");
    assert_eq!(done["seasons"][0]["complete"], true);
    app.read(&ann, &done).await;
    assert!(app.unread(&ann).await.is_empty());

    // Removed with the show and added again under new IDs, proof included.
    app.sql("DELETE FROM episode_files; DELETE FROM episodes; DELETE FROM seasons; DELETE FROM tv_shows").await;
    assert!(app.unread(&ann).await.is_empty());
    let show = app.show(4).await;
    app.import(show, 1..=4, 90).await;
    app.sql("UPDATE seasons SET final_episode=4,guide_checked_at=now()")
        .await;
    assert!(app.unread(&ann).await.is_empty());

    // Season 1 was never asked for.
    let ben = app.user("b@example.test").await;
    app.ask(&ben, "tv", "77", None).await;
    app.sql("UPDATE episodes SET has_file=true WHERE season_number=1")
        .await;
    assert_eq!(app.unread(&ben).await[0]["seasons"][0]["season"], 1);
    assert!(app.unread(&ann).await.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn one_title_requested_twice_albums_and_books() -> Result<(), sqlx::Error> {
    let app = app().await?;
    let ann = app.user("a@example.test").await;
    let group = Uuid::new_v4();
    let album = app
        .uuid(&format!("WITH a AS (INSERT INTO artists(name,created_at) VALUES('Daybreak',now()) RETURNING id)
            INSERT INTO albums(artist_id,title,musicbrainz_release_group_id,created_at) SELECT id,'Encore','{group}',now() FROM a RETURNING id"))
        .await;
    app.sql("INSERT INTO tracks(album_id,title,track_number,created_at) SELECT id,'Song '||n,n,now() FROM albums,generate_series(1,3) n").await;
    app.ask(&ann, "album", &album.to_string(), None).await;
    app.ask(&ann, "album", &group.to_string(), None).await;
    app.sql("INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,date_added,created_at) SELECT album_id,id,'x',1,now(),now() FROM tracks WHERE track_number<3;
        UPDATE tracks SET has_file=true WHERE track_number<3").await;
    assert!(app.unread(&ann).await.is_empty(), "still importing");
    app.sql("INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,date_added,created_at) SELECT album_id,id,'x',1,now(),now() FROM tracks WHERE track_number=3;
        UPDATE tracks SET has_file=true").await;
    let items = app.unread(&ann).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["requests"].as_array().unwrap().len(), 2);
    let files = items[0]["play"]["files"].as_array().unwrap();
    assert_eq!(
        files
            .iter()
            .map(|f| f["title"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Song 1", "Song 2", "Song 3"]
    );
    app.read(&ann, &items[0]).await;
    assert!(app.unread(&ann).await.is_empty());

    app.sql("INSERT INTO authors(name,created_at) VALUES('Eli Cole',now())")
        .await;
    for (title, id, file) in [
        ("The Orchard", "/works/OL1W", "o.epub"),
        ("The Mill", "/works/OL2W", "m.mobi"),
    ] {
        app.sql(&format!("INSERT INTO books(author_id,title,openlibrary_id,created_at) SELECT id,'{title}','{id}',now() FROM authors")).await;
        app.ask(&ann, "book", id, None).await;
        app.sql(&format!("INSERT INTO book_files(book_id,relative_path,size_bytes,created_at) SELECT id,'{file}',1,now() FROM books WHERE title='{title}'; UPDATE books SET has_file=true")).await;
    }
    let books = app.unread(&ann).await;
    let readable = |title: &str| {
        books.iter().find(|b| b["title"] == title).unwrap()["play"]["readable"].clone()
    };
    assert_eq!(
        (readable("The Orchard"), readable("The Mill")),
        (json!(true), json!(false))
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn an_upgrade_is_not_news() -> Result<(), sqlx::Error> {
    let app = app().await?;
    let ann = app.user("a@example.test").await;
    let show = app.show(4).await;
    app.import(show, 1..=2, 600).await;
    app.ask(&ann, "tv", "77", Some(2)).await;
    app.sql("INSERT INTO movies(title,tmdb_id,has_file,created_at) VALUES('Old','5',true,now())")
        .await;
    app.ask(&ann, "movie", "5", None).await;
    app.ask(&ann, "movie", "6", None).await;
    app.sql("UPDATE users u SET preferences=jsonb_set(preferences,ARRAY['requestNotes',f.id::text],jsonb_build_object('stamp',extract(epoch from f.created_at)::text,'declined',true))
        FROM recommendation_feedback f WHERE f.external_id='6'; DELETE FROM request_answers").await;
    adopt(&mut *app.pool.acquire().await?).await?;
    assert!(app.unread(&ann).await.is_empty());
    app.import(show, 3..=3, 20).await;
    assert_eq!(app.unread(&ann).await[0]["seasons"][0]["present"], 3);
    // Running it again changes nothing.
    adopt(&mut *app.pool.acquire().await?).await?;
    assert_eq!(app.unread(&ann).await.len(), 1);
    // An older version took a new request and left the row of the previous one behind.
    app.sql("UPDATE request_answers SET read='{\"declined\":0}',sent='{\"first:2\":3}',reason='Old',asked_at=asked_at-interval '1 day'")
        .await;
    app.sql("DELETE FROM request_answers a USING recommendation_feedback f WHERE f.id=a.request_id AND f.media_type='movie'")
        .await;
    let mut conn = app.pool.acquire().await?;
    adopt_title(&mut conn, "tv", "77").await?;
    let rows: Vec<(Value, Value, Value, Option<String>)> =
        sqlx::query_as("SELECT had,read,sent,reason FROM request_answers")
            .fetch_all(&mut *conn)
            .await?;
    assert_eq!(rows, [(json!({"2":3}), json!({}), json!({}), None)]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn play_continues_the_latest_episode() -> Result<(), sqlx::Error> {
    let app = app().await?;
    let ann = app.user("a@example.test").await;
    let show = app.show(4).await;
    app.ask(&ann, "tv", "77", Some(2)).await;
    app.import(show, 1..=4, 60).await;
    // The newest position is not the first episode, and offsets do not sort as text.
    let now = Utc::now();
    let east = chrono::FixedOffset::east_opt(7200).unwrap();
    let ago = |hours| now - chrono::Duration::hours(hours);
    app.resume(&ann, 1, &ago(200).to_rfc3339()).await;
    app.resume(&ann, 3, &ago(4).to_rfc3339()).await;
    app.resume(&ann, 4, &ago(5).with_timezone(&east).to_rfc3339())
        .await;
    assert_eq!(app.unread(&ann).await[0]["play"]["episode"], 3);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_browser_belongs_to_one_account() -> Result<(), sqlx::Error> {
    let app = app().await?;
    let (ann, ben) = (
        app.user("a@example.test").await,
        app.user("b@example.test").await,
    );
    let device = json!({"endpoint":"https://fcm.googleapis.com/fcm/send/one","p256dh":KEY,"auth":AUTH,"showTitles":true});
    let same = json!({"endpoint":device["endpoint"]});
    app.call(&ann, "PUT", "/me/push", device.clone(), 409).await;
    for contact in ["", "http://hamster.lan", "mailto:nobody", "https://"] {
        app.call(
            &ann,
            "PUT",
            "/settings/push",
            json!({"enabled":true,"contact":contact}),
            422,
        )
        .await;
    }
    let on = json!({"enabled":true,"contact":"https://hamster.example.test"});
    let saved = app
        .call(&ann, "PUT", "/settings/push", on.clone(), 200)
        .await;
    assert!(
        saved.get("key").is_none(),
        "the private key stays on the server"
    );
    let key = app.call(&ann, "GET", "/me/push", Value::Null, 200).await["key"].clone();
    assert_eq!(key.as_str().unwrap().len(), 87);

    // What is unread already is not pushed.
    app.sql(
        "INSERT INTO movies(title,tmdb_id,created_at) VALUES('One','1',now()),('Two','2',now())",
    )
    .await;
    app.ask(&ann, "movie", "1", None).await;
    app.ask(&ann, "movie", "2", None).await;
    app.sql("UPDATE movies SET has_file=true WHERE title='One'")
        .await;
    let mut bad = device.clone();
    bad["endpoint"] = json!("https://hamster.example.test/collect");
    app.call(&ann, "PUT", "/me/push", bad, 422).await;
    app.call(&ann, "PUT", "/me/push", device.clone(), 204).await;
    assert_eq!(app.unread(&ann).await.len(), 1);
    assert_eq!(app.pushes(&ann).await, 0);
    app.sql("UPDATE movies SET has_file=true").await;
    assert_eq!(app.pushes(&ann).await, 1);
    assert_eq!(app.pushes(&ann).await, 0, "claimed once");
    app.sql("UPDATE movies SET has_file=false").await;
    app.sql("UPDATE movies SET has_file=true").await;
    assert_eq!(app.pushes(&ann).await, 0);
    let state = app
        .call(&ann, "POST", "/me/push/check", same.clone(), 200)
        .await;
    assert_eq!(state, json!({"active":true,"showTitles":true}));

    // Ben signs in to the same browser. Ann's notices stop, and Ben gets none unasked.
    let state = app
        .call(&ben, "POST", "/me/push/check", same.clone(), 200)
        .await;
    assert_eq!(state["active"], false);
    let state = app
        .call(&ann, "POST", "/me/push/check", same.clone(), 200)
        .await;
    assert_eq!(state["active"], false);
    // Turning it on moves the browser, and only its owner can turn it off.
    app.call(&ann, "PUT", "/me/push", device.clone(), 204).await;
    app.call(&ben, "PUT", "/me/push", device.clone(), 204).await;
    assert_eq!(app.uuid("SELECT user_id FROM push_devices").await, ben.id);
    app.call(&ann, "DELETE", "/me/push", same.clone(), 204)
        .await;
    let state = app
        .call(&ben, "POST", "/me/push/check", same.clone(), 200)
        .await;
    assert_eq!(state["active"], true);

    // The shared account of a trusted network has no push and ends the previous one.
    for method in ["GET", "PUT", "DELETE"] {
        app.send(&ben, true, method, "/me/push", device.clone(), 403)
            .await;
    }
    let state = app
        .send(&ben, true, "POST", "/me/push/check", same.clone(), 200)
        .await;
    assert_eq!(state["active"], false);

    // A new password ends delivery.
    app.call(&ben, "PUT", "/me/push", device, 204).await;
    app.sql("UPDATE users SET password='other'").await;
    let state = app.call(&ben, "POST", "/me/push/check", same, 200).await;
    assert_eq!(state["active"], false);
    // Off and on again keeps the key that browsers subscribed to.
    app.call(
        &ann,
        "PUT",
        "/settings/push",
        json!({"enabled":false,"contact":""}),
        200,
    )
    .await;
    assert!(app.call(&ann, "GET", "/me/push", Value::Null, 200).await["key"].is_null());
    app.call(&ann, "PUT", "/settings/push", on, 200).await;
    assert_eq!(
        app.call(&ann, "GET", "/me/push", Value::Null, 200).await["key"],
        key
    );
    Ok(())
}

/// Two servers on one database, for a title that was requested under two IDs.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn two_workers_send_one_push() -> Result<(), sqlx::Error> {
    // Temporary tables are private to a connection, so this one needs a schema.
    let schema = format!("notices_{}", Uuid::new_v4().simple());
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("TEST_DATABASE_URL").unwrap().parse()?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.options([("search_path", &schema)]))
        .await?;
    sqlx::raw_sql(&format!("CREATE SCHEMA {schema}"))
        .execute(&pool)
        .await?;
    for name in TABLES {
        sqlx::raw_sql(&format!("CREATE TABLE {schema}.{name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES INCLUDING GENERATED)"))
            .execute(&pool)
            .await?;
    }
    let router = router().with_state(pool.clone());
    let app = App { pool, router };
    let ann = app.user("a@example.test").await;
    let group = Uuid::new_v4();
    let album = app
        .uuid(&format!("WITH a AS (INSERT INTO artists(name,created_at) VALUES('Daybreak',now()) RETURNING id)
            INSERT INTO albums(artist_id,title,musicbrainz_release_group_id,created_at) SELECT id,'Encore','{group}',now() FROM a RETURNING id"))
        .await;
    app.sql("INSERT INTO tracks(album_id,title,track_number,created_at) SELECT id,'Song',1,now() FROM albums").await;
    app.ask(&ann, "album", &album.to_string(), None).await;
    app.ask(&ann, "album", &group.to_string(), None).await;
    app.sql("INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,date_added,created_at) SELECT album_id,id,'x',1,now(),now() FROM tracks;
        UPDATE tracks SET has_file=true").await;

    app.sql("INSERT INTO push_devices(user_id,endpoint,p256dh,auth,password_fingerprint) SELECT id,'x','x','x','' FROM users").await;

    let mut first = app.pool.begin().await?;
    let mut second = app.pool.acquire().await?;
    let won = delivery::due(&mut first, ann.id).await?;
    let user = ann.id;
    let other = tokio::spawn(async move { delivery::due(&mut second, user).await });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let waited = !other.is_finished();
    first.commit().await?;
    let lost = other.await.unwrap()?;
    app.sql(&format!("DROP SCHEMA {schema} CASCADE")).await;
    assert_eq!((won, waited, lost), (1, true, 0));
    Ok(())
}

/// The only connection of the pool: its setting, and whether a transaction is still open.
async fn left(app: &App) -> (String, bool) {
    let mut conn = app.pool.acquire().await.unwrap();
    // now() stands still inside a transaction.
    let mut seen = Vec::new();
    for _ in 0..2 {
        let row: (String, DateTime<Utc>) = sqlx::query_as("SELECT current_setting('jit'),now()")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        seen.push(row);
    }
    (seen[0].0.clone(), seen[0].1 == seen[1].1)
}

#[tokio::test]
#[ignore = "requires PostgreSQL"]
async fn only_the_notices_query_runs_without_jit() {
    let app = app().await.unwrap();
    let sam = app.user("sam@example.test").await;
    app.ask(&sam, "movie", "1", None).await;
    let clean = ("on".to_owned(), false);
    let of_sam = || Scope {
        user: Some(sam.id),
        ..Scope::default()
    };
    app.sql("SET jit=on").await;
    // The query itself reports the setting it runs with, in place of the title.
    app.sql(
        "ALTER TABLE recommendation_feedback RENAME TO asked;
         CREATE TEMP VIEW recommendation_feedback AS SELECT id,user_id,media_type,external_id,action,
             current_setting('jit') AS title,poster_url,genres,created_at FROM asked",
    )
    .await;
    let mut conn = app.pool.acquire().await.unwrap();
    assert_eq!(facts(&mut conn, of_sam()).await.unwrap()[0].title, "off");
    drop(conn);
    assert_eq!(left(&app).await, clean);
    app.call(&sam, "GET", "/me/notices", Value::Null, 200).await;
    assert_eq!(left(&app).await, clean);

    // Inside the caller's transaction only the setting goes back, not the caller's work.
    let jit = "SELECT current_setting('jit')";
    let mut tx = app.pool.begin().await.unwrap();
    sqlx::query("UPDATE users SET full_name='Sam'")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(facts(&mut tx, of_sam()).await.unwrap()[0].title, "off");
    let now: String = sqlx::query_scalar(jit).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(now, "on");
    tx.commit().await.unwrap();
    assert_eq!(left(&app).await, clean);
    let name: String = sqlx::query_scalar("SELECT full_name FROM users")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(name, "Sam");

    // A request that is given up while the query runs.
    app.sql(
        "CREATE OR REPLACE TEMP VIEW recommendation_feedback AS SELECT id,user_id,media_type,external_id,action,
             current_setting('jit')||pg_sleep(1) AS title,poster_url,genres,created_at FROM asked",
    )
    .await;
    let slow = app.call(&sam, "GET", "/me/notices", Value::Null, 200);
    let given_up = tokio::time::timeout(std::time::Duration::from_millis(300), slow).await;
    assert!(given_up.is_err());
    assert_eq!(left(&app).await, clean);

    // A query that fails, by itself and in the caller's transaction.
    app.sql("DROP VIEW recommendation_feedback").await;
    let mut conn = app.pool.acquire().await.unwrap();
    assert!(facts(&mut conn, of_sam()).await.is_err());
    drop(conn);
    assert_eq!(left(&app).await, clean);
    app.call(&sam, "GET", "/me/notices", Value::Null, 200).await;
    assert_eq!(left(&app).await, clean);
    let mut tx = app.pool.begin().await.unwrap();
    assert!(facts(&mut tx, of_sam()).await.is_err());
    let now: String = sqlx::query_scalar(jit).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(now, "on");
    drop(tx);
    assert_eq!(left(&app).await, clean);
}
