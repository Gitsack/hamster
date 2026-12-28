use super::*;
use crate::personal::{bookmark, mark, resume};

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
