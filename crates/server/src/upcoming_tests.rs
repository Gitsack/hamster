//! One release date rule decides Movies, Missing, the dashboard, search, Calendar, Explore
//! and automation.
use serde_json::{Value, json};
use sqlx::{Row, postgres::PgPoolOptions};
use std::collections::BTreeSet;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn unreleased_films_are_upcoming_everywhere_and_never_missing() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "movies",
        "movie_files",
        "tv_shows",
        "episodes",
        "episode_files",
        "books",
        "book_files",
        "authors",
        "albums",
        "artists",
        "tracks",
        "track_files",
        "downloads",
        "download_clients",
        "indexers",
        "prowlarr_configs",
        "history",
        "app_settings",
        "quality_profiles",
        "root_folders",
        "recommendation_feedback",
        "users",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS)"
        ))
        .execute(&pool)
        .await?;
    }
    // Years follow the current date, so the test holds on New Year's Eve too.
    sqlx::raw_sql(
        "INSERT INTO movies(title,tmdb_id,release_date,year,requested,monitored,has_file,created_at)
        SELECT 'Film '||name,'Film '||name,day,year,requested,monitored,has_file,now() FROM (VALUES
            ('yesterday',current_date-1,extract(year FROM current_date-1)::int,true,false,false),
            ('today',current_date,extract(year FROM current_date)::int,true,false,false),
            ('tomorrow',current_date+1,extract(year FROM current_date+1)::int,true,false,false),
            ('followed',current_date+400,extract(year FROM current_date+400)::int,false,true,false),
            ('unwanted',current_date+400,extract(year FROM current_date+400)::int,false,false,false),
            ('on disk early',current_date+1,extract(year FROM current_date+1)::int,true,true,true),
            ('next year',NULL,extract(year FROM current_date)::int+1,true,false,false),
            ('this year',NULL,extract(year FROM current_date)::int,true,false,false),
            ('undated',NULL,NULL,true,false,false),
            ('out, later year',current_date-1,extract(year FROM current_date)::int+1,true,false,false),
            ('rerelease',current_date+1,1980,true,false,false)
        ) v(name,day,year,requested,monitored,has_file)",
    )
    .execute(&pool)
    .await?;
    let set = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| format!("Film {name}")).collect()
    };
    let upcoming = set(&["tomorrow", "followed", "unwanted", "next year", "rerelease"]);
    let wanted = set(&[
        "yesterday",
        "today",
        "this year",
        "undated",
        "out, later year",
    ]);

    let titles = |rows: &[Value]| -> BTreeSet<String> {
        rows.iter()
            .filter(|row| row["upcoming"] == true)
            .map(|row| row["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let library: Vec<Value> = sqlx::query_scalar(include_str!("../../movies/src/index.sql"))
        .fetch_all(&pool)
        .await?;
    assert_eq!(library.len(), 11);
    assert_eq!(titles(&library), upcoming);
    let mut details = Vec::new();
    let mut found = Vec::new();
    for film in &library {
        let id: Uuid = film["id"].as_str().unwrap().parse().unwrap();
        let detail: Value = sqlx::query_scalar(include_str!("../../movies/src/show.sql"))
            .bind(id)
            .fetch_one(&pool)
            .await?;
        assert_eq!(detail["releaseDate"], film["releaseDate"]);
        details.push(detail);
        let hits: Vec<Value> = sqlx::query_scalar(include_str!("finder.sql"))
            .bind(film["title"].as_str())
            .fetch_all(&pool)
            .await?;
        found.extend(hits);
    }
    assert_eq!(titles(&details), upcoming);
    assert_eq!(titles(&found), upcoming);

    let missing: Value = sqlx::query_scalar(include_str!("../../watchlist/src/missing.sql"))
        .bind(vec!["movies"])
        .bind("")
        .bind("")
        .bind(0i64)
        .fetch_one(&pool)
        .await?;
    let listed: BTreeSet<String> = missing["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(listed, wanted);
    assert_eq!(missing["total"], 5);

    // The unwanted film shows as upcoming in Movies, but nobody waits for it.
    let dashboard: Value = sqlx::query_scalar(include_str!("dashboard.sql"))
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        dashboard["shelves"]["movies"],
        json!({"owned":1,"wanted":5,"upcoming":4,"creators":0})
    );
    assert_eq!(dashboard["shelves"]["tvshows"]["upcoming"], 0);

    // The Calendar holds the films with a date. One due today is out, not upcoming.
    let today: chrono::NaiveDate = sqlx::query_scalar("SELECT current_date")
        .fetch_one(&pool)
        .await?;
    let releases: Vec<Value> = sqlx::query_scalar(include_str!("calendar.sql"))
        .bind(today - chrono::Duration::days(1))
        .bind(today + chrono::Duration::days(400))
        .bind(true)
        .fetch_all(&pool)
        .await?;
    let on_calendar = |wanted: fn(&Value) -> bool| -> BTreeSet<String> {
        releases
            .iter()
            .filter(|row| wanted(row))
            .map(|row| {
                let title = row["title"].as_str().unwrap();
                title.split(" (").next().unwrap().to_owned()
            })
            .collect()
    };
    assert_eq!(
        on_calendar(|row| row["upcoming"] == true),
        set(&["tomorrow", "followed", "unwanted", "rerelease"])
    );
    assert_eq!(
        on_calendar(|row| row["upcoming"] == false),
        set(&["yesterday", "today", "on disk early", "out, later year"])
    );
    // Explore keys the same films by their provider ID.
    let keys: Vec<&str> = library
        .iter()
        .map(|film| film["title"].as_str().unwrap())
        .collect();
    let explored = sqlx::query(include_str!("../../watchlist/src/status.sql"))
        .bind("movies")
        .bind(&keys)
        .bind(Uuid::nil())
        .bind(false)
        .fetch_all(&pool)
        .await?;
    assert_eq!(explored.len(), 11);
    let explored: BTreeSet<String> = explored
        .iter()
        .filter(|row| row.get::<Option<Value>, _>(7).is_some())
        .map(|row| row.get(0))
        .collect();
    assert_eq!(explored, upcoming);

    // Automation already skips every film shown as upcoming.
    let searched: Vec<String> = sqlx::query_scalar(concat!(
        include_str!("../../search/src/targeted/requested.sql"),
        include_str!("../../search/src/targeted/selection/candidates.sql"),
        "SELECT m.title FROM candidates c JOIN movies m ON m.id=c.item_id WHERE $1::uuid[] IS NOT NULL"
    ))
    .bind(Vec::<Uuid>::new())
    .bind(vec!["movies", "tvshows"])
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        searched.into_iter().collect::<BTreeSet<_>>(),
        set(&["yesterday", "today", "this year"])
    );
    pool.close().await;
    Ok(())
}
