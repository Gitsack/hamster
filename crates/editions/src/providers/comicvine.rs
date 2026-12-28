//! ComicVine allows 200 requests per hour and resource with a free key.
use super::*;
use std::collections::HashSet;

const PAGES: usize = 20;

async fn key(pool: &PgPool) -> Result<String, Error> {
    if let Ok(key) = std::env::var("COMICVINE_API_KEY")
        && !key.trim().is_empty()
    {
        return Ok(key.trim().to_owned());
    }
    sqlx::query_scalar("SELECT value #>> '{}' FROM app_settings WHERE key='comicVineApiKey' AND jsonb_typeof(value)='string' AND length(trim(value #>> '{}'))>0")
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .ok_or_else(|| {
            bad("Add a ComicVine API key in Settings → Media → Libraries or set COMICVINE_API_KEY. You can also add the series by hand.")
        })
}

async fn call(pool: &PgPool, path: &str, params: &[(&str, &str)]) -> Result<Value, Error> {
    let key = key(pool).await?;
    let c = client();
    let data = get(
        Provider::ComicVine,
        c.get(format!("{}/{path}/", Provider::ComicVine.base()))
            .query(&[("api_key", key.as_str()), ("format", "json")])
            .query(params),
    )
    .await?;
    match data["status_code"].as_i64() {
        Some(1) => Ok(data),
        Some(100) => Err(bad(
            "ComicVine rejected the API key. Check it in Settings → Media → Libraries.",
        )),
        Some(107) => Err(problem(
            StatusCode::TOO_MANY_REQUESTS,
            "ComicVine's request limit is reached. Try again in an hour.",
        )),
        _ => Err(Provider::ComicVine.unexpected()),
    }
}

pub async fn search(pool: &PgPool, q: &str) -> Result<Vec<Match>, Error> {
    let data = call(
        pool,
        "search",
        &[("query", q), ("resources", "volume"), ("limit", "20")],
    )
    .await?;
    volumes(&data).ok_or_else(|| Provider::ComicVine.unexpected())
}

pub(crate) fn volumes(data: &Value) -> Option<Vec<Match>> {
    Some(
        data["results"]
            .as_array()?
            .iter()
            .filter_map(|v| {
                Some(Match {
                    title: text(&v["name"])?,
                    provider_id: format!("comicvine:{}", v["id"].as_u64()?),
                    creator: text(&v["publisher"]["name"]),
                    year: year(&v["start_year"]),
                    image: text(&v["image"]["medium_url"]),
                    overview: plain(&v["deck"]).or_else(|| plain(&v["description"])),
                    issues: v["count_of_issues"].as_i64(),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

pub async fn issues(pool: &PgPool, volume: u32) -> Result<Vec<Entry>, Error> {
    let filter = format!("volume:{volume}");
    let mut list = Vec::new();
    let mut seen = HashSet::new();
    for page in 0..PAGES {
        let offset = (page * 100).to_string();
        let data = call(
            pool,
            "issues",
            &[
                ("filter", filter.as_str()),
                ("sort", "id:asc"),
                (
                    "field_list",
                    "id,issue_number,name,cover_date,store_date,image",
                ),
                ("limit", "100"),
                ("offset", offset.as_str()),
            ],
        )
        .await?;
        let count = data["results"]
            .as_array()
            .ok_or_else(|| Provider::ComicVine.unexpected())?
            .len();
        list.extend(
            entries(&data)
                .into_iter()
                .filter(|entry| seen.insert(entry.issue)),
        );
        if count < 100 {
            break;
        }
    }
    Ok(list)
}

/// Numbers such as 1.MU or ½ have no reliable release name and are left out.
pub(crate) fn entries(data: &Value) -> Vec<Entry> {
    data["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let raw = v["issue_number"].as_str()?;
            Some(Entry {
                issue: Issue::parse(Series::Comic, raw)?,
                name: text(&v["name"]),
                image: text(&v["image"]["medium_url"]),
                date: date(&v["store_date"]).or_else(|| date(&v["cover_date"])),
            })
        })
        .collect()
}
