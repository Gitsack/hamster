use super::*;
use std::fs;

struct Series {
    pool: PgPool,
    media: PathBuf,
    user: Uuid,
    show: Uuid,
    other: Uuid,
}

impl Drop for Series {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.media);
    }
}

impl Series {
    async fn new() -> Result<Self, sqlx::Error> {
        // A reconnect must fail closed if the temporary tables disappear.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    sqlx::query("SET search_path TO pg_temp,pg_catalog")
                        .execute(conn)
                        .await?;
                    Ok(())
                })
            })
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        for name in [
            "root_folders",
            "tv_shows",
            "seasons",
            "episodes",
            "episode_files",
            "media_versions",
            "downloads",
            "history",
            "blacklisted_releases",
            "media_tags",
            "movies",
            "movie_files",
            "authors",
            "books",
            "book_files",
            "artists",
            "albums",
            "tracks",
            "track_files",
        ] {
            sqlx::query(&format!(
                "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS)"
            ))
            .execute(&pool)
            .await?;
        }
        let show = Uuid::new_v4();
        let media = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(show.to_string());
        assert_eq!(files::local(&media), media);
        fs::create_dir(&media).unwrap();
        let lib = Self {
            pool,
            media,
            user: Uuid::new_v4(),
            show,
            other: Uuid::new_v4(),
        };
        let pool = &lib.pool;
        let root = lib.media.join("tv");
        fs::create_dir(&root).unwrap();
        sqlx::query(
            "INSERT INTO root_folders(id,name,path,media_type,created_at)
             VALUES($1,'Series',$2,'tv',now())",
        )
        .bind(show)
        .bind(root.to_str())
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO tv_shows(id,title,root_folder_id,season_count,episode_count,created_at)
             VALUES($1,'North',$1,2,2,now()), ($2,'South',$1,1,1,now())",
        )
        .bind(show)
        .bind(lib.other)
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO seasons(tv_show_id,season_number,episode_count,created_at)
             VALUES($1,1,1,now()), ($1,2,1,now()), ($2,1,1,now())",
        )
        .bind(show)
        .bind(lib.other)
        .execute(pool)
        .await?;
        sqlx::raw_sql(
            "INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,has_file,created_at)
             SELECT tv_show_id,id,season_number,1,true,now() FROM seasons;
             UPDATE seasons SET requested=true;
             UPDATE episodes SET requested=true;
             INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
             SELECT e.id,t.id,t.title || e.season_number || '.mkv',4,now()
             FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id;
             UPDATE episodes e SET episode_file_id=f.id FROM episode_files f WHERE f.episode_id=e.id;
             INSERT INTO media_versions(episode_id,tv_show_id,label,status,relative_path,size_bytes,created_at)
             SELECT episode_id,tv_show_id,'Mobile','ready','copy.mp4',4,now()
             FROM episode_files WHERE relative_path='North1.mkv';",
        )
        .execute(pool)
        .await?;
        for name in ["North1.mkv", "North2.mkv", "copy.mp4", "South1.mkv"] {
            fs::write(root.join(name), b"data").unwrap();
        }
        Ok(lib)
    }

    async fn preview(&self, season: Option<i32>, disk: bool) -> Uuid {
        let media = disk.then(|| self.media.clone());
        let Json(plan) = prepare_series(&self.pool, self.user, media, self.show, season)
            .await
            .unwrap();
        assert_eq!(plan["title"], "North");
        assert_eq!(plan["seasonNumber"], json!(season));
        assert_eq!(plan["episodeCount"], if season.is_some() { 1 } else { 2 });
        assert_eq!(plan["deleteFiles"], disk);
        let mut paths = plan["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| {
                assert!(Uuid::parse_str(file["id"].as_str().unwrap()).is_ok());
                assert_eq!(file["bytes"], 4);
                file["path"].as_str().unwrap()
            })
            .collect::<Vec<_>>();
        paths.sort_unstable();
        match season {
            Some(1) => assert_eq!(paths, ["North1.mkv", "copy.mp4"]),
            Some(2) => assert_eq!(paths, ["North2.mkv"]),
            None => assert_eq!(paths, ["North1.mkv", "North2.mkv", "copy.mp4"]),
            _ => unreachable!(),
        }
        Uuid::parse_str(plan["token"].as_str().unwrap()).unwrap()
    }

    async fn confirm(&self, token: Uuid, disk: bool) -> Reply {
        let media = disk.then(|| self.media.clone());
        execute_series(&self.pool, self.user, media, self.show, token).await
    }

    async fn check_catalog(
        &self,
        seasons: i64,
        files: i64,
        copies: i64,
    ) -> Result<(), sqlx::Error> {
        // South and its first season must survive all operations on North.
        let counts = sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM tv_shows), (SELECT count(*) FROM seasons),
                    (SELECT count(*) FROM episodes), (SELECT count(*) FROM episode_files),
                    (SELECT count(*) FROM media_versions)",
        )
        .fetch_one(&self.pool)
        .await?;
        let total = seasons + 1;
        assert_eq!(
            counts,
            (1 + i64::from(seasons > 0), total, total, files + 1, copies)
        );
        let paths = sqlx::query_scalar::<_, String>(
            "SELECT f.relative_path FROM tv_shows t JOIN seasons s ON s.tv_show_id=t.id
             JOIN episodes e ON e.season_id=s.id AND e.tv_show_id=t.id
             JOIN episode_files f ON e.episode_file_id=f.id AND f.episode_id=e.id
             WHERE t.id=$1 AND e.has_file",
        )
        .bind(self.other)
        .fetch_all(&self.pool)
        .await?;
        assert_eq!(paths, ["South1.mkv"]);
        assert_eq!(fs::read(self.media.join("tv/South1.mkv")).unwrap(), b"data");
        Ok(())
    }
}

fn rejected(response: Reply) {
    let (status, Json(error)) = response.unwrap_err();
    assert!(status.is_client_error(), "{status} {error}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn season_removal_only_clears_selected_requests_and_optional_files() -> Result<(), sqlx::Error>
{
    for disk in [false, true] {
        let lib = Series::new().await?;
        let root = lib.media.join("tv");
        let token = lib.preview(Some(1), disk).await;
        let Json(result) = lib.confirm(token, disk).await.unwrap();
        assert_eq!(result["deleted"], if disk { 2 } else { 0 });
        if disk {
            lib.check_catalog(2, 1, 0).await?;
        } else {
            lib.check_catalog(2, 2, 1).await?;
        }
        let rows = sqlx::query_as::<_, (i32, bool, bool, bool, Option<String>)>(
            "SELECT s.season_number,s.requested,e.requested,e.has_file,f.relative_path
             FROM seasons s JOIN episodes e ON e.season_id=s.id
             LEFT JOIN episode_files f ON f.id=e.episode_file_id AND f.episode_id=e.id
             WHERE s.tv_show_id=$1 ORDER BY s.season_number",
        )
        .bind(lib.show)
        .fetch_all(&lib.pool)
        .await?;
        let first = (!disk).then(|| "North1.mkv".to_owned());
        assert_eq!(rows[0], (1, false, false, !disk, first));
        assert_eq!(rows[1], (2, true, true, true, Some("North2.mkv".into())));
        rejected(lib.confirm(token, disk).await);
        for name in ["North1.mkv", "copy.mp4"] {
            assert_eq!(root.join(name).try_exists().unwrap(), !disk);
        }
        assert_eq!(fs::read(root.join("North2.mkv")).unwrap(), b"data");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn removing_show_without_disk_access_preserves_files() -> Result<(), sqlx::Error> {
    let lib = Series::new().await?;
    let token = lib.preview(None, false).await;
    let Json(result) = lib.confirm(token, false).await.unwrap();
    assert_eq!(result["deleted"], 0);
    lib.check_catalog(0, 0, 0).await?;
    for name in ["North1.mkv", "North2.mkv", "copy.mp4"] {
        assert_eq!(fs::read(lib.media.join("tv").join(name)).unwrap(), b"data");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn confirmed_show_removal_deletes_only_reviewed_files() -> Result<(), sqlx::Error> {
    let lib = Series::new().await?;
    let root = lib.media.join("tv");
    fs::write(root.join("unregistered.mkv"), b"keep").unwrap();
    let token = lib.preview(None, true).await;
    lib.check_catalog(2, 2, 1).await?;
    assert_eq!(fs::read_dir(&root).unwrap().count(), 5);
    let Json(result) = lib.confirm(token, true).await.unwrap();
    assert_eq!(result["deleted"], 3);
    lib.check_catalog(0, 0, 0).await?;
    assert_eq!(fs::read(root.join("unregistered.mkv")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    rejected(lib.confirm(token, true).await);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn preview_cannot_change_user_show_or_disk_mode() -> Result<(), sqlx::Error> {
    let lib = Series::new().await?;
    for (user, show, disk) in [
        (Uuid::new_v4(), lib.show, true),
        (lib.user, lib.other, true),
        (lib.user, lib.show, false),
    ] {
        let token = lib.preview(Some(1), true).await;
        let media = disk.then(|| lib.media.clone());
        rejected(execute_series(&lib.pool, user, media, show, token).await);
    }
    let keep = lib.preview(None, false).await;
    rejected(lib.confirm(keep, true).await);
    lib.check_catalog(2, 2, 1).await?;
    assert_eq!(fs::read_dir(lib.media.join("tv")).unwrap().count(), 4);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn stale_series_previews_leave_catalog_and_files_intact() -> Result<(), sqlx::Error> {
    let lib = Series::new().await?;
    let root = lib.media.join("tv");
    let token = lib.preview(None, true).await;
    fs::write(root.join("replacement"), b"swap").unwrap();
    fs::rename(root.join("replacement"), root.join("copy.mp4")).unwrap();
    rejected(lib.confirm(token, true).await);
    lib.check_catalog(2, 2, 1).await?;
    for name in ["North1.mkv", "North2.mkv"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"data");
    }
    assert_eq!(fs::read(root.join("copy.mp4")).unwrap(), b"swap");
    assert_eq!(fs::read_dir(root).unwrap().count(), 4);

    let token = lib.preview(Some(1), false).await;
    sqlx::query(
        "UPDATE episode_files SET relative_path='changed.mkv' WHERE relative_path='North1.mkv'",
    )
    .execute(&lib.pool)
    .await?;
    rejected(lib.confirm(token, false).await);
    lib.check_catalog(2, 2, 1).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn active_transfer_blocks_removal_and_completed_history_survives() -> Result<(), sqlx::Error>
{
    let lib = Series::new().await?;
    let token = lib.preview(None, true).await;
    sqlx::query("INSERT INTO downloads(tv_show_id,episode_id,title,status,created_at)
        SELECT tv_show_id,id,'North 2','downloading',now() FROM episodes WHERE tv_show_id=$1 AND season_number=2")
        .bind(lib.show).execute(&lib.pool).await?;
    rejected(lib.confirm(token, true).await);
    lib.check_catalog(2, 2, 1).await?;
    assert_eq!(fs::read(lib.media.join("tv/North2.mkv")).unwrap(), b"data");
    // A transfer in season two does not block unrequesting the first.
    let first = lib.preview(Some(1), false).await;
    assert_eq!(lib.confirm(first, false).await.unwrap().0["deleted"], 0);
    sqlx::raw_sql("UPDATE downloads SET status='completed';
        INSERT INTO history(tv_show_id,episode_id,episode_file_id,event_type,source_title,created_at)
        SELECT tv_show_id,episode_id,id,'import_completed','North 2',now() FROM episode_files WHERE relative_path='North2.mkv';")
        .execute(&lib.pool).await?;
    let token = lib.preview(None, false).await;
    assert_eq!(lib.confirm(token, false).await.unwrap().0["deleted"], 0);
    for sql in [
        "SELECT count(*) FROM downloads WHERE title='North 2' AND tv_show_id IS NULL AND episode_id IS NULL",
        "SELECT count(*) FROM history WHERE source_title='North 2' AND tv_show_id IS NULL AND episode_id IS NULL AND episode_file_id IS NULL",
    ] {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&lib.pool)
                .await?,
            1
        );
    }
    Ok(())
}
