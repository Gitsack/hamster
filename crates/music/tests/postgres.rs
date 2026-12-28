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
    sqlx::raw_sql(
        r#"
        INSERT INTO track_files(album_id,relative_path,size_bytes,created_at)
            SELECT id,'bonus/99% Live.flac',700,now() FROM albums;
        INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at)
            SELECT album_id,id,'02.flac',800,now() FROM tracks WHERE title='Outro';
    "#,
    )
    .execute(&mut *tx)
    .await?;
    let files = |album: Option<Uuid>, q: &'static str, limit: Option<i64>, offset: i64| {
        sqlx::query_scalar::<_, Value>(include_str!("../src/files.sql"))
            .bind(album)
            .bind(q)
            .bind(limit)
            .bind(offset)
            .bind("Artist")
    };
    let list = files(Some(album), "", None, 0).fetch_all(&mut *tx).await?;
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["track"]["title"], "Intro");
    assert_eq!(list[0]["format"], "FLAC");
    assert_eq!(list[0]["size"], "7000000");
    assert_eq!(list[1]["track"]["title"], "Outro");
    assert_eq!(list[2]["track"], Value::Null);
    let page = files(None, "artIst", Some(1), 1)
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(page.len(), 1);
    assert_eq!(page[0]["title"], "Outro");
    assert_eq!(page[0]["size"], 800);
    let literal = files(None, "%", None, 0).fetch_all(&mut *tx).await?;
    assert_eq!(literal.len(), 1);
    assert_eq!(literal[0]["title"], "99% Live.flac");
    let owned = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, String, Uuid, Option<Uuid>)>(
        include_str!("../src/owned.sql"),
    )
    .bind(Vec::<Uuid>::new())
    .bind(vec![group])
    .fetch_all(&mut *tx)
    .await?;
    assert_eq!(owned.len(), 1);
    assert_eq!(owned[0].2, "Intro");
    assert_eq!(json!(owned[0].4), list[0]["id"]);
    tx.rollback().await
}

// Most imports set track_files.track_id but leave tracks.track_file_id empty. The album
// sheet must still offer those tracks for playback.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn album_tracks_linked_from_the_file_side_are_playable() -> Result<(), sqlx::Error> {
    let mut db = PgConnection::connect(&std::env::var("TEST_DATABASE_URL").unwrap()).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        r#"
    SET LOCAL search_path TO pg_temp, pg_catalog;
    CREATE TEMP TABLE artists (LIKE public.artists INCLUDING DEFAULTS);
    CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
    CREATE TEMP TABLE tracks (LIKE public.tracks INCLUDING DEFAULTS);
    CREATE TEMP TABLE track_files (LIKE public.track_files INCLUDING DEFAULTS);
    CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
    CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
    INSERT INTO artists(name, monitored, created_at) VALUES ('Artist',false,now());
    INSERT INTO albums(artist_id,title,created_at) SELECT id,'Record',now() FROM artists;
    INSERT INTO tracks(album_id,title,track_number,has_file,created_at)
        SELECT id,'Intro',1,true,now() FROM albums;
    INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at)
        SELECT album_id,id,'01.flac',700,now() FROM tracks;
    INSERT INTO tracks(album_id,title,track_number,created_at)
        SELECT id,'Outro',2,now() FROM albums;
    "#,
    )
    .execute(&mut *tx)
    .await?;
    let album: Uuid = sqlx::query_scalar("SELECT id FROM albums")
        .fetch_one(&mut *tx)
        .await?;
    let detail = sqlx::query_scalar::<_, Value>(include_str!("../src/albums.sql"))
        .bind(None::<Uuid>)
        .bind(album)
        .bind(false)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(
        detail["tracks"][0]["trackFileId"],
        detail["trackFiles"][0]["id"]
    );
    assert_eq!(detail["tracks"][1]["trackFileId"], Value::Null);
    tx.rollback().await
}

// The track list sorts on the server; titles file under their first word.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn server_sorted_lists_ignore_leading_punctuation_and_articles() -> Result<(), sqlx::Error> {
    let mut db = PgConnection::connect(&std::env::var("TEST_DATABASE_URL").unwrap()).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(r#"
    SET LOCAL search_path TO pg_temp, pg_catalog;
    CREATE TEMP TABLE artists (LIKE public.artists INCLUDING DEFAULTS);
    CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
    CREATE TEMP TABLE tracks (LIKE public.tracks INCLUDING DEFAULTS);
    CREATE TEMP TABLE track_files (LIKE public.track_files INCLUDING DEFAULTS);
    INSERT INTO artists(name, monitored, created_at) VALUES ('Artist',false,now());
    INSERT INTO albums(artist_id,title,created_at)
        SELECT id,t,now() FROM artists,
        unnest(ARRAY['...Baby One More Time','The Wall','"Heroes"','Abbey Road','A Night at the Opera','Theory']) t;
    INSERT INTO track_files(album_id,relative_path,size_bytes,created_at)
        SELECT id,title||'.flac',1,now() FROM albums;
    INSERT INTO tracks(album_id,title,track_number,has_file,track_file_id,created_at)
        SELECT album_id,regexp_replace(relative_path,'\.flac$',''),1,true,id,now() FROM track_files;
    "#).execute(&mut *tx).await?;
    let expected = [
        "Abbey Road",
        "...Baby One More Time",
        "\"Heroes\"",
        "A Night at the Opera",
        "Theory",
        "The Wall",
    ];
    for (sort, key) in [("Name (A–Z)", "title"), ("Album", "album")] {
        let rows = sqlx::query_scalar::<_, Value>(include_str!("../src/files.sql"))
            .bind(None::<Uuid>)
            .bind("")
            .bind(None::<i64>)
            .bind(0i64)
            .bind(sort)
            .fetch_all(&mut *tx)
            .await?;
        let titles: Vec<_> = rows.iter().map(|row| row[key].as_str().unwrap()).collect();
        assert_eq!(titles, expected, "{sort}");
    }
    tx.rollback().await
}
