use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn music_catalog() -> Result<(), sqlx::Error> {
    let mut db = PgConnection::connect(&std::env::var("TEST_DATABASE_URL").unwrap()).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(r#"
    SET LOCAL search_path TO pg_temp, pg_catalog;
    CREATE TEMP TABLE artists (LIKE public.artists INCLUDING DEFAULTS);
    CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
    CREATE TEMP TABLE tracks (LIKE public.tracks INCLUDING DEFAULTS);
    CREATE TEMP TABLE track_files (LIKE public.track_files INCLUDING DEFAULTS);
    CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
    CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
    INSERT INTO artists(name, monitored, created_at) VALUES ('Hidden',false,now()),('Artist',false,now());
    INSERT INTO albums(artist_id,title,release_date,musicbrainz_release_group_id,created_at)
        SELECT id,'Record','2025-10-12',gen_random_uuid(),now() FROM artists WHERE name='Artist';
    INSERT INTO track_files(album_id,relative_path,size_bytes,media_info,created_at)
        SELECT id,'01.flac',7000000,'{"codec":"FLAC","bitrate":800}',now() FROM albums;
    INSERT INTO tracks(album_id,title,track_number,has_file,track_file_id,created_at)
        SELECT album_id,'Intro',1,true,id,now() FROM track_files;
    INSERT INTO tracks(album_id,title,track_number,created_at)
        SELECT id,'Outro',2,now() FROM albums;
    "#).execute(&mut *tx).await?;
    let (album, artist, group): (Uuid, Uuid, Uuid) =
        sqlx::query_as("SELECT id,artist_id,musicbrainz_release_group_id FROM albums")
            .fetch_one(&mut *tx)
            .await?;
    let artists = sqlx::query_scalar::<_, Value>(include_str!("../src/artists.sql"))
        .bind(None::<Uuid>)
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(artists.len(), 1);
    assert_eq!(artists[0]["id"], json!(artist));
    assert_eq!(artists[0]["ownedAlbumCount"], 1);
    let list = sqlx::query_scalar::<_, Value>(include_str!("../src/albums.sql"))
        .bind(artist)
        .bind(None::<Uuid>)
        .bind(true)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(list["musicbrainzId"], json!(group));
    assert_eq!(list["trackCount"], 2);
    assert_eq!(list["fileCount"], 1);
    assert_eq!(list["releaseDate"], "2025-10-12");
    let detail = sqlx::query_scalar::<_, Value>(include_str!("../src/albums.sql"))
        .bind(None::<Uuid>)
        .bind(album)
        .bind(false)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(detail["artistName"], "Artist");
    assert_eq!(detail["tracks"][0]["title"], "Intro");
    assert_eq!(detail["tracks"][1]["hasFile"], false);
    assert_eq!(detail["trackFiles"][0]["format"], "FLAC");
    assert_eq!(detail["trackFiles"][0]["bitrate"], 800);
    assert_eq!(
        detail["tracks"][0]["trackFileId"],
        detail["trackFiles"][0]["id"]
    );
    tx.rollback().await
}
