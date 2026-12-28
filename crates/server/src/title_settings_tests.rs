use super::*;
use std::fs;
use std::sync::atomic::AtomicBool;

// Moves lock the file tables with NOWAIT. Run these tests one at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Fixture {
    _serial: tokio::sync::MutexGuard<'static, ()>,
    pool: PgPool,
    media: PathBuf,
    old: Uuid,
    new: Uuid,
    tv: Uuid,
    movie_profile: Uuid,
    tv_profile: Uuid,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.media);
    }
}

async fn fixture() -> Fixture {
    let serial = SERIAL.lock().await;
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(database, "hamster_smoke");
    let media = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("hamster-settings-{}", Uuid::new_v4()));
    fs::create_dir_all(media.join("movies")).unwrap();
    fs::create_dir_all(media.join("archive")).unwrap();
    fs::create_dir_all(media.join("tv")).unwrap();
    let [old, new, tv, movie_profile, tv_profile] = [(); 5].map(|_| Uuid::new_v4());
    for (id, path, kind) in [
        (old, "movies", "movies"),
        (new, "archive", "movies"),
        (tv, "tv", "tv"),
    ] {
        sqlx::query("INSERT INTO root_folders(id,name,path,media_type,created_at) VALUES($1,$2,$3,$4,now())")
            .bind(id)
            .bind(path)
            .bind(media.join(path).to_str())
            .bind(kind)
            .execute(&pool)
            .await
            .unwrap();
    }
    for (id, kind) in [(movie_profile, "movies"), (tv_profile, "tv")] {
        sqlx::query("INSERT INTO quality_profiles(id,name,cutoff,media_type,created_at) VALUES($1,'Test',0,$2,now())")
            .bind(id)
            .bind(kind)
            .execute(&pool)
            .await
            .unwrap();
    }
    Fixture {
        _serial: serial,
        pool,
        media,
        old,
        new,
        tv,
        movie_profile,
        tv_profile,
    }
}

impl Fixture {
    /// Remove every row this fixture created, so other suites see a clean library.
    async fn cleanup(&self, creators: &[Uuid]) {
        let roots = vec![self.old, self.new, self.tv];
        sqlx::query("DELETE FROM media_versions WHERE movie_id IN (SELECT id FROM movies WHERE root_folder_id=ANY($1))")
            .bind(&roots).execute(&self.pool).await.unwrap();
        for sql in [
            "DELETE FROM movies WHERE root_folder_id=ANY($1)",
            "DELETE FROM tv_shows WHERE root_folder_id=ANY($1)",
            "DELETE FROM artists WHERE id=ANY($1)",
            "DELETE FROM authors WHERE id=ANY($1)",
            "DELETE FROM root_folders WHERE id=ANY($1)",
            "DELETE FROM quality_profiles WHERE id=ANY($1)",
        ] {
            let ids = if sql.contains("artists") || sql.contains("authors") {
                creators.to_vec()
            } else if sql.contains("quality") {
                vec![self.movie_profile, self.tv_profile]
            } else {
                roots.clone()
            };
            sqlx::query(sql)
                .bind(ids)
                .execute(&self.pool)
                .await
                .unwrap();
        }
    }
}

/// A movie in the old folder with a file and a ready version on disk.
async fn movie(f: &Fixture, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO movies(id,title,root_folder_id,has_file,created_at) VALUES($1,$2,$3,true,now())")
        .bind(id)
        .bind(name)
        .bind(f.old)
        .execute(&f.pool)
        .await
        .unwrap();
    let dir = f.media.join("movies").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Film.mkv"), b"film").unwrap();
    fs::write(dir.join("Film - 720p.mp4"), b"copy").unwrap();
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,$2,4,now())")
        .bind(id)
        .bind(format!("{name}/Film.mkv"))
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO media_versions(movie_id,label,status,relative_path,size_bytes,created_at) VALUES($1,'720p','ready',$2,4,now())")
        .bind(id)
        .bind(format!("{name}/Film - 720p.mp4"))
        .execute(&f.pool)
        .await
        .unwrap();
    id
}

async fn root_of(f: &Fixture, id: Uuid) -> Option<Uuid> {
    sqlx::query_scalar("SELECT root_folder_id FROM movies WHERE id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

fn change(value: Value) -> Change {
    serde_json::from_value(value).unwrap()
}

fn status(reply: Reply) -> (StatusCode, Value) {
    match reply {
        Ok(Json(body)) => (StatusCode::OK, body),
        Err((code, Json(body))) => (code, body),
    }
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn validates_media_type_and_move_choice() {
    let f = fixture().await;
    let id = movie(&f, "Validation").await;
    let media = Some(f.media.clone());
    for body in [
        json!({"qualityProfileId": f.tv_profile}),
        json!({"rootFolderId": f.tv, "moveFiles": false}),
        json!({"qualityProfileId": Uuid::new_v4()}),
        json!({}),
    ] {
        let (code, _) = status(apply(&f.pool, Kind::Movie, id, change(body), media.clone()).await);
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // A folder change without an explicit choice must ask first.
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new})),
            media.clone(),
        )
        .await,
    );
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["needsMoveChoice"], true);
    // Unknown fields are refused rather than ignored.
    assert!(serde_json::from_value::<Change>(json!({"path": "/etc"})).is_err());
    // Moving needs write mode and a media root.
    let (code, _) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": true})),
            None,
        )
        .await,
    );
    assert_eq!(code, StatusCode::FORBIDDEN);
    let (code, _) = status(
        apply(
            &f.pool,
            Kind::Movie,
            Uuid::new_v4(),
            change(json!({"monitored": true})),
            None,
        )
        .await,
    );
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(root_of(&f, id).await, Some(f.old));

    // Profile and monitoring alone change only those columns.
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"qualityProfileId": f.movie_profile, "monitored": true})),
            None,
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["qualityProfileId"], json!(f.movie_profile));
    assert_eq!(body["monitored"], true);
    assert_eq!(body["rootFolderId"], json!(f.old));
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn keep_files_only_updates_the_folder() {
    let f = fixture().await;
    let id = movie(&f, "Keep").await;
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": false})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["moved"], 0);
    assert_eq!(root_of(&f, id).await, Some(f.new));
    assert!(f.media.join("movies/Keep/Film.mkv").exists());
    assert!(!f.media.join("archive/Keep").exists());
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn move_files_previews_then_moves_everything() {
    let f = fixture().await;
    let id = movie(&f, "Move").await;
    let (_, preview) =
        status(read(&f.pool, Kind::Movie, id, Some(f.new), Some(f.media.clone())).await);
    assert_eq!(preview["files"], 2);
    assert_eq!(preview["move"]["files"], 2, "{preview}");
    assert_eq!(preview["move"]["bytes"], 8);
    assert_eq!(preview["move"]["conflicts"], json!([]));

    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": true})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["moved"], 2);
    assert_eq!(body["kept"], json!([]));
    assert_eq!(root_of(&f, id).await, Some(f.new));
    // Relative paths now resolve under the new folder.
    let paths: Vec<(String, String)> = sqlx::query_as(
        "SELECT r.path,f.relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id
         JOIN root_folders r ON r.id=m.root_folder_id WHERE m.id=$1",
    )
    .bind(id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    let (root, rel) = &paths[0];
    assert_eq!(
        fs::read(std::path::Path::new(root).join(rel)).unwrap(),
        b"film"
    );
    assert_eq!(
        fs::read(f.media.join("archive/Move/Film - 720p.mp4")).unwrap(),
        b"copy"
    );
    assert!(!f.media.join("movies/Move").exists());
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn conflicts_move_nothing() {
    let f = fixture().await;
    let id = movie(&f, "Clash").await;
    fs::create_dir_all(f.media.join("archive/Clash")).unwrap();
    fs::write(f.media.join("archive/Clash/Film - 720p.mp4"), b"other").unwrap();
    let (_, preview) =
        status(read(&f.pool, Kind::Movie, id, Some(f.new), Some(f.media.clone())).await);
    assert_eq!(
        preview["move"]["conflicts"],
        json!(["Clash/Film - 720p.mp4"]),
        "{preview}"
    );
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": true, "monitored": true})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::CONFLICT);
    assert_eq!(
        body["conflicts"],
        json!(["Clash/Film - 720p.mp4"]),
        "{body}"
    );
    assert_eq!(root_of(&f, id).await, Some(f.old));
    let monitored: bool = sqlx::query_scalar("SELECT monitored FROM movies WHERE id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(!monitored, "nothing else changes either");
    assert!(f.media.join("movies/Clash/Film.mkv").exists());
    assert!(!f.media.join("archive/Clash/Film.mkv").exists());
    assert_eq!(
        fs::read(f.media.join("archive/Clash/Film - 720p.mp4")).unwrap(),
        b"other"
    );

    // A file another title also uses is never moved away from it.
    let other = movie(&f, "Shared").await;
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'Shared/Film.mkv',4,now())")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    fs::remove_file(f.media.join("archive/Clash/Film - 720p.mp4")).unwrap();
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": true})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["conflicts"], json!(["Shared/Film.mkv"]));
    assert!(f.media.join("movies/Shared/Film.mkv").exists());
    assert_eq!(root_of(&f, other).await, Some(f.old));
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn creators_and_shows_list_their_files() {
    let f = fixture().await;
    let [show, season, episode, artist, album, author, book] = [(); 7].map(|_| Uuid::new_v4());
    sqlx::raw_sql(&format!(
        "INSERT INTO tv_shows(id,title,root_folder_id,created_at) VALUES('{show}','Show','{tv}',now());
         INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES('{season}','{show}',1,now());
         INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,title,created_at) VALUES('{episode}','{show}','{season}',1,1,'Pilot',now());
         INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at) VALUES('{episode}','{show}','Show/S01E01.mkv',5,now());
         INSERT INTO artists(id,name,created_at) VALUES('{artist}','Band',now());
         INSERT INTO albums(id,artist_id,title,created_at) VALUES('{album}','{artist}','Record',now());
         INSERT INTO track_files(album_id,relative_path,size_bytes,created_at) VALUES('{album}','Band/Record/01.flac',6,now());
         INSERT INTO authors(id,name,created_at) VALUES('{author}','Writer',now());
         INSERT INTO books(id,author_id,title,created_at) VALUES('{book}','{author}','Novel',now());
         INSERT INTO book_files(book_id,relative_path,size_bytes,created_at) VALUES('{book}','Writer/Novel.epub',7,now());",
        tv = f.tv
    ))
    .execute(&f.pool)
    .await
    .unwrap();
    for (kind, id, bytes, media) in [
        (Kind::Show, show, 5, "tv"),
        (Kind::Artist, artist, 6, "music"),
        (Kind::Author, author, 7, "books"),
    ] {
        let (code, body) = status(read(&f.pool, kind, id, None, None).await);
        assert_eq!(code, StatusCode::OK, "{body}");
        assert_eq!(
            (body["files"].clone(), body["bytes"].clone()),
            (json!(1), json!(bytes))
        );
        assert_eq!(body["mediaType"], media);
    }
    // A movie folder is not a TV folder.
    let (code, _) = status(
        apply(
            &f.pool,
            Kind::Show,
            show,
            change(json!({"rootFolderId": f.old, "moveFiles": false})),
            None,
        )
        .await,
    );
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    // Creators keep monitored_at in step with monitoring.
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Author,
            author,
            change(json!({"monitored": true})),
            None,
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    let since: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT monitored_at FROM authors WHERE id=$1")
            .bind(author)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(since.is_some());
    f.cleanup(&[artist, author]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn offline_folders_refuse_moves_up_front() {
    let f = fixture().await;
    let id = movie(&f, "Away").await;
    let media = Some(f.media.clone());
    let attempt = || {
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": true})),
            media.clone(),
        )
    };

    // The NAS is away: its mount point is empty although files are registered.
    let away = f.media.join("parked");
    fs::rename(f.media.join("movies/Away"), &away).unwrap();
    let (_, preview) = status(read(&f.pool, Kind::Movie, id, Some(f.new), media.clone()).await);
    let reason = preview["move"]["unavailable"].as_str().unwrap_or_default();
    assert!(
        reason.contains("current library folder") && reason.contains("not mounted"),
        "{preview}"
    );
    let (code, body) = status(attempt().await);
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(root_of(&f, id).await, Some(f.old));
    assert_eq!(fs::read_dir(f.media.join("archive")).unwrap().count(), 0);
    fs::rename(&away, f.media.join("movies/Away")).unwrap();

    // The new folder is missing or unreadable.
    fs::rename(f.media.join("archive"), &away).unwrap();
    let (_, preview) = status(read(&f.pool, Kind::Movie, id, Some(f.new), media.clone()).await);
    let reason = preview["move"]["unavailable"].as_str().unwrap_or_default();
    assert!(reason.contains("new library folder"), "{preview}");
    let (code, body) = status(attempt().await);
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(root_of(&f, id).await, Some(f.old));
    assert!(f.media.join("movies/Away/Film.mkv").exists());
    assert!(!f.media.join("archive").exists());
    fs::rename(&away, f.media.join("archive")).unwrap();

    // Both back: the same move goes through, on one device without a copy.
    let (_, preview) = status(read(&f.pool, Kind::Movie, id, Some(f.new), media.clone()).await);
    assert_eq!(preview["move"]["copy"], false, "{preview}");
    assert!(preview["move"]["unavailable"].is_null(), "{preview}");
    let (code, body) = status(attempt().await);
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(f.media.join("archive/Away/Film.mkv").exists());
    f.cleanup(&[]).await;
}

/// Hold the row locks an import takes on a title and its root folder.
async fn import_lock(f: &Fixture, movie: Uuid) -> sqlx::Transaction<'static, sqlx::Postgres> {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query(
        "SELECT i.id FROM movies i JOIN root_folders r ON r.id=i.root_folder_id
         WHERE i.id=$1 FOR UPDATE OF i,r",
    )
    .bind(movie)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx
}

fn spawn_move(f: &Fixture, id: Uuid) -> tokio::task::JoinHandle<(StatusCode, Value)> {
    let (pool, media, new) = (f.pool.clone(), f.media.clone(), f.new);
    tokio::spawn(async move {
        status(
            apply(
                &pool,
                Kind::Movie,
                id,
                change(json!({"rootFolderId": new, "moveFiles": true})),
                Some(media),
            )
            .await,
        )
    })
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn an_import_into_the_new_folder_during_a_move_does_not_deadlock() {
    let f = fixture().await;
    let id = movie(&f, "Busy").await;
    let other = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO movies(id,title,root_folder_id,created_at) VALUES($1,'Other',$2,now())",
    )
    .bind(other)
    .bind(f.new)
    .execute(&f.pool)
    .await
    .unwrap();
    // An import into the new folder holds its root folder row…
    let mut import = import_lock(&f, other).await;
    let moving = spawn_move(&f, id);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    // …then writes its file record while the move waits.
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'Other/Other.mkv',1,now())")
        .bind(other)
        .execute(&mut *import)
        .await
        .expect("the import must not deadlock with the move");
    import.commit().await.unwrap();
    let (code, body) = moving.await.unwrap();
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["moved"], 2);
    assert_eq!(root_of(&f, id).await, Some(f.new));
    assert!(f.media.join("archive/Busy/Film.mkv").exists());
    assert!(!f.media.join("movies/Busy").exists());
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn files_that_change_during_a_move_cancel_it() {
    let f = fixture().await;
    let id = movie(&f, "Changing").await;
    // An import into this title starts while its files are being copied.
    let mut import = import_lock(&f, id).await;
    let moving = spawn_move(&f, id);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    fs::write(f.media.join("movies/Changing/Film.srt"), b"subs").unwrap();
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'Changing/Film.srt',4,now())")
        .bind(id)
        .execute(&mut *import)
        .await
        .unwrap();
    import.commit().await.unwrap();
    let (code, body) = moving.await.unwrap();
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    // Nothing changed: the new subtitle still resolves in the old folder.
    assert_eq!(root_of(&f, id).await, Some(f.old));
    for name in ["Film.mkv", "Film - 720p.mp4", "Film.srt"] {
        assert!(
            f.media.join("movies/Changing").join(name).exists(),
            "{name}"
        );
    }
    assert!(!f.media.join("archive/Changing").exists());
    f.cleanup(&[]).await;
}

/// A move whose storage call hangs and only returns long after the stall
/// limit. Kernel calls cannot be cancelled, so it ignores the cancel flag.
fn stuck(plan: &relocate::Plan, _: relocate::Control) -> std::io::Result<relocate::Placement> {
    std::thread::sleep(std::time::Duration::from_millis(800));
    let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
    relocate::place_watched(
        plan,
        relocate::Control {
            progress: &progress,
            cancel: &cancel,
        },
    )
}

/// Like `stuck`, but it hangs after placing every file, for example in the
/// final sync, so the new names exist while the move is abandoned.
fn stuck_after_placing(
    plan: &relocate::Plan,
    _: relocate::Control,
) -> std::io::Result<relocate::Placement> {
    let (progress, cancel) = (AtomicU64::new(0), AtomicBool::new(false));
    let placed = relocate::place_watched(
        plan,
        relocate::Control {
            progress: &progress,
            cancel: &cancel,
        },
    );
    std::thread::sleep(std::time::Duration::from_millis(800));
    placed
}

/// Set when `waits_for_cancel` returns.
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Slow storage that does stop once the move is cancelled.
fn waits_for_cancel(
    plan: &relocate::Plan,
    control: relocate::Control,
) -> std::io::Result<relocate::Placement> {
    for _ in 0..100 {
        if control.cancel.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let result = relocate::place_watched(plan, control);
    STOPPED.store(true, Ordering::Relaxed);
    result
}

fn slow_but_moving(
    plan: &relocate::Plan,
    control: relocate::Control,
) -> std::io::Result<relocate::Placement> {
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        control.progress.fetch_add(1, Ordering::Relaxed);
    }
    relocate::place_watched(plan, control)
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn stalled_storage_ends_the_move_and_removes_what_it_placed() {
    let f = fixture().await;
    let id = movie(&f, "Stalled").await;
    let request = || change(json!({"rootFolderId": f.new, "moveFiles": true}));
    let short = std::time::Duration::from_millis(150);
    let (code, body) = status(
        apply_with(
            &f.pool,
            Kind::Movie,
            id,
            request(),
            Some(f.media.clone()),
            short,
            stuck,
        )
        .await,
    );
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(root_of(&f, id).await, Some(f.old));
    // Once the stuck call returns, what it placed is removed again.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert!(!f.media.join("archive/Stalled").exists());
    assert!(f.media.join("movies/Stalled/Film.mkv").exists());

    // A slow move that keeps making progress is not cut off.
    let (code, body) = status(
        apply_with(
            &f.pool,
            Kind::Movie,
            id,
            request(),
            Some(f.media.clone()),
            short,
            slow_but_moving,
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    assert!(f.media.join("archive/Stalled/Film.mkv").exists());
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn moving_an_artist_takes_the_album_covers_along() {
    let f = fixture().await;
    let [from, to, artist, album] = [(); 4].map(|_| Uuid::new_v4());
    for (id, name) in [(from, "music"), (to, "music-archive")] {
        fs::create_dir_all(f.media.join(name)).unwrap();
        sqlx::query("INSERT INTO root_folders(id,name,path,media_type,created_at) VALUES($1,$2,$3,'music',now())")
            .bind(id)
            .bind(name)
            .bind(f.media.join(name).to_str())
            .execute(&f.pool)
            .await
            .unwrap();
    }
    sqlx::raw_sql(&format!(
        "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES('{artist}','Band','{from}',now());
         INSERT INTO albums(id,artist_id,title,created_at) VALUES('{album}','{artist}','Record',now());
         INSERT INTO track_files(album_id,relative_path,size_bytes,created_at) VALUES('{album}','Band/Record/01.flac',5,now());"
    ))
    .execute(&f.pool)
    .await
    .unwrap();
    let record = f.media.join("music/Band/Record");
    fs::create_dir_all(&record).unwrap();
    fs::write(record.join("01.flac"), b"track").unwrap();
    fs::write(record.join("folder.jpg"), b"cover").unwrap();
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Artist,
            artist,
            change(json!({"rootFolderId": to, "moveFiles": true})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    let moved = f.media.join("music-archive/Band/Record");
    assert_eq!(fs::read(moved.join("01.flac")).unwrap(), b"track");
    assert_eq!(fs::read(moved.join("folder.jpg")).unwrap(), b"cover");
    assert!(!f.media.join("music/Band").exists());
    sqlx::query("DELETE FROM artists WHERE id=$1")
        .bind(artist)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM root_folders WHERE id=ANY($1)")
        .bind(vec![from, to])
        .execute(&f.pool)
        .await
        .unwrap();
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_retry_after_a_stall_waits_until_the_abandoned_move_is_undone() {
    let f = fixture().await;
    let id = movie(&f, "Retry").await;
    let request = || change(json!({"rootFolderId": f.new, "moveFiles": true}));
    let short = std::time::Duration::from_millis(150);
    let (code, body) = status(
        apply_with(
            &f.pool,
            Kind::Movie,
            id,
            request(),
            Some(f.media.clone()),
            short,
            stuck_after_placing,
        )
        .await,
    );
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    // The abandoned move's hard links are in place. A retry must not adopt
    // them, or the abandoned move's rollback would remove the only names.
    let (code, body) =
        status(apply(&f.pool, Kind::Movie, id, request(), Some(f.media.clone())).await);
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert!(f.media.join("movies/Retry/Film.mkv").exists());
    assert!(!f.media.join("archive/Retry").exists());
    // Once the abandoned move is undone, the retry goes through.
    let (code, body) =
        status(apply(&f.pool, Kind::Movie, id, request(), Some(f.media.clone())).await);
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        fs::read(f.media.join("archive/Retry/Film.mkv")).unwrap(),
        b"film"
    );
    assert!(!f.media.join("movies/Retry").exists());
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn overlapping_moves_of_one_title_run_one_at_a_time() {
    let f = fixture().await;
    let id = movie(&f, "Twice").await;
    let first = {
        let (pool, media, new) = (f.pool.clone(), f.media.clone(), f.new);
        tokio::spawn(async move {
            status(
                apply_with(
                    &pool,
                    Kind::Movie,
                    id,
                    change(json!({"rootFolderId": new, "moveFiles": true})),
                    Some(media),
                    std::time::Duration::from_secs(5),
                    slow_but_moving,
                )
                .await,
            )
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    for moving in [true, false] {
        let (code, body) = status(
            apply(
                &f.pool,
                Kind::Movie,
                id,
                change(json!({"rootFolderId": f.new, "moveFiles": moving})),
                Some(f.media.clone()),
            )
            .await,
        );
        assert_eq!(code, StatusCode::CONFLICT, "{body}");
    }
    let (code, body) = first.await.unwrap();
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        fs::read(f.media.join("archive/Twice/Film.mkv")).unwrap(),
        b"film"
    );
    assert_eq!(root_of(&f, id).await, Some(f.new));
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_file_another_title_starts_using_during_the_copy_cancels_the_move() {
    let f = fixture().await;
    let id = movie(&f, "Taken").await;
    let other = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO movies(id,title,root_folder_id,created_at) VALUES($1,'Other',$2,now())",
    )
    .bind(other)
    .bind(f.old)
    .execute(&f.pool)
    .await
    .unwrap();
    // While the files are copied, an import links one of them to another title.
    let mut import = import_lock(&f, other).await;
    let moving = spawn_move(&f, id);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'Taken/Film.mkv',4,now())")
        .bind(other)
        .execute(&mut *import)
        .await
        .unwrap();
    import.commit().await.unwrap();
    let (code, body) = moving.await.unwrap();
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["conflicts"], json!(["Taken/Film.mkv"]));
    assert_eq!(root_of(&f, id).await, Some(f.old));
    assert_eq!(
        fs::read(f.media.join("movies/Taken/Film.mkv")).unwrap(),
        b"film"
    );
    assert!(!f.media.join("archive/Taken").exists());
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_cancelled_move_stops_and_frees_the_title_at_once() {
    let f = fixture().await;
    let id = movie(&f, "Cancel").await;
    let request = || change(json!({"rootFolderId": f.new, "moveFiles": true}));
    let (code, body) = status(
        apply_with(
            &f.pool,
            Kind::Movie,
            id,
            request(),
            Some(f.media.clone()),
            std::time::Duration::from_millis(150),
            waits_for_cancel,
        )
        .await,
    );
    assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    // The abandoned move stops at once instead of copying every remaining
    // file, places nothing and releases the title.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(
        STOPPED.load(Ordering::Relaxed),
        "the abandoned move kept going"
    );
    assert!(!f.media.join("archive/Cancel").exists());
    let (code, body) =
        status(apply(&f.pool, Kind::Movie, id, request(), Some(f.media.clone())).await);
    assert_eq!(code, StatusCode::OK, "{body}");
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_cover_another_artist_still_shows_stays_put() {
    let f = fixture().await;
    let [from, to, artist, band, album, other_album] = [(); 6].map(|_| Uuid::new_v4());
    for (id, name) in [(from, "music"), (to, "music-archive")] {
        fs::create_dir_all(f.media.join(name)).unwrap();
        sqlx::query("INSERT INTO root_folders(id,name,path,media_type,created_at) VALUES($1,$2,$3,'music',now())")
            .bind(id)
            .bind(name)
            .bind(f.media.join(name).to_str())
            .execute(&f.pool)
            .await
            .unwrap();
    }
    // A compilation folder holds tracks of two artists and one cover.
    sqlx::raw_sql(&format!(
        "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES('{artist}','Singer','{from}',now()),('{band}','Band','{from}',now());
         INSERT INTO albums(id,artist_id,title,created_at) VALUES('{album}','{artist}','Hits',now()),('{other_album}','{band}','Hits',now());
         INSERT INTO track_files(album_id,relative_path,size_bytes,created_at) VALUES('{album}','Hits/01.flac',3,now()),('{other_album}','Hits/02.flac',3,now());"
    ))
    .execute(&f.pool)
    .await
    .unwrap();
    let hits = f.media.join("music/Hits");
    fs::create_dir_all(&hits).unwrap();
    fs::write(hits.join("01.flac"), b"one").unwrap();
    fs::write(hits.join("02.flac"), b"two").unwrap();
    fs::write(hits.join("folder.jpg"), b"cover").unwrap();
    let (_, preview) = status(
        read(
            &f.pool,
            Kind::Artist,
            artist,
            Some(to),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(preview["move"]["files"], 1, "{preview}");
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Artist,
            artist,
            change(json!({"rootFolderId": to, "moveFiles": true})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        fs::read(f.media.join("music-archive/Hits/01.flac")).unwrap(),
        b"one"
    );
    assert_eq!(fs::read(hits.join("folder.jpg")).unwrap(), b"cover");
    assert_eq!(fs::read(hits.join("02.flac")).unwrap(), b"two");
    assert!(!f.media.join("music-archive/Hits/folder.jpg").exists());
    sqlx::query("DELETE FROM artists WHERE id=ANY($1)")
        .bind(vec![artist, band])
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM root_folders WHERE id=ANY($1)")
        .bind(vec![from, to])
        .execute(&f.pool)
        .await
        .unwrap();
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn copies_kept_by_a_failed_move_are_reported() {
    let f = fixture().await;
    let id = movie(&f, "Renamed").await;
    // A file is renamed while the move copies, as an import or tool might.
    let mut import = import_lock(&f, id).await;
    let moving = spawn_move(&f, id);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let dir = f.media.join("movies/Renamed");
    fs::rename(dir.join("Film.mkv"), dir.join("Feature.mkv")).unwrap();
    sqlx::query("UPDATE movie_files SET relative_path='Renamed/Feature.mkv' WHERE movie_id=$1")
        .bind(id)
        .execute(&mut *import)
        .await
        .unwrap();
    import.commit().await.unwrap();
    let (code, body) = moving.await.unwrap();
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    // The copy of the renamed file is the only one under its old name: kept, and said so.
    assert_eq!(body["kept"], json!(["Renamed/Film.mkv"]), "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("keeps 1 file"),
        "{body}"
    );
    assert_eq!(
        fs::read(f.media.join("archive/Renamed/Film.mkv")).unwrap(),
        b"film"
    );
    assert_eq!(root_of(&f, id).await, Some(f.old));
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_file_imported_again_under_the_same_name_during_the_copy_cancels_the_move() {
    let f = fixture().await;
    let id = movie(&f, "Again").await;
    let mut import = import_lock(&f, id).await;
    let moving = spawn_move(&f, id);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    // Deleted and imported again: same path, new record, new content.
    fs::remove_file(f.media.join("movies/Again/Film.mkv")).unwrap();
    fs::write(f.media.join("movies/Again/Film.mkv"), b"new film").unwrap();
    sqlx::raw_sql(&format!(
        "DELETE FROM movie_files WHERE movie_id='{id}' AND relative_path='Again/Film.mkv';
         INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES('{id}','Again/Film.mkv',8,now());"
    ))
    .execute(&mut *import)
    .await
    .unwrap();
    import.commit().await.unwrap();
    let (code, body) = moving.await.unwrap();
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(root_of(&f, id).await, Some(f.old));
    assert_eq!(
        fs::read(f.media.join("movies/Again/Film.mkv")).unwrap(),
        b"new film"
    );
    // The copy holds the deleted file's content, the last there is: kept and reported.
    assert_eq!(body["kept"], json!(["Again/Film.mkv"]), "{body}");
    assert_eq!(
        fs::read(f.media.join("archive/Again/Film.mkv")).unwrap(),
        b"film"
    );
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_library_folder_path_changed_during_the_copy_cancels_the_move() {
    let f = fixture().await;
    let id = movie(&f, "Repointed").await;
    let moving = {
        let (pool, media, new) = (f.pool.clone(), f.media.clone(), f.new);
        tokio::spawn(async move {
            status(
                apply_with(
                    &pool,
                    Kind::Movie,
                    id,
                    change(json!({"rootFolderId": new, "moveFiles": true})),
                    Some(media),
                    std::time::Duration::from_secs(5),
                    slow_but_moving,
                )
                .await,
            )
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    // Admins are refused now. The database could still be changed by hand.
    assert!(hamster_storage::moving::root_busy(f.new));
    fs::create_dir_all(f.media.join("archive2")).unwrap();
    sqlx::query("UPDATE root_folders SET path=$2 WHERE id=$1")
        .bind(f.new)
        .bind(f.media.join("archive2").to_str())
        .execute(&f.pool)
        .await
        .unwrap();
    let (code, body) = moving.await.unwrap();
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(root_of(&f, id).await, Some(f.old));
    assert_eq!(
        fs::read(f.media.join("movies/Repointed/Film.mkv")).unwrap(),
        b"film"
    );
    assert!(!f.media.join("archive/Repointed").exists());
    assert!(!hamster_storage::moving::root_busy(f.new));
    f.cleanup(&[]).await;
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_users_copy_in_the_new_folder_blocks_the_move() {
    let f = fixture().await;
    let id = movie(&f, "Mine").await;
    // The user's own copy of the film, identical down to the modification time.
    let (from, to) = (
        f.media.join("movies/Mine/Film.mkv"),
        f.media.join("archive/Mine/Film.mkv"),
    );
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(&from, &to).unwrap();
    let modified = fs::metadata(&from).unwrap().modified().unwrap();
    fs::File::options()
        .write(true)
        .open(&to)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let (_, preview) =
        status(read(&f.pool, Kind::Movie, id, Some(f.new), Some(f.media.clone())).await);
    assert_eq!(
        preview["move"]["conflicts"],
        json!(["Mine/Film.mkv"]),
        "{preview}"
    );
    assert!(preview["move"].get("resumed").is_none(), "{preview}");
    let (code, body) = status(
        apply(
            &f.pool,
            Kind::Movie,
            id,
            change(json!({"rootFolderId": f.new, "moveFiles": true})),
            Some(f.media.clone()),
        )
        .await,
    );
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("Mine/Film.mkv"),
        "{body}"
    );
    assert_eq!(root_of(&f, id).await, Some(f.old));
    assert_eq!(fs::read(&to).unwrap(), b"film");
    assert_eq!(fs::read(&from).unwrap(), b"film");
    assert!(!f.media.join("archive/Mine/Film - 720p.mp4").exists());
    f.cleanup(&[]).await;
}

#[test]
fn a_failed_move_reports_the_files_its_rollback_kept() {
    let partial = relocate::Partial {
        error: std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "Show/S01E02.mkv already exists in the new folder",
        ),
        kept: vec!["Show/S01E01.mkv".into()],
    };
    let (code, Json(body)) = disk(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        partial,
    ));
    assert_eq!(code, StatusCode::CONFLICT);
    assert_eq!(body["kept"], json!(["Show/S01E01.mkv"]));
    let error = body["error"].as_str().unwrap();
    assert!(
        error.contains("Show/S01E02.mkv") && error.contains("Show/S01E01.mkv"),
        "{error}"
    );
}
