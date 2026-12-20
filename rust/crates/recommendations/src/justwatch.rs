//! Optional direct links using the existing JustWatch web GraphQL contract.
//! Unavailable or unmatched offers leave the regional TMDB links in place.
use super::*;
use std::time::Duration;
use tokio::sync::Mutex;
static SLOT: Mutex<Option<tokio::time::Instant>> = Mutex::const_new(None);

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/justwatch/streaming", get(availability))
        .route("/settings/justwatch", get(status).put(toggle))
}

async fn enabled(pool: &PgPool) -> Result<bool, Error> {
    sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM app_settings WHERE key='justwatchEnabled' AND value='true'::jsonb)").fetch_one(pool).await.map_err(db)
}
fn admin(user: &User) -> Result<(), Error> {
    if user.is_admin {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Administrator required"})),
        ))
    }
}
async fn status(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    admin(&user)?;
    Ok(Json(json!({"enabled":enabled(&pool).await?})))
}
#[derive(Deserialize)]
struct Toggle {
    enabled: bool,
}
async fn toggle(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(data): Json<Toggle>,
) -> Write {
    admin(&user)?;
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('justwatchEnabled',$1,now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()")
        .bind(json!(data.enabled)).execute(&pool).await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

const GRAPH: &str = r#"query GetPopularTitles($country:Country!, $language:Language!, $filter:TitleFilter) {
    popularTitles(country:$country, first:10, filter:$filter, sortBy:POPULAR, sortRandomSeed:0) {
      edges { node { content(country:$country, language:$language) { title originalReleaseYear externalIds { tmdbId } }
        offers(country:$country, platform:WEB) {
          monetizationType presentationType standardWebURL retailPrice(language:$language) currency
          package { packageId clearName icon(profile:S100) }
        }
      }}
    }
}"#;

async fn fetch(region: &str, title: &str, kind: &str) -> Option<Value> {
    let payload = json!({"query":GRAPH,"variables":{"language":"en","country":region,"filter":{"searchQuery":title,
        "objectTypes":[if kind=="movie"{"MOVIE"}else{"SHOW"}]}}});
    graph(payload).await
}

pub(super) async fn graph(payload: Value) -> Option<Value> {
    let mut slot = tokio::time::timeout(Duration::from_secs(2), SLOT.lock())
        .await
        .ok()?;
    if let Some(at) = *slot {
        tokio::time::sleep_until(at).await
    }
    *slot = Some(tokio::time::Instant::now() + Duration::from_millis(500));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client
        .post("https://apis.justwatch.com/graphql")
        .json(&payload)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    read_json(response).await
}

pub(super) async fn read_json(mut response: reqwest::Response) -> Option<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 2_097_152 {
            return None;
        }
        bytes.extend(chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

fn extract(raw: &Value, id: Option<u32>, title: &str, year: Option<i32>) -> Vec<Value> {
    let nodes = raw["data"]["popularTitles"]["edges"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|edge| &edge["node"]);
    let mut results = Vec::new();
    for node in nodes.take(10) {
        let content = &node["content"];
        let matched = if let Some(id) = id {
            let external = &content["externalIds"]["tmdbId"];
            external
                .as_u64()
                .or_else(|| external.as_str()?.parse().ok())
                == Some(u64::from(id))
        } else {
            content["title"]
                .as_str()
                .is_some_and(|s| s.to_lowercase() == title.to_lowercase())
                && content["originalReleaseYear"].as_i64() == year.map(i64::from)
        };
        if !matched {
            continue;
        }
        for offer in node["offers"].as_array().into_iter().flatten().take(250) {
            let Some(provider) = offer["package"]["packageId"].as_u64() else {
                continue;
            };
            let Some(link) = offer["standardWebURL"]
                .as_str()
                .and_then(|v| reqwest::Url::parse(v).ok())
            else {
                continue;
            };
            if link.scheme() != "https"
                || !link.username().is_empty()
                || link.password().is_some()
                || link.host_str().is_none()
            {
                continue;
            }
            let mode = offer["monetizationType"]
                .as_str()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(mode.as_str(), "flatrate" | "rent" | "buy" | "free" | "ads") {
                continue;
            }
            let icon = offer["package"]["icon"]
                .as_str()
                .filter(|s| s.starts_with('/'))
                .map(|s| {
                    format!(
                        "https://images.justwatch.com{}",
                        s.replace("{format}", "png")
                    )
                });
            results.push(json!({"providerId":provider,"providerName":offer["package"]["clearName"],
                "providerIconUrl":icon,"monetizationType":mode,"presentationType":offer["presentationType"],
                "retailPrice":offer["retailPrice"],"currency":offer["currency"],"url":link.as_str()}));
        }
        break;
    }
    results
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Search {
    title: String,
    year: i32,
    content_type: String,
}
async fn availability(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(q): Query<Search>,
) -> Reply {
    if !matches!(q.content_type.as_str(), "movie" | "show")
        || q.title.trim().is_empty()
        || q.title.chars().count() > 255
    {
        return Err(bad());
    }
    let mut offers = Vec::new();
    if enabled(&pool).await? {
        let region = streaming::selection(&pool, user.id).await?.region;
        if let Some(raw) = fetch(&region, q.title.trim(), &q.content_type).await {
            offers = extract(&raw, None, q.title.trim(), Some(q.year));
        }
    }
    Ok(Json(json!({"offers":offers})))
}
pub(super) async fn apply(
    pool: &PgPool,
    region: &str,
    kind: &str,
    id: u32,
    title: &str,
    links: &mut [Value],
) {
    if links.is_empty()
        || title.trim().is_empty()
        || title.chars().count() > 255
        || !enabled(pool).await.unwrap_or(false)
    {
        return;
    }
    let Some(raw) = fetch(region, title.trim(), kind).await else {
        return;
    };
    let offers = extract(&raw, Some(id), title, None);
    for link in links {
        if let Some(offer) = offers
            .iter()
            .find(|o| o["providerId"] == link["id"] && o["monetizationType"] == link["offer"])
        {
            link["url"] = offer["url"].clone();
            link["direct"] = json!(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_title_and_secure_offers() {
        let raw = json!({"data":{"popularTitles":{"edges":[{"node":{
            "content":{"title":"Same title","originalReleaseYear":2019,"externalIds":{"tmdbId":"123"}},
            "offers":[{"package":{"packageId":4},"monetizationType":"FLATRATE","standardWebURL":"https://provider.example/title"},
                {"package":{"packageId":1},"monetizationType":"RENT","standardWebURL":"javascript:void(0)"}]
        }}]}}});
        assert_eq!(extract(&raw, Some(123), "", None).len(), 1);
        assert!(extract(&raw, Some(456), "Same title", Some(2019)).is_empty());
        assert!(extract(&raw, None, "Same title", Some(2022)).is_empty());
        assert_eq!(
            extract(&raw, None, "Same title", Some(2019))[0]["providerId"],
            4
        );
    }
}
