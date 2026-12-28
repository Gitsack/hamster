use super::*;
use std::{fs, os::unix::fs::symlink};

struct Temp(PathBuf);
impl Temp {
    fn create() -> Self {
        let dir = std::env::temp_dir().join(format!("hamster-naming-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn patterns_and_metadata_are_distinct() {
    for kind in KINDS {
        kind.validate(kind.fields().2).unwrap();
    }
    for bad in [
        "../{movie_title}",
        "{year}/title",
        "{movie_title}\\a",
        "{unknown}",
        "{year",
        "title",
        "{year}}",
        "{year}\0",
    ] {
        assert!(Kind::Movies.validate(bad).is_err());
    }
    assert_eq!(
        pattern::render(
            "{movie_title} ({year})",
            &json!({"movie_title":"Part 1: A/B {year}","year":null})
        )
        .unwrap(),
        "Part 1- A-B {year}"
    );
    assert_eq!(pattern::render(Kind::Tv.fields().2,&json!({"season_number":0,"episode_number":3,"episode_title":"Pilot","show_title":"Orbit"})).unwrap(),"Orbit - S00E03 - Pilot");
}

#[test]
fn refuses_symlinks_and_traversal() {
    let dir = Temp::create();
    let root = &dir.0;
    fs::write(root.join("a.mkv"), b"original").unwrap();
    symlink("a.mkv", root.join("file")).unwrap();
    symlink(".", root.join("link")).unwrap();
    symlink("missing", root.join("dest")).unwrap();
    for path in ["link/a.mkv", "../a.mkv", "/a.mkv", "file", "./a.mkv"] {
        assert!(files::inspect(root, root, path, "b.mkv").is_err())
    }
    assert!(files::inspect(root, &root.join("link"), "a.mkv", "b.mkv").is_err());
    assert!(files::inspect(&root.join("elsewhere"), root, "a.mkv", "b.mkv").is_err());
    assert!(files::inspect(root, root, "a.mkv", "dest").is_err());
    assert!(files::inspect(root, root, "a.mkv", "../dest").is_err());
}

#[test]
fn late_collision_preserves_all_originals_and_destination() {
    let dir = Temp::create();
    let root = &dir.0;
    fs::write(root.join("a"), b"first").unwrap();
    fs::write(root.join("b"), b"second").unwrap();
    let pairs = vec![
        files::inspect(root, root, "a", "c").unwrap(),
        files::inspect(root, root, "b", "d").unwrap(),
    ];
    fs::write(root.join("d"), b"existing").unwrap();
    assert!(files::publish(pairs).is_err());
    assert_eq!(fs::read(root.join("a")).unwrap(), b"first");
    assert_eq!(fs::read(root.join("b")).unwrap(), b"second");
    assert!(!root.join("c").exists());
    assert_eq!(fs::read(root.join("d")).unwrap(), b"existing");
}

#[test]
fn cleanup_will_not_remove_a_replacement() {
    let dir = Temp::create();
    let root = &dir.0;
    fs::write(root.join("a"), b"original").unwrap();
    let pairs = files::publish(vec![files::inspect(root, root, "a", "b").unwrap()]).unwrap();
    assert_eq!(fs::read(root.join("a")).unwrap(), b"original");
    fs::remove_file(root.join("a")).unwrap();
    fs::write(root.join("a"), b"replacement").unwrap();
    assert_eq!(files::cleanup(pairs), ["a"]);
    assert_eq!(fs::read(root.join("a")).unwrap(), b"replacement");
    assert_eq!(fs::read(root.join("b")).unwrap(), b"original");
}

// The kernel stamps ctime from a clock that only advances once per tick, so an
// edit right after the preview used to keep the previewed ctime.
#[test]
fn detects_an_edit_right_after_the_preview() {
    let dir = Temp::create();
    let root = &dir.0;
    for i in 0..100 {
        let (old, new) = (format!("a{i}"), format!("b{i}"));
        fs::write(root.join(&old), b"original").unwrap();
        let pair = files::inspect(root, root, &old, &new).unwrap();
        fs::write(root.join(&old), b"modified").unwrap();
        assert!(files::publish(vec![pair]).is_err(), "edit {i} was missed");
        assert!(!root.join(&new).exists());
    }
}

#[test]
fn rejects_replaced_directory() {
    let dir = Temp::create();
    let root = &dir.0;
    fs::create_dir(root.join("media")).unwrap();
    fs::write(root.join("media/a"), b"original").unwrap();
    let pair = files::inspect(root, root, "media/a", "b").unwrap();
    fs::rename(root.join("media"), root.join("moved")).unwrap();
    symlink("moved", root.join("media")).unwrap();
    assert!(files::publish(vec![pair]).is_err());
    assert!(!root.join("moved/b").exists());
    assert!(root.join("moved/a").exists());
}

#[test]
fn ordinary_users_cannot_access_settings_or_confirm() {
    let viewer = User {
        id: Uuid::new_v4(),
        email: String::new(),
        full_name: None,
        is_admin: false,
    };
    for write in [true, false] {
        assert_eq!(access(&viewer, write).unwrap_err().0, StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn preview_confirm_and_replay() -> Result<(), sqlx::Error> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        return Ok(());
    };
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await?;
    let dir = Temp::create();
    let root = &dir.0;
    for table in [
        "root_folders",
        "movies",
        "movie_files",
        "tv_shows",
        "episodes",
        "episode_files",
        "artists",
        "albums",
        "tracks",
        "track_files",
        "authors",
        "books",
        "book_files",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {table} AS TABLE public.{table} WITH NO DATA"
        ))
        .execute(&pool)
        .await?;
    }
    sqlx::raw_sql("CREATE TEMP TABLE app_settings (LIKE public.app_settings INCLUDING DEFAULTS INCLUDING INDEXES);
        INSERT INTO app_settings(key,value,created_at) VALUES ('namingPatterns','{\"movies\":{\"movieFolder\":\"{movie_title}\"}}',now())").execute(&pool).await?;
    let saved = save_pattern(
        &pool,
        Change {
            kind: Kind::Movies,
            patterns: HashMap::from([("movieFile".into(), "{movie_title} ({year})".into())]),
        },
    )
    .await
    .unwrap();
    assert_eq!(saved.0["files"][0]["pattern"], "{movie_title} ({year})");
    let stored = stored(&mut *pool.acquire().await?).await.unwrap();
    assert_eq!(stored["movies"]["movieFolder"], "{movie_title}");
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO root_folders(id,path) VALUES($1,$2)")
        .bind(id)
        .bind(root.to_str().unwrap())
        .execute(&pool)
        .await?;
    for insert in [
        "movies(id,root_folder_id,title,year) VALUES($1,$1,'Arrival',2016)",
        "movie_files(id,movie_id,relative_path) VALUES($1,$1,'film.mkv')",
        "tv_shows(id,root_folder_id,title) VALUES($1,$1,'Orbit')",
        "episodes(id,tv_show_id,season_number,episode_number,title) VALUES($1,$1,1,3,'Pilot')",
        "episode_files(id,episode_id,tv_show_id,relative_path) VALUES($1,$1,$1,'clip.mp4')",
        "artists(id,root_folder_id) VALUES($1,$1)",
        "albums(id,artist_id) VALUES($1,$1)",
        "tracks(id,album_id,title,track_number) VALUES($1,$1,'Echo',7)",
        "track_files(id,track_id,album_id,relative_path) VALUES($1,$1,$1,'music.flac')",
        "authors(id,root_folder_id) VALUES($1,$1)",
        "books(id,author_id,title,release_date) VALUES($1,$1,'Novel','1990-01-01')",
        "book_files(id,book_id,relative_path) VALUES($1,$1,'read.epub')",
    ] {
        sqlx::query(&format!("INSERT INTO {insert}"))
            .bind(id)
            .execute(&pool)
            .await?;
    }
    for (kind, old, new) in [
        (Kind::Movies, "film.mkv", "Arrival (2016).mkv"),
        (Kind::Tv, "clip.mp4", "Orbit - S01E03 - Pilot.mp4"),
        (Kind::Music, "music.flac", "07 - Echo.flac"),
        (Kind::Books, "read.epub", "Novel (1990).epub"),
    ] {
        fs::write(root.join(old), b"original").unwrap();
        let run = |token| execute(pool.clone(), id, kind, id, root.clone(), token);
        let plan = run(None).await.unwrap().0;
        assert_eq!(plan["items"], json!([{"from":old,"to":new}]));
        assert!(!root.join(new).exists());
        let stale = serde_json::from_value(plan["token"].clone()).unwrap();
        fs::write(root.join(old), b"modified").unwrap();
        assert_eq!(run(Some(stale)).await.unwrap_err().0, StatusCode::CONFLICT);
        assert!(root.join(old).exists());
        let token = serde_json::from_value(run(None).await.unwrap().0["token"].clone()).unwrap();
        assert_eq!(run(Some(token)).await.unwrap().0["moved"], 1);
        assert!(run(Some(token)).await.is_err());
        assert_eq!(fs::read(root.join(new)).unwrap(), b"modified");
        assert!(!root.join(old).exists());
        assert_eq!(run(None).await.unwrap().0["items"], json!([]));
    }
    Ok(())
}
