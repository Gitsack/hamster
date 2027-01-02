use super::*;
use std::fs;

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn import_all_media() {
    run(false).await;
    run(true).await;
}
async fn run(link: bool) {
    let _turn = automatic::TURN.lock().await;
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
    fs::create_dir(dst.join("nested")).unwrap();
    sqlx::query("INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Test',$2,now())")
        .bind(id)
        .bind(dst.to_str())
        .execute(&pool)
        .await
        .unwrap();
    for sql in [
        "INSERT INTO movies(id,title,root_folder_id,created_at) VALUES ($1,'Film',$1,now())",
        "INSERT INTO authors(id,name,root_folder_id,created_at) VALUES ($1,'Writer',$1,now())",
        "INSERT INTO books(id,title,author_id,created_at) VALUES ($1,'Book',$1,now())",
        "INSERT INTO tv_shows(id,title,root_folder_id,created_at) VALUES ($1,'Series',$1,now())",
        "INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES ($1,$1,1,now())",
        "INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,created_at) VALUES ($1,$1,$1,1,1,now())",
        "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES ($1,'Band',$1,now())",
        "INSERT INTO albums(id,artist_id,title,created_at) VALUES ($1,$1,'Album',now())",
        "INSERT INTO tracks(id,album_id,title,track_number,created_at) VALUES ($1,$1,'Song',1,now())",
    ] {
        sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO downloads(id,movie_id,title,status,progress,output_path,created_at) VALUES ($1,$1,'Film','importing',100,$2,now())").bind(id).bind(src.join("film.mp4").to_str()).execute(&pool).await.unwrap();
    for (kind, name) in [
        (Kind::Movie, "film.mp4"),
        (Kind::Book, "book.pdf"),
        (Kind::Episode, "Series.S01E01.mkv"),
        (Kind::Track, "song.flac"),
    ] {
        let relative = PathBuf::from("nested").join(name);
        let source = if link {
            dst.join(&relative)
        } else {
            src.join(name)
        };
        fs::write(&source, b"fixture").unwrap();
        if link {
            scan::check(&pool, id, kind, &dst, false).await;
        }
        let mut conn = pool.acquire().await.unwrap();
        let target = find(&mut conn, kind, "", Some(id), false)
            .await
            .unwrap()
            .pop()
            .unwrap();
        let (staged, stamp) = if link {
            (None, files::existing(&dst, &dst, &relative).unwrap())
        } else {
            let pair = files::open(&src, &dst, &source, &dst, None, target.3.as_ref()).unwrap();
            let stamp = pair.stamp.clone();
            (Some(pair.stage().unwrap()), stamp)
        };
        if link {
            let stale_plan = Plan {
                user: id,
                kind,
                target: target.clone(),
                source: relative.clone(),
                stamp: stamp.clone(),
                link_in_place: true,
                part: None,
                created: Instant::now(),
            };
            fs::write(&source, b"changed size").unwrap();
            assert_eq!(
                record(pool.clone(), None, stale_plan, dst.clone())
                    .await
                    .unwrap_err()
                    .0,
                StatusCode::CONFLICT
            );
            fs::write(&source, b"fixture").unwrap();
        }
        let stamp = if link {
            files::existing(&dst, &dst, &relative).unwrap()
        } else {
            stamp
        };
        let plan = Plan {
            user: id,
            kind,
            target,
            source: if link { relative } else { source.clone() },
            stamp,
            link_in_place: link,
            part: None,
            created: Instant::now(),
        };
        let _result = record(pool.clone(), staged, plan, dst.clone())
            .await
            .unwrap();
        if link {
            scan::check(&pool, id, kind, &dst, true).await;
        }
        let row: (String, i64) = sqlx::query_as(&format!(
            "SELECT relative_path,size_bytes FROM {f}_files WHERE {f}_id=$1",
            f = kind.spec().file
        ))
        .bind(id)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert_eq!(
            row.0,
            if link {
                format!("nested/{name}")
            } else if kind == Kind::Episode {
                format!("Series/Season 01/{name}")
            } else {
                name.to_string()
            }
        );
        assert_eq!(row.1, 7);
        assert_eq!(
            fs::read(&source).unwrap(),
            if link {
                assert!(!dst.join(name).exists());
                b"fixture".to_vec()
            } else {
                fs::read(dst.join(&row.0)).unwrap()
            }
        );
        assert!(
            find(&mut conn, kind, "", Some(id), false)
                .await
                .unwrap()
                .is_empty()
        );
    }
    let status: String = sqlx::query_scalar("SELECT status FROM downloads WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, if link { "importing" } else { "completed" });
    for table in [
        "downloads",
        "movies",
        "authors",
        "tv_shows",
        "artists",
        "root_folders",
    ] {
        sqlx::query(&format!("DELETE FROM {table} WHERE id=$1"))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    if link {
        fs::remove_dir_all(dst).unwrap();
    }
    fs::remove_dir_all(base).unwrap();
}
