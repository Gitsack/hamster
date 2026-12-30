//! Swap a single secondary with its primary, in place. The version slot keeps
//! its label and profile, preventing a second encode of the promoted copy.
//! Its rollback envelope stores the primary-only quality fields alongside the
//! original JSON and associates it with the specific promoted file.
use super::*;
use sqlx::Row;
use std::os::unix::fs::MetadataExt;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Confirm {
    pub version_id: Uuid,
    pub path: String,
    pub confirm: String,
}
/// Refuse while the version's title moves to another library folder.
async fn moving(pool: &PgPool, version: Uuid) -> Result<(), Error> {
    let owner = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>)>(
        "SELECT movie_id,tv_show_id FROM media_versions WHERE id=$1",
    )
    .bind(version)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let busy = match owner {
        Some((Some(movie), _)) => hamster_storage::moving::busy("movies", movie),
        Some((None, Some(show))) => hamster_storage::moving::busy("tv_shows", show),
        _ => false,
    };
    if busy {
        return Err(error(StatusCode::CONFLICT, hamster_storage::moving::BUSY));
    }
    Ok(())
}

fn conflict() -> Error {
    error(
        StatusCode::CONFLICT,
        "Files changed, ambiguous or in use. Refresh and check both copies.",
    )
}
pub(super) async fn movie(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(body): Json<Confirm>,
) -> Reply {
    if id != body.version_id {
        return Err(bad("Confirm the selected version."));
    }
    swap(pool, None, body).await
}
pub(super) async fn episode(
    State(pool): State<PgPool>,
    Path(show): Path<Uuid>,
    Json(body): Json<Confirm>,
) -> Reply {
    swap(pool, Some(show), body).await
}
pub(super) async fn unlink(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(body): Json<Confirm>,
) -> Reply {
    if id != body.version_id || body.confirm != "unlink" {
        return Err(bad("Confirm unlinking this copy."));
    }
    moving(&pool, id).await?;
    let result=sqlx::query("DELETE FROM media_versions WHERE id=$1 AND status='ready' AND relative_path=$2
        AND encoder IS DISTINCT FROM 'rust-original' AND NOT keep_only AND staged_source_path IS NULL")
        .bind(id).bind(body.path).execute(&pool).await.map_err(db)?;
    if result.rows_affected() != 1 {
        return Err(conflict());
    }
    Ok(Json(json!({"unlinked":id})))
}

async fn inspect(root: &str, path: &str, size: i64) -> Result<(u64, u64, f64), Error> {
    let file = hamster_playback::file::open(root.to_owned(), path.to_owned())
        .await
        .map_err(|_| conflict())?;
    if !file.mime.starts_with("video/") {
        return Err(conflict());
    }
    let mut fd = file.file.into_std().await;
    let meta = fd.metadata().map_err(|_| conflict())?;
    if size <= 0 || meta.len() != size as u64 {
        return Err(conflict());
    }
    let (duration, _) = encode::probe(&mut fd).await.map_err(bad)?;
    Ok((meta.dev(), meta.ino(), duration))
}

async fn swap(pool: PgPool, show: Option<Uuid>, body: Confirm) -> Reply {
    moving(&pool, body.version_id).await?;
    let _slot = ENCODER.try_acquire().map_err(|_| conflict())?;
    let mut tx = pool.begin().await.map_err(db)?;
    let id = body.version_id;
    let version = sqlx::query(
        "SELECT coalesce(movie_id,episode_id) AS owner,size_bytes,label,
        encoder IS NOT DISTINCT FROM 'rust-original' AS restore
        FROM media_versions WHERE id=$1 AND status='ready' AND relative_path=$2
        AND NOT keep_only AND staged_source_path IS NULL AND tv_show_id IS NOT DISTINCT FROM $3
        AND (episode_id IS NOT NULL)=($3::uuid IS NOT NULL) AND size_bytes IS NOT NULL FOR UPDATE",
    )
    .bind(id)
    .bind(&body.path)
    .bind(show)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or_else(conflict)?;
    let restore: bool = version.get("restore");
    if body.confirm != if restore { "restore" } else { "promote" } {
        return Err(bad("Confirm the requested swap."));
    }
    let owner: Uuid = version.get("owner");
    let (table, key, join) = if show.is_some() {
        (
            "episode_files",
            "episode_id",
            "JOIN episodes e ON e.id=f.episode_id AND e.tv_show_id=f.tv_show_id JOIN tv_shows o ON o.id=e.tv_show_id",
        )
    } else {
        (
            "movie_files",
            "movie_id",
            "JOIN movies o ON o.id=f.movie_id",
        )
    };
    let files = sqlx::query(&format!(
        "SELECT f.id,f.relative_path,f.size_bytes,f.version_label,r.path,o.id AS parent
        FROM {table} f {join} JOIN root_folders r ON r.id=o.root_folder_id
        WHERE f.{key}=$1 LIMIT 2 FOR UPDATE OF f FOR SHARE OF o,r"
    ))
    .bind(owner)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let [file] = files.as_slice() else {
        return Err(conflict());
    };
    let label: Option<&str> = file.get("version_label");
    if label != restore.then(|| version.get::<&str, _>("label"))
        || show.is_some_and(|s| s != file.get::<Uuid, _>("parent"))
    {
        return Err(conflict());
    }
    let active = sqlx::query_scalar::<_, bool>(&format!(
        "SELECT EXISTS(SELECT 1 FROM media_versions
        WHERE {key}=$1 AND status IN ('queued','encoding'))"
    ))
    .bind(owner)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if active {
        return Err(conflict());
    }
    let root = file.get("path");
    let (dev, ino, duration) =
        inspect(root, file.get("relative_path"), file.get("size_bytes")).await?;
    let (other_dev, other_ino, length) =
        inspect(root, &body.path, version.get("size_bytes")).await?;
    if (dev, ino) == (other_dev, other_ino) || (length - duration).abs() > 1.0 {
        return Err(conflict());
    }
    // PostgreSQL uses one snapshot for both updates, so neither reads the
    // other's new values. Refuse to restore over a different primary.
    let count=sqlx::query_scalar::<_,i64>(&format!("WITH primary_change AS (
        UPDATE {table} f SET relative_path=v.relative_path,size_bytes=v.size_bytes,
            media_info=CASE WHEN NOT $3 THEN v.media_info WHEN (v.media_info->>'is_null')::boolean THEN NULL ELSE v.media_info->'info' END,
            quality=CASE WHEN $3 THEN v.media_info->>'quality' END,
            quality_origin=CASE WHEN $3 THEN nullif((v.media_info->'origin')::jsonb,'null') END,
            version_label=CASE WHEN NOT $3 THEN v.label END,updated_at=now()
        FROM media_versions v WHERE f.id=$1 AND v.id=$2
            AND (NOT $3 OR (v.media_info->>'file'=f.id::text AND v.media_info->>'promoted'=f.relative_path))
        RETURNING f.id
    ), secondary_change AS (
        UPDATE media_versions v SET relative_path=f.relative_path,size_bytes=f.size_bytes,
            media_info=CASE WHEN $3 THEN f.media_info ELSE json_build_object('file',f.id,'promoted',v.relative_path,
                'quality',f.quality,'origin',f.quality_origin,'info',f.media_info,'is_null',f.media_info IS NULL,'encoder',v.encoder) END,
            encoder=CASE WHEN $3 THEN v.media_info->>'encoder' ELSE 'rust-original' END,updated_at=now()
        FROM {table} f JOIN primary_change p ON f.id=p.id WHERE v.id=$2 RETURNING v.id
    ) SELECT count(*) FROM secondary_change"))
        .bind(file.get::<Uuid,_>("id")).bind(id).bind(restore).fetch_one(&mut *tx).await.map_err(db)?;
    if count != 1 {
        return Err(conflict());
    }
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"versionId":id,"restored":restore})))
}
