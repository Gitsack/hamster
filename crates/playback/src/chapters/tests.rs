use super::*;
use sqlx::postgres::PgPoolOptions;
use std::path::Path as FilePath;

fn chapter(title: &str, start: f64, end: f64) -> Chapter {
    Chapter {
        title: title.into(),
        start,
        end,
    }
}

/// Three seconds of silence, or of video, with the given chapter marks.
fn sample(target: &FilePath, marks: &[(&str, u32, u32)]) {
    let metadata = target.with_extension("txt");
    let mut text = ";FFMETADATA1\n".to_owned();
    for (title, start, end) in marks {
        text += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={start}\nEND={end}\n");
        if !title.is_empty() {
            text += &format!("title={title}\n");
        }
    }
    std::fs::write(&metadata, text).unwrap();
    let mut command = std::process::Command::new("ffmpeg");
    command.args(["-v", "error", "-y", "-f", "lavfi", "-i"]);
    if target.extension().is_some_and(|e| e == "mkv") {
        command.args(["color=size=64x64:d=3:r=5", "-i"]);
    } else {
        command.args(["anullsrc=r=8000:cl=mono:d=3", "-i"]);
    }
    command
        .arg(&metadata)
        .args(["-map", "0", "-map_chapters", "1"]);
    if target.extension().is_some_and(|e| e == "m4b") {
        command.args(["-c:a", "aac", "-f", "mp4"]);
    }
    assert!(command.arg(target).status().unwrap().success());
}

#[test]
fn cleans_up_chapters() {
    let row = |start: &str, end: &str, title: Value| json!({"start_time":start,"end_time":end,"tags":{"title":title}});
    let probe = json!({"chapters":[
        row("60.5", "90", json!("  Low Tide ")),
        row("0.000000", "60.500000", Value::Null),
        row("90", "90", json!("Empty")),
        row("N/A", "95", json!("Broken")),
        {"start_time":"90","end_time":"120"},
    ]});
    assert_eq!(
        parse(&probe),
        [
            chapter("Chapter 1", 0.0, 60.5),
            chapter("Low Tide", 60.5, 90.0),
            chapter("Chapter 3", 90.0, 120.0),
        ]
    );
    assert_eq!(parse(&json!({})), []);
}

#[test]
fn a_changed_file_is_read_again() {
    let mut cache = Cache::default();
    let id = Uuid::new_v4();
    let version = (10, Some(SystemTime::UNIX_EPOCH));
    cache.put(id, version, vec![chapter("One", 0.0, 1.0)]);
    assert_eq!(cache.get(id, version).unwrap().len(), 1);
    assert!(cache.get(id, (11, version.1)).is_none());
    assert!(cache.get(id, (10, Some(SystemTime::now()))).is_none());
    for _ in 0..CACHED_FILES * 2 {
        cache.put(Uuid::new_v4(), version, vec![]);
    }
    assert!(cache.0.len() <= CACHED_FILES);
}

#[tokio::test]
#[ignore = "requires FFmpeg and ffprobe"]
async fn reads_chapters_from_audiobooks_and_videos() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["book.m4b", "film.mkv"] {
        let path = dir.path().join(name);
        sample(
            &path,
            &[
                ("The Harbour", 0, 1000),
                ("Low Tide", 1000, 2000),
                ("Ebbe & Flut", 2000, 3000),
            ],
        );
        let chapters = read(File::open(&path).await.unwrap()).await.unwrap();
        assert_eq!(
            chapters
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            ["The Harbour", "Low Tide", "Ebbe & Flut"],
            "{name}"
        );
        for (index, chapter) in chapters.iter().enumerate() {
            assert!(
                (chapter.start - index as f64).abs() < 0.1,
                "{name} {chapter:?}"
            );
            assert!(
                (chapter.end - index as f64 - 1.0).abs() < 0.2,
                "{name} {chapter:?}"
            );
        }
        sample(&path, &[]);
        let plain = read(File::open(&path).await.unwrap()).await.unwrap();
        assert_eq!(plain, [], "{name}");
    }
    let broken = dir.path().join("broken.m4b");
    std::fs::write(&broken, "not media").unwrap();
    assert_eq!(read(File::open(&broken).await.unwrap()).await, Err(INVALID));
}

#[tokio::test]
#[ignore = "requires FFmpeg and TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn serves_chapters_and_the_next_episode() -> Result<(), sqlx::Error> {
    let dir = tempfile::tempdir().unwrap();
    let db = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&db)
        .await?;
    for name in [
        "root_folders",
        "authors",
        "books",
        "book_files",
        "tv_shows",
        "episodes",
        "episode_files",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} AS SELECT * FROM public.{name} WITH NO DATA"
        ))
        .execute(&db)
        .await?;
    }
    let id = Uuid::new_v4();
    let text = Uuid::new_v4();
    for statement in [
        "INSERT INTO authors(id,root_folder_id) VALUES ($1,$1)",
        "INSERT INTO books(id,author_id) VALUES ($1,$1)",
        "INSERT INTO book_files(id,book_id,relative_path) VALUES ($1,$1,'book.m4b')",
        "INSERT INTO tv_shows(id,title,poster_url) VALUES ($1,'Skyline','/poster.jpg')",
    ] {
        sqlx::query(statement).bind(id).execute(&db).await?;
    }
    sqlx::query("INSERT INTO root_folders(id,path) VALUES ($1,$2)")
        .bind(id)
        .bind(dir.path().to_str().unwrap())
        .execute(&db)
        .await?;
    sqlx::query("INSERT INTO book_files(id,book_id,relative_path) VALUES ($1,$2,'book.epub')")
        .bind(text)
        .bind(id)
        .execute(&db)
        .await?;
    let user = || {
        Extension(User {
            id: Uuid::nil(),
            full_name: None,
            email: "test@example.invalid".into(),
            is_admin: false,
        })
    };
    let chapters = |file: Uuid| {
        index(
            user(),
            State(db.clone()),
            Path(("audiobook".to_owned(), file)),
        )
    };
    let path = dir.path().join("book.m4b");
    sample(&path, &[("One", 0, 1500), ("Two", 1500, 3000)]);
    assert_eq!(chapters(id).await.unwrap().0.len(), 2);
    // A replaced file is read again, not answered from memory.
    sample(&path, &[("Only", 0, 3000)]);
    assert_eq!(chapters(id).await.unwrap().0[0].title, "Only");
    std::fs::write(dir.path().join("book.epub"), "text").unwrap();
    assert_eq!(chapters(text).await.err(), Some(StatusCode::NOT_FOUND));

    // Season 1 has a gap, and season 2 follows it.
    let mut files = HashMap::new();
    for (season, episode, title, versions) in [
        (0, 1, Some("Making of"), 1),
        (1, 1, Some("Pilot"), 1),
        (1, 2, Some("Missing"), 0),
        (1, 3, None, 2),
        (2, 1, Some("Return"), 1),
    ] {
        let episode_id = Uuid::new_v4();
        sqlx::query("INSERT INTO episodes(id,tv_show_id,season_number,episode_number,title,runtime) VALUES ($1,$2,$3,$4,$5,45)")
            .bind(episode_id).bind(id).bind(season).bind(episode).bind(title)
            .execute(&db).await?;
        for age in 0..versions {
            let file = Uuid::new_v4();
            sqlx::query("INSERT INTO episode_files(id,episode_id,tv_show_id,created_at) VALUES ($1,$2,$3,now()-$4*interval '1 day')")
                .bind(file).bind(episode_id).bind(id).bind(age)
                .execute(&db).await?;
            files.entry((season, episode)).or_insert(file);
        }
    }
    let after = |season, episode| next(user(), State(db.clone()), Path(files[&(season, episode)]));
    let third = after(1, 1).await.unwrap().0.unwrap();
    assert_eq!(
        third,
        json!({"id":files[&(1, 3)],"title":"Episode 3","show":"Skyline","season":"Season 1",
            "art":"/poster.jpg","duration":2700})
    );
    let second_season = after(1, 3).await.unwrap().0.unwrap();
    assert_eq!(second_season["title"], "Return");
    assert_eq!(second_season["season"], "Season 2");
    assert_eq!(after(2, 1).await.unwrap().0, None);
    assert_eq!(after(0, 1).await.unwrap().0, None);
    db.close().await;
    Ok(())
}
