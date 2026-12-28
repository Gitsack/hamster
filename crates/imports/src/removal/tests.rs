use super::*;
use std::{fs, os::unix::fs::symlink};

struct Library {
    pool: PgPool,
    media: PathBuf,
    owner: Uuid,
    episode: Uuid,
    user: Uuid,
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.media);
    }
}

impl Library {
    async fn new() -> Result<Self, sqlx::Error> {
        // Only this connection can see the fixtures. A reconnect must never
        // fall through to the real tables, even if a test is interrupted.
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
            "movies",
            "authors",
            "books",
            "tv_shows",
            "seasons",
            "episodes",
            "artists",
            "albums",
            "tracks",
            "movie_files",
            "episode_files",
            "book_files",
            "track_files",
            "media_versions",
            "history",
        ] {
            sqlx::query(&format!(
                "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS)"
            ))
            .execute(&pool)
            .await?;
        }
        let owner = Uuid::new_v4();
        let media = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(owner.to_string());
        assert_eq!(files::local(&media), media);
        fs::create_dir(&media).unwrap();
        let library = Self {
            pool,
            media,
            owner,
            episode: Uuid::new_v4(),
            user: Uuid::new_v4(),
        };
        let root = library.media.join("library");
        fs::create_dir(&root).unwrap();
        sqlx::query(
            "INSERT INTO root_folders(id,name,path,created_at) VALUES($1,'Library',$2,now())",
        )
        .bind(owner)
        .bind(root.to_str())
        .execute(&library.pool)
        .await?;
        for sql in [
            "INSERT INTO movies(id,title,root_folder_id,has_file,created_at) VALUES($1,'Film',$1,true,now())",
            "INSERT INTO tv_shows(id,title,root_folder_id,created_at) VALUES($1,'Series',$1,now())",
            "INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES($1,$1,1,now())",
            "INSERT INTO artists(id,name,root_folder_id,created_at) VALUES($1,'Band',$1,now())",
            "INSERT INTO albums(id,artist_id,title,created_at) VALUES($1,$1,'Album',now())",
            "INSERT INTO tracks(id,album_id,title,track_number,has_file,created_at) VALUES($1,$1,'Song',1,true,now())",
            "INSERT INTO authors(id,name,root_folder_id,created_at) VALUES($1,'Writer',$1,now())",
            "INSERT INTO books(id,author_id,title,has_file,created_at) VALUES($1,$1,'Book',true,now())",
            "INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'film.mkv',4,now())",
            "INSERT INTO book_files(book_id,relative_path,size_bytes,created_at) VALUES($1,'book.pdf',4,now())",
            // records::load stages files by id. Make the stale second file exercise rollback.
            "INSERT INTO track_files(id,track_id,album_id,relative_path,size_bytes,created_at) VALUES
                ('00000000-0000-0000-0000-000000000001',$1,$1,'a.flac',4,now()),
                ('00000000-0000-0000-0000-000000000002',NULL,$1,'b.flac',4,now())",
            "INSERT INTO media_versions(movie_id,label,status,relative_path,size_bytes,created_at) VALUES($1,'Mobile','ready','copy.mp4',4,now())",
        ] {
            sqlx::query(sql).bind(owner).execute(&library.pool).await?;
        }
        for sql in [
            "INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,has_file,created_at) VALUES($2,$1,$1,1,1,true,now())",
            "INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at) VALUES($2,$1,'episode.mkv',4,now())",
        ] {
            sqlx::query(sql)
                .bind(owner)
                .bind(library.episode)
                .execute(&library.pool)
                .await?;
        }
        sqlx::raw_sql("UPDATE episodes SET episode_file_id=(SELECT id FROM episode_files);
            UPDATE tracks SET track_file_id=(SELECT id FROM track_files WHERE track_id IS NOT NULL);")
            .execute(&library.pool).await?;
        for name in [
            "film.mkv",
            "episode.mkv",
            "book.pdf",
            "a.flac",
            "b.flac",
            "copy.mp4",
        ] {
            fs::write(root.join(name), b"data").unwrap();
        }
        Ok(library)
    }

    async fn selection(&self, section: &str) -> Selection {
        let table = match section {
            "movies" => "movie_files",
            "books" => "book_files",
            "albums" => "track_files",
            "tvshows" => "episode_files",
            "versions" => "media_versions",
            _ => unreachable!(),
        };
        let files = sqlx::query_as::<_, (Uuid, String)>(&format!(
            "SELECT id,relative_path FROM {table} ORDER BY relative_path"
        ))
        .fetch_all(&self.pool)
        .await
        .unwrap()
        .into_iter()
        .map(|(id, path)| SelectedFile { id, path })
        .collect::<Vec<_>>();
        Selection {
            section: section.into(),
            id: if section == "versions" {
                files[0].id
            } else {
                self.owner
            },
            episode_id: (section == "tvshows").then_some(self.episode),
            files,
        }
    }

    async fn preview(&self, selected: Selection) -> Reply {
        prepare(&self.pool, self.user, self.media.clone(), selected).await
    }

    async fn token(&self, section: &str) -> Uuid {
        let Json(preview) = self.preview(self.selection(section).await).await.unwrap();
        Uuid::parse_str(preview["token"].as_str().unwrap()).unwrap()
    }

    async fn confirm(&self, token: Uuid) -> Reply {
        execute(&self.pool, self.user, self.media.clone(), token).await
    }
}

fn rejected(response: Reply) {
    let (status, Json(error)) = response.unwrap_err();
    assert!(status.is_client_error(), "{status} {error}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn confirmed_removal_updates_only_the_selected_files() -> Result<(), sqlx::Error> {
    let lib = Library::new().await?;
    let root = lib.media.join("library");
    for (section, paths, cleared) in [
        (
            "versions",
            vec!["copy.mp4"],
            "SELECT NOT EXISTS(SELECT FROM media_versions) AND has_file FROM movies",
        ),
        (
            "tvshows",
            vec!["episode.mkv"],
            "SELECT NOT EXISTS(SELECT FROM episode_files) AND NOT has_file AND episode_file_id IS NULL FROM episodes",
        ),
        (
            "albums",
            vec!["a.flac", "b.flac"],
            "SELECT NOT EXISTS(SELECT FROM track_files) AND NOT has_file AND track_file_id IS NULL FROM tracks",
        ),
        (
            "books",
            vec!["book.pdf"],
            "SELECT NOT EXISTS(SELECT FROM book_files) AND NOT has_file FROM books",
        ),
        (
            "movies",
            vec!["film.mkv"],
            "SELECT NOT EXISTS(SELECT FROM movie_files) AND NOT has_file FROM movies",
        ),
    ] {
        let token = lib.token(section).await;
        for path in &paths {
            assert_eq!(fs::read(root.join(path)).unwrap(), b"data");
        }
        let Json(result) = lib.confirm(token).await.unwrap();
        assert_eq!(result["deleted"], paths.len());
        for path in paths {
            assert!(!root.join(path).try_exists().unwrap());
        }
        assert!(
            sqlx::query_scalar::<_, bool>(cleared)
                .fetch_one(&lib.pool)
                .await?
        );
        if section != "movies" {
            assert_eq!(fs::read(root.join("film.mkv")).unwrap(), b"data");
        }
        rejected(lib.confirm(token).await);
    }
    assert!(fs::read_dir(root).unwrap().next().is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn rejects_other_users_and_stale_album_previews() -> Result<(), sqlx::Error> {
    let lib = Library::new().await?;
    let root = lib.media.join("library");
    let token = lib.token("movies").await;
    rejected(execute(&lib.pool, Uuid::new_v4(), lib.media.clone(), token).await);
    assert_eq!(fs::read(root.join("film.mkv")).unwrap(), b"data");

    // A different user cannot spend the original user's confirmation.
    let Json(result) = lib.confirm(token).await.unwrap();
    assert_eq!(result["deleted"], 1);
    let token = lib.token("albums").await;
    // Replace the last file with a different inode of exactly the same size.
    fs::write(root.join("new"), b"swap").unwrap();
    fs::rename(root.join("new"), root.join("b.flac")).unwrap();
    rejected(lib.confirm(token).await);
    assert_eq!(fs::read(root.join("a.flac")).unwrap(), b"data");
    assert_eq!(fs::read(root.join("b.flac")).unwrap(), b"swap");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 5);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM track_files")
            .fetch_one(&lib.pool)
            .await?,
        2
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn deleting_one_copy_preserves_the_remaining_track() -> Result<(), sqlx::Error> {
    let lib = Library::new().await?;
    let root = lib.media.join("library");
    let mut subset = lib.selection("albums").await;
    subset.files.remove(0);
    let id = subset.files[0].id;
    let Json(preview) = lib.preview(subset).await.unwrap();
    assert_eq!(
        preview["files"],
        json!([{"id":id,"path":"b.flac","bytes":4}])
    );
    let token = Uuid::parse_str(preview["token"].as_str().unwrap()).unwrap();
    let Json(report) = lib.confirm(token).await.unwrap();
    assert_eq!(report["deleted"], 1);
    assert_eq!(fs::read(root.join("a.flac")).unwrap(), b"data");
    assert!(!root.join("b.flac").try_exists().unwrap());
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT has_file AND track_file_id=(SELECT id FROM track_files) FROM tracks"
        )
        .fetch_one(&lib.pool)
        .await?
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn refuses_shared_paths_protected_versions_and_symlinks() -> Result<(), sqlx::Error> {
    let lib = Library::new().await?;
    let root = lib.media.join("library");
    let token = lib.token("movies").await;
    sqlx::query("UPDATE media_versions SET relative_path='film.mkv'")
        .execute(&lib.pool)
        .await?;
    rejected(lib.confirm(token).await);
    rejected(lib.preview(lib.selection("movies").await).await);
    assert_eq!(fs::read(root.join("film.mkv")).unwrap(), b"data");
    sqlx::query("UPDATE media_versions SET relative_path='copy.mp4',encoder='rust-original'")
        .execute(&lib.pool)
        .await?;
    rejected(lib.preview(lib.selection("versions").await).await);
    assert_eq!(fs::read(root.join("copy.mp4")).unwrap(), b"data");
    let mut mismatched = lib.selection("tvshows").await;
    mismatched.files[0].path = "film.mkv".into();
    rejected(lib.preview(mismatched).await);
    let mut wrong_show = lib.selection("tvshows").await;
    wrong_show.id = Uuid::new_v4();
    rejected(lib.preview(wrong_show).await);
    fs::rename(root.join("book.pdf"), root.join("target.pdf")).unwrap();
    symlink("target.pdf", root.join("book.pdf")).unwrap();
    rejected(lib.preview(lib.selection("books").await).await);
    assert_eq!(fs::read(root.join("target.pdf")).unwrap(), b"data");
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn files_of_a_title_that_is_moving_cannot_be_removed() -> Result<(), sqlx::Error> {
    let lib = Library::new().await?;
    let root = lib.media.join("library");
    for (section, owner, path) in [
        ("movies", "movies", "film.mkv"),
        ("versions", "movies", "copy.mp4"),
        ("tvshows", "tv_shows", "episode.mkv"),
        ("albums", "artists", "a.flac"),
        ("books", "authors", "book.pdf"),
    ] {
        // Reviewed before the move started, confirmed while it runs.
        let token = lib.token(section).await;
        let moving = hamster_storage::moving::begin(owner, lib.owner).unwrap();
        let (status, Json(error)) = lib.preview(lib.selection(section).await).await.unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT, "{section} {error}");
        assert_eq!(error["error"], hamster_storage::moving::BUSY);
        let (status, _) = lib.confirm(token).await.unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT, "{section}");
        assert!(root.join(path).exists(), "{section}");
        drop(moving);
    }
    let moving = hamster_storage::moving::begin("tv_shows", lib.owner).unwrap();
    let (status, _) = prepare_series(&lib.pool, lib.user, None, lib.owner, None)
        .await
        .unwrap_err();
    assert_eq!(status, StatusCode::CONFLICT);
    drop(moving);
    Ok(())
}
