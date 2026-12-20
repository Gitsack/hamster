use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn reads_tv_shows_and_seasons() -> Result<(), sqlx::Error> {
    let url = std::env::var("TEST_DATABASE_URL").expect("set TEST_DATABASE_URL");
    let mut db = PgConnection::connect(&url).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        r#"
        SET LOCAL search_path TO pg_temp, pg_catalog;
        CREATE TEMP TABLE tv_shows (LIKE public.tv_shows INCLUDING DEFAULTS);
        CREATE TEMP TABLE seasons (LIKE public.seasons INCLUDING DEFAULTS INCLUDING INDEXES);
        CREATE TEMP TABLE episodes (LIKE public.episodes INCLUDING DEFAULTS);
        CREATE TEMP TABLE episode_files (LIKE public.episode_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE downloads (LIKE public.downloads INCLUDING DEFAULTS);
        CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
        CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
        INSERT INTO tv_shows (title, sort_title, monitored, created_at)
            VALUES ('Show', 'show', true, now()), ('Empty', 'empty', false, now());
        INSERT INTO seasons (tv_show_id, season_number, requested, created_at)
            SELECT id, n, true, now() FROM tv_shows CROSS JOIN (VALUES (1), (0)) numbers(n)
            WHERE title = 'Show';
        INSERT INTO episodes (tv_show_id, season_id, season_number, episode_number, requested, has_file, created_at)
            SELECT tv_show_id, id, season_number, n, true, n = 1, now()
            FROM seasons CROSS JOIN (VALUES (3), (2), (1)) numbers(n) WHERE season_number = 1;
        INSERT INTO episode_files (episode_id, tv_show_id, relative_path, size_bytes, created_at)
            SELECT id, tv_show_id, 'episode.mkv', 9876543210, now() FROM episodes WHERE has_file;
        INSERT INTO downloads (title, status, tv_show_id, episode_id, created_at)
            SELECT 'Pending', state, tv_show_id, id, now() FROM episodes
            CROSS JOIN (VALUES ('paused'), ('queued')) states(state) WHERE episode_number = 2;
        "#,
    ).execute(&mut *tx).await?;

    let shows = sqlx::query_scalar::<_, Value>(include_str!("../src/index.sql"))
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(shows.len(), 2);
    assert_eq!(shows[0]["downloadedEpisodeCount"], 0);
    assert_eq!(shows[1]["downloadedEpisodeCount"], 1);
    assert_eq!(shows[1]["monitored"], true);
    let id: Uuid = serde_json::from_value(shows[1]["id"].clone()).unwrap();
    let show = sqlx::query_scalar::<_, Value>(include_str!("../src/show.sql"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(show["title"], "Show");
    let query = include_str!("../src/seasons.sql");
    let seasons = sqlx::query_scalar::<_, Value>(query)
        .bind(id)
        .bind(None::<i32>)
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(seasons.len(), 2);
    assert_eq!(seasons[0]["episodes"], json!([]));
    assert_eq!(seasons[0]["requested"], false);
    assert_eq!(seasons[1]["downloadedCount"], 1);
    assert_eq!(seasons[1]["downloadingCount"], 1);
    assert_eq!(seasons[1]["requestedCount"], 1);
    assert_eq!(seasons[1]["episodes"][0]["episodeNumber"], 1);
    assert!(seasons[1]["episodes"][0]["episodeFile"].is_null());
    let season = sqlx::query_scalar::<_, Value>(query)
        .bind(id)
        .bind(1)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(season["episodes"][0]["episodeFile"]["size"], "9876543210");
    assert_eq!(season["episodes"][1]["downloading"], true);
    assert!(
        sqlx::query_scalar::<_, Value>(query)
            .bind(id)
            .bind(2)
            .fetch_optional(&mut *tx)
            .await?
            .is_none()
    );
    tx.rollback().await
}
