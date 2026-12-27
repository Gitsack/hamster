use super::*;
use hamster_discovery::{Explore, video_genres, video_lookup};
use std::collections::HashMap;

pub(super) fn router() -> Router<PgPool> {
    let mut routes = Router::new()
        .route("/explore/{lane}/{kind}/{id}", get(credits))
        .route("/for-you/extras/{kind}/{id}", get(extras))
        .route("/for-you/lists/saved", get(watchlist).delete(clear_saved))
        .route("/for-you/lists/requested", get(requested));
    for (prefix, kind, category) in [("movies", "movie", "movies"), ("tvshows", "tv", "tv")] {
        routes = routes.merge(
            Router::new()
                .route(&format!("/{prefix}/discover"), get(discover))
                .route(&format!("/{prefix}/similar"), get(similar))
                .route(&format!("/{prefix}/{{id}}/similar"), get(similar))
                .route(&format!("/recommendations/{category}"), get(lanes))
                .layer(Extension(kind)),
        );
    }
    routes
}

async fn requested(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Reply {
    list(&pool, user.id, "requested").await
}
async fn clear_saved(Extension(user): Extension<User>, State(pool): State<PgPool>) -> Write {
    forget(&pool, user.id, None, &["interested"]).await
}

pub(super) fn image(path: &Value, size: &str) -> Option<String> {
    let path = path.as_str()?.strip_prefix('/')?;
    if path.is_empty()
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    Some(format!("https://image.tmdb.org/t/p/{size}/{path}"))
}
fn details(data: Value) -> Value {
    let key = data["videos"]["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["site"] == "YouTube")
        .filter_map(|v| Some((v["type"].as_str(), v["key"].as_str()?)))
        .filter(|(_, key)| {
            (6..=32).contains(&key.len())
                && key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
        .min_by_key(|(kind, _)| match *kind {
            Some("Trailer") => 0,
            Some("Teaser") => 1,
            _ => 2,
        })
        .map(|(_, key)| key);
    let cast:Vec<_>=data["credits"]["cast"].as_array().into_iter().flatten().take(8)
        .map(|c|json!({"id":c["id"].as_u64(),"name":c["name"],"character":c["character"],"photo":image(&c["profile_path"],"w185")})).collect();
    let directors: Vec<_> = data["credits"]["crew"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["job"] == "Director")
        .chain(data["created_by"].as_array().into_iter().flatten())
        .filter_map(|c| Some(json!({"id":c["id"].as_u64()?,"name":c["name"].as_str()?})))
        .take(4)
        .collect();
    let collection = &data["belongs_to_collection"];
    let genres: Vec<_> = data["genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|genre| genre["name"].as_str())
        .take(8)
        .collect();
    json!({
        "key": key,
        "cast": cast,
        "directors":directors,
        "collection":collection["id"].as_u64().map(|id|json!({"id":id,"name":collection["name"].as_str()})),
        "genres": genres,
        "backdropUrl": image(&data["backdrop_path"], "w780"),
        "overview": data["overview"].as_str(),
        "rating": data["vote_average"].as_f64(),
        "runtime": data["runtime"].as_u64().or_else(|| data["episode_run_time"].get(0)?.as_u64()),
        "seasons": data["number_of_seasons"].as_u64(),
        "episodes": data["number_of_episodes"].as_u64()
    })
}
async fn extras(State(pool): State<PgPool>, Path((kind, id)): Path<(String, u32)>) -> Reply {
    if !matches!(kind.as_str(), "movie" | "tv") || id == 0 {
        return Err(bad());
    }
    Ok(Json(details(
        video_lookup(&pool, &kind, id, "extras").await?,
    )))
}

fn titles(data: &Value, kind: &str, collection: bool) -> Vec<Value> {
    let credits = &data[format!("{kind}_credits")];
    let mut titles = if collection {
        data["parts"].as_array().cloned().unwrap_or_default()
    } else {
        credits["cast"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(
                credits["crew"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|entry| entry["job"] == "Director" || entry["job"] == "Creator"),
            )
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut seen = std::collections::HashSet::new();
    titles.retain(|v| {
        v["adult"] != true && v["id"].as_u64().is_some_and(|id| id > 0 && seen.insert(id))
    });
    if collection {
        titles.sort_by(|a, b| {
            a["release_date"]
                .as_str()
                .unwrap_or("9999")
                .cmp(b["release_date"].as_str().unwrap_or("9999"))
        });
    } else {
        let popularity = |v: &Value| v["popularity"].as_f64().unwrap_or_default();
        titles.sort_by(|a, b| popularity(b).total_cmp(&popularity(a)));
    }
    titles
}
async fn credits(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path((lane, kind, id)): Path<(String, String, u32)>,
) -> Reply {
    let collection = lane == "collection";
    if !(lane == "person" || collection && kind == "movie")
        || !matches!(kind.as_str(), "movie" | "tv")
        || id == 0
    {
        return Err(bad());
    }
    let data = video_lookup(&pool, &kind, id, &lane).await?;
    let list = titles(&data, &kind, collection);
    let mut items = Vec::new();
    // Bound the client payload and number of library queries even for prolific actors.
    for batch in list.chunks(20).take(6) {
        items.extend(
            project(
                &pool,
                user.id,
                &kind,
                json!({"results":batch}),
                "Credits",
                false,
                true,
            )
            .await?,
        );
    }
    Ok(Json(
        json!({"name":data["name"],"description":if collection {&data["overview"]}else{&data["biography"]},
        "art":image(if collection{&data["poster_path"]}else{&data["profile_path"]},"w185"),"results":items,"truncated":list.len()>120}),
    ))
}

#[derive(Deserialize)]
struct Search {
    #[serde(rename = "tmdbId")]
    id: Option<u32>,
    source: Option<String>,
}

fn table(kind: &str) -> &'static str {
    if kind == "movie" {
        "movies"
    } else {
        "tv_shows"
    }
}

async fn similar(
    Extension(user): Extension<User>,
    Extension(kind): Extension<&'static str>,
    State(pool): State<PgPool>,
    Path(params): Path<HashMap<String, String>>,
    Query(query): Query<Search>,
) -> Reply {
    let id = if let Some(id) = query.id {
        id
    } else {
        let local = Uuid::parse_str(params.get("id").ok_or_else(bad)?).map_err(|_| bad())?;
        let tmdb = sqlx::query_scalar::<_, Option<String>>(&format!(
            "SELECT tmdb_id FROM {} WHERE id=$1",
            table(kind)
        ))
        .bind(local)
        .fetch_optional(&pool)
        .await
        .map_err(db)?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                Json(json!({"error":"Title not found."})),
            )
        })?;
        let Some(id) = tmdb.and_then(|s| s.parse::<u32>().ok()) else {
            return Ok(Json(json!({"results":[],"tmdbId":null})));
        };
        id
    };
    if id == 0 {
        return Err(bad());
    }
    let data = video_lookup(&pool, kind, id, "similar").await?;
    let rows = enrich(&pool, user.id, kind, data, "Similar on TMDB", true).await?;
    Ok(Json(json!({"results":rows,"tmdbId":id})))
}

async fn recent_seed(pool: &PgPool, user: Uuid, kind: &str) -> Result<Option<u32>, Error> {
    let id = sqlx::query_scalar::<_, String>(
        "SELECT external_id FROM recommendation_feedback WHERE user_id=$1 AND media_type=$2
         AND action IN ('interested','requested') AND external_id ~ '^[1-9][0-9]{0,8}$'
         ORDER BY created_at DESC, id LIMIT 1",
    )
    .bind(user)
    .bind(kind)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    Ok(id.and_then(|v| v.parse().ok()))
}

async fn discover(
    Extension(user): Extension<User>,
    Extension(kind): Extension<&'static str>,
    State(pool): State<PgPool>,
    Query(query): Query<Explore>,
) -> Reply {
    let seed = if query.personal() {
        recent_seed(&pool, user.id, kind).await?
    } else {
        None
    };
    let unavailable = || Json(json!({"results":[],"page":1,"totalPages":0,"unavailable":true}));
    let Some(data) = query.fetch(&pool, kind, seed).await? else {
        return Ok(unavailable());
    };
    let (Some(page @ 1..=500), Some(total)) = (data["page"].as_u64(), data["total_pages"].as_u64())
    else {
        return Ok(unavailable());
    };
    if !data["results"].is_array() {
        return Ok(unavailable());
    }
    let reason = if query.personal() {
        "Based on your recent picks"
    } else {
        "Explore on TMDB"
    };
    let results = enrich(&pool, user.id, kind, data, reason, false).await?;
    Ok(Json(
        json!({"results":results,"page":page,"totalPages":total.min(500)}),
    ))
}

async fn lanes(
    Extension(user): Extension<User>,
    Extension(kind): Extension<&'static str>,
    State(pool): State<PgPool>,
    Query(query): Query<Search>,
) -> Reply {
    match query.source.as_deref() {
        Some(source @ ("simkl" | "justwatch")) => {
            return super::external::lanes(&pool, user.id, kind, source).await;
        }
        None | Some("tmdb") => (),
        _ => return Ok(Json(json!({"lanes":[]}))),
    }
    let seed = recent_seed(&pool, user.id, kind).await?;
    let mut lanes = Vec::new();
    let mut feeds = vec![("popular", 0, "Popular now"), ("top_rated", 0, "Top rated")];
    if let Some(id) = seed {
        feeds.insert(0, ("recommendations", id, "Based on your recent picks"))
    }
    for (key, id, label) in feeds {
        let data = video_lookup(&pool, kind, id, key).await?;
        let items = enrich(&pool, user.id, kind, data, label, false).await?;
        lanes.push(json!({"key":key,"label":label,"source":"tmdb","items":items}));
    }
    Ok(Json(json!({"lanes":lanes})))
}
pub(super) async fn enrich(
    pool: &PgPool,
    user: Uuid,
    kind: &str,
    data: Value,
    reason: &str,
    string_ids: bool,
) -> Result<Vec<Value>, Error> {
    project(pool, user, kind, data, reason, string_ids, false).await
}

// An explicit collection or filmography includes skipped titles so that its
// on-disk count remains accurate. Recommendations still respect skips.
async fn project(
    pool: &PgPool,
    user: Uuid,
    kind: &str,
    data: Value,
    reason: &str,
    string_ids: bool,
    complete: bool,
) -> Result<Vec<Value>, Error> {
    let source = data["results"].as_array().ok_or_else(bad)?;
    let ids: Vec<String> = source
        .iter()
        .take(20)
        .filter_map(|r| r["id"].as_u64().map(|n| n.to_string()))
        .collect();
    let file = if kind == "movie" {
        "m.has_file"
    } else {
        "EXISTS(SELECT FROM episodes e WHERE e.tv_show_id=m.id AND e.has_file)"
    };
    let sql = format!(
        "SELECT k, m.id,coalesce(m.requested,false),coalesce({file},false),f.action FROM unnest($1::text[]) k LEFT JOIN {} m ON m.tmdb_id=k LEFT JOIN recommendation_feedback f ON f.external_id=k AND f.media_type=$2 AND f.user_id=$3",
        table(kind)
    );
    let state = sqlx::query_as::<_, (String, Option<Uuid>, bool, bool, Option<String>)>(&sql)
        .bind(ids)
        .bind(kind)
        .bind(user)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut results = Vec::new();
    for row in source.iter().take(20) {
        let Some(id) = row["id"].as_u64() else {
            continue;
        };
        let external = id.to_string();
        let Some((_, library_id, requested, has_file, action)) =
            state.iter().find(|r| r.0 == external)
        else {
            continue;
        };
        if (!complete && action.as_deref() == Some("skipped")) || row["adult"] == true {
            continue;
        }
        let Some(title) = row["title"].as_str().or_else(|| row["name"].as_str()) else {
            continue;
        };
        let year = row["release_date"]
            .as_str()
            .or_else(|| row["first_air_date"].as_str())
            .and_then(|s| s.get(..4))
            .and_then(|s| s.parse::<i32>().ok());
        results.push(json!({"tmdbId":if string_ids{json!(external)}else{json!(id)},"title":title,"year":year,
            "posterUrl":image(&row["poster_path"],"w342"),"rating":row["vote_average"],"genres":video_genres(row),"overview":row["overview"],"reason":reason,
            "inLibrary":library_id.is_some(),"libraryId":library_id,"requested":requested,"hasFile":has_file,"saved":action.as_deref()==Some("interested")}));
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn discover_precedes_dynamic_detail_routes() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;
        let pool = PgPool::connect_lazy("postgres://localhost/unused").unwrap();
        let app = Router::new()
            .route("/movies/{id}", get(|| async { StatusCode::NO_CONTENT }))
            .route("/tvshows/{id}", get(|| async { StatusCode::NO_CONTENT }))
            .merge(router())
            .layer(Extension(User {
                id: Uuid::nil(),
                email: String::new(),
                full_name: None,
                is_admin: false,
            }))
            .with_state(pool);
        for prefix in ["movies", "tvshows"] {
            for (suffix, status) in [
                ("discover?page=501", StatusCode::UNPROCESSABLE_ENTITY),
                ("discover?anything=x", StatusCode::BAD_REQUEST),
                (
                    "00000000-0000-0000-0000-000000000000",
                    StatusCode::NO_CONTENT,
                ),
            ] {
                let request = Request::get(format!("/{prefix}/{suffix}"))
                    .body(Body::empty())
                    .unwrap();
                assert_eq!(app.clone().oneshot(request).await.unwrap().status(), status);
            }
        }
    }
    #[test]
    fn show_details_include_art_and_episode_metadata() {
        let show = details(json!({
            "episode_run_time": [43], "number_of_seasons": 2, "number_of_episodes": 19,
            "genres": [{"name": "Drama"}, {}], "backdrop_path": "/show.jpg"
        }));
        assert_eq!(show["runtime"], 43);
        assert_eq!(show["episodes"], 19);
        assert_eq!(show["seasons"], 2);
        assert_eq!(show["genres"], json!(["Drama"]));
        assert_eq!(
            show["backdropUrl"],
            "https://image.tmdb.org/t/p/w780/show.jpg"
        );
    }
    #[test]
    fn credits_are_distinct_and_ordered() {
        let data = json!({"movie_credits":{"cast":[{"id":2},{"id":3,"adult":true}],
           "crew":[{"id":2,"job":"Director"},{"id":7,"job":"Director","popularity":2},{"id":9,"job":"Sound"}]},
           "parts":[{"id":7,"release_date":"2022-01-01"},{"id":2,"release_date":"2007-08-01"}]});
        let ids = |c| {
            titles(&data, "movie", c)
                .iter()
                .map(|v| v["id"].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), [7, 2]);
        assert_eq!(ids(true), [2, 7]);
    }
    #[test]
    fn bounded_trailers() {
        let result = details(
            json!({"credits":{"cast":vec![json!({"name":"Cast"});12]},"videos":{"results":[{"site":"YouTube","type":"Trailer","key":"../unsafe"},{"site":"YouTube","type":"Trailer","key":"Valid_1"}]}}),
        );
        assert_eq!(result["key"], "Valid_1");
        let fallback = details(json!({"videos":{"results":[
            {"site":"YouTube","type":"Clip","key":"Clip_123"},
            {"site":"YouTube","type":"Teaser","key":"Teaser_1"}
        ]}}));
        assert_eq!(fallback["key"], "Teaser_1");
        assert_eq!(result["cast"].as_array().unwrap().len(), 8);
    }
}
