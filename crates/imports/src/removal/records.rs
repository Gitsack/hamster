use super::*;

fn changed() -> Error {
    fail(
        StatusCode::CONFLICT,
        "The selected file changed or is in use. Refresh and review the selection.",
    )
}

pub(super) fn lock_error(error: sqlx::Error) -> Error {
    if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("55P03") {
        changed()
    } else {
        db(error)
    }
}

pub(super) async fn lock_files(conn: &mut PgConnection) -> Result<(), Error> {
    // Paths aren't unique, even within a single table. Prevent new references
    // appearing between the cross-library check and filesystem removal.
    sqlx::query(
        "LOCK TABLE movie_files, episode_files, media_versions, book_files, track_files
         IN SHARE ROW EXCLUSIVE MODE NOWAIT",
    )
    .execute(&mut *conn)
    .await
    .map_err(lock_error)?;
    Ok(())
}

pub(super) async fn load(
    conn: &mut PgConnection,
    selected: &Selection,
    disk: bool,
) -> Result<Vec<Record>, Error> {
    super::moving(&mut *conn, selected).await?;
    let ids: Vec<_> = selected.files.iter().map(|f| f.id).collect();
    if ids.is_empty() || selected.episode_id.is_some() != (selected.section == "tvshows") {
        return Err(fail(StatusCode::BAD_REQUEST, "Check the selected files."));
    }

    if disk {
        lock_files(conn).await?;
    }
    let version = selected.section == "versions";
    let (kind, owner, show) = match selected.section.as_str() {
        "movies" => (Kind::Movie, selected.id, None),
        "books" => (Kind::Book, selected.id, None),
        "albums" => (Kind::Track, selected.id, None),
        "tvshows" => (
            Kind::Episode,
            selected.episode_id.ok_or_else(changed)?,
            Some(selected.id),
        ),
        "versions" if ids == [selected.id] => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT movie_id,episode_id,tv_show_id FROM media_versions
                 WHERE id=$1 AND status='ready' AND encoder IS DISTINCT FROM 'rust-original'
                 AND NOT keep_only AND staged_source_path IS NULL AND size_bytes IS NOT NULL
                 AND relative_path IS NOT NULL FOR UPDATE NOWAIT",
            )
            .bind(selected.id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(lock_error)?;
            match row {
                Some((Some(id), None, None)) => (Kind::Movie, id, None),
                Some((None, Some(id), Some(show))) => (Kind::Episode, id, Some(show)),
                _ => return Err(changed()),
            }
        }
        _ => return Err(changed()),
    };
    let spec = kind.spec();
    let (join, key, guard) = match kind {
        Kind::Track => (
            "albums i JOIN artists p ON p.id=i.artist_id JOIN root_folders r ON r.id=p.root_folder_id",
            "album_id",
            "AND (f.track_id IS NULL OR EXISTS (SELECT FROM tracks t WHERE t.id=f.track_id AND t.album_id=i.id))
             AND NOT EXISTS (SELECT FROM tracks t WHERE t.track_file_id=f.id AND t.album_id<>i.id)",
        ),
        Kind::Episode => (
            spec.join,
            "episode_id",
            "AND i.tv_show_id=$4 AND f.tv_show_id=$4",
        ),
        Kind::Book | Kind::Audiobook => (spec.join, "book_id", ""),
        Kind::Movie => (spec.join, "movie_id", ""),
    };
    let table = if version {
        "media_versions".into()
    } else {
        format!("{}_files", spec.file)
    };
    let sql = format!(
        "SELECT f.id,r.path,f.relative_path,f.size_bytes FROM {join} JOIN {table} f ON f.{key}=i.id
         WHERE i.id=$1 AND f.id=ANY($2) AND (r.media_type=$3 OR r.media_type IS NULL)
         {guard} ORDER BY f.id FOR UPDATE NOWAIT"
    );
    let mut query = sqlx::query_as::<_, (Uuid, String, String, i64)>(&sql)
        .bind(owner)
        .bind(&ids)
        .bind(spec.media);
    if let Some(show) = show {
        query = query.bind(show);
    }
    let rows = query.fetch_all(&mut *conn).await.map_err(lock_error)?;
    if rows.len() != ids.len() {
        return Err(changed());
    }
    let mut records = Vec::with_capacity(rows.len());
    for (id, root, path, bytes) in rows {
        if !selected.files.iter().any(|f| f.id == id && f.path == path) {
            return Err(changed());
        }
        records.push(Record {
            id,
            root: root.into(),
            path,
            bytes,
        });
    }
    if matches!(kind, Kind::Movie | Kind::Episode) {
        let busy = sqlx::query_scalar::<_, bool>(&format!(
            "SELECT EXISTS(SELECT FROM media_versions WHERE {key}=$1 AND
                (status IN ('queued','encoding') OR keep_only OR staged_source_path IS NOT NULL OR encoder='rust-original'))
             OR EXISTS(SELECT FROM {}_files WHERE {key}=$1 AND version_label IS NOT NULL)",
            spec.file
        ))
        .bind(owner)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?;
        if busy {
            return Err(fail(
                StatusCode::CONFLICT,
                "Finish encoding or restore the original before removing files.",
            ));
        }
    }
    if disk {
        check_paths(conn, &records).await?;
    }
    Ok(records)
}

pub(super) async fn check_paths(conn: &mut PgConnection, records: &[Record]) -> Result<(), Error> {
    // Narrow the database scan by filename, then compare actual mapped paths.
    // Two different logical or nested roots can refer to the same local file.
    let names = records
        .iter()
        .map(|f| Path::new(&f.path).file_name()?.to_str())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(changed)?;
    let links = sqlx::query_as::<_, (String, String)>(
        "WITH links(root_id,path) AS (
            SELECT m.root_folder_id,f.relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id
            UNION ALL SELECT t.root_folder_id,f.relative_path FROM episode_files f JOIN tv_shows t ON t.id=f.tv_show_id
            UNION ALL SELECT a.root_folder_id,f.relative_path FROM book_files f JOIN books b ON b.id=f.book_id JOIN authors a ON a.id=b.author_id
            UNION ALL SELECT a.root_folder_id,f.relative_path FROM track_files f JOIN albums b ON b.id=f.album_id JOIN artists a ON a.id=b.artist_id
            UNION ALL SELECT coalesce(m.root_folder_id,t.root_folder_id),p.path FROM media_versions v
                LEFT JOIN movies m ON m.id=v.movie_id LEFT JOIN tv_shows t ON t.id=v.tv_show_id
                CROSS JOIN LATERAL (VALUES (v.relative_path), (v.staged_source_path)) p(path)
        )
        SELECT r.path,l.path FROM links l JOIN root_folders r ON r.id=l.root_id
        WHERE split_part(l.path,'/',-1)=ANY($1::text[])",
    )
    .bind(names)
    .fetch_all(conn)
    .await
    .map_err(db)?;
    let mut references = HashMap::new();
    for (root, path) in links {
        let local = files::local(&Path::new(&root).join(path));
        *references.entry(local).or_insert(0) += 1;
    }
    if records
        .iter()
        .any(|f| references.get(&files::local(&f.root.join(&f.path))) != Some(&1))
    {
        return Err(fail(
            StatusCode::CONFLICT,
            "A file has multiple library links. Review its links before deleting it.",
        ));
    }
    Ok(())
}

// Called only after load has verified and locked every selected id and owner.
pub(super) async fn remove(conn: &mut PgConnection, selected: &Selection) -> Result<(), Error> {
    let (table, update) = match selected.section.as_str() {
        "movies" => ("movie_files", "UPDATE movies SET has_file=EXISTS(SELECT FROM movie_files WHERE movie_id=$1),updated_at=now() WHERE id=$1"),
        "books" => ("book_files", "UPDATE books SET has_file=EXISTS(SELECT FROM book_files WHERE book_id=$1),updated_at=now() WHERE id=$1"),
        "tvshows" => ("episode_files",
            "UPDATE episodes e SET has_file=(f.id IS NOT NULL),episode_file_id=f.id,updated_at=now()
             FROM (SELECT (SELECT x.id FROM episode_files x JOIN episodes i ON i.id=x.episode_id AND i.tv_show_id=x.tv_show_id
                   WHERE i.id=$1 ORDER BY (i.episode_file_id=x.id) DESC,x.date_added DESC NULLS LAST,x.id LIMIT 1) AS id) f
             WHERE e.id=$1"),
        "albums" => ("track_files",
            "WITH remaining AS (
                SELECT t.id,(SELECT f.id FROM track_files f WHERE f.album_id=t.album_id
                    AND (f.track_id=t.id OR (f.track_id IS NULL AND f.id=t.track_file_id))
                    ORDER BY (f.id=t.track_file_id) DESC,f.id LIMIT 1) AS file_id
                FROM tracks t WHERE t.album_id=$1)
             UPDATE tracks t SET has_file=(r.file_id IS NOT NULL),track_file_id=r.file_id,updated_at=now()
             FROM remaining r WHERE t.id=r.id"),
        "versions" => ("media_versions", ""),
        _ => return Err(changed()),
    };
    let ids: Vec<_> = selected.files.iter().map(|f| f.id).collect();
    let result = sqlx::query(&format!("DELETE FROM {table} WHERE id=ANY($1)"))
        .bind(&ids)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    if result.rows_affected() != ids.len() as u64 {
        return Err(changed());
    }
    if !update.is_empty() {
        sqlx::query(update)
            .bind(selected.episode_id.unwrap_or(selected.id))
            .execute(conn)
            .await
            .map_err(db)?;
    }
    Ok(())
}
