use super::*;

#[derive(Debug, PartialEq)]
pub(super) struct Scope {
    pub(super) title: String,
    pub(super) episodes: Vec<Uuid>,
    pub(super) records: Vec<Record>,
    seasons: Vec<(Uuid, i32, bool)>,
    episode_state: Vec<(Uuid, i32, Option<Uuid>, bool)>,
    owners: Vec<(Uuid, bool)>,
}

fn conflict() -> Error {
    fail(
        StatusCode::CONFLICT,
        "The series is busy or its file links changed. Review it again.",
    )
}

pub(super) async fn load(
    conn: &mut PgConnection,
    show: Uuid,
    season: Option<i32>,
    disk: bool,
) -> Result<Scope, Error> {
    if disk {
        records::lock_files(conn).await?;
    }
    let (title, root_id) = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT title,root_folder_id FROM tv_shows WHERE id=$1 FOR UPDATE NOWAIT",
    )
    .bind(show)
    .fetch_optional(&mut *conn)
    .await
    .map_err(records::lock_error)?
    .ok_or_else(|| fail(StatusCode::NOT_FOUND, "TV show not found."))?;
    let seasons = sqlx::query_as::<_, (Uuid, i32, bool)>(
        "SELECT id,season_number,requested IS TRUE FROM seasons
         WHERE tv_show_id=$1 AND ($2::int IS NULL OR season_number=$2)
         ORDER BY id FOR UPDATE NOWAIT",
    )
    .bind(show)
    .bind(season)
    .fetch_all(&mut *conn)
    .await
    .map_err(records::lock_error)?;
    if season.is_some() && seasons.is_empty() {
        return Err(fail(StatusCode::NOT_FOUND, "Season not found."));
    }
    let removing = disk || season.is_none();
    if removing {
        // episodes.episode_file_id has no FK. Prevent new cross-links during removal.
        sqlx::query("LOCK TABLE episodes IN SHARE ROW EXCLUSIVE MODE NOWAIT")
            .execute(&mut *conn)
            .await
            .map_err(records::lock_error)?;
    }
    // Both sides of the relationship must agree before any cascade is safe.
    let season_ids: Vec<_> = seasons.iter().map(|s| s.0).collect();
    let rows = sqlx::query_as::<_, (Uuid, Uuid, i32, Option<Uuid>, bool, bool)>(
        "SELECT e.id,e.season_id,e.episode_number,e.episode_file_id,e.requested IS TRUE,
            e.tv_show_id=$1 AND EXISTS(SELECT FROM seasons s WHERE s.id=e.season_id
               AND s.tv_show_id=$1 AND s.season_number=e.season_number)
         FROM episodes e WHERE (e.tv_show_id=$1 AND ($2::int IS NULL OR e.season_number=$2))
            OR e.season_id=ANY($3) ORDER BY e.id FOR UPDATE NOWAIT",
    )
    .bind(show)
    .bind(season)
    .bind(&season_ids)
    .fetch_all(&mut *conn)
    .await
    .map_err(records::lock_error)?;
    let mut scope = Scope {
        title,
        seasons,
        episodes: vec![],
        episode_state: vec![],
        records: vec![],
        owners: vec![],
    };
    for (episode, parent, number, file, requested, valid) in rows {
        if !valid {
            return Err(conflict());
        }
        scope.episodes.push(episode);
        scope.episode_state.push((parent, number, file, requested));
    }
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT status IN ('queued','downloading','paused','importing') IS TRUE
         FROM downloads WHERE episode_id=ANY($1)
            OR (tv_show_id=$2 AND ($3::int IS NULL OR episode_id IS NULL))
         FOR UPDATE NOWAIT",
    )
    .bind(&scope.episodes)
    .bind(show)
    .bind(season)
    .fetch_all(&mut *conn)
    .await
    .map_err(records::lock_error)?;
    if active.contains(&true) {
        return Err(fail(
            StatusCode::CONFLICT,
            "Finish or cancel active downloads for this selection first.",
        ));
    }
    let primary = sqlx::query_as::<_, (Uuid, Uuid, String, i64, bool)>(
        "SELECT id,episode_id,relative_path,size_bytes,
            tv_show_id=$1 AND episode_id=ANY($2) AND version_label IS NULL
         FROM episode_files WHERE episode_id=ANY($2) OR ($3::int IS NULL AND tv_show_id=$1)
         ORDER BY id FOR UPDATE NOWAIT",
    )
    .bind(show)
    .bind(&scope.episodes)
    .bind(season)
    .fetch_all(&mut *conn)
    .await
    .map_err(records::lock_error)?;
    let versions = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<String>, Option<i64>, bool, bool)>(
        "SELECT id,episode_id,relative_path,size_bytes,status='ready',
            tv_show_id IS NOT DISTINCT FROM $1 AND episode_id IS NOT NULL AND episode_id=ANY($2)
            AND movie_id IS NULL AND (status='ready' OR (status='failed' AND relative_path IS NULL))
            AND encoder IS DISTINCT FROM 'rust-original' AND NOT keep_only AND staged_source_path IS NULL
         FROM media_versions WHERE episode_id=ANY($2) OR ($3::int IS NULL AND tv_show_id=$1)
         ORDER BY id FOR UPDATE NOWAIT"
    ).bind(show).bind(&scope.episodes).bind(season).fetch_all(&mut *conn).await.map_err(records::lock_error)?;
    let files_present = !primary.is_empty() || versions.iter().any(|v| v.4);
    let root = if disk && files_present {
        PathBuf::from(sqlx::query_scalar::<_,String>(
            "SELECT path FROM root_folders WHERE id=$1 AND (media_type='tv' OR media_type IS NULL)
             FOR UPDATE NOWAIT"
        ).bind(root_id).fetch_optional(&mut *conn).await.map_err(records::lock_error)?.ok_or_else(disk_error)?)
    } else {
        PathBuf::new()
    };
    for (id, owner, path, bytes, valid) in primary {
        if removing && !valid {
            return Err(conflict());
        }
        scope.records.push(Record {
            id,
            root: root.clone(),
            path,
            bytes,
        });
        scope.owners.push((owner, false));
    }
    for (id, owner, path, bytes, ready, valid) in versions {
        if removing && !valid {
            return Err(fail(
                StatusCode::CONFLICT,
                "Check linked versions, finish encoding or restore the original first.",
            ));
        }
        if ready {
            if disk && (path.is_none() || bytes.is_none()) {
                return Err(disk_error());
            }
            scope.records.push(Record {
                id,
                root: root.clone(),
                path: path.unwrap_or_default(),
                bytes: bytes.unwrap_or_default(),
            });
            scope.owners.push((owner.ok_or_else(conflict)?, true));
        }
    }
    if removing {
        let invalid = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM episodes e LEFT JOIN episode_files f ON f.id=e.episode_file_id
                WHERE e.episode_file_id IS NOT NULL AND (e.id=ANY($1) OR f.episode_id=ANY($1))
                AND f.episode_id IS DISTINCT FROM e.id)"
        ).bind(&scope.episodes).fetch_one(&mut *conn).await.map_err(db)?;
        if invalid {
            return Err(conflict());
        }
        sqlx::query(
            "SELECT id FROM history WHERE episode_file_id IN
            (SELECT id FROM episode_files WHERE episode_id=ANY($1))
            OR ($2::int IS NULL AND (tv_show_id=$3 OR episode_id=ANY($1))) FOR UPDATE NOWAIT",
        )
        .bind(&scope.episodes)
        .bind(season)
        .bind(show)
        .execute(&mut *conn)
        .await
        .map_err(records::lock_error)?;
    }
    if season.is_none() {
        sqlx::query(
            "SELECT id FROM blacklisted_releases WHERE episode_id=ANY($1) FOR UPDATE NOWAIT",
        )
        .bind(&scope.episodes)
        .execute(&mut *conn)
        .await
        .map_err(records::lock_error)?;
        sqlx::query(
            "SELECT id FROM media_tags WHERE media_type='tvshow' AND media_id=$1 FOR UPDATE NOWAIT",
        )
        .bind(show)
        .execute(&mut *conn)
        .await
        .map_err(records::lock_error)?;
    }
    if disk {
        records::check_paths(conn, &scope.records).await?;
    }
    Ok(scope)
}

// Called in the same transaction as load. Retain history even when its catalog
// targets disappear, clearing only references to rows in this selection.
pub(super) async fn apply(
    conn: &mut PgConnection,
    show: Uuid,
    season: Option<i32>,
    disk: bool,
) -> Result<(), Error> {
    if disk || season.is_none() {
        for sql in [
            "UPDATE history SET episode_file_id=NULL WHERE episode_file_id IN
              (SELECT id FROM episode_files WHERE episode_id IN (SELECT id FROM target))",
            "DELETE FROM media_versions WHERE episode_id IN (SELECT id FROM target)",
            "DELETE FROM episode_files WHERE episode_id IN (SELECT id FROM target)",
        ] {
            let query = format!(
                "WITH target AS (SELECT id FROM episodes WHERE tv_show_id=$1
                AND ($2::int IS NULL OR season_number=$2)) {sql}"
            );
            sqlx::query(&query)
                .bind(show)
                .bind(season)
                .execute(&mut *conn)
                .await
                .map_err(records::lock_error)?;
        }
    }
    if let Some(number) = season {
        sqlx::query(
            "UPDATE seasons SET requested=false,updated_at=now()
            WHERE tv_show_id=$1 AND season_number=$2",
        )
        .bind(show)
        .bind(number)
        .execute(&mut *conn)
        .await
        .map_err(records::lock_error)?;
        sqlx::query(
            "UPDATE episodes SET requested=false,updated_at=now(),
            has_file=CASE WHEN $3 THEN false ELSE has_file END,
            episode_file_id=CASE WHEN $3 THEN NULL ELSE episode_file_id END
            WHERE tv_show_id=$1 AND season_number=$2",
        )
        .bind(show)
        .bind(number)
        .bind(disk)
        .execute(conn)
        .await
        .map_err(records::lock_error)?;
    } else {
        for sql in [
            "UPDATE history SET tv_show_id=NULL WHERE tv_show_id=$1",
            "UPDATE history SET episode_id=NULL WHERE episode_id IN (SELECT id FROM episodes WHERE tv_show_id=$1)",
            "UPDATE downloads SET tv_show_id=NULL WHERE tv_show_id=$1",
            "UPDATE downloads SET episode_id=NULL WHERE episode_id IN (SELECT id FROM episodes WHERE tv_show_id=$1)",
            "DELETE FROM blacklisted_releases WHERE episode_id IN (SELECT id FROM episodes WHERE tv_show_id=$1)",
            "DELETE FROM media_tags WHERE media_type='tvshow' AND media_id=$1",
            "DELETE FROM episodes WHERE tv_show_id=$1",
            "DELETE FROM seasons WHERE tv_show_id=$1",
            "DELETE FROM tv_shows WHERE id=$1",
        ] {
            sqlx::query(sql)
                .bind(show)
                .execute(&mut *conn)
                .await
                .map_err(records::lock_error)?;
        }
    }
    Ok(())
}
