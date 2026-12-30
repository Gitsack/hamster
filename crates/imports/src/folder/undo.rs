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

impl Added {
    fn tmdb(&self) -> Option<&str> {
        self.snapshot.as_ref()?["tmdb"].as_str()
    }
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

type Moment = Option<sqlx::types::chrono::DateTime<sqlx::types::chrono::Utc>>;

async fn added_at(conn: &mut PgConnection, check: Uuid) -> Result<Moment, Error> {
    sqlx::query_scalar("SELECT added_at FROM folder_checks WHERE id=$1")
        .bind(check)
        .fetch_one(conn)
        .await
        .map_err(db)
}

/// Traces of use that a lock on the title does not hold back.
async fn used(conn: &mut PgConnection, title: &Added, since: Moment) -> Result<Vec<String>, Error> {
    sqlx::query_scalar(include_str!("used.sql"))
        .bind(title.library_id)
        .bind(&title.section)
        .bind(title.files.iter().map(|f| f.item).collect::<Vec<_>>())
        .bind(since)
        .bind(title.files.iter().map(|f| f.file).collect::<Vec<_>>())
        .bind(title.created)
        .bind(title.tmdb())
        .fetch_one(conn)
        .await
        .map_err(db)
}

fn tables(section: &str) -> (&'static str, &'static str, &'static str) {
    if section == "movies" {
        ("movies", "movies", "movie")
    } else {
        ("tv_shows", "episodes", "episode")
    }
}

/// Someone else is changing the title right now.
const HELD: StatusCode = StatusCode::LOCKED;

/// Holds a title and its episodes until the transaction ends. Members' saves and requests
/// come first or wait. Others may hold episodes in another order, so this gives up before PostgreSQL has
/// to end one of the two. `run` then tries again.
async fn lock(conn: &mut PgConnection, title: &Added) -> Result<(), Error> {
    let held = |error: sqlx::Error| match error.as_database_error().and_then(|e| e.code()) {
        Some(code) if matches!(code.as_ref(), "55P03" | "40P01") => fail(
            HELD,
            "A title is being changed by someone else. Continue in a moment.",
        ),
        _ => db(error),
    };
    let (table, items, _) = tables(&title.section);
    sqlx::query("SET LOCAL lock_timeout='300ms'")
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    let kind = if items == "movies" { "movie" } else { "tv" };
    hamster_storage::turns::remove(conn, title.library_id, kind, title.tmdb())
        .await
        .map_err(held)?;
    sqlx::query(&format!("SELECT FROM {table} WHERE id=$1 FOR UPDATE"))
        .bind(title.library_id)
        .execute(&mut *conn)
        .await
        .map_err(held)?;
    if items == "episodes" {
        sqlx::query("SELECT FROM episodes WHERE tv_show_id=$1 ORDER BY id FOR UPDATE")
            .bind(title.library_id)
            .execute(&mut *conn)
            .await
            .map_err(held)?;
    }
    sqlx::query("SET LOCAL lock_timeout TO DEFAULT")
        .execute(conn)
        .await
        .map_err(db)?;
    Ok(())
}

/// Why a title stays. Empty if nothing happened since.
async fn reasons(
    conn: &mut PgConnection,
    check: Uuid,
    title: &Added,
) -> Result<Vec<String>, Error> {
    let (table, _, file) = tables(&title.section);
    let present = sqlx::query(&format!("SELECT FROM {table} WHERE id=$1"))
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
    let since = added_at(conn, check).await?;
    let mut found: Vec<String> = sqlx::query_scalar(include_str!("activity.sql"))
        .bind(title.library_id)
        .bind(&title.section)
        .bind(&ids)
        .bind(since)
        .bind(&records)
        .bind(title.created)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?;
    found.extend(used(conn, title, since).await?);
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
    if now["monitored"] != before["monitored"] {
        found.push("followed".into());
    }
    // A request that someone cancelled since must not come back with the old state.
    let mut requests = vec![(&before["requested"], &now["requested"])];
    if let Some(seasons) = before["seasons"].as_object() {
        requests.extend(seasons.iter().map(|(n, was)| (was, &now["seasons"][n])));
    }
    for (_, is) in requests.into_iter().filter(|(was, is)| was != is) {
        let reason = if *is == json!(true) {
            "requested"
        } else {
            "unrequested"
        };
        found.push(reason.into());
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
        let why = reasons(conn, check.id, title).await?;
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
        let mut tries = 0;
        while let Err((status, body)) = take_back(pool, check, &title).await {
            tries += 1;
            if status != HELD || tries == 40 {
                return Err((status, body));
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    sqlx::query("UPDATE folder_checks SET undone_at=now() WHERE id=$1")
        .bind(check.id)
        .execute(pool)
        .await
        .map_err(db)?;
    advance(pool, check.id, "added").await
}

/// One title in one transaction. It stays whole or goes whole.
async fn take_back(pool: &PgPool, check: &Check, title: &Added) -> Result<(), Error> {
    let mut tx = pool.begin().await.map_err(db)?;
    lock(&mut tx, title).await?;
    if !reasons(&mut tx, check.id, title).await?.is_empty() {
        return Ok(());
    }
    revert(&mut tx, title).await?;
    // Someone may have tagged or reported it in the meantime. Then it stays after all.
    let since = added_at(&mut tx, check.id).await?;
    if used(&mut tx, title, since).await?.is_empty() {
        tx.commit().await.map_err(db)?;
    }
    Ok(())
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
    if file == "movie" {
        // It goes with the movie, and import lists may know nothing else. See leftover.rs.
        sqlx::query(
            "UPDATE folder_check_titles t SET snapshot=t.snapshot||jsonb_build_object('imdb',m.imdb_id)
             FROM movies m WHERE m.id=$1 AND m.imdb_id IS NOT NULL
                AND t.id IN (SELECT title_id FROM folder_check_files WHERE id=ANY($2))",
        )
        .bind(title.library_id)
        .bind(title.files.iter().map(|f| f.id).collect::<Vec<_>>())
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    }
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
