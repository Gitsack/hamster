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

#[tokio::test]
async fn files_of_a_title_that_is_moving_cannot_be_renamed() {
    // Refused before any database work, so a lazy pool that never connects will do.
    let pool = sqlx::PgPool::connect_lazy("postgres://127.0.0.1:1/none").unwrap();
    let id = Uuid::new_v4();
    for (kind, owner) in [
        (Kind::Movies, "movies"),
        (Kind::Tv, "tv_shows"),
        (Kind::Music, "artists"),
        (Kind::Books, "authors"),
    ] {
        let moving = hamster_storage::moving::begin(owner, id).unwrap();
        let (status, Json(error)) = execute(
            pool.clone(),
            Uuid::new_v4(),
            kind,
            id,
            std::env::temp_dir(),
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT, "{owner} {error}");
        assert_eq!(error["error"], hamster_storage::moving::BUSY);
        drop(moving);
    }
}

mod relocate_tests {
    use super::Temp;
    use crate::relocate::{self, Status};
    use std::{fs, os::unix::fs::symlink, path::Path};

    fn setup() -> (Temp, std::path::PathBuf, std::path::PathBuf) {
        let dir = Temp::create();
        let (old, new) = (dir.0.join("movies"), dir.0.join("archive"));
        fs::create_dir_all(old.join("Film (2020)/Extras")).unwrap();
        fs::create_dir(&new).unwrap();
        fs::write(old.join("Film (2020)/Film.mkv"), b"film").unwrap();
        fs::write(old.join("Film (2020)/Extras/Trailer.mkv"), b"trailer").unwrap();
        (dir, old, new)
    }
    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|p| p.to_string()).collect()
    }
    const FILES: [&str; 2] = ["Film (2020)/Film.mkv", "Film (2020)/Extras/Trailer.mkv"];

    #[test]
    fn moves_files_keeping_relative_paths() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        assert_eq!(plan.count(Status::Move), 2);
        assert_eq!(plan.bytes(), 11);
        let placed = relocate::place(&plan).unwrap();
        // Until the database commits, both names exist.
        assert!(old.join(FILES[0]).exists() && new.join(FILES[0]).exists());
        assert_eq!(placed.len(), 2);
        assert!(relocate::cleanup(placed).is_empty());
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"trailer");
        // Emptied folders go, the old library folder stays.
        assert!(!old.join("Film (2020)").exists());
        assert!(old.exists());
    }

    #[test]
    fn conflict_moves_nothing() {
        let (dir, old, new) = setup();
        fs::create_dir(new.join("Film (2020)")).unwrap();
        fs::write(new.join(FILES[0]), b"other").unwrap();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        assert_eq!(plan.conflicts(), vec![FILES[0].to_string()]);
        assert_eq!(
            relocate::place(&plan).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"other");
        assert!(!new.join(FILES[1]).exists());
        assert!(old.join(FILES[0]).exists() && old.join(FILES[1]).exists());
    }

    #[test]
    fn failure_midway_rolls_back() {
        let (dir, old, new) = setup();
        fs::write(old.join("Film (2020)/Film.srt"), b"subs").unwrap();
        let list = paths(&[FILES[0], FILES[1], "Film (2020)/Film.srt"]);
        let plan = relocate::plan(&dir.0, &old, &new, &list).unwrap();
        assert!(relocate::place_failing_at(&plan, 2).is_err());
        assert_eq!(
            fs::read_dir(&new).unwrap().count(),
            0,
            "created folders removed"
        );
        for path in &list {
            assert!(old.join(path).exists());
        }

        // A destination that appears after the preview is never replaced.
        let plan = relocate::plan(&dir.0, &old, &new, &list).unwrap();
        fs::create_dir_all(new.join("Film (2020)/Extras")).unwrap();
        fs::write(new.join(FILES[1]), b"late").unwrap();
        assert_eq!(
            relocate::place(&plan).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert!(!new.join(FILES[0]).exists());
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"late");
        assert!(old.join(FILES[0]).exists());
    }

    #[test]
    fn statuses_and_unsafe_paths() {
        let (dir, old, new) = setup();
        fs::create_dir(new.join("Film (2020)")).unwrap();
        fs::write(new.join("Film (2020)/Moved.mkv"), b"moved").unwrap();
        fs::hard_link(old.join(FILES[0]), new.join(FILES[0])).unwrap();
        let list = paths(&[FILES[0], "Film (2020)/Moved.mkv", "Film (2020)/Gone.mkv"]);
        let plan = relocate::plan(&dir.0, &old, &new, &list).unwrap();
        let status: Vec<_> = plan.items.iter().map(|i| i.status).collect();
        // Anything already in the new folder blocks, even a hard link to the original.
        assert_eq!(
            status,
            [Status::Conflict, Status::Conflict, Status::Missing]
        );
        assert!(relocate::place(&plan).is_err());

        symlink(old.join(FILES[0]), old.join("Film (2020)/Link.mkv")).unwrap();
        symlink(old.join("Film (2020)"), old.join("Linked")).unwrap();
        for bad in [
            "Film (2020)/Link.mkv",
            "Linked/Film.mkv",
            "../movies/x.mkv",
            "/x.mkv",
            "a//b.mkv",
            ".hidden/a.mkv",
        ] {
            assert!(
                relocate::plan(&dir.0, &old, &new, &paths(&[bad])).is_err(),
                "{bad}"
            );
        }
        // Both folders must be distinct and below the media root.
        assert!(relocate::plan(&new, &old, &new, &paths(&FILES)).is_err());
        assert!(relocate::plan(&dir.0, &old, &old, &paths(&FILES)).is_err());
        assert!(relocate::plan(Path::new("/"), &old, &new, &paths(&FILES)).is_err());
    }

    #[test]
    fn copies_across_file_systems_without_replacing() {
        let (_dir, old, new) = setup();
        let source = old.join(FILES[0]);
        let modified = fs::metadata(&source).unwrap().modified().unwrap();
        let mut file = fs::File::open(&source).unwrap();
        let meta = file.metadata().unwrap();
        let target = fs::File::open(&new).unwrap();
        relocate::copy_for_test(&mut file, &meta, &target, "Film.mkv").unwrap();
        assert_eq!(fs::read(new.join("Film.mkv")).unwrap(), b"film");
        assert_eq!(
            fs::metadata(new.join("Film.mkv"))
                .unwrap()
                .modified()
                .unwrap(),
            modified
        );
        let mut file = fs::File::open(&source).unwrap();
        assert!(relocate::copy_for_test(&mut file, &meta, &target, "Film.mkv").is_err());
        assert_eq!(fs::read(new.join("Film.mkv")).unwrap(), b"film");
    }
    /// Hidden entries in a folder, such as staged copies.
    fn hidden(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with('.'))
            .collect()
    }

    #[test]
    fn refuses_a_cross_disk_copy_that_does_not_fit_before_touching_anything() {
        let (dir, old, new) = setup();
        let mut plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        // A temporary directory is one device, so hard links need no space.
        assert!(!plan.cross_device && plan.fits());
        plan.cross_device = true;
        plan.free = plan.bytes() + relocate::RESERVE - 1;
        assert!(!plan.fits());
        assert_eq!(
            relocate::place(&plan).unwrap_err().kind(),
            std::io::ErrorKind::StorageFull
        );
        assert_eq!(fs::read_dir(&new).unwrap().count(), 0, "nothing created");
        for path in FILES {
            assert!(old.join(path).exists());
        }
        plan.free += 1;
        assert!(plan.fits());
        assert_eq!(relocate::place(&plan).unwrap().len(), 2);
    }

    #[test]
    fn a_crash_during_a_copy_leaves_no_partial_file_under_the_real_name() {
        let (dir, old, new) = setup();
        let source = old.join(FILES[0]);
        let mut file = fs::File::open(&source).unwrap();
        let meta = file.metadata().unwrap();
        fs::create_dir(new.join("Film (2020)")).unwrap();
        let target = fs::File::open(new.join("Film (2020)")).unwrap();
        // The process dies after writing the copy, before giving it its name.
        let staged = relocate::stage_for_test(&mut file, &meta, &target).unwrap();
        assert!(staged.starts_with(".hamster-move-") && staged.ends_with(".part"));
        assert!(!new.join(FILES[0]).exists());
        assert_eq!(fs::read(&source).unwrap(), b"film");
        // After a restart the move is retried, not blocked by a conflict.
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        assert_eq!(plan.count(Status::Move), 2);
        assert!(relocate::cleanup(relocate::place(&plan).unwrap()).is_empty());
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        // A finished copy leaves no staged file behind.
        let mut file = fs::File::open(new.join(FILES[0])).unwrap();
        let meta = file.metadata().unwrap();
        relocate::copy_for_test(&mut file, &meta, &target, "Copy.mkv").unwrap();
        assert_eq!(hidden(&new.join("Film (2020)")), vec![staged]);
    }

    /// Mount `real` a second time at `at` for the rest of the test.
    struct Mount(std::path::PathBuf);
    impl Mount {
        fn new(at: &Path, real: &Path) -> Self {
            relocate::MOUNTS
                .lock()
                .unwrap()
                .push((at.to_owned(), real.to_owned()));
            Self(at.to_owned())
        }
    }
    impl Drop for Mount {
        fn drop(&mut self) {
            relocate::MOUNTS
                .lock()
                .unwrap()
                .retain(|(at, _)| at != &self.0);
        }
    }

    #[test]
    fn one_directory_mounted_twice_is_refused_and_keeps_the_only_copy() {
        let (dir, old, _new) = setup();
        // /media/films is a second mount of /media/movies.
        let films = dir.0.join("films");
        let _mount = Mount::new(&films, &old);
        let plan = relocate::plan(&dir.0, &old, &films, &paths(&FILES)).unwrap();
        assert!(plan.same_folder);
        let err = relocate::place(&plan).unwrap_err();
        assert!(relocate::is_same_folder(&err), "{err}");
        for path in FILES {
            assert!(old.join(path).exists(), "{path}");
        }
    }

    #[test]
    fn cleanup_never_unlinks_when_the_new_name_is_the_old_entry() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan).unwrap();
        // Between placing and cleanup the new folder turns out to be the old one.
        fs::remove_dir_all(&new).unwrap();
        let _mount = Mount::new(&new, &old);
        let mut kept = relocate::cleanup(placed);
        kept.sort();
        let mut all = paths(&FILES);
        all.sort();
        assert_eq!(kept, all);
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(old.join(FILES[1])).unwrap(), b"trailer");
    }

    #[test]
    fn a_restart_with_the_same_process_id_can_retry_a_staged_copy() {
        let (_dir, old, new) = setup();
        let source = old.join(FILES[0]);
        let mut file = fs::File::open(&source).unwrap();
        let meta = file.metadata().unwrap();
        let target = fs::File::open(&new).unwrap();
        let staged = relocate::stage_for_test(&mut file, &meta, &target).unwrap();
        let id = staged
            .strip_prefix(".hamster-move-")
            .and_then(|n| n.strip_suffix(".part"))
            .unwrap();
        assert!(uuid::Uuid::parse_str(id).is_ok(), "{staged}");
        // In a container the restarted server has the same process ID, so
        // leftovers named after it must not block the retry.
        let pid = std::process::id();
        for n in 0..256 {
            fs::write(new.join(format!(".hamster-move-{pid}-{n}.part")), b"").unwrap();
        }
        let mut file = fs::File::open(&source).unwrap();
        relocate::copy_for_test(&mut file, &meta, &target, "Film.mkv").unwrap();
        assert_eq!(fs::read(new.join("Film.mkv")).unwrap(), b"film");
    }

    #[test]
    fn covers_travel_with_the_tracks_without_blocking_the_move() {
        let (dir, old, new) = setup();
        fs::write(old.join("Film (2020)/folder.jpg"), b"cover").unwrap();
        fs::create_dir_all(new.join("Film (2020)/Extras")).unwrap();
        fs::write(old.join("Film (2020)/Extras/cover.jpg"), b"mine").unwrap();
        fs::write(new.join("Film (2020)/Extras/cover.jpg"), b"theirs").unwrap();
        let extras = relocate::Extras(paths(&[
            "Film (2020)/folder.jpg",
            "Film (2020)/cover.png",
            "Film (2020)/Extras/cover.jpg",
        ]));
        let plan = relocate::plan_with(&dir.0, &old, &new, &paths(&FILES), &extras).unwrap();
        // The missing and the conflicting cover are left out, not reported.
        assert_eq!(plan.count(Status::Move), 3);
        assert_eq!(plan.count(Status::Missing), 0);
        assert!(plan.conflicts().is_empty());
        assert!(relocate::cleanup(relocate::place(&plan).unwrap()).is_empty());
        assert_eq!(
            fs::read(new.join("Film (2020)/folder.jpg")).unwrap(),
            b"cover"
        );
        assert_eq!(
            fs::read(new.join("Film (2020)/Extras/cover.jpg")).unwrap(),
            b"theirs"
        );
        assert_eq!(
            fs::read(old.join("Film (2020)/Extras/cover.jpg")).unwrap(),
            b"mine"
        );
    }

    #[test]
    fn rollback_never_removes_the_last_name_left() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let abandoned = relocate::place(&plan).unwrap();
        // Something else removed the old names meanwhile.
        for path in FILES {
            fs::remove_file(old.join(path)).unwrap();
        }
        // Undoing the abandoned move must keep the new names, the only ones left.
        let mut kept = relocate::rollback(abandoned);
        kept.sort();
        let mut all = paths(&FILES);
        all.sort();
        assert_eq!(kept, all);
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"trailer");
    }

    #[test]
    fn hard_linked_files_and_symlinked_covers_do_not_block_a_move() {
        let (dir, old, new) = setup();
        let film = old.join("Film (2020)");
        // Two tracked names of one inode, and two covers sharing another.
        fs::hard_link(film.join("Film.mkv"), film.join("Film (copy).mkv")).unwrap();
        fs::write(film.join("folder.jpg"), b"cover").unwrap();
        fs::hard_link(film.join("folder.jpg"), film.join("cover.jpg")).unwrap();
        symlink("/etc/hostname", film.join("folder.png")).unwrap();
        let tracked = paths(&[FILES[0], FILES[1], "Film (2020)/Film (copy).mkv"]);
        let extras = relocate::Extras(paths(&[
            "Film (2020)/folder.jpg",
            "Film (2020)/cover.jpg",
            "Film (2020)/folder.png",
        ]));
        let plan = relocate::plan_with(&dir.0, &old, &new, &tracked, &extras).unwrap();
        // The symlinked cover is left out rather than failing the whole plan.
        assert_eq!(plan.count(Status::Move), 5);
        let placed = relocate::place(&plan).unwrap();
        assert_eq!(placed.len(), 5);
        assert!(relocate::cleanup(placed).is_empty());
        let moved = new.join("Film (2020)");
        assert_eq!(fs::read(moved.join("Film (copy).mkv")).unwrap(), b"film");
        assert_eq!(fs::read(moved.join("cover.jpg")).unwrap(), b"cover");
        assert!(!moved.join("folder.png").exists());
        assert!(fs::symlink_metadata(film.join("folder.png")).is_ok());
    }

    fn control<'a>(
        progress: &'a std::sync::atomic::AtomicU64,
        cancel: &'a std::sync::atomic::AtomicBool,
    ) -> relocate::Control<'a> {
        relocate::Control { progress, cancel }
    }

    #[test]
    fn a_cancelled_move_stops_before_the_next_file_and_undoes_itself() {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(true));
        let err = relocate::place_watched(&plan, control(&progress, &cancel)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(fs::read_dir(&new).unwrap().count(), 0);
        assert_eq!(progress.load(Ordering::Relaxed), 0);
        // A copy checks between chunks too and leaves no staged file behind.
        let mut file = fs::File::open(old.join(FILES[0])).unwrap();
        let meta = file.metadata().unwrap();
        let target = fs::File::open(&new).unwrap();
        let staged =
            relocate::stage_with_for_test(&mut file, &meta, &target, control(&progress, &cancel));
        assert_eq!(staged.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(hidden(&new), Vec::<String>::new());
        for path in FILES {
            assert!(old.join(path).exists());
        }
    }

    #[test]
    fn file_systems_without_hard_links_copy_then_remove_the_originals() {
        let (dir, old, new) = setup();
        relocate::NO_HARD_LINKS.set(true);
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan);
        relocate::NO_HARD_LINKS.set(false);
        let placed = placed.unwrap();
        // Copies are new inodes; the originals stay until the commit.
        let (a, b) = (
            fs::metadata(old.join(FILES[0])).unwrap(),
            fs::metadata(new.join(FILES[0])).unwrap(),
        );
        assert_ne!(
            std::os::unix::fs::MetadataExt::ino(&a),
            std::os::unix::fs::MetadataExt::ino(&b)
        );
        assert_eq!(a.modified().unwrap(), b.modified().unwrap());
        assert!(relocate::cleanup(placed).is_empty());
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"trailer");
        assert!(!old.join("Film (2020)").exists());
        assert_eq!(hidden(&new.join("Film (2020)")), Vec::<String>::new());
    }

    #[test]
    fn moves_across_devices_copy_for_real() {
        use std::os::unix::fs::MetadataExt;
        let (dir, old, _new) = setup();
        // /dev/shm is a separate tmpfs on Linux. Without one, nothing to test here.
        let shm = Path::new("/dev/shm");
        let Ok(meta) = fs::metadata(shm) else {
            eprintln!("no /dev/shm, skipped");
            return;
        };
        if meta.dev() == fs::metadata(&old).unwrap().dev() {
            eprintln!("/dev/shm is on the same device, skipped");
            return;
        }
        let real = shm.join(format!("hamster-relocate-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&real).unwrap();
        let other = dir.0.join("other-disk");
        let _mount = Mount::new(&other, &real);
        let mut plan = relocate::plan(&dir.0, &old, &other, &paths(&FILES)).unwrap();
        assert!(plan.cross_device);
        // A small /dev/shm cannot hold the usual reserve.
        plan.reserve = 0;
        let placed = relocate::place(&plan).unwrap();
        assert!(relocate::cleanup(placed).is_empty());
        let result = (
            fs::read(real.join(FILES[0])).unwrap(),
            fs::read(real.join(FILES[1])).unwrap(),
            old.join("Film (2020)").exists(),
        );
        fs::remove_dir_all(&real).unwrap();
        assert_eq!(result, (b"film".to_vec(), b"trailer".to_vec(), false));
    }

    /// The old folder is a pool that also shows the new folder, a member disk.
    struct Pool(std::path::PathBuf);
    impl Pool {
        fn new(pool: &Path, member: &Path) -> Self {
            relocate::POOLS
                .lock()
                .unwrap()
                .push((pool.to_owned(), member.to_owned()));
            Self(pool.to_owned())
        }
    }
    impl Drop for Pool {
        fn drop(&mut self) {
            relocate::POOLS
                .lock()
                .unwrap()
                .retain(|(p, _)| p != &self.0);
        }
    }

    /// Runs with hard links unavailable, as between a pool and its disks.
    fn without_hard_links<T>(f: impl FnOnce() -> T) -> T {
        relocate::NO_HARD_LINKS.set(true);
        let result = f();
        relocate::NO_HARD_LINKS.set(false);
        result
    }

    #[test]
    fn a_pool_and_one_of_its_disks_count_as_one_folder() {
        let (dir, old, new) = setup();
        // /media/pool/movies (mergerfs over d1 and d2) to /media/d2/movies.
        let _pool = Pool::new(&old, &new);
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        assert!(plan.same_folder, "the preview must already refuse");
        let err = without_hard_links(|| relocate::place(&plan)).unwrap_err();
        assert!(relocate::is_same_folder(&err), "{err}");
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(old.join(FILES[1])).unwrap(), b"trailer");
    }

    #[test]
    fn a_pool_that_appears_after_the_preview_is_caught_while_copying() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        assert!(!plan.same_folder);
        let _pool = Pool::new(&old, &new);
        let err = without_hard_links(|| relocate::place(&plan)).unwrap_err();
        assert!(relocate::is_same_folder(&err), "{err}");
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        // Rolled back: the folders it created are gone, staged copies too.
        assert!(!new.join("Film (2020)").exists());
    }

    /// Rewrite a file in place with the same size and a later modification time.
    fn edit(path: &Path, content: &[u8]) {
        fs::write(path, content).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(later)
            .unwrap();
    }

    #[test]
    fn an_original_edited_after_it_was_copied_is_kept() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = without_hard_links(|| relocate::place(&plan)).unwrap();
        // A tag editor rewrites the original before the move commits.
        edit(&old.join(FILES[0]), b"FILM");
        assert_eq!(relocate::cleanup(placed), vec![FILES[0].to_string()]);
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"FILM");
        assert!(!old.join(FILES[1]).exists());
    }

    #[test]
    fn an_edit_while_copying_cancels_the_move() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let source = old.join(FILES[0]);
        relocate::AFTER_COPY.set(Some(Box::new(move || edit(&source, b"FILM"))));
        let result = without_hard_links(|| relocate::place(&plan));
        relocate::AFTER_COPY.set(None);
        assert!(result.is_err());
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"FILM");
        assert!(!new.join(FILES[0]).exists());
        assert_eq!(hidden(&new), Vec::<String>::new());
    }

    #[test]
    fn a_failed_folder_sync_removes_the_new_name() {
        for copy in [false, true] {
            let (dir, old, new) = setup();
            let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
            relocate::FAIL_DIR_SYNC.set(true);
            relocate::NO_HARD_LINKS.set(copy);
            let result = relocate::place(&plan);
            relocate::FAIL_DIR_SYNC.set(false);
            relocate::NO_HARD_LINKS.set(false);
            assert!(result.is_err());
            // Nothing is left that would block the next attempt.
            assert!(!new.join(FILES[0]).exists(), "copy: {copy}");
            assert!(!new.join(FILES[1]).exists(), "copy: {copy}");
            assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
            let retry = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
            assert!(retry.conflicts().is_empty());
        }
    }

    #[test]
    fn copies_left_by_an_interrupted_move_block_the_retry_and_stay() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        // Copied, then the server restarts before committing.
        drop(without_hard_links(|| relocate::place(&plan)).unwrap());
        let retry = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let mut conflicts = retry.conflicts();
        conflicts.sort();
        let mut all = paths(&FILES);
        all.sort();
        assert_eq!(conflicts, all);
        let err = relocate::place(&retry).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert!(
            err.to_string().contains("already exists in the new folder"),
            "{err}"
        );
        // Nothing is reused or removed: both copies stay for the user to check.
        for path in FILES {
            assert!(old.join(path).exists() && new.join(path).exists(), "{path}");
        }
    }

    #[test]
    fn a_users_copy_in_the_new_folder_blocks_the_move_and_is_never_touched() {
        let (dir, old, new) = setup();
        // The user's own copy, identical down to size and modification time.
        view_of(&old.join(FILES[0]), &new.join(FILES[0]));
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        // Whatever happens next, a rollback must leave it alone.
        let result = relocate::place(&plan).map(relocate::rollback);
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        let err = result.unwrap_err();
        assert!(err.to_string().contains(FILES[0]), "{err}");
        assert!(!new.join(FILES[1]).exists());

        // The same when it appears while the move runs: the move refuses and
        // its rollback removes only what it created itself.
        fs::remove_file(new.join(FILES[0])).unwrap();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        fs::create_dir_all(new.join("Film (2020)/Extras")).unwrap();
        fs::write(new.join(FILES[1]), b"mine").unwrap();
        let err = relocate::place(&plan).unwrap_err();
        assert!(err.to_string().contains(FILES[1]), "{err}");
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"mine");
        assert!(!new.join(FILES[0]).exists());
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
    }

    #[test]
    fn a_move_never_deletes_files_it_did_not_write() {
        let (dir, old, new) = setup();
        // Another move's live probe and staged copy, and a stale one.
        let folder = new.join("Film (2020)");
        fs::create_dir(&folder).unwrap();
        let others = [
            ".hamster-probe-0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20.part",
            ".hamster-move-1b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20.part",
        ];
        for name in others {
            fs::write(folder.join(name), b"busy").unwrap();
        }
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = without_hard_links(|| relocate::place(&plan)).unwrap();
        assert!(relocate::cleanup(placed).is_empty());
        for name in others {
            assert_eq!(fs::read(folder.join(name)).unwrap(), b"busy", "{name}");
        }
    }

    #[test]
    fn every_new_folder_is_synced_in_its_parent() {
        let (dir, old, new) = setup();
        relocate::SYNCED.with_borrow_mut(Vec::clear);
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        relocate::place(&plan).unwrap();
        let synced = relocate::SYNCED.with_borrow(Clone::clone);
        for folder in [
            new.clone(),
            new.join("Film (2020)"),
            new.join("Film (2020)/Extras"),
        ] {
            assert!(synced.contains(&folder), "{folder:?} in {synced:?}");
        }
    }

    #[test]
    fn a_failed_sync_keeps_the_copy_when_the_original_is_gone() {
        let (dir, old, new) = setup();
        fs::create_dir_all(new.join("Film (2020)/Extras")).unwrap();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES[..1])).unwrap();
        // The original disappears while it is copied; then the folder sync fails.
        let original = old.join(FILES[0]);
        relocate::AFTER_COPY.set(Some(Box::new(move || fs::remove_file(&original).unwrap())));
        relocate::FAIL_DIR_SYNC.set(true);
        let result = without_hard_links(|| relocate::place(&plan));
        relocate::FAIL_DIR_SYNC.set(false);
        relocate::AFTER_COPY.set(None);
        let err = result.unwrap_err();
        assert_eq!(relocate::kept(&err), Some(FILES[0]), "{err}");
        // The copy is the only one left: it stays.
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
    }

    #[test]
    fn an_uncertain_visibility_check_refuses_the_move() {
        let (dir, old, new) = setup();
        // A share that answers "permission denied" proves nothing either way.
        relocate::STAT_ERROR.set(Some(rustix::io::Errno::ACCESS));
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES));
        relocate::STAT_ERROR.set(None);
        let plan = plan.unwrap();
        assert!(plan.same_folder);
        assert!(relocate::is_same_folder(
            &relocate::place(&plan).unwrap_err()
        ));
        assert!(!new.join("Film (2020)").exists());
    }

    #[test]
    fn where_no_replace_renames_are_rejected_originals_are_still_removed_safely() {
        // mergerfs and NFS reject renames that may not replace.
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan).unwrap();
        relocate::NO_NOREPLACE.set(true);
        let kept = relocate::cleanup(placed);
        relocate::NO_NOREPLACE.set(false);
        assert!(kept.is_empty(), "{kept:?}");
        assert!(!old.join("Film (2020)").exists());
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        // Undoing works there too.
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan).unwrap();
        relocate::NO_NOREPLACE.set(true);
        let kept = relocate::rollback(placed);
        relocate::NO_NOREPLACE.set(false);
        assert!(kept.is_empty(), "{kept:?}");
        assert!(!new.join("Film (2020)").exists());
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
    }

    /// Run `f` with no-replace renames rejected and these unlink errors queued.
    fn on_nfs<T>(errors: &[Option<bool>], f: impl FnOnce() -> T) -> T {
        relocate::NO_NOREPLACE.set(true);
        relocate::UNLINK_ERRORS.with_borrow_mut(|e| e.extend(errors.iter().copied()));
        let result = f();
        relocate::UNLINK_ERRORS.with_borrow_mut(|e| e.clear());
        relocate::NO_NOREPLACE.set(false);
        result
    }

    #[test]
    fn cleanup_survives_an_unlink_error_that_did_take_effect() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan).unwrap();
        // The unlink of each old name happens, but the reply says it failed.
        let kept = on_nfs(&[Some(true), Some(true)], || relocate::cleanup(placed));
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"trailer");
        assert!(!old.join("Film (2020)").exists());
    }

    #[test]
    fn cleanup_keeps_the_original_after_an_unlink_error_that_did_not_take_effect() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan).unwrap();
        let kept = on_nfs(&[Some(false), Some(false)], || relocate::cleanup(placed));
        assert_eq!(kept.len(), 2);
        for path in FILES {
            assert!(old.join(path).exists() && new.join(path).exists(), "{path}");
        }
        // The extra name the fallback made is gone again.
        assert_eq!(hidden(&old.join("Film (2020)")), Vec::<String>::new());
    }

    /// Clean up a move whose new folder turns out to be a view of the old one,
    /// so every original is set aside and then restored.
    fn restore_on_nfs(errors: &[Option<bool>]) -> (Temp, std::path::PathBuf, Vec<String>) {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = without_hard_links(|| relocate::place(&plan)).unwrap();
        let _pool = Pool::new(&new, &old);
        let kept = on_nfs(errors, || relocate::cleanup(placed));
        (dir, old, kept)
    }

    #[test]
    fn a_restore_keeps_the_real_name_after_an_unlink_error_that_did_not_take_effect() {
        // Set aside fine, then the restore's unlink of the hidden name fails.
        let (_dir, old, kept) = restore_on_nfs(&[None, Some(false), None, Some(false)]);
        assert_eq!(kept.len(), 2);
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(old.join(FILES[1])).unwrap(), b"trailer");
    }

    #[test]
    fn a_restore_keeps_the_real_name_after_an_unlink_error_that_did_take_effect() {
        let (_dir, old, kept) = restore_on_nfs(&[None, Some(true), None, Some(true)]);
        assert_eq!(kept.len(), 2);
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(old.join(FILES[1])).unwrap(), b"trailer");
        assert_eq!(hidden(&old.join("Film (2020)")), Vec::<String>::new());
    }

    #[test]
    fn a_move_that_fails_partway_reports_what_its_rollback_kept() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        // While the second file is copied, the first one's original disappears
        // and the user puts a file at the second one's name.
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let (seen, first, second) = (calls.clone(), old.join(FILES[0]), new.join(FILES[1]));
        relocate::AFTER_COPY.set(Some(Box::new(move || {
            seen.set(seen.get() + 1);
            if seen.get() == 2 {
                fs::remove_file(&first).unwrap();
                fs::write(&second, b"mine").unwrap();
            }
        })));
        let result = without_hard_links(|| relocate::place(&plan));
        relocate::AFTER_COPY.set(None);
        let err = result.unwrap_err();
        // Rollback could not remove the first copy, the only one left. Say so.
        let message = err.to_string();
        assert!(
            message.contains(FILES[1]) && message.contains(FILES[0]),
            "{message}"
        );
        assert_eq!(
            relocate::kept_after(&err),
            Some(&[FILES[0].to_string()][..])
        );
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[1])).unwrap(), b"mine");
    }

    #[test]
    fn without_a_safe_way_to_remove_them_the_originals_stay_and_are_reported() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = relocate::place(&plan).unwrap();
        relocate::NO_NOREPLACE.set(true);
        let kept = without_hard_links(|| relocate::cleanup(placed));
        relocate::NO_NOREPLACE.set(false);
        assert_eq!(kept.len(), 2);
        for path in FILES {
            assert!(old.join(path).exists() && new.join(path).exists(), "{path}");
        }
    }

    /// Another view's entry of the same file: a separate inode with the same
    /// size and modification time, as a FUSE pool or an overlay reports it.
    fn view_of(original: &Path, view: &Path) {
        fs::create_dir_all(view.parent().unwrap()).unwrap();
        fs::copy(original, view).unwrap();
        let modified = fs::metadata(original).unwrap().modified().unwrap();
        fs::File::options()
            .write(true)
            .open(view)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    /// Plan and place a move whose new folder already shows the files.
    fn refused(dir: &Path, old: &Path, new: &Path) {
        let result = relocate::plan(dir, old, new, &paths(&FILES))
            .and_then(|plan| relocate::place(&plan).map(relocate::cleanup));
        // Refused as one storage, or because the files already show there.
        let err = result.unwrap_err();
        assert!(
            relocate::is_same_folder(&err) || err.kind() == std::io::ErrorKind::AlreadyExists,
            "{err}"
        );
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(old.join(FILES[1])).unwrap(), b"trailer");
    }

    #[test]
    fn moving_from_a_disk_into_a_pool_that_contains_it_keeps_the_file() {
        let (dir, old, new) = setup();
        // /media/disk1/movies into /media/pool/movies, a mergerfs pool over
        // disk1 and disk2. A probe created in the pool lands on disk2.
        for path in FILES {
            view_of(&old.join(path), &new.join(path));
        }
        let _pool = Pool::new(&new, &old);
        refused(&dir.0, &old, &new);
    }

    #[test]
    fn moving_between_pools_that_share_a_disk_keeps_the_file() {
        let (dir, old, new) = setup();
        // /media/poolA/movies into /media/poolB/movies, both over disk X.
        let disk = dir.0.join("disk");
        for path in FILES {
            view_of(&old.join(path), &disk.join(path));
            view_of(&old.join(path), &new.join(path));
        }
        let _a = Pool::new(&old, &disk);
        let _b = Pool::new(&new, &disk);
        refused(&dir.0, &old, &new);
    }

    #[test]
    fn moving_from_an_overlay_lower_folder_into_its_merged_view_keeps_the_file() {
        let (dir, old, new) = setup();
        // overlayfs: the merged view shows the lower folder's files.
        for path in FILES {
            view_of(&old.join(path), &new.join(path));
        }
        let _overlay = Pool::new(&new, &old);
        refused(&dir.0, &old, &new);
    }

    #[test]
    fn a_new_folder_that_cannot_be_written_to_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, old, new) = setup();
        // A read-only second view of the same disk.
        for path in FILES {
            view_of(&old.join(path), &new.join(path));
        }
        let _view = Pool::new(&new, &old);
        let lock = |mode| {
            for folder in [
                new.clone(),
                new.join("Film (2020)"),
                new.join("Film (2020)/Extras"),
            ] {
                fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
            }
        };
        lock(0o555);
        if fs::write(new.join("probe"), b"").is_ok() {
            lock(0o755);
            eprintln!("running as root: permissions are not enforced, skipped");
            return;
        }
        let result = std::panic::catch_unwind(|| refused(&dir.0, &old, &new));
        lock(0o755);
        result.unwrap();
    }

    #[test]
    fn cleanup_restores_an_original_the_copy_turns_out_to_depend_on() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = without_hard_links(|| relocate::place(&plan)).unwrap();
        // Discovered only now: the new folder is a view of the old storage.
        let _pool = Pool::new(&new, &old);
        let mut kept = relocate::cleanup(placed);
        kept.sort();
        let mut all = paths(&FILES);
        all.sort();
        assert_eq!(kept, all);
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
        assert_eq!(hidden(&old.join("Film (2020)")), Vec::<String>::new());
    }

    #[test]
    fn rollback_keeps_a_new_name_the_original_turns_out_to_depend_on() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        let placed = without_hard_links(|| relocate::place(&plan)).unwrap();
        let _pool = Pool::new(&old, &new);
        assert_eq!(relocate::rollback(placed).len(), 2);
        assert_eq!(fs::read(old.join(FILES[0])).unwrap(), b"film");
        assert_eq!(fs::read(new.join(FILES[0])).unwrap(), b"film");
    }

    #[test]
    fn without_hard_links_a_copy_never_replaces_an_existing_name() {
        let (_dir, old, new) = setup();
        let source = old.join(FILES[0]);
        let mut file = fs::File::open(&source).unwrap();
        let meta = file.metadata().unwrap();
        let target = fs::File::open(&new).unwrap();
        fs::write(new.join("Film.mkv"), b"mine").unwrap();
        let result =
            without_hard_links(|| relocate::copy_for_test(&mut file, &meta, &target, "Film.mkv"));
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(new.join("Film.mkv")).unwrap(), b"mine");
        assert_eq!(hidden(&new), Vec::<String>::new());
    }

    #[test]
    fn a_crash_before_the_commit_keeps_both_copies_and_the_retry_refuses() {
        let (dir, old, new) = setup();
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        // Placed, then the process dies: no rollback, no cleanup, no commit.
        drop(relocate::place(&plan).unwrap());
        for path in FILES {
            assert!(old.join(path).exists(), "original kept: {path}");
            assert!(new.join(path).exists(), "copy kept: {path}");
        }
        // The new names are not adopted: the retry refuses and changes nothing.
        let plan = relocate::plan(&dir.0, &old, &new, &paths(&FILES)).unwrap();
        assert_eq!(plan.count(Status::Conflict), 2);
        assert!(relocate::place(&plan).is_err());
        for path in FILES {
            assert!(old.join(path).exists() && new.join(path).exists(), "{path}");
        }
    }
}
