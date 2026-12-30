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
        .route("/user/resume", get(resume).put(bookmark))
        .route("/user/next", get(next))
}

pub(crate) type Reply = Result<Json<Vec<Value>>, StatusCode>;
pub(crate) fn problem(error: sqlx::Error) -> StatusCode {
    tracing::error!(code=?error.as_database_error().and_then(|e|e.code()),"library view unavailable");
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Why a save was refused. Without a text only the status is sent.
#[derive(Debug, PartialEq)]
pub(crate) struct Refused(pub StatusCode, pub &'static str);

/// The title or file went away, for example because an administrator undid its import.
pub(crate) const GONE: Refused = Refused(
    StatusCode::NOT_FOUND,
    "This title is no longer in the library. Nothing was saved. Reload the page to see what is available.",
);

impl From<StatusCode> for Refused {
    fn from(status: StatusCode) -> Self {
        Self(status, "")
    }
}

impl From<sqlx::Error> for Refused {
    fn from(error: sqlx::Error) -> Self {
        // A foreign key: the title was removed since we looked.
        if error
            .as_database_error()
            .is_some_and(|e| e.is_foreign_key_violation())
        {
            return GONE;
        }
        problem(error).into()
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        if self.1.is_empty() {
            return self.0.into_response();
        }
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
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

// Serialize a user's changes in one UPDATE, retaining at most 50 recent
// positions. A zero position removes the entry, and so does finishing a movie or
// episode, which marks it as watched. Never accept a URL or title.
pub(crate) async fn bookmark(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(mark): Json<Mark>,
) -> Result<StatusCode, Refused> {
    if mark.user_id != user.id {
        return Err(StatusCode::FORBIDDEN.into());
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
        || (mark.hide && mark.start > 0.)
    {
        return Err(StatusCode::BAD_REQUEST.into());
    }
    let mut tx = pool.begin().await?;
    if mark.start > 0. {
        let exists = match mark.kind.as_str() {
            "movie" => "SELECT EXISTS(SELECT FROM movie_files WHERE id=$1)",
            "episode" => "SELECT EXISTS(SELECT FROM episode_files WHERE id=$1)",
            "audiobook" | "book" => "SELECT EXISTS(SELECT FROM book_files WHERE id=$1)",
            _ => "SELECT EXISTS(SELECT FROM track_files WHERE id=$1)",
        };
        let title = match mark.kind.as_str() {
            "movie" => Some("SELECT movie_id FROM movie_files WHERE id=$1"),
            "episode" => Some("SELECT tv_show_id FROM episode_files WHERE id=$1"),
            _ => None,
        };
        if let Some(sql) = title {
            let title: Vec<Uuid> = sqlx::query_scalar(sql)
                .bind(mark.id)
                .fetch_all(&mut *tx)
                .await?;
            hamster_playback::turns::save(&mut tx, &title).await?;
        }
        if !sqlx::query_scalar::<_, bool>(exists)
            .bind(mark.id)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(GONE);
        }
    }
    let episode = mark.kind == "episode";
    let finished = watched::finished(&mark.kind, mark.start, mark.duration);
    if finished {
        watched::record(&mut tx, user.id, &mark.kind, mark.id).await?;
    }
    sqlx::query("UPDATE users u SET preferences=jsonb_set(coalesce(preferences,'{}'),'{resume}',coalesce((
        SELECT jsonb_agg(entry ORDER BY stamp DESC) FROM (
            SELECT x AS entry,(x->>'at')::timestamptz AS stamp FROM jsonb_array_elements(coalesce(u.preferences->'resume','[]')) x
              WHERE x->>'id'<>$2::uuid::text AND (x->>'at')::timestamptz>now()-interval '30 days'
            UNION ALL
            SELECT jsonb_strip_nulls(jsonb_build_object('id',$2::uuid,'kind',$3::text,'start',$4::float8,'transcode',$5::boolean,'duration',$6::float8,'place',$7::text,'at',now())),now()
              WHERE $4>0
            ORDER BY stamp DESC LIMIT 50
        ) r
    ),'[]')) WHERE u.id=$1")
    .bind(user.id).bind(mark.id).bind(mark.kind).bind(if finished { 0. } else { mark.start }).bind(mark.transcode)
    .bind(mark.duration.filter(|d| *d > 0.)).bind(mark.place)
    .execute(&mut *tx).await?;
    if mark.hide && episode {
        hide_show(&mut tx, user.id, mark.id).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// Kept beside the positions: one date per show, compared with later activity.
async fn hide_show(conn: &mut PgConnection, user: Uuid, file: Uuid) -> Result<(), Refused> {
    let show: Uuid = sqlx::query_scalar("SELECT tv_show_id FROM episode_files WHERE id=$1")
        .bind(file)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(GONE)?;
    sqlx::query(
        "UPDATE users SET preferences=jsonb_set(coalesce(preferences,'{}'),'{hiddenShows}',(
            SELECT coalesce(jsonb_object_agg(h.key,h.value),'{}')
            FROM jsonb_each(coalesce(preferences->'hiddenShows','{}')) h JOIN tv_shows t ON t.id=h.key::uuid
         ) || jsonb_build_object($2::uuid::text,now())) WHERE id=$1",
    )
    .bind(user)
    .bind(show)
    .execute(conn)
    .await?;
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
                hide: false,
            })
        };
        let state = || State(pool.clone());
        assert_eq!(
            bookmark(state(), as_user(users[1]), mark(18.)).await,
            Err(StatusCode::FORBIDDEN.into())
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
