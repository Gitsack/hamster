use super::identity::*;
use super::*;
use serde_json::json;

fn tags(artist: &str, album: &str, track: i32) -> Tags {
    Tags {
        artist: Some(artist.into()),
        album: Some(album.into()),
        title: None,
        track: Some(track),
        ..Tags::default()
    }
}
fn old() -> Album {
    Album {
        artist: "Old".into(),
        title: "Die schöne Müllerin".into(),
        mbids: vec![],
    }
}

#[test]
fn reads_container_and_stream_tags() {
    let mp3 = json!({"format":{"tags":{"album_artist":"Franz Schubert","artist":"Fritz Wunderlich","album":"Die schöne Müllerin","track":"3/20","disc":"1/1","MusicBrainz Release Group Id":"8F4C1D3A-0000-4000-8000-000000000001"}},"streams":[{}]});
    let t = Tags::from_probe(&mp3);
    assert_eq!(t.album_artist.as_deref(), Some("Franz Schubert"));
    assert_eq!(t.album.as_deref(), Some("Die schöne Müllerin"));
    assert_eq!((t.track, t.disc), (Some(3), Some(1)));
    let flac = json!({"format":{},"streams":[{"tags":{"ALBUMARTIST":"Orchester","ALBUM":"Tanzbar","TRACKNUMBER":"5","MUSICBRAINZ_ALBUMID":"x"}}]});
    let t = Tags::from_probe(&flac);
    assert_eq!(t.album_artist.as_deref(), Some("Orchester"));
    assert_eq!(t.track, Some(5));
    assert_eq!(t.release.as_deref(), Some("x"));
    assert_eq!(
        Tags::from_probe(&json!({"format":{"tags":{"album":"  "}}})),
        Tags::default()
    );
}

// The shape behind the "Old" album: untagged files deep under a top-level
// folder. The old scanner took pathParts[0] as the artist and pathParts[1] as
// the album; neither is evidence of anything.
#[test]
fn top_level_and_grandparent_folders_never_name_an_album() {
    for path in [
        "Old/Tanzmusik/tanzbar/Rumba/05 Rumba.mp3",
        "Old/PartyMIX_alt/Ruhiger/Song.mp3",
        "Old/neue lieder/track.mp3",
        "Oldies/track.mp3",
        "track.mp3",
    ] {
        assert!(Identity::of(&Tags::default(), path).is_empty(), "{path}");
    }
    let schubert = Identity::of(
        &Tags::default(),
        "Old/Aeltere Lieder_Alben/Franz Schubert - Die schöne Müllerin/Franz Schubert - Das Wandern.mp3",
    );
    assert_eq!(schubert.artist.as_deref(), Some("Franz Schubert"));
    assert_eq!(schubert.album.as_deref(), Some("Die schöne Müllerin"));
    let musical = Identity::of(
        &Tags::default(),
        "Old/Alben/musical/1996 - Die Schöne und das Biest/01 Ouvertüre.mp3",
    );
    assert_eq!(musical.artist, None);
    assert_eq!(musical.album.as_deref(), Some("Die Schöne und das Biest"));
}

#[test]
fn groups_by_album_artist_and_album_not_by_title_prefix() {
    let path = "Music/x.mp3";
    let same = |t: Tags| verdict(&Identity::of(&t, path), &old());
    assert_eq!(
        same(tags("Old", "Die schöne Müllerin", 1)),
        Verdict::Belongs
    );
    assert_eq!(
        same(tags("old", "Die Schöne Müllerin (Remastered)", 1)),
        Verdict::Belongs
    );
    assert_eq!(
        same(tags("Old feat. Guest", "Die schöne Müllerin", 1)),
        Verdict::Belongs
    );
    // Same title, different artist: a different album.
    assert_eq!(
        same(tags("Franz Schubert", "Die schöne Müllerin", 1)),
        Verdict::Foreign
    );
    // The legacy prefix rule matched "Die schöne" and every empty title.
    assert_eq!(same(tags("Old", "Die schöne", 1)), Verdict::Foreign);
    assert_eq!(
        same(tags("Old", "Die Schöne und das Biest", 1)),
        Verdict::Foreign
    );
    assert_eq!(same(tags("Old", "[Unknown Album]", 1)), Verdict::Foreign);
    // An album artist outranks the track artist.
    let mut t = tags("Fritz Wunderlich", "Die schöne Müllerin", 1);
    t.album_artist = Some("Old".into());
    assert_eq!(same(t), Verdict::Belongs);
    // MusicBrainz decides when both sides have it.
    let mut album = old();
    album.mbids = vec!["8f4c1d3a-0000-4000-8000-000000000001".into()];
    let mut t = tags("Someone", "Other", 1);
    t.release_group = Some("8F4C1D3A-0000-4000-8000-000000000001".into());
    assert_eq!(verdict(&Identity::of(&t, path), &album), Verdict::Belongs);
    t.release_group = Some("00000000-0000-4000-8000-000000000002".into());
    t.artist = Some("Old".into());
    t.album = Some("Die schöne Müllerin".into());
    assert_eq!(verdict(&Identity::of(&t, path), &album), Verdict::Foreign);
    // Track artists on a compilation.
    let va = Album {
        artist: "Various Artists".into(),
        title: "Tanzbar".into(),
        mbids: vec![],
    };
    assert_eq!(
        verdict(&Identity::of(&tags("Orchester", "Tanzbar", 1), path), &va),
        Verdict::Belongs
    );
    assert_eq!(
        verdict(&Identity::of(&Tags::default(), path), &old()),
        Verdict::Unknown
    );
}

#[test]
fn disc_folders_share_the_album_home() {
    assert_eq!(home("A - B/CD 2/01.flac"), "A - B");
    assert_eq!(home("A - B/Disc1/01.flac"), "A - B");
    assert_eq!(home("A - B/01.flac"), "A - B");
    assert_eq!(home("Old/Tanzmusik/Rumba/01.mp3"), "Old/Tanzmusik/Rumba");
    assert_eq!(home("01.mp3"), "");
}

pub(crate) async fn isolated() -> PgPool {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut sql = String::from("SET search_path TO pg_temp,pg_catalog;");
    for table in [
        "root_folders",
        "artists",
        "albums",
        "tracks",
        "track_files",
        "authors",
        "books",
        "book_files",
        "movies",
        "movie_files",
        "tv_shows",
        "episodes",
        "episode_files",
    ] {
        sql.push_str(&format!(
            "CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING DEFAULTS);"
        ));
    }
    sqlx::raw_sql(&sql).execute(&pool).await.unwrap();
    pool
}

const SCHUBERT: &str = "Klassik/Franz Schubert - Die schöne Müllerin";

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated hamster_smoke database"]
async fn repair_relinks_or_unlinks_strays_and_is_idempotent() -> Result<(), sqlx::Error> {
    let pool = isolated().await;
    let ids: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    let (old, schubert, tanz, root) = (ids[0], ids[1], ids[2], ids[3]);
    sqlx::query(
        "INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Music','/music',now())",
    )
    .bind(root)
    .execute(&pool)
    .await?;
    for (id, artist, album) in [
        (old, "Old", "Die schöne Müllerin"),
        (schubert, "Franz Schubert", "Die schöne Müllerin"),
        (tanz, "Orchester", "Tanzbar"),
    ] {
        sqlx::query(
            "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES ($1,$2,$3,now())",
        )
        .bind(id)
        .bind(artist)
        .bind(root)
        .execute(&pool)
        .await?;
        sqlx::query("INSERT INTO albums(id,artist_id,title,created_at) VALUES ($1,$1,$2,now())")
            .bind(id)
            .bind(album)
            .execute(&pool)
            .await?;
        sqlx::query("INSERT INTO tracks(album_id,title,track_number,created_at) SELECT $1,'Track '||n,n,now() FROM generate_series(1,6) n")
            .bind(id)
            .execute(&pool)
            .await?;
    }
    sqlx::query("UPDATE tracks SET title='Das Wandern' WHERE track_number=1")
        .execute(&pool)
        .await?;
    // Album "Old - Die schöne Müllerin" as the legacy scanner left it: files from
    // all over the "Old" tree, linked through track_files.track_id only.
    let files: Vec<(&str, Option<Tags>)> = vec![
        (
            "Old/Aeltere Lieder_Alben/Franz Schubert - Die schöne Müllerin/01 Das Wandern.mp3",
            Some(tags("Franz Schubert", "Die schöne Müllerin", 1)),
        ),
        (
            "Old/Alben/musical/1996 - Die Schöne und das Biest/02 Ouvertüre.mp3",
            Some(Tags::default()),
        ),
        (
            "Old/Tanzmusik/tanzbar/Rumba/03 Rumba.mp3",
            Some(tags("Orchester", "Tanzbar", 3)),
        ),
        ("Old/neue lieder/04 Lied.mp3", Some(Tags::default())),
        ("Old/sonstiges/05 Unreadable.mp3", None),
    ];
    let mut probe = HashMap::new();
    for (n, (path, t)) in files.into_iter().enumerate() {
        let file: Uuid = sqlx::query_scalar(
            "INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at)
             SELECT $1,id,$2,1,now() FROM tracks WHERE album_id=$1 AND track_number=$3 RETURNING id",
        )
        .bind(old)
        .bind(path)
        .bind(n as i32 + 1)
        .fetch_one(&pool)
        .await?;
        probe.insert(file, t);
    }
    sqlx::query("UPDATE tracks SET has_file=true WHERE album_id=$1 AND track_number<=5")
        .bind(old)
        .execute(&pool)
        .await?;
    // A healthy album with a disc folder and one stray from the "Old" tree.
    let mut healthy = HashMap::new();
    for (n, path, t) in [
        (
            1,
            format!("{SCHUBERT}/01.flac"),
            Some(tags("Franz Schubert", "Die schöne Müllerin", 1)),
        ),
        (2, format!("{SCHUBERT}/CD 2/02.flac"), Some(Tags::default())),
        (
            3,
            "Old/Tanzmusik/Walzer/03.mp3".to_owned(),
            Some(Tags::default()),
        ),
    ] {
        let file: Uuid = sqlx::query_scalar(
            "INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at)
             SELECT $1,id,$2,1,now() FROM tracks WHERE album_id=$1 AND track_number=$3 RETURNING id",
        )
        .bind(schubert)
        .bind(path)
        .bind(n)
        .fetch_one(&pool)
        .await?;
        healthy.insert(file, t);
    }
    sqlx::query("UPDATE tracks SET has_file=true WHERE album_id=$1 AND track_number<=3")
        .bind(schubert)
        .execute(&pool)
        .await?;

    // Preview writes nothing.
    let preview = regroup(&pool, old, &probe, false).await.unwrap();
    assert_eq!(
        (preview["moved"].as_i64(), preview["unlinked"].as_i64()),
        (Some(1), Some(3))
    );
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM track_files WHERE album_id=$1")
            .bind(old)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(count().await, 5);

    let report = regroup(&pool, old, &probe, true).await.unwrap();
    let action = |path: &str| {
        report["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"].as_str().unwrap().contains(path))
            .unwrap()["action"]
            .clone()
    };
    // Schubert track 1 already has a file, so the Schubert copy is unlinked;
    // the Rumba file goes to Tanzbar track 3, the unreadable one stays.
    assert_eq!(action("Das Wandern"), "unlink");
    assert_eq!(action("Rumba"), "move");
    assert_eq!(action("Ouvertüre"), "unlink");
    assert_eq!(action("neue lieder"), "unlink");
    assert_eq!(action("Unreadable"), "keep");
    assert_eq!(count().await, 1);
    let rumba: (Uuid, bool, bool) = sqlx::query_as(
        "SELECT f.album_id,t.has_file,t.track_file_id=f.id FROM track_files f JOIN tracks t ON t.id=f.track_id
         WHERE f.relative_path LIKE '%Rumba%'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(rumba, (tanz, true, true));
    let flags: Vec<(i32, bool, bool)> = sqlx::query_as(
        "SELECT track_number,has_file,track_file_id IS NOT NULL FROM tracks WHERE album_id=$1 ORDER BY track_number",
    )
    .bind(old)
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        flags,
        [
            (1, false, false),
            (2, false, false),
            (3, false, false),
            (4, false, false),
            (5, true, true),
            (6, false, false)
        ]
    );

    // The healthy album only loses the stray from another folder.
    let report = regroup(&pool, schubert, &healthy, true).await.unwrap();
    assert_eq!(
        (report["moved"].as_i64(), report["unlinked"].as_i64()),
        (Some(0), Some(1))
    );
    let kept: Vec<String> = sqlx::query_scalar(
        "SELECT relative_path FROM track_files WHERE album_id=$1 ORDER BY relative_path",
    )
    .bind(schubert)
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        kept,
        [
            format!("{SCHUBERT}/01.flac"),
            format!("{SCHUBERT}/CD 2/02.flac")
        ]
    );
    let backfilled: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tracks WHERE album_id=$1 AND has_file AND track_file_id IS NOT NULL",
    )
    .bind(schubert)
    .fetch_one(&pool)
    .await?;
    assert_eq!(backfilled, 2);

    // Idempotent: a second run finds nothing to do and changes nothing.
    let stamp = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT string_agg(concat(id,has_file,track_file_id,updated_at),',' ORDER BY id) FROM tracks",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = stamp().await;
    for (album, probe) in [(old, &probe), (schubert, &healthy)] {
        let again = regroup(&pool, album, probe, true).await.unwrap();
        assert_eq!(
            (again["moved"].as_i64(), again["unlinked"].as_i64()),
            (Some(0), Some(0))
        );
    }
    assert_eq!(stamp().await, before);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated hamster_smoke database"]
async fn availability_sync_backfills_track_file_links() -> Result<(), sqlx::Error> {
    let pool = isolated().await;
    let id = Uuid::new_v4();
    sqlx::raw_sql(&format!(
        "INSERT INTO albums(id,artist_id,title,created_at) VALUES ('{id}','{id}','A',now()),(gen_random_uuid(),'{id}','B',now());
         INSERT INTO tracks(id,album_id,title,track_number,has_file,created_at) VALUES ('{id}','{id}','T',1,true,now());
         INSERT INTO tracks(album_id,title,track_number,has_file,created_at) VALUES ('{id}','U',2,false,now());
         INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at) VALUES ('{id}','{id}','a.flac',1,now());"
    ))
    .execute(&pool)
    .await?;
    let Json(first) = links::reconcile(&pool).await.unwrap();
    assert_eq!(first["results"]["tracks"]["linked"], 1);
    let ok: bool = sqlx::query_scalar(
        "SELECT track_file_id=(SELECT id FROM track_files) FROM tracks WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await?;
    assert!(ok);
    let Json(second) = links::reconcile(&pool).await.unwrap();
    assert_eq!(second["results"]["tracks"]["linked"], 0);
    Ok(())
}

// Library scan suggestions used the artist name as the tie-breaker, so any
// path under a top-level "Old" folder preferred the albums of an artist "Old".
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated hamster_smoke database"]
async fn library_scan_prefers_the_album_named_in_the_path() -> Result<(), sqlx::Error> {
    let pool = isolated().await;
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    std::fs::create_dir_all(base.join("Old/Tanzmusik/Tanzbar")).unwrap();
    std::fs::write(base.join("Old/Tanzmusik/Tanzbar/05 Rumba.mp3"), "audio").unwrap();
    let (root, old, tanz) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Music',$2,now())")
        .bind(root)
        .bind(base.to_str())
        .execute(&pool)
        .await?;
    for (id, artist, album) in [
        (old, "Old", "Die schöne Müllerin"),
        (tanz, "Orchester", "Tanzbar"),
    ] {
        for sql in [
            "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES ($1,$2,$4,now())",
            "INSERT INTO albums(id,artist_id,title,created_at) VALUES ($1,$1,$3,now())",
            "INSERT INTO tracks(id,album_id,title,track_number,created_at) VALUES ($1,$1,'Rumba',5,now())",
        ] {
            sqlx::query(sql)
                .bind(id)
                .bind(artist)
                .bind(album)
                .bind(root)
                .execute(&pool)
                .await?;
        }
    }
    let walk = scan::walk_formats(&base, Kind::Track.spec().extensions).unwrap();
    let Json(report) = scan::suggestions(
        &pool,
        scan::Scan {
            kind: Kind::Track,
            root_id: root,
        },
        walk,
    )
    .await
    .unwrap();
    std::fs::remove_dir_all(&base).unwrap();
    assert_eq!(report["files"][0]["matches"][0]["id"], json!(tanz));
    Ok(())
}
