//! A share that disconnects and leaves something in its mount point. Swapping
//! directories stands in for the mount. Called by the worker test, because
//! only one import runs at a time.
use super::{
    automatic::{Outcome, attempt},
    *,
};
use std::{fs, time::SystemTime};

async fn imported(pool: &PgPool, src: &Path, media: &Path, id: Uuid) -> Result<bool, Error> {
    let outcome = attempt(pool, src, media, id, None).await?;
    Ok(outcome == Outcome::Imported)
}

/// Every file below a folder.
fn tree(dir: &Path) -> Vec<String> {
    let mut all = vec![];
    let mut open = vec![dir.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path)
            } else {
                all.push(path.strip_prefix(dir).unwrap().display().to_string())
            }
        }
    }
    all.sort();
    all
}

/// An attempt that has returned must not hold up the next one: neither the lock
/// all imports share nor the row of its own download.
async fn assert_released(pool: &PgPool, download: Uuid) {
    let mut tx = pool.begin().await.unwrap();
    let free: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(super::automatic::LOCK)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(free, "the import lock is still held");
    let row: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM downloads WHERE id=$1 FOR UPDATE SKIP LOCKED")
            .bind(download)
            .fetch_optional(&mut *tx)
            .await
            .unwrap();
    assert_eq!(row, Some(download), "the download is still locked");
    tx.rollback().await.unwrap();
}

pub(super) async fn exercise(pool: &PgPool) {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    let (src, media, away) = (base.join("in"), base.join("media"), base.join("away"));
    let (share, local) = (media.join("share"), media.join("local"));
    for dir in [&src, &share.join("Lake"), &local, &media.join("new")] {
        fs::create_dir_all(dir).unwrap();
    }
    let mut roots = vec![];
    for name in ["share", "local", "new"] {
        roots.push(
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO root_folders(name,path,created_at) VALUES($1,$2,now()) RETURNING id",
            )
            .bind(name)
            .bind(media.join(name).to_str())
            .fetch_one(pool)
            .await
            .unwrap(),
        );
    }
    let mut links = vec![];
    for (root, folder, title) in [
        (roots[0], &share, "Lake"),
        (roots[0], &share, "Hill"),
        (roots[1], &local, "Moor"),
    ] {
        let path = format!("{title}/{title}.mkv");
        fs::create_dir_all(folder.join(title)).unwrap();
        fs::write(folder.join(&path), "owned").unwrap();
        links.push(
            sqlx::query_scalar::<_, Uuid>(
                "WITH m AS (INSERT INTO movies(title,root_folder_id,has_file,created_at) VALUES($1,$2,true,now()) RETURNING id)
                 INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,$3,5,now() FROM m RETURNING id",
            )
            .bind(title)
            .bind(root)
            .bind(path)
            .fetch_one(pool)
            .await
            .unwrap(),
        );
    }
    // A finished download for each folder.
    let mut downloads = vec![];
    for (root, title) in [
        (roots[0], "River"),
        (roots[1], "Delta"),
        (roots[2], "Coast"),
    ] {
        let path = src.join(format!("{title}.2022.mkv"));
        fs::write(&path, title).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(120))
            .unwrap();
        downloads.push(
            sqlx::query_scalar::<_, Uuid>(
                "WITH m AS (INSERT INTO movies(title,year,root_folder_id,created_at) VALUES($1,2022,$2,now()) RETURNING id)
                 INSERT INTO downloads(movie_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at)
                 SELECT id,'movies',$1,'importing',100,0,$3,now(),now()-interval '2 minutes' FROM m RETURNING id",
            )
            .bind(title)
            .bind(root)
            .bind(path.to_str())
            .fetch_one(pool)
            .await
            .unwrap(),
        );
    }
    // What a scan of the folder offers for linking.
    let scan = async |root: Uuid, path: &Path| -> Result<Vec<String>, String> {
        let query = serde_json::from_value(json!({"kind":"movie","rootId":root})).unwrap();
        let walk = scan::walk_formats(path, Kind::Movie.spec().extensions).unwrap();
        match scan::suggestions(pool, query, walk).await {
            Ok(Json(report)) => Ok(report["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|file| file["path"].as_str().unwrap().to_owned())
                .collect()),
            Err((code, Json(problem))) => {
                assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
                Err(problem["error"].as_str().unwrap().to_owned())
            }
        }
    };
    let tick = |id| imported(pool, &src, &media, id);
    // This pool takes a while to clean up a connection it gets back, so an
    // attempt that leaves its rollback to the pool is caught every time.
    let slow = sqlx::postgres::PgPoolOptions::new()
        .after_release(|_, _| {
            Box::pin(async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                Ok(true)
            })
        })
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let slowly = |id| imported(&slow, &src, &media, id);
    let status = async |id: Uuid| -> String {
        sqlx::query_scalar("SELECT status FROM downloads WHERE id=$1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    let linked = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM movie_files WHERE id=ANY($1)")
            .bind(&links)
            .fetch_one(pool)
            .await
            .unwrap()
    };

    fs::write(share.join("Unlinked.mkv"), "found").unwrap();
    assert_eq!(scan(roots[0], &share).await.unwrap(), ["Unlinked.mkv"]);

    // The share goes away and its mount point holds a leftover.
    fs::rename(&share, &away).unwrap();
    fs::create_dir_all(share.join("old")).unwrap();
    fs::write(share.join("old/notes.txt"), "leftover").unwrap();
    for _ in 0..3 {
        let (code, Json(problem)) = tick(downloads[0]).await.unwrap_err();
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
        let text = problem["error"].as_str().unwrap();
        assert!(text.contains("not mounted") && text.contains("System → Health"));
    }
    assert_eq!(tree(&share), ["old/notes.txt"]);
    assert!(slowly(downloads[0]).await.is_err());
    assert_released(pool, downloads[0]).await;
    // A leftover video is not offered either. The reason is the same.
    fs::write(share.join("old/Stray.mkv"), "leftover").unwrap();
    for _ in 0..2 {
        let text = scan(roots[0], &share).await.unwrap_err();
        assert!(text.contains("not mounted") && text.contains("System → Health"));
    }
    // Other folders can be scanned, also a new one without registered files.
    fs::write(media.join("new/First.mkv"), "found").unwrap();
    let first = scan(roots[2], &media.join("new")).await;
    assert_eq!(first.unwrap(), ["First.mkv"]);
    fs::remove_file(media.join("new/First.mkv")).unwrap();
    assert!(scan(roots[1], &local).await.unwrap().is_empty());
    assert_eq!(status(downloads[0]).await, "importing");
    assert_eq!(linked().await, 3);
    // The same when the file is not ready, and when registering it fails.
    let delta = src.join("Delta.2022.mkv");
    let modified = fs::metadata(&delta).unwrap().modified().unwrap();
    let touch = |time| {
        let file = fs::File::options().write(true).open(&delta).unwrap();
        file.set_modified(time).unwrap()
    };
    touch(SystemTime::now());
    assert!(!slowly(downloads[1]).await.unwrap());
    assert_released(pool, downloads[1]).await;
    touch(modified);
    let rename = async |path: &str| {
        sqlx::query("UPDATE movie_files SET relative_path=$2 WHERE id=$1")
            .bind(links[2])
            .bind(path)
            .execute(pool)
            .await
            .unwrap();
    };
    fs::write(local.join(hamster_storage::MARKER), "").unwrap();
    rename("Delta.2022.mkv").await;
    let (code, _) = slowly(downloads[1]).await.unwrap_err();
    assert_eq!(code, StatusCode::CONFLICT);
    assert_released(pool, downloads[1]).await;
    rename("Moor/Moor.mkv").await;
    fs::remove_file(local.join(hamster_storage::MARKER)).unwrap();
    // Other folders go on, including a new and empty one.
    assert!(tick(downloads[1]).await.unwrap());
    assert!(tick(downloads[2]).await.unwrap());
    assert_eq!(tree(&local), ["Delta.2022.mkv", "Moor/Moor.mkv"]);
    assert_eq!(tree(&media.join("new")), ["Coast.2022.mkv"]);

    // The share returns: the same download is imported once.
    fs::remove_dir_all(&share).unwrap();
    fs::rename(&away, &share).unwrap();
    assert_eq!(scan(roots[0], &share).await.unwrap(), ["Unlinked.mkv"]);
    fs::remove_file(share.join("Unlinked.mkv")).unwrap();
    assert!(tick(downloads[0]).await.unwrap());
    assert!(!tick(downloads[0]).await.unwrap());
    assert_eq!(status(downloads[0]).await, "completed");
    assert_eq!(
        tree(&share),
        ["Hill/Hill.mkv", "Lake/Lake.mkv", "River.2022.mkv"]
    );
    assert_eq!(linked().await, 3);

    // Some files deleted on purpose are no outage. All of them look like one
    // until an administrator confirms the folder with the marker.
    let again = async || {
        fs::remove_file(share.join("River.2022.mkv")).unwrap();
        sqlx::raw_sql(&format!(
            "DELETE FROM movie_files WHERE movie_id=(SELECT movie_id FROM downloads WHERE id='{0}');
             UPDATE movies SET has_file=false WHERE id=(SELECT movie_id FROM downloads WHERE id='{0}');
             UPDATE downloads SET status='importing' WHERE id='{0}'",
            downloads[0]
        ))
        .execute(pool)
        .await
        .unwrap();
    };
    fs::remove_dir_all(share.join("Lake")).unwrap();
    again().await;
    assert!(tick(downloads[0]).await.unwrap());
    fs::remove_dir_all(share.join("Hill")).unwrap();
    again().await;
    fs::write(share.join("poster.jpg"), "").unwrap();
    assert_eq!(
        tick(downloads[0]).await.unwrap_err().0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    fs::write(share.join(hamster_storage::MARKER), "").unwrap();
    assert!(tick(downloads[0]).await.unwrap());
    // Removing the old links works as well.
    again().await;
    fs::remove_file(share.join(hamster_storage::MARKER)).unwrap();
    sqlx::query("DELETE FROM movie_files WHERE id=ANY($1)")
        .bind(&links[..2])
        .execute(pool)
        .await
        .unwrap();
    assert!(tick(downloads[0]).await.unwrap());

    for sql in [
        "DELETE FROM downloads WHERE movie_id IN (SELECT id FROM movies WHERE root_folder_id=ANY($1))",
        "DELETE FROM movies WHERE root_folder_id=ANY($1)",
        "DELETE FROM root_folders WHERE id=ANY($1)",
    ] {
        sqlx::query(sql).bind(&roots).execute(pool).await.unwrap();
    }
    fs::remove_dir_all(base).unwrap();
}
