use super::*;
use crate::personal::{Next, bookmark, mark, next, resume};
use axum::extract::Query;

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
        "user_watched",
    ] {
        sqlx::raw_sql(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING ALL)"
        ))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO users(email,password,preferences,created_at) VALUES ('a@test','x','{\"theme\":\"dark\"}',now()),('b@test','x','{}',now());
        INSERT INTO movies(title,has_file,runtime,created_at) VALUES ('Silver River',true,100,now());
        INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'a.mkv',1,now() FROM movies;
        INSERT INTO tv_shows(title,created_at) VALUES ('Skyline',now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,has_file,created_at)
            SELECT id,gen_random_uuid(),s,n,'E'||n,s=0 OR n<4,now() FROM tv_shows, (VALUES (0,1),(1,1),(1,2),(1,3),(1,4)) e(s,n);
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
            SELECT id,tv_show_id,'e'||episode_number,1,now() FROM episodes WHERE season_number=1 AND episode_number IN (1,3);
        UPDATE episodes SET episode_file_id=(SELECT id FROM episode_files WHERE relative_path='e1') WHERE season_number=1 AND episode_number<3;",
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

fn as_user(id: Uuid) -> Extension<User> {
    Extension(User {
        id,
        email: String::new(),
        is_admin: false,
        full_name: None,
    })
}

async fn id(pool: &PgPool, sql: &str) -> Uuid {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[test]
fn only_video_near_its_end_is_finished() {
    assert!(finished("movie", 90., Some(100.)));
    assert!(finished("episode", 100., Some(100.)));
    assert!(!finished("movie", 89.9, Some(100.)));
    assert!(!finished("movie", 0., Some(0.)));
    assert!(!finished("movie", 5000., None));
    assert!(!finished("audiobook", 100., Some(100.)));
    assert!(!finished("stream", 100., Some(100.)));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn playback_marks_at_ninety_percent() {
    let (pool, users) = setup().await;
    let state = || State(pool.clone());
    let me = || as_user(users[0]);
    let movie = id(&pool, "SELECT id FROM movies").await;
    let file = id(&pool, "SELECT id FROM movie_files").await;
    let play = |kind, file, start| {
        bookmark(
            state(),
            me(),
            Json(mark(users[0], kind, file, start, Some(5000.))),
        )
    };
    play("movie", file, 4400.).await.unwrap();
    let list = resume(state(), me()).await.unwrap().0;
    // The measured length wins over the rounded catalog runtime.
    assert_eq!(list[0]["duration"], 5000.);
    assert_eq!(list[0]["itemId"], movie.to_string());
    assert_eq!(library(state(), me()).await.unwrap().0["movies"], json!([]));

    play("movie", file, 4500.).await.unwrap();
    assert!(resume(state(), me()).await.unwrap().0.is_empty());
    let seen = library(state(), me()).await.unwrap().0;
    assert_eq!(seen["movies"][0]["id"], movie.to_string());
    let other = library(state(), as_user(users[1])).await.unwrap().0;
    assert_eq!(other["movies"], json!([]));

    // Watching again moves the date. Starting again keeps it.
    sqlx::query("UPDATE user_watched SET watched_at='2020-01-01'")
        .execute(&pool)
        .await
        .unwrap();
    let year = "SELECT extract(year FROM watched_at)::int FROM user_watched WHERE kind='movie'";
    play("movie", file, 60.).await.unwrap();
    let kept: i32 = sqlx::query_scalar(year).fetch_one(&pool).await.unwrap();
    assert_eq!(kept, 2020);
    play("movie", file, 4999.).await.unwrap();
    let moved: i32 = sqlx::query_scalar(year).fetch_one(&pool).await.unwrap();
    assert!(moved > 2020);

    // One file holding two episodes marks both.
    let double = id(
        &pool,
        "SELECT id FROM episode_files WHERE relative_path='e1'",
    )
    .await;
    play("episode", double, 4800.).await.unwrap();
    let show_id = id(&pool, "SELECT id FROM tv_shows").await;
    let list = show(state(), me(), Path(show_id)).await.unwrap().0;
    assert_eq!(list.as_array().unwrap().len(), 2);
    let seen = library(state(), me()).await.unwrap().0;
    assert_eq!(
        seen["shows"],
        json!([{"id": show_id, "watched": 2, "available": 3}])
    );
    let missing = play("movie", Uuid::new_v4(), 4800.).await;
    assert_eq!(missing, Err(StatusCode::NOT_FOUND));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn seasons_change_together_and_clear_positions() {
    let (pool, users) = setup().await;
    let state = || State(pool.clone());
    let me = || as_user(users[0]);
    let put = |user_id, kind, ids, watched| {
        change(
            state(),
            me(),
            Json(Change {
                user_id,
                kind,
                ids,
                watched,
            }),
        )
    };
    let season: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM episodes WHERE season_number=1")
        .fetch_all(&pool)
        .await
        .unwrap();
    let show_id = id(&pool, "SELECT id FROM tv_shows").await;
    let file = id(
        &pool,
        "SELECT id FROM episode_files WHERE relative_path='e3'",
    )
    .await;
    let movie = id(&pool, "SELECT id FROM movie_files").await;
    for (kind, file) in [("episode", file), ("movie", movie)] {
        bookmark(state(), me(), Json(mark(users[0], kind, file, 60., None)))
            .await
            .unwrap();
    }
    assert_eq!(
        put(users[1], Kind::Episode, season.clone(), true).await,
        Err(StatusCode::FORBIDDEN)
    );
    assert_eq!(
        put(users[0], Kind::Episode, vec![], true).await,
        Err(StatusCode::BAD_REQUEST)
    );
    // An episode is not a movie.
    assert_eq!(
        put(users[0], Kind::Movie, season.clone(), true).await,
        Err(StatusCode::NOT_FOUND)
    );
    for _ in 0..2 {
        put(users[0], Kind::Episode, season.clone(), true)
            .await
            .unwrap();
    }
    let seen = library(state(), me()).await.unwrap().0;
    // Specials and episodes without a file do not count.
    assert_eq!(
        seen["shows"],
        json!([{"id": show_id, "watched": 3, "available": 3}])
    );
    let list = resume(state(), me()).await.unwrap().0;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["kind"], "movie");
    let theme: String =
        sqlx::query_scalar("SELECT preferences->>'theme' FROM users WHERE email='a@test'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(theme, "dark");
    put(users[0], Kind::Episode, season, false).await.unwrap();
    assert_eq!(library(state(), me()).await.unwrap().0["shows"], json!([]));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn one_user_never_changes_another() {
    let (pool, users) = setup().await;
    let state = || State(pool.clone());
    let show_id = id(&pool, "SELECT id FROM tv_shows").await;
    let episode = id(
        &pool,
        "SELECT id FROM episodes WHERE season_number=1 AND episode_number=1",
    )
    .await;
    let put = |user, watched| {
        change(
            state(),
            as_user(user),
            Json(Change {
                user_id: user,
                kind: Kind::Episode,
                ids: vec![episode],
                watched,
            }),
        )
    };
    let view = async |user| {
        let list = show(state(), as_user(user), Path(show_id)).await;
        let all = library(state(), as_user(user)).await;
        (list.unwrap().0, all.unwrap().0)
    };
    put(users[0], true).await.unwrap();
    // Dates differ, so a list that leaks across users cannot look the same.
    sqlx::query("UPDATE user_watched SET watched_at='2020-01-01'")
        .execute(&pool)
        .await
        .unwrap();
    put(users[1], true).await.unwrap();
    let before = view(users[1]).await;
    assert_eq!(before.0.as_array().unwrap().len(), 1);
    assert_eq!(before.0[0]["id"], episode.to_string());
    assert_eq!(
        before.1["shows"],
        json!([{"id": show_id, "watched": 1, "available": 3}])
    );
    assert_ne!(view(users[0]).await.0, before.0);

    put(users[0], false).await.unwrap();
    assert_eq!(
        view(users[0]).await,
        (json!([]), json!({"movies": [], "shows": []}))
    );
    assert_eq!(view(users[1]).await, before);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn rows_leave_with_their_title() {
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let (movie, user) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO users(id,email,password,created_at) VALUES ($1,$1::text,'x',now())")
        .bind(user)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO movies(id,title,created_at) VALUES ($1,'Gone',now())")
        .bind(movie)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO user_watched(user_id,kind,item_id) VALUES ($1,'movie',$2)")
        .bind(user)
        .bind(movie)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("DELETE FROM movies WHERE id=$1")
        .bind(movie)
        .execute(&mut *tx)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM user_watched WHERE user_id=$1")
        .bind(user)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Skyline has files for 1x01 and 1x02 (one file), 1x03, 2x01 and a special.
/// 1x04 has none and 2x02 has not aired.
async fn series() -> (PgPool, Vec<Uuid>) {
    let (pool, users) = setup().await;
    sqlx::raw_sql(
        "INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,runtime,air_date,created_at)
            SELECT id,gen_random_uuid(),2,n,CASE n WHEN 1 THEN 'Low Tide' END,45,CASE n WHEN 2 THEN date '2999-01-01' END,now()
            FROM tv_shows,generate_series(1,2) n;
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
            SELECT id,tv_show_id,'s'||season_number||'e'||episode_number,1,now() FROM episodes
            WHERE (season_number,episode_number) IN ((2,1),(0,1));",
    )
    .execute(&pool)
    .await
    .unwrap();
    (pool, users)
}

/// Moves everything so far a day back, so that the next step is the latest.
async fn tomorrow(pool: &PgPool) {
    sqlx::raw_sql(
        "UPDATE user_watched SET watched_at=watched_at-interval '1 day';
        UPDATE users SET preferences=preferences
            || jsonb_build_object('hiddenShows',coalesce((SELECT jsonb_object_agg(key,value::timestamptz-interval '1 day')
                FROM jsonb_each_text(preferences->'hiddenShows')),'{}'))
            || jsonb_build_object('resume',coalesce((SELECT jsonb_agg(x||jsonb_build_object('at',(x->>'at')::timestamptz-interval '1 day'))
                FROM jsonb_array_elements(preferences->'resume') x),'[]'));",
    )
    .execute(pool)
    .await
    .unwrap();
}

async fn file(pool: &PgPool, path: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM episode_files WHERE relative_path=$1")
        .bind(path)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn play(pool: &PgPool, user: Uuid, path: &str, start: f64) {
    let mark = mark(user, "episode", file(pool, path).await, start, Some(100.));
    bookmark(State(pool.clone()), as_user(user), Json(mark))
        .await
        .unwrap();
}

async fn hide(pool: &PgPool, user: Uuid, path: &str) {
    let mut mark = mark(user, "episode", file(pool, path).await, 0., None);
    mark.hide = true;
    bookmark(State(pool.clone()), as_user(user), Json(mark))
        .await
        .unwrap();
}

async fn next_in(pool: &PgPool, user: Uuid, show: Option<Uuid>) -> Vec<Value> {
    let rows = next(State(pool.clone()), as_user(user), Query(Next { show })).await;
    rows.unwrap().0
}

/// The offered episodes, such as "2x1". Details must offer what the dashboard does.
async fn offered(pool: &PgPool, user: Uuid) -> Vec<String> {
    let rows = next_in(pool, user, None).await;
    let show = id(pool, "SELECT id FROM tv_shows WHERE title='Skyline'").await;
    let details = next_in(pool, user, Some(show)).await;
    if details.iter().any(|e| e["hidden"] == true) {
        assert!(rows.is_empty());
    } else {
        assert_eq!(details, rows);
    }
    codes(&rows)
}

fn codes(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|e| format!("{}x{}", e["seasonNumber"], e["episodeNumber"]))
        .collect()
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn next_episode_follows_the_one_seen_last() {
    let (pool, users) = series().await;
    let me = users[0];
    assert!(offered(&pool, me).await.is_empty());
    // A special alone does not start the show.
    play(&pool, me, "s0e1", 95.).await;
    assert!(offered(&pool, me).await.is_empty());
    // The file of 1x01 also holds 1x02.
    tomorrow(&pool).await;
    play(&pool, me, "e1", 95.).await;
    assert_eq!(offered(&pool, me).await, ["1x3"]);
    // Half an episode is not a step forward.
    play(&pool, me, "e3", 50.).await;
    assert_eq!(offered(&pool, me).await, ["1x3"]);
    // 1x04 has no file, so season 2 follows.
    tomorrow(&pool).await;
    play(&pool, me, "e3", 95.).await;
    assert_eq!(offered(&pool, me).await, ["2x1"]);
    let rows = next_in(&pool, me, None).await;
    let row = &rows[0];
    assert_eq!(row["id"], file(&pool, "s2e1").await.to_string());
    assert_eq!(row["title"], "Low Tide");
    assert_eq!(row["show"], "Skyline");
    assert_eq!(row["duration"], 2700);
    // A special keeps the place, and so does the other user's viewing.
    tomorrow(&pool).await;
    play(&pool, me, "s0e1", 95.).await;
    play(&pool, users[1], "e1", 95.).await;
    assert_eq!(offered(&pool, me).await, ["2x1"]);
    assert_eq!(offered(&pool, users[1]).await, ["1x3"]);
    // Going back to 1x01 still leads to the first episode not seen yet.
    tomorrow(&pool).await;
    play(&pool, me, "e1", 95.).await;
    assert_eq!(offered(&pool, me).await, ["2x1"]);
    // 2x02 has no file yet: nothing to offer until it arrives.
    tomorrow(&pool).await;
    play(&pool, me, "s2e1", 95.).await;
    assert!(offered(&pool, me).await.is_empty());
    sqlx::raw_sql(
        "INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
            SELECT id,tv_show_id,'s2e2',1,now() FROM episodes WHERE season_number=2 AND episode_number=2",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(offered(&pool, me).await, ["2x2"]);
    let rows = next_in(&pool, me, None).await;
    assert_eq!(rows[0]["title"], "Episode 2");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_removed_show_returns_when_watched_again() {
    let (pool, users) = series().await;
    let positions = async |user| {
        let rows = resume(State(pool.clone()), as_user(user)).await.unwrap().0;
        rows.iter()
            .map(|p| p["hidden"].as_bool().unwrap())
            .collect::<Vec<_>>()
    };
    for user in &users {
        play(&pool, *user, "e1", 95.).await;
        play(&pool, *user, "s2e1", 50.).await;
    }
    hide(&pool, users[0], "e3").await;
    // Details still know the place, and only for this account.
    let show = Some(id(&pool, "SELECT id FROM tv_shows").await);
    let kept = next_in(&pool, users[0], show).await;
    assert_eq!(codes(&kept), ["1x3"]);
    assert_eq!(kept[0]["hidden"], true);
    assert_eq!(next_in(&pool, users[1], show).await[0]["hidden"], false);
    // The credits of the same viewing do not bring it back.
    play(&pool, users[0], "e1", 98.).await;
    assert!(offered(&pool, users[0]).await.is_empty());
    assert_eq!(positions(users[0]).await, [true]);
    assert_eq!(offered(&pool, users[1]).await, ["1x3"]);
    assert_eq!(positions(users[1]).await, [false]);

    tomorrow(&pool).await;
    assert!(offered(&pool, users[0]).await.is_empty());
    // Starting an episode brings the show back, and so does finishing one.
    play(&pool, users[0], "e3", 40.).await;
    assert_eq!(positions(users[0]).await, [false, true]);
    play(&pool, users[0], "e3", 95.).await;
    assert_eq!(offered(&pool, users[0]).await, ["2x1"]);

    // Removing an unfinished episode drops its position and offers no other.
    tomorrow(&pool).await;
    play(&pool, users[1], "e3", 40.).await;
    hide(&pool, users[1], "e3").await;
    assert_eq!(positions(users[1]).await, [true]);
    assert!(offered(&pool, users[1]).await.is_empty());
    let mut bad = mark(users[0], "episode", file(&pool, "e3").await, 5., None);
    bad.hide = true;
    assert_eq!(
        bookmark(State(pool.clone()), as_user(users[0]), Json(bad)).await,
        Err(StatusCode::BAD_REQUEST)
    );
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn details_ask_for_one_show_of_one_account() {
    let (pool, users) = series().await;
    sqlx::raw_sql(
        "INSERT INTO tv_shows(title,created_at) VALUES ('Harbor Lights',now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,has_file,created_at)
            SELECT id,gen_random_uuid(),1,n,'H'||n,true,now() FROM tv_shows,generate_series(1,2) n WHERE title='Harbor Lights';
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
            SELECT id,tv_show_id,lower(title),1,now() FROM episodes WHERE title IN ('H1','H2');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let skyline = id(&pool, "SELECT id FROM tv_shows WHERE title='Skyline'").await;
    let harbor = id(&pool, "SELECT id FROM tv_shows WHERE title='Harbor Lights'").await;
    play(&pool, users[0], "e3", 95.).await;
    play(&pool, users[0], "h1", 95.).await;
    play(&pool, users[1], "e1", 95.).await;
    let one = async |user, show| codes(&next_in(&pool, user, Some(show)).await);
    // The first account skipped 1x01 and 1x02. The gap is not offered.
    assert_eq!(one(users[0], skyline).await, ["2x1"]);
    assert_eq!(one(users[0], harbor).await, ["1x2"]);
    assert_eq!(one(users[1], skyline).await, ["1x3"]);
    assert!(one(users[1], harbor).await.is_empty());
    assert!(one(users[0], Uuid::new_v4()).await.is_empty());
    assert_eq!(next_in(&pool, users[0], None).await.len(), 2);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn an_episode_due_today_is_still_offered_after_a_season_mark() {
    let (pool, users) = series().await;
    let me = users[0];
    sqlx::raw_sql(
        "CREATE TEMP TABLE seasons (LIKE public.seasons INCLUDING ALL);
        CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING ALL);
        INSERT INTO seasons(id,tv_show_id,season_number,created_at)
            SELECT season_id,tv_show_id,2,now() FROM episodes WHERE season_number=2 AND episode_number=1;
        UPDATE episodes SET season_id=(SELECT id FROM seasons),has_file=episode_number=1 WHERE season_number=2;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let show = id(&pool, "SELECT id FROM tv_shows").await;
    let put = async |ids: Vec<Uuid>, watched| {
        let body = Change {
            user_id: me,
            kind: Kind::Episode,
            ids,
            watched,
        };
        change(State(pool.clone()), as_user(me), Json(body)).await
    };
    // What the season button sends, by the rule of markable() in web/src/watched.ts.
    let season = async || -> Vec<Uuid> {
        let row: Value = sqlx::query_scalar(include_str!("../../tv/src/seasons.sql"))
            .bind(show)
            .bind(2)
            .fetch_one(&pool)
            .await
            .unwrap();
        let episodes = row["episodes"].as_array().unwrap().iter();
        episodes
            .filter(|e| e["hasFile"] == true || e["daysUntil"].as_i64().is_some_and(|d| d < 0))
            .map(|e| e["id"].as_str().unwrap().parse().unwrap())
            .collect()
    };
    let first = id(
        &pool,
        "SELECT id FROM episodes WHERE season_number=2 AND episode_number=1",
    )
    .await;
    let second = id(
        &pool,
        "SELECT id FROM episodes WHERE season_number=2 AND episode_number=2",
    )
    .await;
    // These zones are 26 hours apart, so at least one of them is never on the UTC day.
    for zone in ["Etc/GMT+12", "UTC", "Etc/GMT-14"] {
        // Both are due today and only the first is on disk.
        sqlx::raw_sql(&format!(
            "SET TIME ZONE '{zone}'; DELETE FROM user_watched;
            DELETE FROM episode_files WHERE relative_path='s2e2';
            UPDATE episodes SET air_date=current_date WHERE season_number=2;"
        ))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(season().await, [first], "{zone}");
        put(season().await, true).await.unwrap();
        assert!(offered(&pool, me).await.is_empty(), "{zone}");
        sqlx::raw_sql(
            "INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
            SELECT id,tv_show_id,'s2e2',1,now() FROM episodes WHERE season_number=2 AND episode_number=2",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(offered(&pool, me).await, ["2x2"], "{zone}");
        // A mark on the episode itself is always kept, whatever its date.
        put(vec![second], true).await.unwrap();
        assert!(offered(&pool, me).await.is_empty(), "{zone}");
        put(vec![second], false).await.unwrap();
        assert_eq!(offered(&pool, me).await, ["2x2"], "{zone}");
        // Past midnight on the server, its day is over and the season covers it.
        sqlx::raw_sql("UPDATE episodes SET air_date=current_date-1 WHERE season_number=2")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(season().await, [first, second], "{zone}");
    }
    pool.close().await;
}
