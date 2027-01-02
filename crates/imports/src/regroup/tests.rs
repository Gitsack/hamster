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
        ids: Ids::default(),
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
    // The release group decides when both sides have it.
    let mut album = old();
    album.ids.group = Some(GROUP.into());
    let mut t = tags("Someone", "Other", 1);
    t.release_group = Some(GROUP.to_uppercase());
    assert_eq!(verdict(&Identity::of(&t, path), &album), Verdict::Belongs);
    t.release_group = Some("00000000-0000-4000-8000-000000000002".into());
    t.artist = Some("Old".into());
    t.album = Some("Die schöne Müllerin".into());
    assert_eq!(verdict(&Identity::of(&t, path), &album), Verdict::Foreign);
    // Track artists on a compilation.
    let va = Album {
        artist: "Various Artists".into(),
        title: "Tanzbar".into(),
        ids: Ids::default(),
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

const GROUP: &str = "8f4c1d3a-0000-4000-8000-000000000001";
const RELEASE: &str = "8f4c1d3a-0000-4000-8000-000000000002";

// Discovery stores release groups while many files only carry a release id.
#[test]
fn releases_and_release_groups_are_never_compared() {
    let judge = |t: &Tags, album: &Album| verdict(&Identity::of(t, "x.mp3"), album);
    let mut album = old();
    album.ids.group = Some(GROUP.into());
    let mut t = tags("Old", "Die schöne Müllerin", 1);
    t.release = Some(RELEASE.into());
    assert_eq!(judge(&t, &album), Verdict::Belongs);
    // The same text in different fields is not a match either.
    let mut other = tags("Someone", "Other", 1);
    other.release = Some(GROUP.into());
    assert_eq!(judge(&other, &album), Verdict::Foreign);
    // Another pressing of the album: artist and title decide.
    album.ids.release = Some("00000000-0000-4000-8000-000000000003".into());
    assert_eq!(judge(&t, &album), Verdict::Belongs);
    other.release = album.ids.release.clone();
    assert_eq!(judge(&other, &album), Verdict::Belongs);
    // Ids alone, of kinds that do not line up, say nothing.
    let bare = Tags {
        release: Some(RELEASE.into()),
        ..Tags::default()
    };
    album.ids.release = None;
    assert_eq!(judge(&bare, &album), Verdict::Unknown);
}

#[test]
fn small_spelling_differences_are_the_same_album() {
    for (tag, library) in [
        ("The Wall CD1", "The Wall"),
        ("The Wall (Disc 2)", "The Wall"),
        ("The Wall - Disc 2", "Wall"),
        ("The Wall - Remastered", "The Wall"),
        ("The Wall - 2011 Remaster", "The Wall"),
        ("The Wall [Remastered 2011] CD 2", "The Wall"),
        ("The Wall - Deluxe Edition", "The Wall"),
        ("1984 (Remastered)", "1984"),
        ("1984 Remastered", "1984"),
        ("Summer 1999 Remastered", "Summer 1999"),
        ("Rattle & Hum", "Rattle and Hum"),
        ("Die Schöne & das Biest", "Die Schöne und das Biest"),
        ("Die scho\u{308}ne Mu\u{308}llerin", "Die schöne Müllerin"),
        ("÷", "÷"),
    ] {
        assert!(same_album(tag, library), "{tag} / {library}");
        assert!(same_album(library, tag), "{library} / {tag}");
    }
    for (a, b) in [
        ("Greatest Hits Vol 1", "Greatest Hits Vol 2"),
        ("1984", "1989"),
        ("÷", "×"),
        ("The Wall", "The Wall Live"),
        ("Remastered", "Deluxe Edition"),
        ("", "The Wall"),
    ] {
        assert!(!same_album(a, b), "{a} / {b}");
    }
    for (credit, artist) in [
        ("Beatles", "The Beatles"),
        ("The Beatles", "Beatles"),
        ("Beatles, The", "The Beatles"),
        ("Simon & Garfunkel", "Simon and Garfunkel"),
        ("Various", "Various Artists"),
        ("VA", "Various Artists"),
        ("V.A.", "Various"),
        ("Bjo\u{308}rk", "Björk"),
        ("The The", "The The"),
    ] {
        assert!(same_artist(credit, artist), "{credit} / {artist}");
    }
    assert!(!same_artist("Beatles", "Eagles"));
    assert_eq!(disc_suffix("The Wall CD2"), Some(2));
    assert_eq!(disc_suffix("Disc 1"), Some(1));
    assert_eq!(disc_suffix("Apollo 13"), None);
}

// Real files as MusicBrainz Picard tags them: Vorbis comments, ID3v2 with TXXX
// frames and MP4 atoms with iTunes freeform fields.
#[tokio::test]
async fn reads_tags_from_real_files() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/regroup/fixtures");
    for name in ["tagged.flac", "tagged.mp3", "tagged.m4a", "tagged.ogg"] {
        assert_eq!(
            read_tags(folder.into(), name.into()).await,
            Some(Tags {
                album_artist: Some("Franz Schubert".into()),
                artist: Some("Fritz Wunderlich".into()),
                album: Some("Die schöne Müllerin".into()),
                title: Some("Das Wandern".into()),
                release_group: Some(GROUP.into()),
                release: Some(RELEASE.into()),
                track: Some(3),
                disc: Some(2),
            }),
            "{name}"
        );
    }
    assert_eq!(read_tags(folder.into(), "missing.mp3".into()).await, None);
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
        (Some(1), Some(2))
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
    // Schubert track 1 already has a file and the path names the album title, so
    // that copy stays; the Rumba file goes to Tanzbar track 3, the unreadable
    // one stays.
    assert_eq!(action("Das Wandern"), "keep");
    assert_eq!(action("Rumba"), "move");
    assert_eq!(action("Ouvertüre"), "unlink");
    assert_eq!(action("neue lieder"), "unlink");
    assert_eq!(action("Unreadable"), "keep");
    assert_eq!(count().await, 2);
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
            (1, true, true),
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

struct Library(PgPool);
impl Library {
    async fn root(&self, path: &str) -> Uuid {
        sqlx::query_scalar(
            "INSERT INTO root_folders(name,path,created_at) VALUES ($1,$1,now()) RETURNING id",
        )
        .bind(path)
        .fetch_one(&self.0)
        .await
        .unwrap()
    }
    /// An album with ten tracks named "Track 1" to "Track 10".
    async fn album(&self, root: Uuid, artist: &str, title: &str) -> Uuid {
        let id: Uuid = sqlx::query_scalar(
            "WITH p AS (INSERT INTO artists(name,root_folder_id,created_at) VALUES ($1,$2,now()) RETURNING id)
             INSERT INTO albums(artist_id,title,created_at) SELECT id,$3,now() FROM p RETURNING id",
        )
        .bind(artist)
        .bind(root)
        .bind(title)
        .fetch_one(&self.0)
        .await
        .unwrap();
        sqlx::query("INSERT INTO tracks(album_id,title,track_number,created_at) SELECT $1,'Track '||n,n,now() FROM generate_series(1,10) n")
            .bind(id)
            .execute(&self.0)
            .await
            .unwrap();
        id
    }
    async fn files(&self, album: Uuid, files: Vec<(&str, Tags)>) -> HashMap<Uuid, Option<Tags>> {
        let mut probe = HashMap::new();
        for (n, (path, tags)) in files.into_iter().enumerate() {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at)
                 SELECT $1,id,$2,1,now() FROM tracks WHERE album_id=$1 AND track_number=$3 RETURNING id",
            )
            .bind(album)
            .bind(path)
            .bind(n as i32 + 1)
            .fetch_one(&self.0)
            .await
            .unwrap();
            probe.insert(id, Some(tags));
        }
        probe
    }
    async fn links(&self) -> String {
        sqlx::query_scalar("SELECT string_agg(concat_ws(' ',relative_path,album_id,track_id),E'\n' ORDER BY relative_path) FROM track_files")
            .fetch_one(&self.0)
            .await
            .unwrap()
    }
    /// Applies the repair and returns (action, reason, target root) by path.
    async fn repair(
        &self,
        album: Uuid,
        probe: &HashMap<Uuid, Option<Tags>>,
    ) -> Vec<(String, String, Value)> {
        let preview = regroup(&self.0, album, probe, false).await.unwrap();
        let applied = regroup(&self.0, album, probe, true).await.unwrap();
        assert_eq!(preview["files"], applied["files"]);
        applied["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let text = |key: &str| f[key].as_str().unwrap().to_owned();
                (
                    text("action"),
                    text("reason"),
                    f["target"]["rootPath"].clone(),
                )
            })
            .collect()
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated hamster_smoke database"]
async fn files_never_move_to_an_album_in_another_library_folder() {
    let library = Library(isolated().await);
    let (one, two) = (library.root("/music1").await, library.root("/music2").await);
    let here = library.album(one, "Old", "Mixed").await;
    let elsewhere = library.album(two, "Pink Floyd", "The Wall").await;
    let near = library.album(one, "Orchester", "Tanzbar").await;
    let files = || {
        vec![
            ("stray/a/01.mp3", tags("Pink Floyd", "The Wall", 4)),
            ("stray/b/02.mp3", tags("Orchester", "Tanzbar", 4)),
        ]
    };
    let probe = library.files(here, files()).await;
    let result = library.repair(here, &probe).await;
    assert_eq!(result[0].0, "keep", "{result:?}");
    assert!(result[0].1.contains("/music2"), "{result:?}");
    assert_eq!(
        (result[1].0.as_str(), &result[1].2),
        ("move", &json!("/music1"))
    );
    let links = library.links().await;
    assert!(links.contains(&format!("a/01.mp3 {here}")), "{links}");
    assert!(links.contains(&format!("b/02.mp3 {near}")), "{links}");
    assert!(!links.contains(&elsewhere.to_string()));

    // The same album in both folders: only the one next to the file counts.
    let twin = library.album(one, "Pink Floyd", "The Wall").await;
    let result = library.repair(here, &probe).await;
    assert_eq!(
        (result[0].0.as_str(), &result[0].2),
        ("move", &json!("/music1"))
    );
    assert!(library.links().await.contains(&format!("a/01.mp3 {twin}")));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated hamster_smoke database"]
async fn correctly_filed_albums_survive_the_repair() {
    let library = Library(isolated().await);
    let root = library.root("/music").await;
    let released = |artist: &str, album: &str| Tags {
        release: Some(RELEASE.into()),
        ..tags(artist, album, 1)
    };
    let decomposed = "Die scho\u{308}ne Mu\u{308}llerin";
    for (artist, title, files) in [
        // Release id in the file, release group in the library.
        (
            "Daybreak",
            "Coastline",
            vec![("a/1.mp3", released("Daybreak", "Coastline"))],
        ),
        (
            "The Beatles",
            "Help!",
            vec![("b/1.mp3", tags("Beatles", "Help!", 1))],
        ),
        (
            "Simon and Garfunkel",
            "Bookends",
            vec![("c/1.mp3", tags("Simon & Garfunkel", "Bookends", 1))],
        ),
        (
            "Pink Floyd",
            "The Wall",
            vec![
                ("d/1.mp3", tags("Pink Floyd", "The Wall CD1", 1)),
                ("e/1.mp3", tags("Pink Floyd", "The Wall - Remastered", 1)),
            ],
        ),
        (
            "Various Artists",
            "Tanzbar",
            vec![(
                "f/1.mp3",
                Tags {
                    album_artist: Some("Various".into()),
                    ..tags("Orchester", "Tanzbar", 1)
                },
            )],
        ),
        (
            "Franz Schubert",
            "Die schöne Müllerin",
            vec![("g/1.mp3", tags("Franz Schubert", decomposed, 1))],
        ),
        // Tags nothing like the library, in one folder of their own.
        (
            "Queen",
            "Night at the Opera",
            vec![
                ("h/1.mp3", tags("Quen", "Opera Night", 1)),
                ("h/CD 2/2.mp3", tags("Quen", "Opera Night", 2)),
                ("h/3.mp3", Tags::default()),
            ],
        ),
        // The path names the album although the tags do not.
        (
            "Air",
            "Moon Safari",
            vec![
                (
                    "i/Air - Moon Safari/1.mp3",
                    tags("AIR (French Band)", "Moon", 1),
                ),
                ("j/2.mp3", tags("Air", "Moon Safari", 2)),
            ],
        ),
        // Only a release id, which cannot be compared.
        (
            "Moby",
            "Play",
            vec![
                (
                    "k/1.mp3",
                    Tags {
                        release: Some(RELEASE.into()),
                        ..Tags::default()
                    },
                ),
                ("l/2.mp3", tags("Moby", "Play", 2)),
            ],
        ),
    ] {
        let album = library.album(root, artist, title).await;
        sqlx::query("UPDATE albums SET musicbrainz_release_group_id=gen_random_uuid() WHERE id=$1")
            .bind(album)
            .execute(&library.0)
            .await
            .unwrap();
        let probe = library.files(album, files).await;
        let before = library.links().await;
        for (action, reason, _) in library.repair(album, &probe).await {
            assert_eq!(action, "keep", "{title}: {reason}");
        }
        assert_eq!(library.links().await, before);
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated hamster_smoke database"]
async fn moves_pick_the_right_disc_and_the_exact_title() {
    let library = Library(isolated().await);
    let root = library.root("/music").await;
    let here = library.album(root, "Old", "Mixed").await;
    let wall = library.album(root, "Pink Floyd", "The Wall").await;
    let live = library.album(root, "Pink Floyd", "The Wall (Live)").await;
    sqlx::query("INSERT INTO tracks(album_id,title,disc_number,track_number,created_at) VALUES ($1,'Hey You',2,1,now())")
        .bind(wall)
        .execute(&library.0)
        .await
        .unwrap();
    let probe = library
        .files(
            here,
            vec![
                ("x/1.mp3", tags("Pink Floyd", "The Wall (Live)", 1)),
                ("y/2.mp3", tags("Pink Floyd", "The Wall", 1)),
                ("z/CD 2/3.mp3", tags("Pink Floyd", "The Wall", 1)),
                ("w/4.mp3", tags("Nobody", "Nothing", 1)),
            ],
        )
        .await;
    let result = library.repair(here, &probe).await;
    let actions: Vec<_> = result.iter().map(|r| r.0.as_str()).collect();
    // Sorted by path: w, x, y, z.
    assert_eq!(actions, ["unlink", "move", "move", "move"], "{result:?}");
    assert!(result[0].1.contains("no album in the library matches"));
    let placed: Vec<(String, Uuid, i32, i32)> = sqlx::query_as(
        "SELECT f.relative_path,f.album_id,t.disc_number,t.track_number FROM track_files f JOIN tracks t ON t.id=f.track_id ORDER BY 1",
    )
    .fetch_all(&library.0)
    .await
    .unwrap();
    assert_eq!(
        placed,
        [
            ("x/1.mp3".to_owned(), live, 1, 1),
            ("y/2.mp3".to_owned(), wall, 1, 1),
            ("z/CD 2/3.mp3".to_owned(), wall, 2, 1),
        ]
    );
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
            after: None,
        },
        walk,
    )
    .await
    .unwrap();
    std::fs::remove_dir_all(&base).unwrap();
    assert_eq!(report["files"][0]["matches"][0]["id"], json!(tanz));
    Ok(())
}
