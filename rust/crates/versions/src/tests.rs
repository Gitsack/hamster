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
        State(pool),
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
    Ok(())
}
