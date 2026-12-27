//! Recheck a live request inside the transaction. Never trust a member's poster URL,
//! title or year when writing a new library entry.
use super::*;
use hamster_discovery::{DeckRequest, video_lookup};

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
}

async fn prepare(pool: &PgPool, input: &Approval, admin: Uuid) -> Result<DeckRequest, Error> {
    let kind = &input.media_type;
    let n = input
        .external_id
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == input.external_id)
        .ok_or_else(|| conflict("Use Search to review this title."))?;
    let raw = video_lookup(pool, kind, n, "extras").await?;
    verified(pool, input, admin, n, raw).await
}

async fn verified(
    pool: &PgPool,
    input: &Approval,
    admin: Uuid,
    n: u32,
    raw: Value,
) -> Result<DeckRequest, Error> {
    let kind = &input.media_type;
    let (title, date) = if kind == "tv" {
        (&raw["name"], &raw["first_air_date"])
    } else {
        (&raw["title"], &raw["release_date"])
    };
    let year = date
        .as_str()
        .and_then(|v| v.get(..4))
        .and_then(|v| v.parse::<i32>().ok());
    if raw["id"] != n
        || title
            .as_str()
            .is_none_or(|t| t.trim().to_lowercase() != input.title.trim().to_lowercase())
        || input.year.is_some_and(|y| Some(y) != year)
    {
        return Err(conflict(
            "The provider returned a different title or year. Review it in Search.",
        ));
    }
    let poster = raw["poster_path"]
        .as_str()
        .filter(|path| path.starts_with('/'))
        .map(|p| format!("https://image.tmdb.org/t/p/w500{p}"));
    let card = json!({"mediaType":kind,"externalId":input.external_id,"title":title,"year":year,"overview":raw["overview"],"posterUrl":poster});
    let defaults=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('qualityProfileId',q.id,'rootFolderId',r.id)
        FROM quality_profiles q CROSS JOIN root_folders r
        WHERE (q.media_type=$1 OR q.media_type IS NULL) AND (r.media_type=$1 OR r.media_type IS NULL)
        ORDER BY (q.id=(SELECT default_quality_profile_id FROM user_settings WHERE user_id=$2)) DESC,
            q.media_type NULLS LAST,r.media_type NULLS LAST,q.created_at,q.id,r.created_at,r.id LIMIT 1")
        .bind(if kind=="tv"{"tv"}else{"movies"}).bind(admin).fetch_optional(pool).await.map_err(failed)?.unwrap_or(Value::Null);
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
    let addition = if input.id.is_none() {
        if !matches!(kind.as_str(), "movie" | "tv") {
            return Err(conflict("Use Search to verify the creator."));
        }
        Some(prepare(&pool, &input, user.id).await?)
    } else {
        None
    };
    let mut tx = pool.begin().await.map_err(failed)?;
    let live=sqlx::query_scalar::<_,Uuid>("SELECT f.id FROM recommendation_feedback f LEFT JOIN users u ON f.user_id=u.id
        WHERE f.media_type=$1 AND f.external_id=$2 AND action='requested' AND ($3::integer IS NULL OR
        $3=coalesce(CASE WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
          THEN (u.preferences->'requestNotes'->(f.id::text)->>'season')::integer END,1))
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
    };
    let mut raw = json!({"id":409,"release_date":"2022-04-04","title":"Wrong title","poster_path":"/official.jpg"});
    assert!(matches!(
        verified(pool, &input, admin, 409, raw.clone()).await,
        Err((StatusCode::CONFLICT, _))
    ));
    raw["title"] = json!("City Lights");
    sqlx::query("INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Films','/test','movies',now())").execute(pool).await?;
    sqlx::query("INSERT INTO quality_profiles(name,cutoff,media_type,created_at) VALUES('SD',1,'movies',now())").execute(pool).await?;
    let addition = verified(pool, &input, admin, 409, raw).await.unwrap();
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
