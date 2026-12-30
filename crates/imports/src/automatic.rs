//! Strict, opt-in import of single-file downloads. No inference from global search results.
use super::*;
use hamster_titles::Identity;

const LOCK: i64 = 0x48616d496d707274;

pub async fn run(pool: PgPool) {
    for key in ["HAMSTER_JOBS", "HAMSTER_WRITABLE", "HAMSTER_AUTO_IMPORT"] {
        if !matches!(std::env::var(key).as_deref(), Ok("1" | "true")) {
            return;
        }
    }
    let (Ok(downloads), Ok(media)) = (root("HAMSTER_DOWNLOAD_ROOT"), root("HAMSTER_MEDIA_ROOT"))
    else {
        tracing::warn!("Automatic import disabled: configure the media and download roots");
        return;
    };
    let mut cursor = Uuid::nil();
    loop {
        let ids=sqlx::query_scalar::<_,Uuid>("SELECT id FROM downloads WHERE status='importing' AND id>$1 AND completed_at IS NOT NULL AND output_path IS NOT NULL ORDER BY id LIMIT 25")
            .bind(cursor).fetch_all(&pool).await;
        match ids {
            Ok(rows) => {
                for id in &rows {
                    cursor = *id;
                    match attempt(&pool, &downloads, &media, *id).await {
                        Ok(true) => tracing::info!(%id,"Completed single-file import"),
                        Ok(false) => (),
                        Err((StatusCode::SERVICE_UNAVAILABLE, Json(problem))) => {
                            tracing::warn!(%id,reason=%problem["error"],"Import postponed")
                        }
                        Err(_) => tracing::warn!(%id,"Import requires manual review"),
                    }
                }
                if rows.len() < 25 {
                    cursor = Uuid::nil()
                }
            }
            Err(error) => {
                let _ = db(error);
            }
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

fn normalized(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn matches_name(
    path: &Path,
    kind: Kind,
    title: &str,
    detail: &str,
    identity: Option<&Identity>,
) -> bool {
    let Some(stem) = path.file_stem().and_then(|v| v.to_str()) else {
        return false;
    };
    if !kind.accepts(path) {
        return false;
    }
    let title = normalized(title);
    let name = normalized(stem);
    if title.is_empty()
        || name
            .split_whitespace()
            .any(|x| matches!(x, "sample" | "trailer" | "partial" | "incomplete"))
    {
        return false;
    }
    // These release names follow their own scheme and name the item exactly.
    let file = path.file_name().and_then(|v| v.to_str());
    if identity.is_some_and(|item| file.is_some_and(|name| item.matches(name))) {
        return true;
    }
    match kind {
        Kind::Movie => name == format!("{title} {detail}").trim_end(),
        Kind::Episode => name == format!("{title} {detail}"),
        Kind::Book | Kind::Audiobook => {
            name == title || name == format!("{} {title}", normalized(detail))
        }
        Kind::Track => false,
    }
}

type Ready = (String, String, Uuid, String, String);
async fn ready(conn: &mut PgConnection, id: Uuid) -> Result<Option<Ready>, Error> {
    // A series or album reference alone cannot identify an episode or track.
    sqlx::query_as(include_str!("ready.sql"))
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(db)
}

pub(super) async fn attempt(
    pool: &PgPool,
    downloads: &Path,
    media: &Path,
    id: Uuid,
) -> Result<bool, Error> {
    let Ok(_permit) = COPY.try_acquire() else {
        return Ok(false);
    };
    let mut tx = pool.begin().await.map_err(db)?;
    let acquired = sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_xact_lock($1)")
        .bind(LOCK)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    if !acquired {
        return Ok(false);
    }
    let Some(row) = ready(&mut tx, id).await? else {
        tx.rollback().await.map_err(db)?;
        return Ok(false);
    };
    let kind = match row.1.as_str() {
        "movies" => Kind::Movie,
        "books" => Kind::Book,
        "audiobooks" => Kind::Audiobook,
        "tv" => Kind::Episode,
        _ => return Ok(false),
    };
    let identity = hamster_titles::identity(&mut tx, kind.spec().media, row.2)
        .await
        .map_err(db)?;
    let source = PathBuf::from(&row.0);
    if !source.starts_with(downloads)
        || !matches_name(&source, kind, &row.3, &row.4, identity.as_ref())
        || row
            .0
            .split('/')
            .skip(1)
            .any(|s| s.is_empty() || s.starts_with('.'))
    {
        return Ok(false);
    }
    let Some(target) = find(&mut tx, kind, "", Some(row.2), false).await?.pop() else {
        return Ok(false);
    };
    online(&mut tx, &target.2).await?;
    let from = downloads.to_owned();
    let base = media.to_owned();
    let staged = tokio::task::spawn_blocking(move || {
        let pair = files::open(
            &from,
            &base,
            &source,
            Path::new(&target.2),
            None,
            target.3.as_ref(),
        )
        .ok()?;
        if !pair.settled() {
            return None;
        }
        let plan = Plan {
            user: Uuid::nil(),
            kind,
            target,
            source,
            stamp: pair.stamp.clone(),
            link_in_place: false,
            part: None,
            created: Instant::now(),
        };
        let staged = pair.stage().ok()?;
        // A client may have replaced the directory entry during the copy.
        let current = files::open(
            &from,
            &base,
            &plan.source,
            Path::new(&plan.target.2),
            None,
            plan.target.3.as_ref(),
        )
        .ok()?;
        (current.stamp == plan.stamp).then_some((staged, plan))
    })
    .await
    .map_err(internal)?;
    let Some((copy, plan)) = staged else {
        return Ok(false);
    };
    if ready(&mut tx, id).await? != Some(row) {
        return Ok(false);
    }
    let _ = save(pool, tx, Some(copy), plan, media.to_owned(), Some(id)).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_filenames_only() {
        let movie =
            |name: &str| matches_name(Path::new(name), Kind::Movie, "Silver River", "2022", None);
        assert!(movie("Silver.River.(2022).mkv"));
        for name in [
            "Silver River 2023.mp4",
            "Silver River 2022 sample.mp4",
            "Silver River 2022.mp3",
            "Other.mkv",
        ] {
            assert!(!movie(name))
        }
        assert!(matches_name(
            Path::new("Skyline.S01E02.mkv"),
            Kind::Episode,
            "Skyline",
            "s01e02",
            None
        ));
        assert!(!matches_name(
            Path::new("Skyline.S01E03.mkv"),
            Kind::Episode,
            "Skyline",
            "s01e02",
            None
        ));
        assert!(matches_name(
            Path::new("Eli Cole - Orchard.pdf"),
            Kind::Book,
            "Orchard",
            "Eli Cole",
            None
        ));
        let batman = Identity::Issue {
            series: hamster_titles::Issue::Number(125),
            title: "Batman".into(),
        };
        let comic = |name: &str| {
            matches_name(
                Path::new(name),
                Kind::Book,
                "Batman #125",
                "Batman",
                Some(&batman),
            )
        };
        assert!(comic("Batman 125 (2022) (Digital).cbz"));
        assert!(!comic("Batman 126 (2022) (Digital).cbz"));
        assert!(!comic("Batman 125 (2022).mp3"));
    }
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn single_file_worker() {
    use std::{fs, time::SystemTime};
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(database, "hamster_smoke");
    let id = Uuid::new_v4();
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(id.to_string());
    let src = base.join("incoming");
    let dst = base.join("library");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    let path = src.join("River.2022.mkv");
    let original = src.join("temporary");
    fs::write(&original, "original").unwrap();
    fs::File::options()
        .write(true)
        .open(&original)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    sqlx::query("INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Test',$2,now())")
        .bind(id)
        .bind(dst.to_str())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO movies(id,title,year,root_folder_id,created_at) VALUES ($1,'River',2022,$1,now())").bind(id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO downloads(id,movie_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at) VALUES ($1,$1,'movies','River.2022.1080p.WEB-DL.H.264-GRP','downloading',100,0,$2,now(),now()-interval '2 minutes')").bind(id).bind(path.to_str()).execute(&pool).await.unwrap();
    let tick = || attempt(&pool, &src, &dst, id);
    std::os::unix::fs::symlink(&original, &path).unwrap();
    assert!(!tick().await.unwrap());
    sqlx::query("UPDATE downloads SET status='importing' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!tick().await.unwrap());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(!tick().await.unwrap());
    fs::remove_dir(&path).unwrap();
    fs::rename(&original, &path).unwrap();
    // A registered file in an empty folder means the share is not mounted.
    let other: Uuid = sqlx::query_scalar("INSERT INTO movies(title,root_folder_id,has_file,created_at) VALUES ('Lake',$1,true,now()) RETURNING id").bind(id).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES ($1,'Lake.mkv',4,now())").bind(other).execute(&pool).await.unwrap();
    assert_eq!(tick().await.unwrap_err().0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(fs::read_dir(&dst).unwrap().count(), 0);
    sqlx::query("DELETE FROM movies WHERE id=$1")
        .bind(other)
        .execute(&pool)
        .await
        .unwrap();
    let duplicate:Uuid=sqlx::query_scalar("INSERT INTO downloads(movie_id,title,status,created_at) VALUES ($1,'Other','queued',now()) RETURNING id").bind(id).fetch_one(&pool).await.unwrap();
    assert!(!tick().await.unwrap());
    sqlx::query("DELETE FROM downloads WHERE id=$1")
        .bind(duplicate)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(LOCK)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(!tick().await.unwrap());
    tx.rollback().await.unwrap();
    sqlx::query("UPDATE downloads SET nzb_info=$2 WHERE id=$1")
        .bind(id)
        .bind(json!({"manualImportOnly":true}))
        .execute(&pool)
        .await
        .unwrap();
    assert!(!tick().await.unwrap());
    sqlx::query("UPDATE downloads SET nzb_info=NULL WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(tick().await.unwrap());
    assert!(!tick().await.unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    assert_eq!(
        fs::read_to_string(dst.join("River.2022.mkv")).unwrap(),
        "original"
    );
    let status: String = sqlx::query_scalar("SELECT status FROM downloads WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "completed");
    type Recorded = (Option<String>, Option<serde_json::Value>);
    let recorded = async |table: &str| {
        let sql = format!("SELECT quality,quality_origin FROM {table}_files WHERE {table}_id=$1");
        sqlx::query_as::<_, Recorded>(&sql)
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    // The file is renamed, so its quality is kept from the release name.
    let (quality, origin) = recorded("movie").await;
    assert_eq!(quality.as_deref(), Some("Web 1080p"));
    assert_eq!(
        origin.unwrap(),
        json!({"from":"release","name":"River.2022.1080p.WEB-DL.H.264-GRP","source":"WEB","resolution":"1080p"})
    );
    super::cleanup::exercise(&pool, id, &src, &dst, "River.2022.mkv").await;
    // A normalized SAB filename must not become a loose video in the TV root.
    let episode = src.join("North Sea S01E02.mkv");
    fs::write(&episode, "original").unwrap();
    fs::File::open(&episode)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    for sql in [
        "INSERT INTO tv_shows(id,title,year,root_folder_id,created_at) VALUES ($1,'North Sea',2026,$1,now())",
        "INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES ($1,$1,1,now())",
        "INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,created_at) VALUES ($1,$1,$1,1,2,now())",
    ] {
        sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
    }
    let download: Uuid = sqlx::query_scalar("INSERT INTO downloads(episode_id,tv_show_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at) VALUES ($1,$1,'tv','North.Sea.S01E02.720p.x264-GRP','importing',100,0,$2,now(),now()-interval '2 minutes') RETURNING id")
        .bind(id).bind(episode.to_str()).fetch_one(&pool).await.unwrap();
    assert!(attempt(&pool, &src, &dst, download).await.unwrap());
    let relative: String =
        sqlx::query_scalar("SELECT relative_path FROM episode_files WHERE episode_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(relative, "North Sea (2026)/Season 01/North Sea S01E02.mkv");
    assert_eq!(fs::read(dst.join(&relative)).unwrap(), b"original");
    // The release names no source, so none is made up.
    let (quality, origin) = recorded("episode").await;
    assert_eq!(quality.as_deref(), Some("720p"));
    assert!(origin.unwrap()["source"].is_null());
    super::cleanup::exercise(&pool, download, &src, &dst, &relative).await;
    assert!(!dst.join("North Sea S01E02.mkv").exists());
    sqlx::query("DELETE FROM downloads WHERE id=$1")
        .bind(download)
        .execute(&pool)
        .await
        .unwrap();
    for table in ["downloads", "movies", "tv_shows", "root_folders"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE id=$1"))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    fs::remove_dir_all(base).unwrap();
}
