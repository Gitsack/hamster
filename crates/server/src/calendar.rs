use axum::{
    Json, Router,
    extract::{Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Range {
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    past_days: Option<u16>,
    future_days: Option<u16>,
    unmonitored: Option<bool>,
}
pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/calendar", get(index))
        .route("/calendar.ics", get(export))
}
async fn events(pool: PgPool, range: Range) -> Result<Vec<Value>, StatusCode> {
    // The rows count their days from this date too, so the range never cuts off today.
    let today: NaiveDate = sqlx::query_scalar("SELECT current_date")
        .fetch_one(&pool)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let start = range
        .start
        .unwrap_or(today - Duration::days(range.past_days.unwrap_or(7).into()));
    let end = range
        .end
        .unwrap_or(today + Duration::days(range.future_days.unwrap_or(30).into()));
    if end < start || (end - start).num_days() > 730 {
        return Err(StatusCode::BAD_REQUEST);
    }
    sqlx::query_scalar(include_str!("calendar.sql"))
        .bind(start)
        .bind(end)
        .bind(range.unmonitored.unwrap_or(false))
        .fetch_all(&pool)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
async fn index(
    State(pool): State<PgPool>,
    Query(range): Query<Range>,
) -> Result<Json<Vec<Value>>, StatusCode> {
    events(pool, range).await.map(Json)
}
fn line(output: &mut String, key: &str, text: &str) {
    let escaped = text
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\r', "")
        .replace('\n', "\\n");
    output.push_str(key);
    output.push(':');
    let mut n = key.len() + 1;
    for c in escaped.chars() {
        if n + c.len_utf8() > 75 {
            output.push_str("\r\n ");
            n = 1;
        }
        output.push(c);
        n += c.len_utf8();
    }
    output.push_str("\r\n");
}
async fn export(
    State(pool): State<PgPool>,
    Query(range): Query<Range>,
) -> Result<impl IntoResponse, StatusCode> {
    let mut out =
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Hamster//Media Calendar//EN\r\n".to_owned();
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    for e in events(pool, range).await? {
        out.push_str("BEGIN:VEVENT\r\n");
        line(&mut out, "UID", e["uid"].as_str().unwrap_or_default());
        line(&mut out, "DTSTAMP", &stamp);
        line(
            &mut out,
            "DTSTART;VALUE=DATE",
            &e["startDate"].as_str().unwrap_or_default().replace('-', ""),
        );
        line(&mut out, "SUMMARY", e["title"].as_str().unwrap_or_default());
        if let Some(desc) = e["description"].as_str() {
            line(&mut out, "DESCRIPTION", desc);
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    Ok((
        [
            (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=hamster.ics",
            ),
        ],
        out,
    ))
}
#[test]
fn folds_unicode_and_escapes_text() {
    let mut text = String::new();
    line(
        &mut text,
        "SUMMARY",
        &format!("{}\r\nEND:VEVENT,;", "猫".repeat(50)),
    );
    assert!(text.split("\r\n").all(|l| l.len() <= 75));
    assert!(
        text.replace("\r\n ", "")
            .ends_with("\\nEND:VEVENT\\,\\;\r\n")
    );
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn reports_request_and_transfer_state() -> Result<(), sqlx::Error> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    for name in [
        "movies",
        "tv_shows",
        "episodes",
        "artists",
        "albums",
        "track_files",
        "authors",
        "books",
        "downloads",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS)"
        ))
        .execute(&pool)
        .await?;
    }
    sqlx::raw_sql(
        "INSERT INTO movies(title,release_date,has_file,requested,monitored,created_at) VALUES
            ('Fetching','2024-03-01',false,true,false,now()),('Finished','2024-03-02',true,true,false,now()),
            ('Monitored','2024-03-03',false,false,true,now()),('Unwanted','2024-03-04',false,NULL,false,now());
        INSERT INTO tv_shows(title,created_at) VALUES('Show',now());
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,requested,created_at)
            SELECT id,gen_random_uuid(),1,n,'Part','2024-03-05'::date+n,true,now() FROM tv_shows,generate_series(1,2) n;
        INSERT INTO artists(name,created_at) VALUES('Band',now());
        INSERT INTO albums(artist_id,title,release_date,created_at) SELECT id,'Record','2024-03-08',now() FROM artists;
        INSERT INTO authors(name,created_at) VALUES('Writer',now());
        INSERT INTO books(author_id,title,release_date,created_at) SELECT id,'Novel','2024-03-09',now() FROM authors;
        INSERT INTO downloads(title,status,movie_id,created_at)
            SELECT title,CASE title WHEN 'Fetching' THEN 'paused' ELSE 'completed' END,id,now()
            FROM movies WHERE title IN ('Fetching','Finished');
        INSERT INTO downloads(title,status,tv_show_id,episode_id,created_at)
            SELECT title,'importing',tv_show_id,id,now() FROM episodes WHERE episode_number=1;
        INSERT INTO downloads(title,status,album_id,created_at) SELECT title,'queued',id,now() FROM albums;
        INSERT INTO downloads(title,status,book_id,created_at) SELECT title,'failed',id,now() FROM books;",
    )
    .execute(&pool)
    .await?;
    let list = async |unmonitored| {
        let range = Range {
            start: NaiveDate::from_ymd_opt(2024, 3, 1),
            end: NaiveDate::from_ymd_opt(2024, 3, 31),
            past_days: None,
            future_days: None,
            unmonitored,
        };
        let rows = events(pool.clone(), range).await.unwrap();
        rows.into_iter()
            .map(|r| {
                (
                    r["title"].as_str().unwrap().to_owned(),
                    r["requested"].as_bool().unwrap(),
                    r["downloading"].as_bool().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = [
        ("Fetching", true, true),
        ("Finished", true, false),
        ("Monitored", true, false),
        ("Unwanted", false, false),
        ("Show - S01E01 - Part", true, true),
        ("Show - S01E02 - Part", true, false),
        ("Band - Record", false, true),
        ("Writer - Novel", false, false),
    ]
    .map(|(title, requested, downloading)| (title.to_owned(), requested, downloading));
    assert_eq!(list(Some(true)).await, expected);
    let requested: Vec<_> = expected.into_iter().filter(|row| row.1).collect();
    assert_eq!(list(None).await, requested);
    pool.close().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn episodes_and_films_count_from_the_server_day() -> Result<(), sqlx::Error> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    for name in [
        "movies",
        "tv_shows",
        "seasons",
        "episodes",
        "episode_files",
        "artists",
        "albums",
        "track_files",
        "authors",
        "books",
        "downloads",
        "users",
        "recommendation_feedback",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS)"
        ))
        .execute(&pool)
        .await?;
    }
    sqlx::query("ALTER TABLE seasons ADD PRIMARY KEY (id)")
        .execute(&pool)
        .await?;
    let (show, user) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    sqlx::query("INSERT INTO tv_shows(id,title,tmdb_id,created_at) VALUES($1,'Show','10',now())")
        .bind(show)
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES($1,$1,1,now())",
    )
    .bind(show)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,title,created_at)
        VALUES($1,'tv','10','interested','Show',now())",
    )
    .bind(user)
    .execute(&pool)
    .await?;
    // These zones are 26 hours apart, so at least one of them is never on the UTC day.
    for zone in ["Etc/GMT+12", "UTC", "Etc/GMT-14"] {
        sqlx::raw_sql(&format!(
            "SET TIME ZONE '{zone}'; DELETE FROM movies; DELETE FROM episodes;
            INSERT INTO movies(title,release_date,requested,monitored,has_file,created_at)
                SELECT 'Film',current_date+n,true,false,false,now() FROM generate_series(-2,2) n;
            INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,requested,has_file,created_at)
                SELECT id,id,1,n+3,'Part',current_date+n,true,false,now()
                FROM tv_shows,generate_series(-2,2) n;
            INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,requested,has_file,created_at)
                SELECT id,gen_random_uuid(),2,1,'Early copy',current_date+1,true,true,now() FROM tv_shows;"
        ))
        .execute(&pool)
        .await?;
        let list = async |start, end, past_days| {
            let range = Range {
                start,
                end,
                past_days,
                future_days: Some(30),
                unmonitored: Some(true),
            };
            let rows = events(pool.clone(), range).await.unwrap();
            let days = |kind: &str, upcoming: bool| -> Vec<i64> {
                rows.iter()
                    .filter(|r| r["mediaType"] == kind && r["upcoming"] == upcoming)
                    .map(|r| r["daysUntil"].as_i64().unwrap())
                    .collect()
            };
            [
                days("movie", false),
                days("movie", true),
                days("episode", false),
                days("episode", true),
            ]
        };
        // Coming soon starts today for both. The copy on disk is not upcoming.
        assert_eq!(
            list(None, None, Some(0)).await,
            [vec![0], vec![1, 2], vec![1], vec![0, 1, 2]],
            "{zone}"
        );
        // A month asks for its own dates, whatever day it is.
        let today: NaiveDate = sqlx::query_scalar("SELECT current_date")
            .fetch_one(&pool)
            .await?;
        assert_eq!(
            list(
                Some(today - Duration::days(1)),
                Some(today + Duration::days(1)),
                None
            )
            .await,
            [vec![-1, 0], vec![1], vec![-1, 1], vec![0, 1]],
            "{zone}"
        );
        // The show page counts the same days, and an episode without a date has none.
        let guide = async || -> Vec<Value> {
            sqlx::query_scalar::<_, Value>(include_str!("../../tv/src/seasons.sql"))
                .bind(show)
                .bind(None::<i32>)
                .fetch_one(&pool)
                .await
                .unwrap()["episodes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|episode| episode["daysUntil"].clone())
                .collect()
        };
        assert_eq!(guide().await, [-2, -1, 0, 1, 2], "{zone}");
        // The watchlist names the next episode, today's first.
        for next in [Some(0), Some(1), Some(2), None] {
            let saved: Value = sqlx::query_scalar(concat!(
                include_str!("../../watchlist/src/catalog.sql"),
                include_str!("../../watchlist/src/list.sql")
            ))
            .bind(user)
            .bind("interested")
            .bind(false)
            .fetch_one(&pool)
            .await?;
            assert_eq!(
                saved["daysUntil"],
                serde_json::json!(next),
                "{zone} {saved}"
            );
            sqlx::query("UPDATE episodes SET air_date=NULL WHERE air_date=current_date+$1")
                .bind(next.unwrap_or(0))
                .execute(&pool)
                .await?;
        }
        assert_eq!(
            guide().await,
            [
                (-2).into(),
                (-1).into(),
                Value::Null,
                Value::Null,
                Value::Null
            ],
            "{zone}"
        );
    }
    pool.close().await;
    Ok(())
}
