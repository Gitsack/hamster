use super::*;
use sqlx::PgConnection;

pub async fn insert(
    conn: &mut PgConnection,
    item: &mut Addition,
    groups: &[Group],
) -> Result<Uuid, Error> {
    // Serialize discovery writes, including manual entries without provider IDs.
    sqlx::query("SELECT pg_advisory_xact_lock(764812329)")
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    // API clients and older pages may omit the profile. Never store null when one fits.
    if item.quality_profile_id.is_none() {
        item.quality_profile_id =
            hamster_formats::default_profile(&mut *conn, item.kind.media(), item.requester)
                .await
                .map_err(db)?;
        item.defaulted = true;
    }
    let item = &*item;
    let valid=sqlx::query_scalar::<_,bool>(
        "SELECT EXISTS(SELECT FROM root_folders WHERE id=$1 AND (media_type IS NULL OR media_type=$3))
            AND ($2::uuid IS NULL OR EXISTS(SELECT FROM quality_profiles WHERE id=$2 AND (media_type IS NULL OR media_type=$3)))"
    ).bind(item.root_folder_id).bind(item.quality_profile_id).bind(item.kind.media()).fetch_one(&mut *conn).await.map_err(db)?;
    if !valid {
        return Err(bad("Choose a compatible folder and quality profile."));
    }
    match item.kind {
        Movies | Tvshows => video(conn, item, groups).await,
        Albums | Artists | Authors | Books => publication(conn, item, groups).await,
    }
}

async fn video(conn: &mut PgConnection, item: &Addition, groups: &[Group]) -> Result<Uuid, Error> {
    let d = &item.data;
    let table = if item.kind == Movies {
        "movies"
    } else {
        "tv_shows"
    };
    // A music video may share its name with a film.
    // Films with different IMDb IDs are different, and the same ID is the same film.
    let (film, known) = if item.kind == Movies {
        (
            "AND kind='movie' AND NOT coalesce(imdb_id<>$8,false)",
            "OR (($3::text IS NULL OR tmdb_id IS NULL) AND imdb_id=$8)",
        )
    } else {
        ("", "")
    };
    let sql=format!("INSERT INTO {table}
        (title,sort_title,year,tmdb_id,overview,poster_url,requested,monitored,root_folder_id,quality_profile_id,imdb_id,added_at,created_at)
        SELECT $1,regexp_replace(lower($1),'^(the|a|an) +',''),$2,$3,$4,$5,true,true,$6,$7,$8::text,now(),now()
        WHERE NOT EXISTS(SELECT FROM {table} WHERE tmdb_id=$3 {known} OR
            (($3::text IS NULL OR tmdb_id IS NULL) AND lower(title)=lower($1) AND year IS NOT DISTINCT FROM $2 {film}))
        RETURNING id");
    let id: Uuid = sqlx::query_scalar(&sql)
        .bind(&d.title)
        .bind(d.year)
        .bind(&d.provider_id)
        .bind(&d.overview)
        .bind(&d.image)
        .bind(item.root_folder_id)
        .bind(item.quality_profile_id)
        .bind(d.imdb_id())
        .fetch_optional(&mut *conn)
        .await
        .map_err(db)?
        .ok_or_else(duplicate)?;
    if item.kind == Movies {
        return Ok(id);
    }
    if let Some(guide) = &item.data.show {
        guide.save(conn, id).await?;
    }
    let mut total = 0;
    for g in groups {
        let season: Uuid = sqlx::query_scalar(
            "INSERT INTO seasons(tv_show_id,season_number,title,episode_count,requested,created_at)
            VALUES($1,$2,left($3,255),$4,$2>0,now()) RETURNING id",
        )
        .bind(id)
        .bind(g.number)
        .bind(&g.title)
        .bind(g.entries.len() as i32)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?;
        let (numbers, titles): (Vec<_>, Vec<_>) = g.entries.iter().cloned().unzip();
        sqlx::query("INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,requested,created_at)
            SELECT $1,$2,$3,n,left(title,255),$3::integer>0,now() FROM unnest($4::integer[],$5::text[]) AS ep(n,title)")
            .bind(id).bind(season).bind(g.number).bind(numbers).bind(titles).execute(&mut *conn).await.map_err(db)?;
        total += g.entries.len();
    }
    sqlx::query("UPDATE tv_shows SET season_count=$2,episode_count=$3 WHERE id=$1")
        .bind(id)
        .bind(groups.iter().filter(|g| g.number > 0).count() as i32)
        .bind(total as i32)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    Ok(id)
}

async fn creator(conn: &mut PgConnection, item: &Addition) -> Result<Uuid, Error> {
    let person = matches!(item.kind, Authors | Artists);
    let music = matches!(item.kind, Artists | Albums);
    let (table, key, cast) = if music {
        ("artists", "musicbrainz_id", "uuid")
    } else {
        ("authors", "openlibrary_id", "text")
    };
    let d = &item.data;
    let (name, external) = if person {
        (&d.title, &d.provider_id)
    } else {
        (
            d.creator.as_ref().ok_or_else(|| bad("Missing creator."))?,
            &d.creator_id,
        )
    };
    // Comic, manga and magazine series share the table with authors.
    let writer = if music { "" } else { "AND kind='author'" };
    let sql = format!(
        "SELECT id,root_folder_id FROM {table} WHERE {key}=$1::text::{cast}
        OR (($1::text IS NULL OR {key} IS NULL) AND lower(name)=lower($2) {writer})
        ORDER BY {key} IS NULL LIMIT 2 FOR UPDATE"
    );
    let found = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(&sql)
        .bind(external)
        .bind(name)
        .fetch_all(&mut *conn)
        .await
        .map_err(db)?;
    if found.len() > 1 {
        return Err(bad(
            "Multiple creators match this name. Select a provider result.",
        ));
    }
    if let Some(&(id, root)) = found.first() {
        if person {
            return Err(duplicate());
        }
        if root.is_some_and(|r| r != item.root_folder_id) {
            return Err(bad("Choose this creator’s existing folder."));
        }
        // An existing creator keeps its profile unless the request names one.
        let sql=format!("UPDATE {table} SET root_folder_id=$2,quality_profile_id=coalesce(quality_profile_id,$3),
            {key}=coalesce({key},$4::text::{cast}) WHERE id=$1");
        sqlx::query(&sql)
            .bind(id)
            .bind(item.root_folder_id)
            .bind(item.quality_profile_id.filter(|_| !item.defaulted))
            .bind(external)
            .execute(&mut *conn)
            .await
            .map_err(db)?;
        return Ok(id);
    }
    let sql=format!("INSERT INTO {table}(name,sort_name,{key},root_folder_id,quality_profile_id,monitored,monitored_at,created_at,added_at)
        VALUES($1,lower($1),$2::text::{cast},$3,$4,$5,CASE WHEN $5 THEN now() END,now(),now()) RETURNING id");
    sqlx::query_scalar(&sql)
        .bind(name)
        .bind(external)
        .bind(item.root_folder_id)
        .bind(item.quality_profile_id)
        .bind(person)
        .fetch_one(conn)
        .await
        .map_err(db)
}

async fn publication(
    conn: &mut PgConnection,
    item: &Addition,
    groups: &[Group],
) -> Result<Uuid, Error> {
    let parent = creator(conn, item).await?;
    if matches!(item.kind, Authors | Artists) {
        return Ok(parent);
    }
    let d = &item.data;
    let sql = if item.kind == Books {
        "INSERT INTO books(author_id,title,sort_title,openlibrary_id,cover_url,requested,created_at,added_at,release_date)
        SELECT $1,$2,lower($2),$3,$4,true,now(),now(),make_date($5,1,1)
        WHERE NOT EXISTS(SELECT FROM books WHERE kind='ebook' AND (openlibrary_id=$3 OR (author_id=$1 AND lower(title)=lower($2)))) RETURNING id"
    } else {
        "INSERT INTO albums(artist_id,title,musicbrainz_release_group_id,image_url,requested,created_at,release_date)
        SELECT $1,$2,$3::text::uuid,$4,true,now(),make_date($5,1,1)
        WHERE NOT EXISTS(SELECT FROM albums WHERE musicbrainz_release_group_id=$3::text::uuid OR
            (artist_id=$1 AND lower(title)=lower($2))) RETURNING id"
    };
    let id: Uuid = sqlx::query_scalar(sql)
        .bind(parent)
        .bind(&d.title)
        .bind(&d.provider_id)
        .bind(&d.image)
        .bind(d.year)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db)?
        .ok_or_else(duplicate)?;
    for g in groups {
        let (numbers, titles): (Vec<_>, Vec<_>) = g.entries.iter().cloned().unzip();
        sqlx::query(
            "INSERT INTO tracks(album_id,disc_number,track_number,title,requested,created_at)
            SELECT $1,$2,n,title,true,now() FROM unnest($3::integer[],$4::text[]) AS t(n,title)",
        )
        .bind(id)
        .bind(g.number)
        .bind(numbers)
        .bind(titles)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    }
    Ok(id)
}
