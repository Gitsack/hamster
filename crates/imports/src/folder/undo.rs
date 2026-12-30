//! Takes back what one check added, title by title. Only records are removed. A title
//! that anyone used or changed since stays with its files. No code here opens a file.
use super::*;

#[derive(Deserialize, Clone)]
struct Added {
    section: String,
    library_id: Uuid,
    created: bool,
    snapshot: Option<Value>,
    files: Vec<Linked>,
}

#[derive(Deserialize, Clone)]
struct Linked {
    id: Uuid,
    item: Uuid,
    file: Uuid,
    path: String,
    requested: bool,
    review: Vec<Uuid>,
}

async fn added(conn: &mut PgConnection, check: Uuid) -> Result<Vec<Added>, Error> {
    decode(
        sqlx::query_scalar(
            "SELECT to_jsonb(t)||jsonb_build_object('files',jsonb_agg(jsonb_build_object('id',f.id,'item',f.item_id,
                'file',f.file_id,'path',f.relative_path,'requested',f.was_requested,'review',f.review_ids) ORDER BY f.id))
             FROM folder_check_titles t JOIN folder_check_files f ON f.title_id=t.id
             WHERE t.check_id=$1 AND f.state='added' AND t.library_id IS NOT NULL GROUP BY t.id ORDER BY t.id",
        )
        .bind(check)
        .fetch_all(conn)
        .await
        .map_err(db)?,
    )
}

/// Two names in a folder can mean the same show. Its files are then judged together.
fn grouped(rows: Vec<Added>) -> Vec<Added> {
    let mut found: Vec<Added> = Vec::new();
    for row in rows {
        match found.iter_mut().find(|a| a.library_id == row.library_id) {
            Some(first) => {
                first.created |= row.created;
                first.snapshot = first.snapshot.take().or(row.snapshot);
                first.files.extend(row.files);
            }
            None => found.push(row),
        }
    }
    found
}

fn tables(section: &str) -> (&'static str, &'static str, &'static str) {
    if section == "movies" {
        ("movies", "movies", "movie")
    } else {
        ("tv_shows", "episodes", "episode")
    }
}

/// Why a title stays. Empty if nothing happened since. Locks the title when undoing.
async fn reasons(
    conn: &mut PgConnection,
    check: Uuid,
    title: &Added,
    lock: bool,
) -> Result<Vec<String>, Error> {
    let (table, items, file) = tables(&title.section);
    let lock = if lock { " FOR UPDATE" } else { "" };
    let present = sqlx::query(&format!("SELECT FROM {table} WHERE id=$1{lock}"))
        .bind(title.library_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db)?
        .is_some();
    if !present {
        return Ok(vec!["removed".into()]);
    }
    if hamster_storage::moving::busy(table, title.library_id) {
        return Ok(vec!["moving".into()]);
    }
    let ids: Vec<_> = title.files.iter().map(|f| f.item).collect();
    let records: Vec<_> = title.files.iter().map(|f| f.file).collect();
    let paths: Vec<_> = title.files.iter().map(|f| f.path.as_str()).collect();
    if items == "episodes" {
        sqlx::query(&format!(
            "SELECT FROM episodes WHERE tv_show_id=$1 ORDER BY id{lock}"
        ))
        .bind(title.library_id)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    }
    let mut found: Vec<String> =
        sqlx::query_scalar(include_str!("activity.sql"))
            .bind(title.library_id)
            .bind(&title.section)
            .bind(&ids)
            .bind(
                sqlx::query_scalar::<
                    _,
                    Option<sqlx::types::chrono::DateTime<sqlx::types::chrono::Utc>>,
                >("SELECT added_at FROM folder_checks WHERE id=$1")
                .bind(check)
                .fetch_one(&mut *conn)
                .await
                .map_err(db)?,
            )
            .bind(&records)
            .bind(title.created)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?;
    let same: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM {file}_files f JOIN unnest($1::uuid[],$2::uuid[],$3::text[]) AS x(id,item,path)
         ON x.id=f.id AND x.item=f.{file}_id AND x.path=f.relative_path"
    ))
    .bind(&records)
    .bind(&ids)
    .bind(&paths)
    .fetch_one(&mut *conn)
    .await
    .map_err(db)?;
    if same != title.files.len() as i64 {
        found.push("file_changed".into());
    }
    let now: Value = sqlx::query_scalar(add::snapshot(&title.section))
        .bind(title.library_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?;
    let before = title.snapshot.clone().unwrap_or_default();
    for (key, reason) in [("requested", "requested"), ("monitored", "followed")] {
        if now[key] != before[key] {
            found.push(reason.into());
        }
    }
    if ["title", "year", "tmdb", "kind", "type", "profile", "folder"]
        .iter()
        .any(|key| now[*key] != before[*key])
    {
        found.push("edited".into());
    }
    found.sort();
    found.dedup();
    Ok(found)
}

pub(super) async fn preview(conn: &mut PgConnection, check: &Check) -> Result<Value, Error> {
    let titles = grouped(added(conn, check.id).await?);
    let (mut remove, mut restore, mut files, mut wanted) = (0, 0, 0, 0);
    let mut stays = Vec::new();
    for title in &titles {
        let why = reasons(conn, check.id, title, false).await?;
        if !why.is_empty() {
            let (table, ..) = tables(&title.section);
            let name: Option<(String, Option<i32>)> =
                sqlx::query_as(&format!("SELECT title,year FROM {table} WHERE id=$1"))
                    .bind(title.library_id)
                    .fetch_optional(&mut *conn)
                    .await
                    .map_err(db)?;
            let snapshot = title.snapshot.clone().unwrap_or_default();
            let (name, year) = match name {
                Some((name, year)) => (json!(name), json!(year)),
                None => (snapshot["title"].clone(), snapshot["year"].clone()),
            };
            stays.push(
                json!({"section":title.section,"id":title.library_id,"title":name,"year":year,
                "files":title.files.len(),"reasons":why}),
            );
            continue;
        }
        files += title.files.len();
        if title.created {
            remove += 1
        } else {
            restore += 1;
            wanted += title.files.iter().filter(|f| f.requested).count();
        }
    }
    Ok(json!({"remove":remove,"restore":restore,"files":files,"wanted":wanted,"stays":stays}))
}

pub(super) async fn run(pool: &PgPool, check: &Check) -> Result<(), Error> {
    let titles = grouped(added(&mut *pool.acquire().await.map_err(db)?, check.id).await?);
    for title in titles {
        let mut tx = pool.begin().await.map_err(db)?;
        let why = reasons(&mut tx, check.id, &title, true).await?;
        if why.is_empty() {
            revert(&mut tx, &title).await?;
            tx.commit().await.map_err(db)?;
        }
    }
    sqlx::query("UPDATE folder_checks SET undone_at=now() WHERE id=$1")
        .bind(check.id)
        .execute(pool)
        .await
        .map_err(db)?;
    advance(pool, check.id, "added").await
}

async fn revert(conn: &mut PgConnection, title: &Added) -> Result<(), Error> {
    let (table, items, file) = tables(&title.section);
    let records: Vec<_> = title.files.iter().map(|f| f.file).collect();
    let link = if file == "episode" {
        ",episode_file_id=NULL"
    } else {
        ""
    };
    sqlx::query(&format!(
        "UPDATE {items} i SET has_file=false,requested=x.requested{link},updated_at=now()
         FROM unnest($1::uuid[],$2::boolean[]) AS x(id,requested) WHERE i.id=x.id"
    ))
    .bind(title.files.iter().map(|f| f.item).collect::<Vec<_>>())
    .bind(title.files.iter().map(|f| f.requested).collect::<Vec<_>>())
    .execute(&mut *conn)
    .await
    .map_err(db)?;
    sqlx::query(&format!("DELETE FROM {file}_files WHERE id=ANY($1)"))
        .bind(&records)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    if title.created {
        sqlx::query(&format!("DELETE FROM {table} WHERE id=$1"))
            .bind(title.library_id)
            .execute(&mut *conn)
            .await
            .map_err(db)?;
    }
    let reviews: Vec<Uuid> = title.files.iter().flat_map(|f| f.review.clone()).collect();
    sqlx::query("UPDATE unmatched_files SET status='pending',updated_at=now() WHERE id=ANY($1) AND status='matched'")
        .bind(reviews)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    sqlx::query("UPDATE folder_check_files SET state='undone' WHERE id=ANY($1)")
        .bind(title.files.iter().map(|f| f.id).collect::<Vec<_>>())
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    Ok(())
}
