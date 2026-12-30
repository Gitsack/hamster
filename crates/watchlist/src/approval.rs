//! Recheck a live request inside the transaction. Never trust a member's poster URL,
//! title or year when writing a new library entry.
use super::*;
use hamster_discovery::{DeckRequest, library_card, video_lookup};
use hamster_imports::{Evidence, Sought, leftover};

type Error = (StatusCode, Json<Value>);
fn failed(err: sqlx::Error) -> Error {
    (
        db(err),
        Json(json!({"error":"Could not approve this request."})),
    )
}
fn conflict(message: &str) -> Error {
    (StatusCode::CONFLICT, Json(json!({"error":message})))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Approval {
    media_type: String,
    external_id: String,
    id: Option<Uuid>,
    season: Option<i32>,
    title: String,
    year: Option<i32>,
    /// What the administrator was told about files that are still there, and approved anyway.
    leftover: Option<Evidence>,
}

/// Files of this title may still be in a library folder after an undo. An approval would
/// download them again, so it takes a second, informed one. Something more certain than
/// what was accepted asks again.
async fn warn(pool: &PgPool, input: &Approval) -> Result<(), Error> {
    let sought = Sought {
        kind: &input.media_type,
        id: Some(&input.external_id),
        seasons: input.season.map(|n| vec![n]),
        ..Default::default()
    };
    let found = leftover(pool, sought).await?;
    match found {
        Some(found) if input.leftover.is_none_or(|seen| seen < found.state) => Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error":"A library folder may still hold this title. Check the folder again, or approve anyway.",
                "leftover":found,
            })),
        )),
        _ => Ok(()),
    }
}

async fn prepare(pool: &PgPool, input: &Approval, admin: Uuid) -> Result<DeckRequest, Error> {
    let kind = &input.media_type;
    let card = if matches!(kind.as_str(), "movie" | "tv") {
        let n = input
            .external_id
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0 && n.to_string() == input.external_id)
            .ok_or_else(|| conflict("Use Search to review this title."))?;
        video_card(kind, n, video_lookup(pool, kind, n, "extras").await?)
    } else {
        library_card(pool, kind, &input.external_id).await?
    };
    verified(pool, input, admin, card).await
}

/// Only an official TMDB poster path becomes library artwork.
fn video_card(kind: &str, n: u32, raw: Value) -> Value {
    let (title, date) = if kind == "tv" {
        (&raw["name"], &raw["first_air_date"])
    } else {
        (&raw["title"], &raw["release_date"])
    };
    let year = date
        .as_str()
        .and_then(|v| v.get(..4))
        .and_then(|v| v.parse::<i32>().ok());
    let poster = raw["poster_path"]
        .as_str()
        .filter(|path| path.starts_with('/'))
        .map(|p| format!("https://image.tmdb.org/t/p/w500{p}"));
    let external = (raw["id"] == n).then(|| n.to_string());
    json!({"mediaType":kind,"externalId":external,"title":title,"year":year,"overview":raw["overview"],"posterUrl":poster})
}

async fn verified(
    pool: &PgPool,
    input: &Approval,
    admin: Uuid,
    card: Value,
) -> Result<DeckRequest, Error> {
    let kind = &input.media_type;
    let year = card["year"].as_i64();
    // Video providers always date a release. Open Library and MusicBrainz may not.
    let undated = year.is_none() && matches!(kind.as_str(), "album" | "book");
    if card["externalId"] != json!(input.external_id)
        || card["title"]
            .as_str()
            .is_none_or(|t| t.trim().to_lowercase() != input.title.trim().to_lowercase())
        || input
            .year
            .is_some_and(|y| !undated && year != Some(i64::from(y)))
    {
        return Err(conflict(
            "The provider returned a different title or year. Review it in Search.",
        ));
    }
    let category = match kind.as_str() {
        "tv" => "tv",
        "album" => "music",
        "book" => "books",
        _ => "movies",
    };
    let defaults=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('qualityProfileId',q.id,'rootFolderId',r.id)
        FROM quality_profiles q CROSS JOIN root_folders r
        WHERE (q.media_type=$1 OR q.media_type IS NULL) AND (r.media_type=$1 OR r.media_type IS NULL)
        ORDER BY (q.id=(SELECT default_quality_profile_id FROM user_settings WHERE user_id=$2)) DESC,
            q.media_type NULLS LAST,r.media_type NULLS LAST,q.created_at,q.id,r.created_at,r.id LIMIT 1")
        .bind(category).bind(admin).fetch_optional(pool).await.map_err(failed)?.unwrap_or(Value::Null);
    DeckRequest::prepare(pool, &card, &defaults).await
}

pub(super) async fn approve(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(input): Json<Approval>,
) -> Result<Json<Value>, Error> {
    if !user.is_admin {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Administrator access required."})),
        ));
    }
    let kind = &input.media_type;
    let ext = &input.external_id;
    let table = match kind.as_str() {
        "movie" => "movies",
        "tv" => "tv_shows",
        "book" => "books",
        "album" => "albums",
        _ => return Err(conflict("Unknown media type.")),
    };
    if (kind == "tv") != input.season.is_some()
        || input.season.is_some_and(|n| !(-1..=999).contains(&n))
    {
        return Err(conflict("Select the season to approve."));
    }
    warn(&pool, &input).await?;
    let addition = if input.id.is_none() {
        Some(prepare(&pool, &input, user.id).await?)
    } else {
        None
    };
    let mut tx = pool.begin().await.map_err(failed)?;
    let live=sqlx::query_scalar::<_,Uuid>("SELECT f.id FROM recommendation_feedback f LEFT JOIN users u ON f.user_id=u.id
        WHERE f.media_type=$1 AND f.external_id=$2 AND action='requested' AND ($3::integer IS NULL OR
        $3=coalesce(CASE WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
          THEN (u.preferences->'requestNotes'->(f.id::text)->>'season')::integer END,1))
        AND NOT coalesce(u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
          AND u.preferences->'requestNotes'->(f.id::text)->>'declined'='true',false)
        ORDER BY f.id LIMIT 1 FOR UPDATE OF f")
        .bind(kind).bind(ext).bind(input.season).fetch_optional(&mut *tx).await.map_err(failed)?;
    if live.is_none() {
        return Err(conflict("This request changed. Refresh and try again."));
    }
    if addition.is_some() {
        sqlx::query("SELECT pg_advisory_xact_lock(764812329)")
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
    }
    let matches = sqlx::query_scalar::<_, Uuid>(concat!(
        include_str!("catalog.sql"),
        " SELECT id FROM catalog WHERE kind=$1 AND $2 IN (external_id,provider_id,id::text) LIMIT 2"
    ))
    .bind(kind)
    .bind(ext)
    .fetch_all(&mut *tx)
    .await
    .map_err(failed)?;
    let id = match (matches.as_slice(), input.id, addition) {
        ([], None, Some(add)) => add.apply(&mut tx).await?,
        ([id], Some(expected), None) if *id == expected => {
            let query = format!(
                "UPDATE {table} SET requested=true,updated_at=now() WHERE id=$1 RETURNING id"
            );
            sqlx::query_scalar::<_, Uuid>(&query)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(failed)?
                .ok_or_else(|| conflict("The library changed. Refresh and try again."))?
        }
        _ => {
            return Err(conflict(
                "The library changed or has multiple matches. Review this title in Search.",
            ));
        }
    };
    if let Some(number) = input.season {
        let changed=sqlx::query("UPDATE episodes SET requested=true,updated_at=now()
            WHERE tv_show_id=$1 AND NOT has_file AND (season_number=$2 OR ($2=-1 AND season_number>0))")
            .bind(id).bind(number).execute(&mut *tx).await.map_err(failed)?.rows_affected();
        if changed == 0 {
            return Err(conflict(
                "No missing episodes found for this season. Check the episode guide.",
            ));
        }
        // A newly prepared TV addition defaults to season one. Never broaden
        // an explicit season choice or clear an older show's requests.
        if input.id.is_none() && number != -1 {
            sqlx::query(
                "UPDATE episodes SET requested=false WHERE tv_show_id=$1 AND season_number<>$2",
            )
            .bind(id)
            .bind(number)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        }
        sqlx::query("UPDATE seasons s SET requested=EXISTS(SELECT FROM episodes e WHERE e.season_id=s.id AND e.requested) WHERE s.tv_show_id=$1")
            .bind(id).execute(&mut *tx).await.map_err(failed)?;
    }
    tx.commit().await.map_err(failed)?;
    Ok(Json(json!({"id":id})))
}

#[cfg(test)]
pub(super) async fn check_video_approval(pool: &PgPool, admin: Uuid) -> Result<(), sqlx::Error> {
    let input = Approval {
        media_type: "movie".into(),
        external_id: "409".into(),
        year: Some(2022),
        title: "City Lights".into(),
        id: None,
        season: None,
        leftover: None,
    };
    let mut raw = json!({"id":409,"release_date":"2022-04-04","title":"Wrong title","poster_path":"/official.jpg"});
    assert!(matches!(
        verified(pool, &input, admin, video_card("movie", 409, raw.clone())).await,
        Err((StatusCode::CONFLICT, _))
    ));
    raw["title"] = json!("City Lights");
    assert!(matches!(
        verified(pool, &input, admin, video_card("movie", 410, raw.clone())).await,
        Err((StatusCode::CONFLICT, _))
    ));
    sqlx::query("INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Films','/test','movies',now())").execute(pool).await?;
    sqlx::query("INSERT INTO quality_profiles(name,cutoff,media_type,created_at) VALUES('SD',1,'movies',now())").execute(pool).await?;
    let addition = verified(pool, &input, admin, video_card("movie", 409, raw))
        .await
        .unwrap();
    let mut tx = pool.begin().await?;
    let id = addition.apply(&mut tx).await.unwrap();
    let poster: String = sqlx::query_scalar(
        "SELECT poster_url FROM movies WHERE id=$1 AND requested AND tmdb_id='409'",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(poster, "https://image.tmdb.org/t/p/w500/official.jpg");
    tx.rollback().await
}

/// Albums and books are added with the default profile and folder of their own library.
#[cfg(test)]
pub(super) async fn check_library_approval(pool: &PgPool, admin: Uuid) -> Result<(), sqlx::Error> {
    let release = "0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20";
    let artist = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";
    let input = |kind: &str, external: &str, title: &str, year| Approval {
        media_type: kind.into(),
        external_id: external.into(),
        year,
        title: title.into(),
        id: None,
        season: None,
        leftover: None,
    };
    let album = json!({"mediaType":"album","externalId":release,"title":"Encore","year":2001,"subtitle":"Band",
        "posterUrl":format!("https://coverartarchive.org/release-group/{release}/front-500"),
        "albumRef":{"artistMbid":artist,"releaseGroupMbid":release}});
    let book = json!({"mediaType":"book","externalId":"/works/OL5W","title":"Dune","year":null,
        "subtitle":"Frank Herbert","creatorId":"/authors/OL7A","posterUrl":"https://covers.openlibrary.org/b/id/7-L.jpg"});
    let rejected =
        |result: Result<DeckRequest, Error>| matches!(result, Err((StatusCode::CONFLICT, _)));
    assert!(rejected(
        verified(
            pool,
            &input("album", release, "Encore", Some(1999)),
            admin,
            album.clone()
        )
        .await
    ));
    assert!(rejected(
        verified(
            pool,
            &input("album", release, "Other", None),
            admin,
            album.clone()
        )
        .await
    ));
    assert!(rejected(
        verified(
            pool,
            &input("book", "/works/OL6W", "Dune", None),
            admin,
            book.clone()
        )
        .await
    ));
    sqlx::query("INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Music','/music','music',now()),('Books','/books','books',now())").execute(pool).await?;
    sqlx::query("INSERT INTO quality_profiles(name,cutoff,media_type,created_at) VALUES('FLAC',1,'music',now()),('EPUB',1,'books',now())").execute(pool).await?;
    let addition = verified(
        pool,
        &input("album", release, "encore", Some(2001)),
        admin,
        album,
    )
    .await
    .unwrap();
    // Open Library works often have no first publication date.
    let book = verified(
        pool,
        &input("book", "/works/OL5W", "Dune", Some(1965)),
        admin,
        book,
    )
    .await
    .unwrap();
    let mut tx = pool.begin().await?;
    let id = addition.apply(&mut tx).await.unwrap();
    let (profile, folder): (String, String) = sqlx::query_as(
        "SELECT q.name,r.path FROM albums a JOIN artists ar ON ar.id=a.artist_id
         JOIN quality_profiles q ON q.id=ar.quality_profile_id JOIN root_folders r ON r.id=ar.root_folder_id
         WHERE a.id=$1 AND a.requested AND a.musicbrainz_release_group_id::text=$2",
    )
    .bind(id)
    .bind(release)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!((profile.as_str(), folder.as_str()), ("FLAC", "/music"));
    let id = book.apply(&mut tx).await.unwrap();
    let (profile, folder): (String, String) = sqlx::query_as(
        "SELECT q.name,r.path FROM books b JOIN authors au ON au.id=b.author_id
         JOIN quality_profiles q ON q.id=au.quality_profile_id JOIN root_folders r ON r.id=au.root_folder_id
         WHERE b.id=$1 AND b.requested AND b.openlibrary_id='/works/OL5W'",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!((profile.as_str(), folder.as_str()), ("EPUB", "/books"));
    tx.rollback().await
}
