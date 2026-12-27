use super::*;
use std::collections::{HashMap, HashSet};

pub(super) async fn tracks(Path(id): Path<Uuid>) -> Reply {
    Ok(Json(json!(providers::track_data(&id.to_string()).await?.1)))
}

pub(super) async fn albums(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let key = id.to_string();
    let data = providers::metadata(&pool, Artists, &key, true).await?;
    let mut rows: Vec<_> = data["release-groups"]
        .as_array()
        .ok_or_else(|| bad("Invalid discography."))?
        .iter()
        .filter(|r| matches!(r["primary-type"].as_str(), Some("Album" | "EP")))
        .take(100)
        .filter_map(|r| {
            let mbid = Uuid::parse_str(r["id"].as_str()?).ok()?;
            Some((mbid, r))
        })
        .collect();
    rows.sort_by(|(_, a), (_, b)| {
        b["first-release-date"]
            .as_str()
            .cmp(&a["first-release-date"].as_str())
    });
    let ids: Vec<_> = rows.iter().map(|(id, _)| *id).collect();
    let known:HashSet<Uuid>=sqlx::query_scalar("SELECT musicbrainz_release_group_id FROM albums WHERE musicbrainz_release_group_id=ANY($1)")
        .bind(ids).fetch_all(&pool).await.map_err(db)?.into_iter().collect();
    Ok(Json(Value::Array(rows.into_iter().map(|(mbid,r)|json!({
        "musicbrainzId":mbid,"title":r["title"],"artistName":r["artist-credit"][0]["name"],
        "artistMusicbrainzId":key,"releaseDate":r["first-release-date"],"type":r["primary-type"],
        "inLibrary":known.contains(&mbid)
    })).collect())))
}

pub(super) async fn works(State(pool): State<PgPool>, Path(id): Path<String>) -> Reply {
    let key = canonical(Authors, &id)?;
    let data = providers::metadata(&pool, Authors, &key, true).await?;
    let rows = data["entries"]
        .as_array()
        .ok_or_else(|| bad("Invalid bibliography."))?;
    let ids: Vec<_> = rows
        .iter()
        .take(100)
        .filter_map(|r| r["key"].as_str())
        .collect();
    let known: HashMap<_, _> = sqlx::query_as::<_, (String, Uuid, bool, bool)>(
        "SELECT openlibrary_id,id,coalesce(requested,false),coalesce(has_file,false)
         FROM books WHERE kind='ebook' AND openlibrary_id=ANY($1)",
    )
    .bind(ids)
    .fetch_all(&pool)
    .await
    .map_err(db)?
    .into_iter()
    .map(|(key, id, requested, file)| (key, (id, requested, file)))
    .collect();
    Ok(Json(Value::Array(rows.iter().take(100).filter_map(|r|{
        let key=r["key"].as_str()?;
        let existing=known.get(key);
        Some(json!({"openlibraryId":key,"title":r["title"],
            "description":r["description"].as_str().or_else(||r["description"]["value"].as_str()),
            "coverUrl":r["covers"][0].as_u64().map(|n|format!("https://covers.openlibrary.org/b/id/{n}-M.jpg")),
            "subjects":r["subjects"],"inLibrary":existing.is_some(),"bookId":existing.map(|v|v.0),
            "requested":existing.is_some_and(|v|v.1),"hasFile":existing.is_some_and(|v|v.2)
        }))
    }).collect())))
}
