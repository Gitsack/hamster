use crate::watched;
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/finder", get(find))
        .route("/tonight", get(tonight))
        .route("/user/resume", get(resume).put(save))
        .route("/user/next", get(next))
}

pub(crate) type Reply = Result<Json<Vec<Value>>, StatusCode>;
pub(crate) fn problem(error: sqlx::Error) -> StatusCode {
    tracing::error!(code=?error.as_database_error().and_then(|e|e.code()),"library view unavailable");
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Deserialize)]
struct Search {
    q: String,
}

async fn find(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(query): Query<Search>,
) -> Reply {
    let q = query.q.trim();
    if !(2..=120).contains(&q.chars().count()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let sql = hamster_jobs::scoped(include_str!("finder.sql"), &user, 2);
    let mut query = sqlx::query_scalar(&sql).bind(q);
    if !user.is_admin {
        query = query.bind(user.id);
    }
    query.fetch_all(&pool).await.map(Json).map_err(problem)
}

#[derive(Deserialize)]
struct Tonight {
    minutes: Option<i32>,
    genre: Option<String>,
}

async fn tonight(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(query): Query<Tonight>,
) -> Reply {
    if query.genre.as_ref().is_some_and(|s| s.len() > 40) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let films = sqlx::query_scalar(include_str!("tonight.sql"))
        .bind(user.id)
        .bind(query.minutes.map(|n| n.clamp(1, 600)))
        .bind(query.genre.unwrap_or_default())
        .fetch_all(&pool)
        .await;
    match films {
        Err(e) if watched::missing_table(&e) => Ok(Json(vec![])),
        films => films.map(Json).map_err(problem),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mark {
    #[serde(rename = "userId")]
    user_id: Uuid,
    kind: String,
    id: Uuid,
    /// Seconds, the page number of a book, or its percentage when `place` is set.
    start: f64,
    duration: Option<f64>,
    transcode: bool,
    /// Where the text of an EPUB continues: chapter and character, such as `3:1204`.
    place: Option<String>,
    /// The last clearing of this place the reader has heard of, or empty. When there was another
    /// one, the answer is 409 with that clearing and its age, and nothing is saved.
    known: Option<String>,
    /// Also take the show of an episode off the dashboard until it is watched again.
    #[serde(default)]
    pub(crate) hide: bool,
}

fn valid_place(place: &str) -> bool {
    let number = |s: &str| (1..=9).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    place
        .split_once(':')
        .is_some_and(|(chapter, character)| number(chapter) && number(character))
}

async fn save(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(mark): Json<Mark>,
) -> Result<Response, StatusCode> {
    let (account, file) = (user.id, mark.id);
    let saved = bookmark(State(pool.clone()), Extension(user), Json(mark)).await;
    if saved != Err(StatusCode::CONFLICT) {
        return saved.map(IntoResponse::into_response);
    }
    // An age, because the clock of the reader may be off.
    let (cleared, age): (String, f64) = sqlx::query_as(
        "SELECT c,(extract(epoch FROM clock_timestamp()-c::timestamptz)*1000)::float8
         FROM (SELECT preferences->'clearedPlaces'->>$2::uuid::text c FROM users WHERE id=$1) u WHERE c IS NOT NULL",
    )
    .bind(account)
    .bind(file)
    .fetch_one(&pool)
    .await
    .map_err(problem)?;
    let body =
        json!({"error": "This reading position was cleared.", "cleared": cleared, "age": age});
    Ok((StatusCode::CONFLICT, Json(body)).into_response())
}

// Serialize a user's changes in one UPDATE, retaining at most 50 recent
// positions. The place in an EPUB stays until it is removed, the book is finished
// or its file is gone; resume.sql keeps old ones off the dashboard. A zero position
// removes the entry, and so does finishing a movie or episode, which marks it as
// watched. Never accept a URL or title.
pub(crate) async fn bookmark(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(mark): Json<Mark>,
) -> Result<StatusCode, StatusCode> {
    if mark.user_id != user.id {
        return Err(StatusCode::FORBIDDEN);
    }
    if !matches!(
        mark.kind.as_str(),
        "movie" | "episode" | "stream" | "audiobook" | "book"
    ) || !(0.0..=604800.).contains(&mark.start)
        || mark.duration.is_some_and(|d| !(0.0..=604800.).contains(&d))
        || mark
            .place
            .as_deref()
            .is_some_and(|place| mark.kind != "book" || !valid_place(place))
        || mark.known.as_ref().is_some_and(|known| known.len() > 64)
        || (mark.hide && mark.start > 0.)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if mark.start > 0. {
        let exists = match mark.kind.as_str() {
            "movie" => "SELECT EXISTS(SELECT FROM movie_files WHERE id=$1)",
            "episode" => "SELECT EXISTS(SELECT FROM episode_files WHERE id=$1)",
            "audiobook" | "book" => "SELECT EXISTS(SELECT FROM book_files WHERE id=$1)",
            _ => "SELECT EXISTS(SELECT FROM track_files WHERE id=$1)",
        };
        if !sqlx::query_scalar::<_, bool>(exists)
            .bind(mark.id)
            .fetch_one(&pool)
            .await
            .map_err(problem)?
        {
            return Err(StatusCode::NOT_FOUND);
        }
    }
    let episode = mark.kind == "episode";
    let finished = watched::finished(&mark.kind, mark.start, mark.duration);
    let mut tx = pool.begin().await.map_err(problem)?;
    if finished {
        watched::record(&mut tx, user.id, &mark.kind, mark.id)
            .await
            .map_err(problem)?;
    }
    // Readers send their place along when they finish a book. Without one it is cleared by hand.
    let cleared = mark.kind == "book" && mark.start == 0. && mark.place.is_none();
    note_clearings(&mut tx, user.id, cleared.then_some(mark.id)).await?;
    let saved = sqlx::query("UPDATE users u SET preferences=jsonb_set(coalesce(preferences,'{}'),'{resume}',coalesce((
        SELECT jsonb_agg(entry ORDER BY stamp DESC) FROM (
            SELECT entry,stamp,row_number() OVER (ORDER BY stamp DESC) AS n FROM (
                SELECT x AS entry,(x->>'at')::timestamptz AS stamp FROM jsonb_array_elements(coalesce(u.preferences->'resume','[]')) x
                  WHERE x->>'id'<>$2::uuid::text
                UNION ALL
                SELECT jsonb_strip_nulls(jsonb_build_object('id',$2::uuid,'kind',$3::text,'start',$4::float8,'transcode',$5::boolean,'duration',$6::float8,'place',$7::text,'at',now())),now()
                  WHERE $4>0
            ) a
        ) r WHERE (n<=50 AND stamp>now()-interval '30 days')
            OR (entry ? 'place' AND EXISTS(SELECT FROM book_files f WHERE f.id::text=entry->>'id'))
    ),'[]')) WHERE u.id=$1 AND ($8::text IS NULL OR coalesce(u.preferences->'clearedPlaces'->>$2::uuid::text,$8)=$8)")
    .bind(user.id).bind(mark.id).bind(mark.kind).bind(if finished { 0. } else { mark.start }).bind(mark.transcode)
    .bind(mark.duration.filter(|d| *d > 0.)).bind(mark.place).bind(&mark.known)
    .execute(&mut *tx).await.map_err(problem)?;
    if mark.known.is_some() && saved.rows_affected() == 0 {
        return Err(StatusCode::CONFLICT);
    }
    if mark.hide && episode {
        hide_show(&mut tx, user.id, mark.id).await?;
    }
    tx.commit().await.map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}

// Another device may still have the book open, or a save on its way, even the first one.
// Remember when an EPUB was cleared, so that only pages turned after that count. Each save
// also forgets what is older than 30 days, as the reader does not send older pages, and
// what belonged to a file that is gone.
async fn note_clearings(
    conn: &mut PgConnection,
    user: Uuid,
    cleared: Option<Uuid>,
) -> Result<(), StatusCode> {
    sqlx::query(
        "WITH epub AS (SELECT id FROM book_files WHERE id=$2 AND relative_path ILIKE '%.epub')
         UPDATE users SET preferences=jsonb_set(coalesce(preferences,'{}'),'{clearedPlaces}',(
            SELECT coalesce(jsonb_object_agg(c.key,c.value),'{}')
            FROM jsonb_each_text(coalesce(preferences->'clearedPlaces','{}')) c JOIN book_files f ON f.id=c.key::uuid
            WHERE c.value::timestamptz>now()-interval '30 days'
         ) || (SELECT coalesce(jsonb_object_agg(id,clock_timestamp()),'{}') FROM epub))
         WHERE id=$1 AND (EXISTS(SELECT FROM epub) OR EXISTS(
            SELECT FROM jsonb_each_text(coalesce(preferences->'clearedPlaces','{}')) c
            WHERE c.value::timestamptz<=now()-interval '30 days' OR NOT EXISTS(SELECT FROM book_files f WHERE f.id=c.key::uuid)))",
    )
    .bind(user)
    .bind(cleared)
    .execute(conn)
    .await
    .map_err(problem)?;
    Ok(())
}

// Kept beside the positions: one date per show, compared with later activity.
async fn hide_show(conn: &mut PgConnection, user: Uuid, file: Uuid) -> Result<(), StatusCode> {
    let show: Uuid = sqlx::query_scalar("SELECT tv_show_id FROM episode_files WHERE id=$1")
        .bind(file)
        .fetch_optional(&mut *conn)
        .await
        .map_err(problem)?
        .ok_or(StatusCode::NOT_FOUND)?;
    sqlx::query(
        "UPDATE users SET preferences=jsonb_set(coalesce(preferences,'{}'),'{hiddenShows}',(
            SELECT coalesce(jsonb_object_agg(h.key,h.value),'{}')
            FROM jsonb_each(coalesce(preferences->'hiddenShows','{}')) h JOIN tv_shows t ON t.id=h.key::uuid
         ) || jsonb_build_object($2::uuid::text,now())) WHERE id=$1",
    )
    .bind(user)
    .bind(show)
    .execute(conn)
    .await
    .map_err(problem)?;
    Ok(())
}

pub(crate) async fn resume(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    sqlx::query_scalar(include_str!("resume.sql"))
        .bind(user.id)
        .fetch_all(&pool)
        .await
        .map(Json)
        .map_err(problem)
}

#[derive(Deserialize)]
pub(crate) struct Next {
    /// Only this show, even after it was removed from the dashboard.
    pub(crate) show: Option<Uuid>,
}

/// What to start after the last watched episode of each show.
pub(crate) async fn next(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(query): Query<Next>,
) -> Reply {
    let rows = sqlx::query_scalar(include_str!("next-episodes.sql"))
        .bind(user.id)
        .bind(query.show)
        .fetch_all(&pool)
        .await;
    match rows {
        Err(e) if watched::missing_table(&e) => Ok(Json(vec![])),
        rows => rows.map(Json).map_err(problem),
    }
}

#[cfg(test)]
pub(crate) fn mark(user_id: Uuid, kind: &str, id: Uuid, start: f64, duration: Option<f64>) -> Mark {
    Mark {
        user_id,
        kind: kind.to_owned(),
        id,
        start,
        duration,
        transcode: false,
        place: None,
        known: None,
        hide: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_a_chapter_and_a_character() {
        for place in ["0:0", "12:34567", "999999999:1"] {
            assert!(valid_place(place), "{place}");
        }
        for place in [
            "",
            "3",
            ":",
            "3:",
            ":4",
            "-1:2",
            "1:2:3",
            "a:1",
            "1234567890:1",
        ] {
            assert!(!valid_place(place), "{place}");
        }
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn private_resume_and_filtered_library() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql("CREATE TEMP TABLE users (LIKE public.users INCLUDING DEFAULTS);
        CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
        CREATE TEMP TABLE movie_files (LIKE public.movie_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE user_watched (LIKE public.user_watched INCLUDING DEFAULTS);
        CREATE TEMP TABLE recommendation_feedback (LIKE public.recommendation_feedback INCLUDING DEFAULTS);
        INSERT INTO movies(title,has_file,runtime,genres,created_at) VALUES('Silver River',true,105,'[\"Drama\"]',now());
        INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'secret.mkv',14,now() FROM movies;
        INSERT INTO users(email,password,preferences,created_at) VALUES ('viewer@test','test','{\"theme\":\"dark\"}',now()),('reader@test','test','{}',now());").execute(&pool).await?;
        let users = sqlx::query_scalar::<_, Uuid>("SELECT id FROM users ORDER BY email DESC")
            .fetch_all(&pool)
            .await?;
        let file = sqlx::query_scalar::<_, Uuid>("SELECT id FROM movie_files")
            .fetch_one(&pool)
            .await?;
        let as_user = |id| {
            Extension(User {
                id,
                email: String::new(),
                is_admin: false,
                full_name: None,
            })
        };
        let mark = |start| {
            Json(Mark {
                user_id: users[0],
                id: file,
                kind: "movie".to_owned(),
                start,
                duration: None,
                transcode: false,
                place: None,
                known: None,
                hide: false,
            })
        };
        let state = || State(pool.clone());
        assert_eq!(
            bookmark(state(), as_user(users[1]), mark(18.)).await,
            Err(StatusCode::FORBIDDEN)
        );
        for n in [12., 18.] {
            assert_eq!(
                bookmark(state(), as_user(users[0]), mark(n)).await,
                Ok(StatusCode::NO_CONTENT)
            );
        }
        let list = resume(state(), as_user(users[0])).await.unwrap().0;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["start"], 18.);
        assert_eq!(list[0]["duration"], 6300);
        assert!(!list[0].to_string().contains("secret"));
        assert!(
            resume(state(), as_user(users[1]))
                .await
                .unwrap()
                .0
                .is_empty()
        );
        assert_eq!(
            bookmark(state(), as_user(users[0]), mark(0.)).await,
            Ok(StatusCode::NO_CONTENT)
        );
        assert!(
            resume(state(), as_user(users[0]))
                .await
                .unwrap()
                .0
                .is_empty()
        );
        let theme =
            sqlx::query_scalar::<_, String>("SELECT preferences->>'theme' FROM users WHERE id=$1")
                .bind(users[0])
                .fetch_one(&pool)
                .await?;
        assert_eq!(theme, "dark");
        for (limit, size) in [(90, 0), (120, 1)] {
            let query = Query(Tonight {
                minutes: Some(limit),
                genre: Some("Drama".to_owned()),
            });
            assert_eq!(
                tonight(state(), as_user(users[0]), query)
                    .await
                    .unwrap()
                    .0
                    .len(),
                size
            );
        }
        // A watched film leaves the row of that user only.
        sqlx::query(
            "INSERT INTO user_watched(user_id,kind,item_id) SELECT $1,'movie',id FROM movies",
        )
        .bind(users[0])
        .execute(&pool)
        .await?;
        for (user, size) in [(users[0], 0), (users[1], 1)] {
            let query = Query(Tonight {
                minutes: None,
                genre: None,
            });
            let films = tonight(state(), as_user(user), query).await.unwrap().0;
            assert_eq!(films.len(), size);
        }
        Ok(())
    }

    /// Two readers, an EPUB, a comic and 60 tracks.
    async fn shelf() -> (PgPool, Vec<Uuid>) {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        for table in [
            "users",
            "authors",
            "books",
            "book_files",
            "albums",
            "tracks",
            "track_files",
        ] {
            sqlx::raw_sql(&format!(
                "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS)"
            ))
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO users(email,password,preferences,created_at) VALUES ('a@test','x','{\"theme\":\"dark\"}',now()),('b@test','x','{}',now());
            INSERT INTO authors(name,created_at) VALUES ('Mara Lind',now());
            INSERT INTO books(author_id,title,created_at) SELECT id,t,now() FROM authors,unnest(ARRAY['Harbour','Comic']) t;
            INSERT INTO book_files(book_id,relative_path,size_bytes,created_at) SELECT id,title||CASE title WHEN 'Comic' THEN '.cbz' ELSE '.epub' END,1,now() FROM books;
            INSERT INTO albums(artist_id,title,created_at) VALUES (gen_random_uuid(),'Album',now());
            INSERT INTO tracks(album_id,title,track_number,created_at) SELECT id,'Song '||n,n,now() FROM albums,generate_series(1,60) n;
            INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at) SELECT album_id,id,title,1,now() FROM tracks;",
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

    fn reader(id: Uuid) -> Extension<User> {
        Extension(User {
            id,
            email: String::new(),
            is_admin: false,
            full_name: None,
        })
    }

    async fn book(pool: &PgPool, title: &str) -> Uuid {
        sqlx::query_scalar("SELECT id FROM book_files WHERE split_part(relative_path,'.',1)=$1")
            .bind(title)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn read(pool: &PgPool, user: Uuid, title: &str, start: f64, place: Option<&str>) {
        let mut mark = mark(user, "book", book(pool, title).await, start, Some(100.));
        mark.place = place.map(str::to_owned);
        let saved = bookmark(State(pool.clone()), reader(user), Json(mark)).await;
        assert_eq!(saved, Ok(StatusCode::NO_CONTENT));
    }

    /// Plays that many different tracks, one after another.
    async fn listen(pool: &PgPool, user: Uuid, count: i64) {
        let tracks: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM track_files LIMIT $1")
            .bind(count)
            .fetch_all(pool)
            .await
            .unwrap();
        for track in tracks {
            let mark = mark(user, "stream", track, 30., None);
            let saved = bookmark(State(pool.clone()), reader(user), Json(mark)).await;
            assert_eq!(saved, Ok(StatusCode::NO_CONTENT));
        }
    }

    async fn wait(pool: &PgPool, time: &str) {
        sqlx::query(
            "UPDATE users SET preferences=jsonb_set(preferences,'{resume}',(
                SELECT jsonb_agg(x||jsonb_build_object('at',(x->>'at')::timestamptz-$1::text::interval) ORDER BY n)
                FROM jsonb_array_elements(preferences->'resume') WITH ORDINALITY r(x,n)))
             WHERE jsonb_array_length(preferences->'resume')>0",
        )
        .bind(time)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn positions(pool: &PgPool, user: Uuid) -> Vec<Value> {
        resume(State(pool.clone()), reader(user)).await.unwrap().0
    }

    /// The place of a title and whether the dashboard leaves it out.
    async fn place(pool: &PgPool, user: Uuid, title: &str) -> Option<(Value, bool)> {
        let rows = positions(pool, user).await;
        let row = rows.iter().find(|row| row["title"] == title)?;
        Some((row["place"].clone(), row["hidden"] == true))
    }

    async fn on_dashboard(pool: &PgPool, user: Uuid) -> usize {
        let rows = positions(pool, user).await;
        rows.iter().filter(|row| row["hidden"] != true).count()
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn epub_places_outlive_thirty_days() {
        let (pool, users) = shelf().await;
        let me = users[0];
        read(&pool, me, "Harbour", 42., Some("3:1204")).await;
        read(&pool, me, "Comic", 7., None).await;
        read(&pool, users[1], "Harbour", 10., Some("1:5")).await;
        wait(&pool, "29 days 23 hours").await;
        listen(&pool, me, 1).await;
        let kept = |hidden| Some((Value::from("3:1204"), hidden));
        assert_eq!(place(&pool, me, "Harbour").await, kept(false));
        assert_eq!(on_dashboard(&pool, me).await, 3);

        // Reading it does not depend on whether anything was played since.
        wait(&pool, "2 hours").await;
        assert_eq!(place(&pool, me, "Harbour").await, kept(true));
        listen(&pool, me, 1).await;
        assert_eq!(place(&pool, me, "Harbour").await, kept(true));
        // Everything else still expires, and only the track is left to continue.
        assert_eq!(place(&pool, me, "Comic").await, None);
        assert_eq!(on_dashboard(&pool, me).await, 1);
        let theirs = place(&pool, users[1], "Harbour").await;
        assert_eq!(theirs, Some((Value::from("1:5"), true)));

        // Reading on brings it back to the dashboard.
        read(&pool, me, "Harbour", 43., Some("3:1500")).await;
        let moved = Some((Value::from("3:1500"), false));
        assert_eq!(place(&pool, me, "Harbour").await, moved);
        assert_eq!(on_dashboard(&pool, me).await, 2);
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn epub_places_outlive_fifty_newer_positions() {
        let (pool, users) = shelf().await;
        let me = users[0];
        read(&pool, me, "Harbour", 42., Some("3:1204")).await;
        read(&pool, me, "Comic", 7., None).await;
        listen(&pool, me, 48).await;
        let kept = |hidden| Some((Value::from("3:1204"), hidden));
        assert_eq!(place(&pool, me, "Harbour").await, kept(false));
        assert_eq!(on_dashboard(&pool, me).await, 50);
        listen(&pool, me, 60).await;
        assert_eq!(place(&pool, me, "Harbour").await, kept(true));
        assert_eq!(place(&pool, me, "Comic").await, None);
        assert_eq!(on_dashboard(&pool, me).await, 50);
        assert_eq!(positions(&pool, me).await.len(), 51);
        assert!(positions(&pool, users[1]).await.is_empty());
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn removed_epub_places_stay_removed() {
        let (pool, users) = shelf().await;
        let me = users[0];
        for user in &users {
            read(&pool, *user, "Harbour", 42., Some("3:1204")).await;
        }
        // Once pushed out by newer positions, once by age.
        listen(&pool, me, 60).await;
        assert_eq!(on_dashboard(&pool, me).await, 50);
        assert!(place(&pool, me, "Harbour").await.unwrap().1);
        read(&pool, me, "Harbour", 0., None).await;
        listen(&pool, me, 1).await;
        assert_eq!(place(&pool, me, "Harbour").await, None);
        assert_eq!(on_dashboard(&pool, me).await, 50);
        read(&pool, me, "Harbour", 42., Some("3:1204")).await;
        wait(&pool, "40 days").await;
        listen(&pool, me, 1).await;
        // Removing the position, or finishing the book, sends a zero.
        read(&pool, me, "Harbour", 0., None).await;
        listen(&pool, me, 2).await;
        assert_eq!(place(&pool, me, "Harbour").await, None);
        assert!(place(&pool, users[1], "Harbour").await.is_some());

        // An expired place goes with its file.
        sqlx::query("DELETE FROM book_files WHERE relative_path='Harbour.epub'")
            .execute(&pool)
            .await
            .unwrap();
        listen(&pool, users[1], 1).await;
        let left: i32 = sqlx::query_scalar(
            "SELECT jsonb_array_length(preferences->'resume') FROM users WHERE id=$1",
        )
        .bind(users[1])
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(left, 1);
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn saves_from_before_a_clearing_are_refused() {
        let (pool, users) = shelf().await;
        let me = users[0];
        let file = book(&pool, "Harbour").await;
        let send = |user, start, place: Option<&str>, known: Option<&str>| {
            let mut mark = mark(user, "book", file, start, Some(100.));
            mark.place = place.map(str::to_owned);
            mark.known = known.map(str::to_owned);
            save(State(pool.clone()), reader(user), Json(mark))
        };
        for user in &users {
            let saved = send(*user, 42., Some("3:1204"), Some("")).await.unwrap();
            assert_eq!(saved.status(), StatusCode::NO_CONTENT);
        }
        // Finishing the book is not a clearing.
        send(me, 0., Some("9:1"), Some("")).await.unwrap();
        let again = send(me, 42., Some("3:1204"), Some("")).await.unwrap();
        assert_eq!(again.status(), StatusCode::NO_CONTENT);

        send(me, 0., None, None).await.unwrap();
        let mut known = String::new();
        for _ in 0..2 {
            // The first round knows of no clearing, the second only of the one before.
            let refused = send(me, 42., Some("3:1204"), Some(&known)).await.unwrap();
            assert_eq!(refused.status(), StatusCode::CONFLICT);
            let body = axum::body::to_bytes(refused.into_body(), 4096)
                .await
                .unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert!(
                (0. ..60000.).contains(&body["age"].as_f64().unwrap()),
                "{body}"
            );
            assert_eq!(place(&pool, me, "Harbour").await, None);
            known = body["cleared"].as_str().unwrap().to_owned();
            let saved = send(me, 5., Some("1:9"), Some(&known)).await.unwrap();
            assert_eq!(saved.status(), StatusCode::NO_CONTENT);
            assert_eq!(
                place(&pool, me, "Harbour").await,
                Some(("1:9".into(), false))
            );
            // Clients that do not take part keep working.
            let plain = send(me, 6., Some("1:10"), None).await.unwrap();
            assert_eq!(plain.status(), StatusCode::NO_CONTENT);
            send(me, 0., None, None).await.unwrap();
        }
        // Clearing what is not there, such as the page of a comic, leaves no trace.
        read(&pool, me, "Comic", 7., None).await;
        read(&pool, me, "Comic", 0., None).await;
        let traces = "SELECT count(*) FROM users,jsonb_object_keys(preferences->'clearedPlaces')";
        let count: i64 = sqlx::query_scalar(traces).fetch_one(&pool).await.unwrap();
        assert_eq!(count, 1);
        // The other reader was never asked about it.
        let theirs = send(users[1], 43., Some("3:1300"), Some("")).await.unwrap();
        assert_eq!(theirs.status(), StatusCode::NO_CONTENT);
    }

    /// Whose clearing of the book is still remembered.
    async fn noted(pool: &PgPool, users: &[Uuid]) -> Vec<bool> {
        sqlx::query_scalar(
            "SELECT coalesce(preferences->'clearedPlaces','{}')<>'{}' FROM users WHERE id=ANY($1) ORDER BY email",
        )
        .bind(users)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn clearings_are_forgotten_after_thirty_days() {
        let (pool, users) = shelf().await;
        let me = users[0];
        let file = book(&pool, "Harbour").await;
        let late = async |user| {
            let mut mark = mark(user, "book", file, 42., Some(100.));
            mark.place = Some("3:1204".to_owned());
            mark.known = Some(String::new());
            bookmark(State(pool.clone()), reader(user), Json(mark)).await
        };
        let age = async |time: &str| {
            sqlx::query("UPDATE users SET preferences=jsonb_set(preferences,'{clearedPlaces}',(
                SELECT jsonb_object_agg(key,now()-$1::text::interval) FROM jsonb_each(preferences->'clearedPlaces')))")
                .bind(time)
                .execute(&pool)
                .await
                .unwrap();
        };
        // The first save has not arrived when the book is cleared. It must not come back with it.
        for user in &users {
            read(&pool, *user, "Harbour", 0., None).await;
            assert_eq!(late(*user).await, Err(StatusCode::CONFLICT));
        }
        read(&pool, me, "Comic", 7., None).await;

        age("29 days 23 hours").await;
        listen(&pool, me, 1).await;
        assert_eq!(noted(&pool, &users).await, [true, true]);
        assert_eq!(late(me).await, Err(StatusCode::CONFLICT));

        // Any save of an account forgets its own, and nothing else.
        age("30 days 1 hour").await;
        listen(&pool, me, 1).await;
        assert_eq!(noted(&pool, &users).await, [false, true]);
        assert_eq!(positions(&pool, me).await.len(), 2);
        assert_eq!(late(me).await, Ok(StatusCode::NO_CONTENT));
        listen(&pool, me, 2).await;
        let kept = Some((Value::from("3:1204"), false));
        assert_eq!(place(&pool, me, "Harbour").await, kept);
        assert_eq!(positions(&pool, me).await.len(), 4);
        // An old one does not get in the way of the save that forgets it.
        assert_eq!(late(users[1]).await, Ok(StatusCode::NO_CONTENT));
        assert_eq!(noted(&pool, &users).await, [false, false]);

        // The file goes, and the next save of anything forgets that it was cleared.
        read(&pool, me, "Harbour", 0., None).await;
        assert_eq!(noted(&pool, &users).await, [true, false]);
        sqlx::query("DELETE FROM book_files WHERE id=$1")
            .bind(file)
            .execute(&pool)
            .await
            .unwrap();
        listen(&pool, me, 1).await;
        assert_eq!(noted(&pool, &users).await, [false, false]);
        assert_eq!(place(&pool, me, "Comic").await, Some((Value::Null, false)));
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn finder_reports_kind_and_library_status() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        for table in [
            "movies",
            "tv_shows",
            "episodes",
            "artists",
            "albums",
            "tracks",
            "track_files",
            "authors",
            "books",
            "downloads",
        ] {
            sqlx::raw_sql(&format!(
                "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS)"
            ))
            .execute(&pool)
            .await?;
        }
        sqlx::raw_sql(
            "INSERT INTO movies(title,has_file,requested,kind,artist_name,created_at) VALUES
            ('Quill Owned',true,false,'movie',NULL,now()),('Quill Wanted',false,true,'movie',NULL,now()),
            ('Night Drive',true,false,'music_video','Quill Band',now());
        INSERT INTO tv_shows(title,episode_count,requested,created_at) VALUES
            ('Quill Half',2,true,now()),('Quill Empty',2,false,now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,has_file,created_at)
            SELECT id,id,1,n,n=1,now() FROM tv_shows,generate_series(1,2) n WHERE title='Quill Half';
        INSERT INTO artists(name,created_at) VALUES ('Quill Artist',now()),('Quill Stranger',now());
        INSERT INTO albums(artist_id,title,created_at) SELECT id,'Quill Album',now() FROM artists WHERE name='Quill Artist';
        INSERT INTO tracks(album_id,title,track_number,has_file,created_at)
            SELECT id,'Song',n,true,now() FROM albums,generate_series(1,2) n;
        INSERT INTO track_files(album_id,relative_path,size_bytes,created_at) SELECT id,'song.flac',1,now() FROM albums;
        INSERT INTO authors(name,kind,created_at) VALUES ('Quill Comics','comic',now());
        INSERT INTO books(author_id,title,kind,requested,created_at) SELECT id,'Quill Tales','audiobook',true,now() FROM authors;
        INSERT INTO downloads(title,status,created_at) VALUES ('Quill.Owned.1080p','downloading',now())",
        )
        .execute(&pool)
        .await?;
        let query = Query(Search {
            q: "quill".to_owned(),
        });
        // Members only find their own transfers.
        let admin = Extension(User {
            id: Uuid::nil(),
            email: String::new(),
            is_admin: true,
            full_name: None,
        });
        let rows = find(State(pool.clone()), admin, query).await.unwrap().0;
        let mut found: Vec<_> = rows
            .iter()
            .filter(|row| row["section"] != "transfer")
            .map(|row| {
                let state = if row["partial"] == true {
                    "partial"
                } else if row["hasFile"] == true {
                    "owned"
                } else if row["requested"] == true {
                    "requested"
                } else {
                    "missing"
                };
                let kind = row["kind"].as_str().unwrap_or("-");
                format!("{} {kind} {state}", row["title"].as_str().unwrap())
            })
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                "Night Drive music_video owned",
                "Quill Album - owned",
                "Quill Artist - owned",
                "Quill Comics comic requested",
                "Quill Empty - missing",
                "Quill Half - partial",
                "Quill Owned movie owned",
                "Quill Stranger - missing",
                "Quill Tales audiobook requested",
                "Quill Wanted movie requested",
            ]
        );
        assert_eq!(rows.len(), found.len() + 1);
        assert_eq!(rows.last().unwrap()["section"], "transfer");
        Ok(())
    }
}
