//! Exercise the real SQL against the migrated schema. All writes are transaction-local
//! temporary tables, so no existing library contents are selected or changed.
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn reads_library_and_latest_file() -> Result<(), sqlx::Error> {
    let url = std::env::var("TEST_DATABASE_URL").expect("set TEST_DATABASE_URL");
    let mut db = PgConnection::connect(&url).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        r#"
        SET LOCAL search_path TO pg_temp, pg_catalog;
        CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
        CREATE TEMP TABLE movie_files (LIKE public.movie_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
        CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
        INSERT INTO movies (title, sort_title, created_at) VALUES ('Zulu','zulu',now());
        INSERT INTO root_folders (name, path, created_at) VALUES ('Films','/movies',now());
        INSERT INTO quality_profiles (name, cutoff, created_at) VALUES ('HD',1,now());
        "#,
    )
    .execute(&mut *tx)
    .await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO movies (title, sort_title, created_at, genres, quality_profile_id, root_folder_id, has_file)
         SELECT 'The Arrival', 'arrival', now(), '[\"Drama\"]', q.id, r.id, true
         FROM quality_profiles q CROSS JOIN root_folders r RETURNING id",
    ).fetch_one(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO movie_files (movie_id, relative_path, size_bytes, media_info, created_at)
         VALUES ($1,'old.mkv',1,NULL,'2025-01-01'), ($1,'new.mkv',8000000000,'{\"width\":1920}','2026-01-01')",
    ).bind(id).execute(&mut *tx).await?;

    let list = sqlx::query_scalar::<_, Value>(include_str!("../src/index.sql"))
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["id"], json!(id));
    assert_eq!(list[0]["genres"], json!(["Drama"]));
    assert_eq!(list[0]["qualityProfile"], "HD");
    assert_eq!(list[0]["rootFolder"], "/movies");
    assert!(list[0]["fileAddedAt"].is_string());
    assert!(list[1]["fileAddedAt"].is_null());
    let show = include_str!("../src/show.sql");
    let detail = sqlx::query_scalar::<_, Value>(show)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(detail["movieFile"]["path"], "new.mkv");
    assert_eq!(detail["movieFile"]["size"], "8000000000");
    assert_eq!(detail["movieFile"]["mediaInfo"]["width"], 1920);
    assert_eq!(detail["qualityProfile"]["name"], "HD");
    assert_eq!(detail["rootFolder"]["path"], "/movies");
    assert!(
        sqlx::query_scalar::<_, Value>(show)
            .bind(Uuid::nil())
            .fetch_optional(&mut *tx)
            .await?
            .is_none()
    );
    tx.rollback().await
}
