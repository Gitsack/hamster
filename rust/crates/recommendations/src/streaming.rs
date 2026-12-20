use super::*;
use hamster_discovery::video_lookup;
use std::collections::BTreeSet;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/watch-providers/batch", post(batch))
        .route("/watch-providers/links", get(links))
        .route(
            "/user/watch-providers",
            get(preferences).put(save_preferences),
        )
        .route("/settings/watch-providers", get(options))
}

fn valid_region(region: &str) -> bool {
    region.len() == 2 && region.bytes().all(|c| c.is_ascii_uppercase())
}
#[derive(Deserialize, serde::Serialize)]
pub(super) struct Selection {
    pub(super) region: String,
    ids: Vec<u32>,
}
pub(super) async fn selection(pool: &PgPool, user: Uuid) -> Result<Selection, Error> {
    let (own,locale,defaults)=sqlx::query_as::<_,(Option<Value>,Option<String>,Option<Value>)>("SELECT preferences->'streaming',
        (SELECT value#>>'{}' FROM app_settings WHERE key='justwatchLocale'),
        (SELECT value FROM app_settings WHERE key='selectedStreamingProviders') FROM users WHERE id=$1")
        .bind(user).fetch_one(pool).await.map_err(db)?;
    if let Some(data) = own
        && let Ok(p) = serde_json::from_value::<Selection>(data)
        && valid_region(&p.region)
    {
        return Ok(p);
    }
    let region = locale
        .as_deref()
        .and_then(|v| v.split('_').nth(1))
        .filter(|r| valid_region(r))
        .unwrap_or("US")
        .into();
    let ids = defaults
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok(Selection { region, ids })
}
async fn preferences(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    Ok(Json(json!(selection(&pool, user.id).await?)))
}
async fn save_preferences(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(mut pick): Json<Selection>,
) -> Write {
    if !valid_region(&pick.region) || pick.ids.len() > 100 || pick.ids.contains(&0) {
        return Err(bad());
    }
    pick.ids.sort_unstable();
    pick.ids.dedup();
    sqlx::query("UPDATE users SET preferences=jsonb_set(coalesce(preferences,'{}'),'{streaming}',$1),updated_at=now() WHERE id=$2")
        .bind(json!(pick)).bind(user.id).execute(&pool).await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

fn provider(row: &Value) -> Option<Value> {
    let id = row["provider_id"].as_u64()?;
    let name = row["provider_name"].as_str()?;
    let logo = video::image(&row["logo_path"], "w92");
    Some(json!({"id":id,"name":name,"logoUrl":logo,"logoPath":logo}))
}
#[derive(Deserialize)]
struct Region {
    region: Option<String>,
}
async fn options(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(region): Query<Region>,
) -> Reply {
    let code = region
        .region
        .unwrap_or(selection(&pool, user.id).await?.region);
    if !valid_region(&code) {
        return Err(bad());
    }
    let mut providers = Vec::new();
    let mut seen = BTreeSet::new();
    for kind in ["movie", "tv"] {
        let data = video_lookup(&pool, kind, 0, &code).await?;
        for entry in data["results"]
            .as_array()
            .into_iter()
            .flatten()
            .take(500)
            .filter_map(provider)
        {
            if seen.insert(entry["id"].as_u64()) {
                providers.push(entry)
            }
        }
    }
    Ok(Json(json!({"region":code,"providers":providers})))
}

fn filter(data: &Value, pick: &Selection) -> Vec<Value> {
    let entries = &data["results"][&pick.region];
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for mode in ["flatrate", "free", "ads", "rent", "buy"] {
        for mut p in entries[mode]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(provider)
        {
            if let Some(n) = p["id"].as_u64().and_then(|n| u32::try_from(n).ok())
                && pick.ids.contains(&n)
                && seen.insert(n)
            {
                p["offer"] = json!(mode);
                result.push(p)
            }
        }
    }
    result
}
#[derive(Deserialize)]
struct Link {
    title: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "tmdbId")]
    id: u32,
}
async fn links(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(q): Query<Link>,
) -> Reply {
    if !matches!(q.kind.as_str(), "movie" | "tv") || q.id == 0 {
        return Err(bad());
    }
    let pick = selection(&pool, user.id).await?;
    if pick.ids.is_empty() {
        return Ok(Json(json!({"links":[],"configured":false})));
    }
    let data = video_lookup(&pool, &q.kind, q.id, "watch").await?;
    let mut providers = filter(&data, &pick);
    let url = format!(
        "https://www.themoviedb.org/{}/{}/watch?locale={}",
        q.kind, q.id, pick.region
    );
    for p in &mut providers {
        p["direct"] = json!(false);
        p["url"] = json!(url);
    }
    if let Some(title) = q.title {
        justwatch::apply(&pool, &pick.region, &q.kind, q.id, &title, &mut providers).await;
    }
    Ok(Json(
        json!({"configured":true,"links":providers,"region":pick.region}),
    ))
}
#[derive(Deserialize)]
struct Batch {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "tmdbIds")]
    ids: Vec<Value>,
}
async fn batch(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(q): Json<Batch>,
) -> Reply {
    if !matches!(q.kind.as_str(), "movie" | "tv") || q.ids.is_empty() || q.ids.len() > 40 {
        return Err(bad());
    }
    let pick = selection(&pool, user.id).await?;
    let mut providers = json!({});
    if !pick.ids.is_empty() {
        let mut ids = BTreeSet::new();
        for v in q.ids {
            let n = v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .or_else(|| v.as_str()?.parse().ok())
                .filter(|n| *n > 0)
                .ok_or_else(bad)?;
            ids.insert(n);
        }
        tokio::time::timeout(std::time::Duration::from_secs(22), async {
            for id in ids {
                let data = video_lookup(&pool, &q.kind, id, "watch").await?;
                let rows = filter(&data, &pick);
                if !rows.is_empty() {
                    providers[id.to_string()] = json!(rows);
                }
            }
            Ok::<(), Error>(())
        })
        .await
        .map_err(|_| {
            (
                StatusCode::GATEWAY_TIMEOUT,
                Json(json!({"error":"Availability lookup timed out."})),
            )
        })??;
    }
    Ok(Json(json!({"providers":providers})))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_services_only() {
        let p = json!({"provider_id":1,"provider_name":"Example","logo_path":"/one.png"});
        let data = json!({"results":{"AT":{"flatrate":[p,{"provider_id":2,"provider_name":"Other"}],"rent":[p]}}});
        let selected = filter(
            &data,
            &Selection {
                region: "AT".into(),
                ids: vec![1],
            },
        );
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0]["offer"], "flatrate");
        assert!(
            filter(
                &data,
                &Selection {
                    region: "US".into(),
                    ids: vec![1]
                }
            )
            .is_empty()
        );
    }
}
