//! Database-only unlinking. These endpoints never open or modify filesystem paths.
use super::*;
use axum::{extract::Path as Param, routing::delete};

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/files/links/{section}/{id}", get(list))
        .route("/files/sync-status", post(sync))
        .route("/movies/{id}/file", delete(movie))
        .route("/books/{id}/file", delete(book))
        .route("/albums/{id}/file", delete(album))
        .route("/tvshows/{id}/episodes/{episode_id}/file", delete(episode))
}

pub(super) fn authorize(user: &User, write: bool) -> Result<(), Error> {
    if !user.is_admin
        || (write
            && !matches!(
                std::env::var("HAMSTER_WRITABLE").as_deref(),
                Ok("1" | "true")
            ))
    {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Confirm {
    mode: String,
    file_ids: Vec<Uuid>,
}

async fn list(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param((section, id)): Param<(String, Uuid)>,
) -> Reply {
    authorize(&user, false)?;
    let sql = match section.as_str() {
        "movies" => {
            "SELECT json_build_object('id',id,'path',relative_path,'size',size_bytes,'quality',quality,'origin',to_jsonb(f)->'quality_origin') FROM movie_files f WHERE movie_id=$1 ORDER BY relative_path,id"
        }
        "books" => {
            "SELECT json_build_object('id',id,'path',relative_path,'size',size_bytes) FROM book_files WHERE book_id=$1 ORDER BY relative_path,id"
        }
        "albums" => {
            "SELECT json_build_object('id',id,'path',relative_path,'size',size_bytes) FROM track_files WHERE album_id=$1 ORDER BY relative_path,id"
        }
        "tvshows" => {
            "SELECT json_build_object('id',f.id,'path',f.relative_path,'size',f.size_bytes,'quality',f.quality,'origin',to_jsonb(f)->'quality_origin','episodeId',e.id,'label',concat('S',e.season_number,' E',e.episode_number,' · ',e.title)) FROM episode_files f JOIN episodes e ON e.id=f.episode_id AND f.tv_show_id=e.tv_show_id WHERE e.tv_show_id=$1 ORDER BY e.season_number,e.episode_number,f.id"
        }
        _ => return Err(fail(StatusCode::NOT_FOUND, "Unsupported library.")),
    };
    Ok(Json(Value::Array(
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_all(&pool)
            .await
            .map_err(db)?,
    )))
}

macro_rules! handler {
    ($name:ident,$kind:expr) => {
        async fn $name(
            State(pool): State<PgPool>,
            Extension(user): Extension<User>,
            Param(id): Param<Uuid>,
            Json(confirm): Json<Confirm>,
        ) -> Reply {
            authorize(&user, true)?;
            unlink(&pool, $kind, id, None, confirm).await
        }
    };
}
handler!(movie, Kind::Movie);
handler!(book, Kind::Book);
handler!(album, Kind::Track);
async fn episode(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param((show, id)): Param<(Uuid, Uuid)>,
    Json(confirm): Json<Confirm>,
) -> Reply {
    authorize(&user, true)?;
    unlink(&pool, Kind::Episode, id, Some(show), confirm).await
}

async fn unlink(
    pool: &PgPool,
    kind: Kind,
    id: Uuid,
    show: Option<Uuid>,
    mut confirm: Confirm,
) -> Reply {
    if confirm.mode != "unlink" || confirm.file_ids.is_empty() {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Confirm the current file links before unlinking.",
        ));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let lock = match kind {
        Kind::Movie => "SELECT id FROM movies WHERE id=$1 FOR UPDATE",
        Kind::Book | Kind::Audiobook => "SELECT id FROM books WHERE id=$1 FOR UPDATE",
        Kind::Episode => "SELECT id FROM episodes WHERE id=$1 AND tv_show_id=$2 FOR UPDATE",
        Kind::Track => "SELECT id FROM albums WHERE id=$1 FOR UPDATE",
    };
    let mut q = sqlx::query_scalar::<_, Uuid>(lock).bind(id);
    if kind == Kind::Episode {
        q = q.bind(show)
    }
    q.fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "Library entry not found."))?;
    let spec = kind.spec();
    let owner = if kind == Kind::Track {
        "album"
    } else {
        spec.file
    };
    let mut sql = format!("SELECT id FROM {}_files WHERE {owner}_id=$1", spec.file);
    if kind == Kind::Episode {
        sql.push_str(" AND tv_show_id=$2")
    }
    sql.push_str(" ORDER BY id FOR UPDATE");
    let mut query = sqlx::query_scalar::<_, Uuid>(&sql).bind(id);
    if kind == Kind::Episode {
        query = query.bind(show)
    }
    let ids = query.fetch_all(&mut *tx).await.map_err(db)?;
    confirm.file_ids.sort_unstable();
    if ids != confirm.file_ids {
        return Err(fail(
            StatusCode::CONFLICT,
            "File links changed. Review them again.",
        ));
    }
    let remove = format!("DELETE FROM {}_files WHERE id=ANY($1)", spec.file);
    let count = sqlx::query(&remove)
        .bind(&ids)
        .execute(&mut *tx)
        .await
        .map_err(db)?
        .rows_affected();
    if count != ids.len() as u64 {
        return Err(stale());
    }
    let update = match kind {
        Kind::Movie => "UPDATE movies SET has_file=false,updated_at=now() WHERE id=$1",
        Kind::Book | Kind::Audiobook => {
            "UPDATE books SET has_file=false,updated_at=now() WHERE id=$1"
        }
        Kind::Episode => {
            "UPDATE episodes SET has_file=false,episode_file_id=NULL,updated_at=now() WHERE id=$1"
        }
        Kind::Track => {
            "UPDATE tracks SET has_file=false,track_file_id=NULL,updated_at=now() WHERE album_id=$1"
        }
    };
    sqlx::query(update)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({"success":true,"id":id,"unlinked":count,"fileDeleted":false,"message":"Links removed. Files remain on disk."}),
    ))
}

async fn sync(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    authorize(&user, true)?;
    reconcile(&pool).await
}
pub(super) async fn reconcile(pool: &PgPool) -> Reply {
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let mut results = json!({});
    for kind in [Kind::Movie, Kind::Episode, Kind::Book, Kind::Track] {
        let s = kind.spec();
        let predicate = match kind {
            Kind::Movie => "f.movie_id=i.id",
            Kind::Book | Kind::Audiobook => "f.book_id=i.id",
            Kind::Episode => "f.episode_id=i.id AND f.tv_show_id=i.tv_show_id",
            Kind::Track => {
                "f.album_id=i.album_id AND (f.track_id=i.id OR (f.track_id IS NULL AND f.id=i.track_file_id))"
            }
        };
        let sql=format!("WITH flags AS (SELECT i.id,EXISTS(SELECT FROM {f}_files f WHERE {predicate}) AS available FROM {t} i)
            UPDATE {t} i SET has_file=flags.available,updated_at=now() FROM flags WHERE i.id=flags.id AND i.has_file IS DISTINCT FROM flags.available", t=s.table,f=s.file);
        let count = sqlx::query(&sql)
            .execute(&mut *tx)
            .await
            .map_err(db)?
            .rows_affected();
        results[s.table] = json!({"updated":count});
    }
    // Older scans linked files through track_files.track_id only. Point each
    // track at its file too, and drop pointers to files on another album.
    let linked = sqlx::query(
        "WITH best AS (SELECT t.id,(SELECT f.id FROM track_files f WHERE f.album_id=t.album_id
             AND (f.track_id=t.id OR (f.track_id IS NULL AND f.id=t.track_file_id))
             ORDER BY (f.id=t.track_file_id) DESC NULLS LAST,f.date_added DESC NULLS LAST,f.id LIMIT 1) AS file_id
           FROM tracks t)
         UPDATE tracks t SET track_file_id=b.file_id,updated_at=now() FROM best b
         WHERE t.id=b.id AND t.track_file_id IS DISTINCT FROM b.file_id",
    )
    .execute(&mut *tx)
    .await
    .map_err(db)?
    .rows_affected();
    results["tracks"]["linked"] = json!(linked);
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({"success":true,"message":"Availability synced from file records.","results":results}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_admins_can_manage_links() {
        let user = User {
            id: Uuid::new_v4(),
            email: String::new(),
            full_name: None,
            is_admin: false,
        };
        assert_eq!(authorize(&user, true).unwrap_err().0, StatusCode::FORBIDDEN);
        assert!(authorize(&user, false).is_err());
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn unlink_is_scoped_and_requires_a_current_snapshot() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql(
            "SET search_path TO pg_temp,pg_catalog;
            CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
            CREATE TEMP TABLE books (LIKE public.books INCLUDING DEFAULTS);
            CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
            CREATE TEMP TABLE tracks (LIKE public.tracks INCLUDING DEFAULTS);
            CREATE TEMP TABLE episodes (LIKE public.episodes INCLUDING DEFAULTS);
            CREATE TEMP TABLE movie_files (LIKE public.movie_files INCLUDING DEFAULTS);
            CREATE TEMP TABLE book_files (LIKE public.book_files INCLUDING DEFAULTS);
            CREATE TEMP TABLE track_files (LIKE public.track_files INCLUDING DEFAULTS);
            CREATE TEMP TABLE episode_files (LIKE public.episode_files INCLUDING DEFAULTS);",
        )
        .execute(&pool)
        .await?;
        let id = Uuid::new_v4();
        for sql in [
            "INSERT INTO movies(id,title,created_at) VALUES($1,'Film',now())",
            "INSERT INTO books(id,title,author_id,created_at) VALUES($1,'Book',$1,now())",
            "INSERT INTO albums(id,title,artist_id,created_at) VALUES($1,'Album',$1,now())",
            "INSERT INTO tracks(id,title,track_number,album_id,created_at) VALUES($1,'Track',1,$1,now())",
            "INSERT INTO episodes(id,season_id,tv_show_id,season_number,episode_number,created_at) VALUES($1,$1,$1,1,1,now())",
            "INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'film.mkv',1,now())",
            "INSERT INTO book_files(book_id,relative_path,size_bytes,created_at) VALUES($1,'book.pdf',1,now())",
            "INSERT INTO track_files(track_id,album_id,relative_path,size_bytes,created_at) VALUES($1,$1,'audio.flac',1,now()),(NULL,$1,'other.flac',1,now())",
            "INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at) VALUES($1,$1,'s01e01.mp4',1,now())",
        ] {
            sqlx::query(sql).bind(id).execute(&pool).await?;
        }
        let Json(report) = reconcile(&pool).await.unwrap();
        for kind in [Kind::Movie, Kind::Book, Kind::Track, Kind::Episode] {
            let spec = kind.spec();
            assert_eq!(report["results"][spec.table]["updated"], 1);
            let ids: Vec<Uuid> = sqlx::query_scalar(&format!("SELECT id FROM {}_files", spec.file))
                .fetch_all(&pool)
                .await?;
            let confirm = || Confirm {
                mode: "unlink".into(),
                file_ids: ids.clone(),
            };
            let show = (kind == Kind::Episode).then_some(id);
            if kind == Kind::Episode {
                assert_eq!(
                    unlink(&pool, kind, id, Some(Uuid::new_v4()), confirm())
                        .await
                        .unwrap_err()
                        .0,
                    StatusCode::NOT_FOUND
                );
            }
            let stale = Confirm {
                mode: "unlink".into(),
                file_ids: vec![Uuid::new_v4()],
            };
            assert_eq!(
                unlink(&pool, kind, id, show, stale).await.unwrap_err().0,
                StatusCode::CONFLICT
            );
            let Json(result) = unlink(&pool, kind, id, show, confirm()).await.unwrap();
            assert_eq!(result["fileDeleted"], false);
            assert_eq!(result["unlinked"], ids.len());
            assert!(
                !sqlx::query_scalar::<_, bool>(&format!(
                    "SELECT has_file FROM {} WHERE id=$1",
                    spec.table
                ))
                .bind(id)
                .fetch_one(&pool)
                .await?
            );
        }
        Ok(())
    }
}
