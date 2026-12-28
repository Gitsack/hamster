use serde_json::Value;
use sqlx::{Connection, PgConnection};

// The missing list sorts on the server; titles file under their first word.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn missing_titles_ignore_leading_punctuation_and_articles() -> Result<(), sqlx::Error> {
    let mut db = PgConnection::connect(&std::env::var("TEST_DATABASE_URL").unwrap()).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        r#"
    SET LOCAL search_path TO pg_temp, pg_catalog;
    CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
    CREATE TEMP TABLE episodes (LIKE public.episodes INCLUDING DEFAULTS);
    CREATE TEMP TABLE tv_shows (LIKE public.tv_shows INCLUDING DEFAULTS);
    CREATE TEMP TABLE artists (LIKE public.artists INCLUDING DEFAULTS);
    CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
    CREATE TEMP TABLE track_files (LIKE public.track_files INCLUDING DEFAULTS);
    CREATE TEMP TABLE books (LIKE public.books INCLUDING DEFAULTS);
    CREATE TEMP TABLE authors (LIKE public.authors INCLUDING DEFAULTS);
    CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING DEFAULTS);
    CREATE TEMP TABLE app_settings (LIKE public.app_settings INCLUDING DEFAULTS);
    INSERT INTO artists(name, monitored, created_at) VALUES ('Artist',false,now());
    INSERT INTO albums(artist_id,title,requested,created_at)
        SELECT id,t,true,now() FROM artists,
        unnest(ARRAY['...Baby One More Time','The Wall','"Heroes"','Abbey Road','A Night at the Opera','Theory']) t;
    "#,
    )
    .execute(&mut *tx)
    .await?;
    let expected = [
        "Abbey Road",
        "...Baby One More Time",
        "\"Heroes\"",
        "A Night at the Opera",
        "Theory",
        "The Wall",
    ];
    let page = |sort: &'static str| {
        sqlx::query_scalar::<_, Value>(include_str!("../src/missing.sql"))
            .bind(vec!["albums"])
            .bind("")
            .bind(sort)
            .bind(0i64)
    };
    let titles = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let ascending = page("Name (A–Z)").fetch_one(&mut *tx).await?;
    assert_eq!(titles(&ascending), expected);
    assert_eq!(ascending["total"], 6);
    assert_eq!(ascending["items"][0].get("sort_key"), None);
    let descending = page("Name (Z–A)").fetch_one(&mut *tx).await?;
    let mut reversed = expected.map(String::from).to_vec();
    reversed.reverse();
    assert_eq!(titles(&descending), reversed);
    tx.rollback().await
}
