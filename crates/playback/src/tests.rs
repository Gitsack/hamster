use super::*;
use axum::body::to_bytes;
use sqlx::postgres::PgPoolOptions;

pub(crate) fn user() -> Extension<User> {
    Extension(User {
        id: Uuid::nil(),
        full_name: None,
        email: "test@example.invalid".into(),
        is_admin: false,
    })
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn every_file_kind_uses_the_library_root() -> Result<(), sqlx::Error> {
    let dir = tempfile::tempdir().unwrap();
    let db = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    // One session with only temp tables on the search path.
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&db)
        .await?;
    for name in [
        "root_folders",
        "movies",
        "movie_files",
        "tv_shows",
        "episode_files",
        "albums",
        "artists",
        "track_files",
        "tracks",
        "books",
        "authors",
        "book_files",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} AS SELECT * FROM public.{name} WITH NO DATA"
        ))
        .execute(&db)
        .await?;
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO root_folders(id,path) VALUES ($1,$2)")
        .bind(id)
        .bind(dir.path().to_str().unwrap())
        .execute(&db)
        .await?;
    for table in ["movies", "tv_shows", "artists", "authors"] {
        sqlx::query(&format!(
            "INSERT INTO {table}(id,root_folder_id) VALUES ($1,$1)"
        ))
        .bind(id)
        .execute(&db)
        .await?;
    }
    for statement in [
        "INSERT INTO movie_files(id,movie_id,relative_path) VALUES ($1,$1,'movie.mp4')",
        "INSERT INTO episode_files(id,tv_show_id,relative_path,media_info) VALUES ($1,$1,'episode.mkv','{\"duration\":12}')",
        "INSERT INTO books(id,author_id) VALUES ($1,$1)",
        "INSERT INTO book_files(id,book_id,relative_path) VALUES ($1,$1,'book.epub')",
        "INSERT INTO albums(id,artist_id,title) VALUES ($1,$1,'Music')",
        "INSERT INTO tracks(id,album_id,title,duration_ms) VALUES ($1,$1,'Intro',1234)",
        "INSERT INTO track_files(id,album_id,track_id,relative_path) VALUES ($1,$1,$1,'intro.flac')",
    ] {
        sqlx::query(statement).bind(id).execute(&db).await?;
    }
    for (kind, path, mime) in [
        ("movies", "movie.mp4", "video/mp4"),
        ("episodes", "episode.mkv", "video/x-matroska"),
        ("books", "book.epub", "application/epub+zip"),
        ("tracks", "intro.flac", "audio/flac"),
    ] {
        std::fs::write(dir.path().join(path), path).unwrap();
        let reply = download(
            user(),
            State(db.clone()),
            Path((kind.into(), id)),
            Method::GET,
            HeaderMap::new(),
        )
        .await
        .unwrap();
        assert_eq!(reply.headers()[header::CONTENT_TYPE], mime);
        assert_eq!(to_bytes(reply.into_body(), 64).await.unwrap(), path);
    }
    let Json(video) = info(user(), State(db.clone()), Path(("episode".into(), id)))
        .await
        .unwrap();
    assert_eq!(video["duration"], 12.0);
    assert_eq!(video["needsTranscode"], true);
    assert_eq!(video["container"], "video/x-matroska");
    // Not real media: the browser gets no codec answer and tries direct play.
    assert_eq!(video["codecs"], Value::Null);
    sqlx::query(r#"UPDATE episode_files SET media_info='{"duration":12,"codec":"hevc","audioCodec":"ac3"}'"#)
        .execute(&db)
        .await?;
    let Json(stored) = info(user(), State(db.clone()), Path(("episode".into(), id)))
        .await
        .unwrap();
    assert_eq!(stored["codecs"], json!(["hvc1.1.6.L120.90", "ac-3"]));
    // Unscanned files are probed, including their duration.
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=64x36:r=5",
        ])
        .args([
            "-f", "lavfi", "-i", "sine", "-t", "1", "-c:v", "mpeg4", "-c:a", "aac",
        ])
        .arg(dir.path().join("episode.mkv"))
        .status()
        .unwrap();
    assert!(status.success());
    sqlx::query("UPDATE episode_files SET media_info=NULL")
        .execute(&db)
        .await?;
    let Json(probed) = info(user(), State(db.clone()), Path(("episode".into(), id)))
        .await
        .unwrap();
    assert_eq!(probed["codecs"], json!(["mp4v.20.9", "mp4a.40.2"]));
    assert!((probed["duration"].as_f64().unwrap() - 1.0).abs() < 0.2);
    let Json(track) = music::track(user(), State(db.clone()), Path(id))
        .await
        .unwrap();
    assert_eq!(track["duration"], 1.234);
    let Json(playlist) = music::playlist(user(), State(db.clone()), Path(id))
        .await
        .unwrap();
    assert_eq!(playlist, vec![track]);
    std::fs::write(dir.path().join("cover.jpg"), "cover").unwrap();
    let art = music::artwork(
        user(),
        State(db.clone()),
        Path(id),
        Method::GET,
        HeaderMap::new(),
    )
    .await
    .unwrap();
    assert_eq!(art.headers()[header::CONTENT_TYPE], "image/jpeg");
    // Online artwork goes through the server cache, never off-site.
    let artwork = |url: Option<&'static str>, group: Option<Uuid>| {
        let db = db.clone();
        async move {
            sqlx::query(
                "UPDATE albums SET image_url=$2, musicbrainz_release_group_id=$3 WHERE id=$1",
            )
            .bind(id)
            .bind(url)
            .bind(group)
            .execute(&db)
            .await
            .unwrap();
            let reply =
                music::artwork(user(), State(db), Path(id), Method::GET, HeaderMap::new()).await;
            reply.map(|r| {
                let location = r.headers().get(header::LOCATION);
                (r.status(), location.map(|v| v.to_str().unwrap().to_owned()))
            })
        }
    };
    let (status, location) = artwork(Some("https://image.tmdb.org/t/p/w500/a.jpg"), None)
        .await
        .unwrap();
    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(
        location.as_deref(),
        Some(
            "/api/v1/artwork?url=https%3A%2F%2Fimage%2Etmdb%2Eorg%2Ft%2Fp%2Fw500%2Fa%2Ejpg&size=poster"
        )
    );
    let (status, location) = artwork(Some("https://evil.example/a.jpg"), None)
        .await
        .unwrap();
    assert_eq!((status, location), (StatusCode::OK, None));
    std::fs::remove_file(dir.path().join("cover.jpg")).unwrap();
    let group = Uuid::new_v4();
    let (_, location) = artwork(Some("http://evil.example/a.jpg"), Some(group))
        .await
        .unwrap();
    assert_eq!(
        location,
        hamster_artwork::proxy(
            &format!("https://coverartarchive.org/release-group/{group}/front-500"),
            hamster_artwork::Size::Poster
        )
    );
    assert_eq!(
        artwork(Some("https://evil.example/a.jpg"), None)
            .await
            .err(),
        Some(StatusCode::NOT_FOUND)
    );
    db.close().await;
    Ok(())
}

#[test]
fn picks_the_first_page_of_an_archive() {
    let pages = "__MACOSX/a.jpg\nBook/.hidden.png\nBook/ComicInfo.xml\nBook/02.jpg\nBook/01.PNG\n";
    assert_eq!(cover::choose(pages, false), Some("Book/01.PNG"));
    let epub = "OEBPS/a.jpg\nOEBPS/images/Cover.jpg\n";
    assert_eq!(cover::choose(epub, true), Some("OEBPS/images/Cover.jpg"));
    assert_eq!(cover::choose("text.html\n", true), None);
}

#[test]
fn sorts_pages_in_reading_order() {
    let names = "ch 2/1.jpg\nch 10/1.jpg\nch 1/10.jpg\nch 1/2.jpg\nch 1/001.png\nnotes.txt\n";
    assert_eq!(
        cover::sorted(names),
        [
            "ch 1/001.png",
            "ch 1/2.jpg",
            "ch 1/10.jpg",
            "ch 2/1.jpg",
            "ch 10/1.jpg"
        ]
    );
}

#[test]
fn asks_bsdtar_for_exactly_the_listed_name() {
    use std::os::unix::ffi::OsStrExt;
    let escaped = |name| pages::pattern(name).as_bytes().to_vec();
    assert_eq!(escaped("a/01 [x]*?.jpg"), b"a/01 \\[x\\]\\*\\?.jpg");
    // Names in an old code page are listed as octal bytes, a backslash as two.
    assert_eq!(escaped(r"caf\202 \\1.jpg"), b"caf\x82 \\\\1.jpg");
}

#[test]
fn only_images_leave_an_archive() {
    assert_eq!(pages::image_type(b"\xff\xd8\xff"), Some("image/jpeg"));
    assert_eq!(pages::image_type(b"RIFF1234WEBPVP8 "), Some("image/webp"));
    assert_eq!(pages::image_type(b"<svg onload=alert(1)>"), None);
    assert_eq!(pages::image_type(b""), None);
}

/// A PDF with the given number of blank pages. Poppler rebuilds the missing index.
fn pdf(count: usize) -> String {
    let kids: String = (0..count).map(|n| format!("{} 0 R ", n + 3)).collect();
    let pages: String = (0..count)
        .map(|n| {
            let id = n + 3;
            format!("{id} 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]>>\nendobj\n")
        })
        .collect();
    format!(
        "%PDF-1.4\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n\
         2 0 obj\n<</Type/Pages/Count {count}/Kids[{kids}]>>\nendobj\n{pages}\
         trailer\n<</Root 1 0 R>>\n%%EOF\n"
    )
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn serves_the_pages_of_books() -> Result<(), sqlx::Error> {
    let dir = tempfile::tempdir().unwrap();
    let db = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql(
        "SET search_path TO pg_temp, pg_catalog;
        CREATE TEMP TABLE root_folders AS SELECT * FROM public.root_folders WITH NO DATA;
        CREATE TEMP TABLE authors AS SELECT * FROM public.authors WITH NO DATA;
        CREATE TEMP TABLE books AS SELECT * FROM public.books WITH NO DATA;
        CREATE TEMP TABLE book_files AS SELECT * FROM public.book_files WITH NO DATA;",
    )
    .execute(&db)
    .await?;
    let id = Uuid::new_v4();
    let root = dir.path().join("library");
    std::fs::create_dir(&root).unwrap();
    for (statement, value) in [
        (
            "INSERT INTO root_folders(id,path) VALUES ($1,$2)",
            root.to_str().unwrap(),
        ),
        (
            "INSERT INTO authors(id,root_folder_id,name) VALUES ($1,$1,$2)",
            "Series",
        ),
        (
            "INSERT INTO books(id,author_id,title) VALUES ($1,$1,$2)",
            "Issue",
        ),
    ] {
        sqlx::query(statement)
            .bind(id)
            .bind(value)
            .execute(&db)
            .await?;
    }
    let scans = dir.path().join("scans");
    std::fs::create_dir(&scans).unwrap();
    let jpeg = |n: u8| [&[0xff, 0xd8, 0xff][..], &[n; 40]].concat();
    for (name, data) in [
        ("1.jpg", jpeg(1)),
        ("2 [a].jpg", jpeg(2)),
        ("10.jpg", jpeg(10)),
        ("11.jpg", b"<script>alert(1)</script>".to_vec()),
        ("ComicInfo.xml", b"<ComicInfo/>".to_vec()),
    ] {
        std::fs::write(scans.join(name), data).unwrap();
    }
    let pack = |name: &str, format: &str| {
        let status = std::process::Command::new("bsdtar")
            .args(["--format", format, "-cf"])
            .arg(root.join(name))
            .arg("-C")
            .arg(&scans)
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());
    };
    pack("issue.cbz", "zip");
    pack("issue.cb7", "7zip");
    std::fs::write(root.join("magazine.pdf"), pdf(3)).unwrap();
    std::fs::write(root.join("broken.cbz"), "not an archive").unwrap();
    std::fs::write(root.join("novel.epub"), "text").unwrap();
    // Outside the library, reachable only by leaving the root folder.
    std::fs::copy(root.join("issue.cbz"), dir.path().join("private.cbz")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("private.cbz"), root.join("link.cbz")).unwrap();
    let mut files = std::collections::HashMap::new();
    for path in [
        "issue.cbz",
        "issue.cb7",
        "magazine.pdf",
        "broken.cbz",
        "novel.epub",
        "link.cbz",
        "../private.cbz",
    ] {
        let file = Uuid::new_v4();
        sqlx::query("INSERT INTO book_files(id,book_id,relative_path) VALUES ($1,$2,$3)")
            .bind(file)
            .bind(id)
            .bind(path)
            .execute(&db)
            .await?;
        files.insert(path, file);
    }
    let count = async |path: &str| {
        pages::count(user(), State(db.clone()), Path(files[path]))
            .await
            .map(|Json(reply)| reply["pages"].as_u64().unwrap())
            .map_err(|(status, _)| status)
    };
    let page = async |path: &str, number: usize| {
        let reply = pages::page(user(), State(db.clone()), Path((files[path], number)))
            .await
            .map_err(|(status, _)| status)?;
        let headers = reply.headers().clone();
        let body = to_bytes(reply.into_body(), 1 << 22).await.unwrap();
        Ok::<_, StatusCode>((headers, body))
    };
    for path in ["issue.cbz", "issue.cb7"] {
        assert_eq!(count(path).await, Ok(4), "{path}");
        for (number, content) in [(1, 1), (2, 2), (3, 10)] {
            let (headers, body) = page(path, number).await.unwrap();
            assert_eq!(body, jpeg(content), "{path} {number}");
            assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
            assert_eq!(headers[header::CACHE_CONTROL], pages::CACHED);
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        }
        // Named like an image, but not one.
        let script = page(path, 4).await.unwrap_err();
        assert_eq!(script, StatusCode::UNPROCESSABLE_ENTITY);
        for number in [0, 5] {
            let outside = page(path, number).await.unwrap_err();
            assert_eq!(outside, StatusCode::NOT_FOUND);
        }
    }
    assert_eq!(count("magazine.pdf").await, Ok(3));
    let (headers, body) = page("magazine.pdf", 3).await.unwrap();
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    assert!(body.starts_with(&[0xff, 0xd8]));
    assert_eq!(
        page("magazine.pdf", 4).await.unwrap_err(),
        StatusCode::NOT_FOUND
    );
    for path in ["broken.cbz", "novel.epub"] {
        assert_eq!(count(path).await, Err(StatusCode::UNPROCESSABLE_ENTITY));
    }
    for path in ["link.cbz", "../private.cbz"] {
        assert_eq!(count(path).await, Err(StatusCode::NOT_FOUND), "{path}");
        assert_eq!(page(path, 1).await.unwrap_err(), StatusCode::NOT_FOUND);
    }
    db.close().await;
    Ok(())
}

#[test]
fn names_codecs_the_way_browsers_expect() {
    assert_eq!(browser_codec("h264"), "avc1.640028");
    assert_eq!(browser_codec("HEVC"), "hvc1.1.6.L120.90");
    assert_eq!(browser_codec("ac3"), "ac-3");
    assert_eq!(browser_codec("eac3"), "ec-3");
    assert_eq!(browser_codec("aac"), "mp4a.40.2");
    // Unknown names stay unknown to the browser and cannot break the MIME string.
    assert_eq!(browser_codec("msmpeg4v3"), "msmpeg4v3");
    assert_eq!(browser_codec("x\", avc1"), "xavc1");
}
