use super::*;
use std::fs;
use tokio::process::Command;

fn sample() -> Profile {
    Profile {
        name: "Mobile".into(),
        label: "Mobile".into(),
        max_height: 480,
        quality: "small".into(),
        audio: "stereo".into(),
        subtitles: true,
        for_movies: Some(true),
        for_tv: Some(true),
    }
}
#[test]
fn rejects_path_components_and_dangerous_settings() {
    for label in ["../other", "a/b", "a\\b", "NUL.", "", "control\n"] {
        assert!(!encode::safe_label(label))
    }
    let mut profile = sample();
    assert!(profile.validate().is_ok());
    profile.max_height = 123;
    assert!(profile.validate().is_err());
    assert!(
        serde_json::from_value::<Make>(json!({"profileId":Uuid::new_v4(),"keepOnly":true}))
            .is_err()
    );
}

#[tokio::test]
async fn blocks_symlinks_and_preexisting_outputs() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let root = || dir.to_str().unwrap().to_owned();
    fs::write(dir.join("Source.mkv"), b"original").unwrap();
    fs::write(dir.join("Source - Mobile.mkv"), b"unrelated").unwrap();
    std::os::unix::fs::symlink(dir.join("Source.mkv"), dir.join("Link.mkv")).unwrap();
    for path in ["Link.mkv", "Source.mkv", "../Source.mkv", "/etc/passwd"] {
        assert!(encode::run(root(), path.into(), sample()).await.is_err());
    }
    assert_eq!(fs::read(dir.join("Source.mkv")).unwrap(), b"original");
    assert_eq!(
        fs::read(dir.join("Source - Mobile.mkv")).unwrap(),
        b"unrelated"
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database and FFmpeg 7+"]
async fn creates_and_plays_a_smaller_copy() -> Result<(), sqlx::Error> {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("Source.mkv");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=960x540:duration=1",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=1",
                "-c:v",
                "ffv1",
                "-threads",
                "1",
                "-c:a",
                "pcm_s16le"
            ])
            .arg(&source)
            .status()
            .await
            .unwrap()
            .success()
    );
    let original = fs::read(&source).unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql("SET search_path TO pg_temp,pg_catalog;
        CREATE TEMP TABLE tv_shows (LIKE public.tv_shows INCLUDING DEFAULTS);
        CREATE TEMP TABLE episodes (LIKE public.episodes INCLUDING DEFAULTS);
        CREATE TEMP TABLE episode_files (LIKE public.episode_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
        CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
        CREATE TEMP TABLE movie_files (LIKE public.movie_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE version_profiles (LIKE public.version_profiles INCLUDING DEFAULTS INCLUDING INDEXES);
        CREATE TEMP TABLE media_versions (LIKE public.media_versions INCLUDING DEFAULTS INCLUDING INDEXES);").execute(&pool).await?;
    sqlx::query("INSERT INTO root_folders(name,path,created_at) VALUES('Films',$1,now())")
        .bind(tmp.path().to_str().unwrap())
        .execute(&pool)
        .await?;
    let movie: Uuid = sqlx::query_scalar(
        "INSERT INTO movies(title,sort_title,root_folder_id,created_at)
        SELECT 'Source','Source',id,now() FROM root_folders RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'Source.mkv',$2,now())")
        .bind(movie).bind(original.len() as i64).execute(&pool).await?;
    let Json(p) = save(&pool, None, sample()).await.unwrap();
    let profile_id = serde_json::from_value(p["id"].clone()).unwrap();
    let Json(job) = start(State(pool.clone()), Path(movie), Json(Make { profile_id }))
        .await
        .unwrap();
    let permit = tokio::time::timeout(Duration::from_secs(30), ENCODER.acquire())
        .await
        .unwrap()
        .unwrap();
    drop(permit);
    let Json(rows) = list(State(pool.clone()), Path(movie)).await.unwrap();
    let copy = &rows["versions"][0];
    assert_eq!(copy["status"], "ready", "{copy}");
    assert_eq!(copy["path"], "Source - Mobile.mkv");
    assert_eq!(copy["id"], job["id"]);
    assert!(copy["size"].as_u64().unwrap() < original.len() as u64);
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
    assert!(
        start(State(pool.clone()), Path(movie), Json(Make { profile_id }))
            .await
            .is_err()
    );
    let id: Uuid = serde_json::from_value(copy["id"].clone()).unwrap();
    let response = download(
        State(pool.clone()),
        Path(id),
        Query(Options { play: true }),
        Method::GET,
        HeaderMap::new(),
    )
    .await
    .unwrap();
    assert_eq!(response.headers()["content-type"], "video/mp4");
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    assert!(
        queue::launch(pool.clone(), profile_id, queue::Scope::Movies, 11)
            .await
            .is_err()
    );
    fs::write(tmp.path().join("Second.mkv"), &original).unwrap();
    fs::write(tmp.path().join("TV.mkv"), &original).unwrap();
    sqlx::raw_sql(
        "INSERT INTO movies(title,sort_title,root_folder_id,created_at)
        SELECT 'Second','Second',id,now() FROM root_folders;
        INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at)
        SELECT id,'Second.mkv',120000,now() FROM movies WHERE title='Second';
        INSERT INTO tv_shows(title,sort_title,root_folder_id,created_at)
        SELECT 'TV','TV',id,now() FROM root_folders;
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,has_file,created_at)
        SELECT id,gen_random_uuid(),1,1,true,now() FROM tv_shows;
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
        SELECT id,tv_show_id,'TV.mkv',120000,now() FROM episodes;",
    )
    .execute(&pool)
    .await?;
    let Json(batch) = queue::launch(pool.clone(), profile_id, queue::Scope::Movies, 5)
        .await
        .unwrap();
    assert_eq!(batch["queued"], 1);
    drop(
        tokio::time::timeout(Duration::from_secs(30), ENCODER.acquire())
            .await
            .unwrap()
            .unwrap(),
    );
    assert!(tmp.path().join("Second - Mobile.mkv").exists());
    let show: Uuid = sqlx::query_scalar("SELECT id FROM tv_shows")
        .fetch_one(&pool)
        .await?;
    let episode: Uuid = sqlx::query_scalar("SELECT id FROM episodes")
        .fetch_one(&pool)
        .await?;
    assert!(
        queue::launch(
            pool.clone(),
            profile_id,
            queue::Scope::Tv(Uuid::new_v4(), Some(episode), None),
            1
        )
        .await
        .is_err()
    );
    let Json(batch) = queue::launch(
        pool.clone(),
        profile_id,
        queue::Scope::Tv(show, None, Some(1)),
        5,
    )
    .await
    .unwrap();
    assert_eq!(batch["queued"], 1);
    drop(
        tokio::time::timeout(Duration::from_secs(30), ENCODER.acquire())
            .await
            .unwrap()
            .unwrap(),
    );
    let Json(tv) = queue::episodes(State(pool.clone()), Path(show))
        .await
        .unwrap();
    assert_eq!(tv["versions"][0]["episode"]["id"], json!(episode));
    assert_eq!(tv["versions"][0]["status"], "ready");
    assert_eq!(fs::read(tmp.path().join("TV.mkv")).unwrap(), original);
    assert_eq!(fs::read(tmp.path().join("Second.mkv")).unwrap(), original);
    sqlx::query(r#"UPDATE movie_files SET quality='BluRay',quality_origin='{"from":"release","name":"Source.2022.BluRay-GRP"}',media_info='{"codec":"ffv1"}' WHERE movie_id=$1"#).bind(movie).execute(&pool).await?;
    sqlx::query("UPDATE episode_files SET size_bytes=$1")
        .bind(original.len() as i64)
        .execute(&pool)
        .await?;
    for (row, series, table, path, primary) in [
        (copy, None, "movie_files", "Source.mkv", movie),
        (
            &tv["versions"][0],
            Some(show),
            "episode_files",
            "TV.mkv",
            episode,
        ),
    ] {
        let uid: Uuid = serde_json::from_value(row["id"].clone()).unwrap();
        let body = |action: &str, path: &str| {
            Json(swap::Confirm {
                version_id: uid,
                confirm: action.into(),
                path: path.into(),
            })
        };
        let secondary = row["path"].as_str().unwrap();
        let change = |action: &str, path: &str| {
            let b = body(action, path);
            let state = State(pool.clone());
            async move {
                match series {
                    Some(show) => swap::episode(state, Path(show), b).await,
                    None => swap::movie(state, Path(uid), b).await,
                }
            }
        };
        let key = if series.is_some() {
            "episode_id"
        } else {
            "movie_id"
        };
        let query = format!(
            "SELECT relative_path,size_bytes,concat(quality,quality_origin),media_info::text,version_label FROM {table} WHERE {key}=$1"
        );
        let read = || {
            sqlx::query_as::<_, (String, i64, Option<String>, Option<String>, Option<String>)>(
                &query,
            )
            .bind(primary)
            .fetch_one(&pool)
        };
        let before = read().await?;
        assert!(
            swap::episode(
                State(pool.clone()),
                Path(Uuid::new_v4()),
                body("promote", secondary)
            )
            .await
            .is_err()
        );
        assert!(change("restore", secondary).await.is_err());
        assert_eq!(read().await?, before);
        // Force failure of the second update and verify no primary change escaped.
        sqlx::query("ALTER TABLE media_versions ADD CONSTRAINT force_failure CHECK (encoder <> 'rust-original')").execute(&pool).await?;
        assert!(change("promote", secondary).await.is_err());
        assert_eq!(read().await?, before);
        sqlx::query("ALTER TABLE media_versions DROP CONSTRAINT force_failure")
            .execute(&pool)
            .await?;
        let _ = change("promote", secondary).await.unwrap();
        let after = read().await?;
        assert_eq!(after.0, secondary);
        assert_eq!(after.4.as_deref(), Some("Mobile"));
        assert_eq!(
            after.2.as_deref(),
            Some(""),
            "An encode has no release name"
        );
        assert!(change("promote", secondary).await.is_err());
        assert!(
            swap::unlink(State(pool.clone()), Path(uid), body("unlink", path))
                .await
                .is_err()
        );
        let _ = change("restore", path).await.unwrap();
        assert_eq!(read().await?, before);
        assert!(
            swap::unlink(State(pool.clone()), Path(uid), body("promote", secondary))
                .await
                .is_err()
        );
        let _ = swap::unlink(State(pool.clone()), Path(uid), body("unlink", secondary))
            .await
            .unwrap();
        assert!(tmp.path().join(secondary).is_file());
        assert_eq!(fs::read(tmp.path().join(path)).unwrap(), original);
    }
    Ok(())
}
