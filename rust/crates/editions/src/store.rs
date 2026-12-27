use super::*;
use sqlx::PgConnection;

/// One issue as a provider or an administrator describes it.
pub(super) struct Entry {
    pub issue: Issue,
    pub name: Option<String>,
    pub image: Option<String>,
    /// YYYY-MM-DD
    pub date: Option<String>,
}
impl From<Issue> for Entry {
    fn from(issue: Issue) -> Self {
        Self {
            issue,
            name: None,
            image: None,
            date: None,
        }
    }
}

pub(super) struct NewSeries<'a> {
    pub kind: Series,
    pub title: &'a str,
    pub provider: Option<&'a str>,
    pub image: Option<&'a str>,
    pub overview: Option<&'a str>,
    pub root: Uuid,
    pub profile: Option<Uuid>,
}

pub(super) struct Found {
    pub kind: Series,
    pub title: String,
    pub provider: Option<String>,
    pub monitored: bool,
}

async fn lock(conn: &mut PgConnection) -> Result<(), Error> {
    // The same lock as every other library addition.
    sqlx::query("SELECT pg_advisory_xact_lock(764812329)")
        .execute(conn)
        .await
        .map_err(db)?;
    Ok(())
}

async fn compatible(
    conn: &mut PgConnection,
    media: &str,
    root: Uuid,
    profile: Option<Uuid>,
) -> Result<(), Error> {
    let ok = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM root_folders WHERE id=$1 AND (media_type IS NULL OR media_type=$3))
            AND ($2::uuid IS NULL OR EXISTS(SELECT FROM quality_profiles WHERE id=$2 AND (media_type IS NULL OR media_type=$3)))",
    )
    .bind(root)
    .bind(profile)
    .bind(media)
    .fetch_one(conn)
    .await
    .map_err(db)?;
    ok.then_some(())
        .ok_or_else(|| bad("Choose a compatible folder and quality profile."))
}

pub(super) async fn find(conn: &mut PgConnection, id: Uuid) -> Result<Found, Error> {
    let (title, kind, provider, monitored) =
        sqlx::query_as::<_, (String, String, Option<String>, bool)>(
            "SELECT name,kind,external_id,monitored FROM authors WHERE id=$1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    Ok(Found {
        kind: Series::parse(&kind).ok_or_else(missing)?,
        title,
        provider,
        monitored,
    })
}

pub(super) async fn series(conn: &mut PgConnection, item: &NewSeries<'_>) -> Result<Uuid, Error> {
    lock(conn).await?;
    compatible(conn, "books", item.root, item.profile).await?;
    // Without a provider ID, the same name in one library is the same series.
    // Comics often restart under one name, so provider IDs take precedence.
    let taken = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT FROM authors WHERE external_id=$1
            OR (kind=$2 AND lower(name)=lower($3) AND ($1::text IS NULL OR external_id IS NULL)))",
    )
    .bind(item.provider)
    .bind(item.kind.name())
    .bind(item.title)
    .fetch_one(&mut *conn)
    .await
    .map_err(db)?;
    if taken {
        return Err(duplicate());
    }
    sqlx::query_scalar(
        "INSERT INTO authors(name,sort_name,kind,external_id,image_url,overview,root_folder_id,quality_profile_id,
            monitored,monitored_at,created_at,added_at)
         VALUES($1,regexp_replace(lower($1),'^(the|a|an) +',''),$2,$3,$4,$5,$6,$7,$3::text IS NOT NULL,
            CASE WHEN $3::text IS NOT NULL THEN now() END,now(),now()) RETURNING id",
    )
    .bind(item.title)
    .bind(item.kind.name())
    .bind(item.provider)
    .bind(item.image)
    .bind(item.overview)
    .bind(item.root)
    .bind(item.profile)
    .fetch_one(conn)
    .await
    .map_err(db)
}

/// Add unknown issues and fill gaps in known ones. `again` also requests known
/// issues that have no file, which a background refresh must never do.
pub(super) async fn issues(
    conn: &mut PgConnection,
    id: Uuid,
    kind: Series,
    series: &str,
    list: &[Entry],
    requested: bool,
    again: bool,
) -> Result<i64, Error> {
    let rows = list
        .iter()
        .map(|entry| {
            let date = entry.date.clone().or_else(|| {
                entry
                    .issue
                    .date()
                    .map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
            });
            json!({"issue":entry.issue.to_string(),"title":entry.issue.title(series),
                "position":entry.issue.position(),"date":date,"name":entry.name,"image":entry.image})
        })
        .collect::<Vec<_>>();
    sqlx::query_scalar(
        "WITH saved AS (
            INSERT INTO books(author_id,kind,issue,title,sort_title,series_name,series_position,release_date,
                overview,cover_url,requested,created_at,added_at)
            SELECT $1,$2,r.issue,left(r.title,255),lower(left(r.title,255)),$3,r.position,r.date::date,
                r.name,CASE WHEN length(r.image)<=255 THEN r.image END,$5,now(),now()
            FROM jsonb_to_recordset($4) AS r(issue text,title text,position real,date text,name text,image text)
            ON CONFLICT(author_id,issue) WHERE issue IS NOT NULL DO UPDATE SET
                cover_url=coalesce(books.cover_url,excluded.cover_url),
                release_date=coalesce(books.release_date,excluded.release_date),
                overview=coalesce(books.overview,excluded.overview),
                requested=books.requested OR ($6 AND NOT coalesce(books.has_file,false)),
                updated_at=now()
            RETURNING xmax=0 AS fresh
        ) SELECT count(*) FILTER (WHERE fresh) FROM saved",
    )
    .bind(id)
    .bind(kind.name())
    .bind(series)
    .bind(json!(rows))
    .bind(requested)
    .bind(again)
    .fetch_one(conn)
    .await
    .map_err(db)
}

/// Remove a series and its issues while nothing was requested or downloaded.
pub(super) async fn remove(conn: &mut PgConnection, id: Uuid) -> Result<(), Error> {
    find(conn, id).await?;
    sqlx::query("SELECT FROM books WHERE author_id=$1 FOR UPDATE")
        .bind(id)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    let removed = sqlx::query(
        "DELETE FROM authors a WHERE a.id=$1 AND NOT EXISTS(SELECT FROM media_tags WHERE media_id=$1)
         AND NOT EXISTS(SELECT FROM books b WHERE b.author_id=$1 AND (b.requested OR b.has_file
            OR EXISTS(SELECT FROM book_files WHERE book_id=b.id)
            OR EXISTS(SELECT FROM downloads WHERE book_id=b.id)
            OR EXISTS(SELECT FROM history WHERE book_id=b.id)
            OR EXISTS(SELECT FROM blacklisted_releases WHERE book_id=b.id)
            OR EXISTS(SELECT FROM media_tags WHERE media_id=b.id)))",
    )
    .bind(id)
    .execute(conn)
    .await
    .map_err(db)?
    .rows_affected();
    if removed != 1 {
        return Err(problem(
            StatusCode::CONFLICT,
            "Only series without requests, files, activity or tags can be removed.",
        ));
    }
    Ok(())
}

pub(super) async fn audiobook(conn: &mut PgConnection, item: &Audiobook) -> Result<Uuid, Error> {
    lock(conn).await?;
    let (author, title) = match item.book_id {
        Some(book) => sqlx::query_as::<_, (Uuid, String)>(
            "SELECT author_id,title FROM books WHERE id=$1 AND kind='ebook'",
        )
        .bind(book)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db)?
        .ok_or_else(|| problem(StatusCode::NOT_FOUND, "Book not found."))?,
        None => (author(conn, item).await?, item.title.clone()),
    };
    sqlx::query_scalar(
        "INSERT INTO books(author_id,kind,title,sort_title,narrator,duration_minutes,release_date,cover_url,overview,
            requested,created_at,added_at)
         SELECT $1,'audiobook',$2,lower($2),$3,$4,make_date($5,1,1),$6,$7,true,now(),now()
         WHERE NOT EXISTS(SELECT FROM books WHERE author_id=$1 AND kind='audiobook' AND lower(title)=lower($2))
         RETURNING id",
    )
    .bind(author)
    .bind(title)
    .bind(&item.narrator)
    .bind(item.duration_minutes)
    .bind(item.year)
    .bind(&item.image)
    .bind(&item.overview)
    .fetch_optional(conn)
    .await
    .map_err(db)?
    .ok_or_else(duplicate)
}

async fn author(conn: &mut PgConnection, item: &Audiobook) -> Result<Uuid, Error> {
    let known = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM authors WHERE kind='author' AND lower(name)=lower($1) LIMIT 2",
    )
    .bind(&item.author)
    .fetch_all(&mut *conn)
    .await
    .map_err(db)?;
    match known.as_slice() {
        // Files belong in the folder this author already uses.
        [id] => return Ok(*id),
        [] => {}
        _ => {
            return Err(bad(
                "Several authors share this name. Add the audiobook from the book instead.",
            ));
        }
    }
    let root = item
        .root_folder_id
        .ok_or_else(|| bad("Choose a library folder."))?;
    compatible(conn, "books", root, item.quality_profile_id).await?;
    sqlx::query_scalar(
        "INSERT INTO authors(name,sort_name,root_folder_id,quality_profile_id,monitored,created_at,added_at)
         VALUES($1,lower($1),$2,$3,false,now(),now()) RETURNING id",
    )
    .bind(&item.author)
    .bind(root)
    .bind(item.quality_profile_id)
    .fetch_one(conn)
    .await
    .map_err(db)
}

pub(super) async fn video(conn: &mut PgConnection, item: &MusicVideo) -> Result<Uuid, Error> {
    lock(conn).await?;
    compatible(conn, "movies", item.root_folder_id, item.quality_profile_id).await?;
    sqlx::query_scalar(
        "INSERT INTO movies(kind,title,sort_title,artist_name,year,runtime,poster_url,musicbrainz_id,
            requested,monitored,root_folder_id,quality_profile_id,added_at,created_at)
         SELECT 'music_video',$1,lower($1),$2,$3,$4,$5,$6,true,false,$7,$8,now(),now()
         WHERE NOT EXISTS(SELECT FROM movies WHERE kind='music_video' AND (musicbrainz_id=$6 OR lower(title)=lower($1)))
         RETURNING id",
    )
    .bind(format!("{} - {}", item.artist, item.title))
    .bind(&item.artist)
    .bind(item.year)
    .bind(item.runtime)
    .bind(&item.image)
    .bind(item.provider_id.map(|id| id.to_string()))
    .bind(item.root_folder_id)
    .bind(item.quality_profile_id)
    .fetch_optional(conn)
    .await
    .map_err(db)?
    .ok_or_else(duplicate)
}
