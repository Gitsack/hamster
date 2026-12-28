//! MangaDex allows about five requests per second and needs a real User-Agent.
use super::*;
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::Semaphore;

static COVERS: Semaphore = Semaphore::const_new(6);

async fn call(path: &str, params: &[(&str, &str)]) -> Result<Value, Error> {
    let c = client();
    get(
        Provider::MangaDex,
        c.get(format!("{}/{path}", Provider::MangaDex.base()))
            .query(params),
    )
    .await
}

pub async fn search(q: &str) -> Result<Vec<Match>, Error> {
    let data = call(
        "manga",
        &[
            ("title", q),
            ("limit", "20"),
            ("order[relevance]", "desc"),
            ("contentRating[]", "safe"),
            ("contentRating[]", "suggestive"),
            ("includes[]", "cover_art"),
            ("includes[]", "author"),
        ],
    )
    .await?;
    matches(&data).ok_or_else(|| Provider::MangaDex.unexpected())
}

fn english(v: &Value) -> Option<String> {
    text(&v["en"])
        .or_else(|| text(&v["ja-ro"]))
        .or_else(|| v.as_object()?.values().find_map(text))
}

pub(crate) fn matches(data: &Value) -> Option<Vec<Match>> {
    Some(
        data["data"]
            .as_array()?
            .iter()
            .filter_map(|m| {
                let id = Uuid::parse_str(m["id"].as_str()?).ok()?;
                let info = &m["attributes"];
                let related = |kind: &str| {
                    m["relationships"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|r| r["type"] == kind)
                        .map(|r| &r["attributes"])
                };
                Some(Match {
                    title: english(&info["title"])?,
                    provider_id: format!("mangadex:{id}"),
                    creator: related("author").and_then(|a| text(&a["name"])),
                    year: info["year"].as_i64().and_then(|y| i32::try_from(y).ok()),
                    image: related("cover_art").and_then(|a| image(id, &a["fileName"])),
                    overview: plain(&info["description"]["en"]),
                    issues: text(&info["lastVolume"]).and_then(|n| n.parse().ok()),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

fn image(manga: Uuid, file: &Value) -> Option<String> {
    let file = file.as_str().filter(|f| covers::name(f))?;
    Some(format!("{}{manga}/{file}", covers::PREFIX))
}

/// Volumes come from the covers and from the chapter list. Neither is complete.
pub async fn volumes(id: Uuid) -> Result<Vec<Entry>, Error> {
    let mut found = BTreeMap::new();
    let manga = id.to_string();
    for page in 0..5 {
        let offset = (page * 100).to_string();
        let data = call(
            "cover",
            &[
                ("manga[]", manga.as_str()),
                ("limit", "100"),
                ("offset", offset.as_str()),
                ("order[volume]", "asc"),
            ],
        )
        .await?;
        let rows = data["data"]
            .as_array()
            .ok_or_else(|| Provider::MangaDex.unexpected())?;
        covers(id, rows, &mut found);
        if rows.len() < 100 {
            break;
        }
    }
    chapters(
        &call(&format!("manga/{id}/aggregate"), &[]).await?,
        &mut found,
    );
    Ok(entries(found))
}

fn volume(raw: &str) -> Option<i32> {
    raw.parse().ok().filter(|n| (1..=999).contains(n))
}
type Volumes = BTreeMap<i32, Option<String>>;

pub(crate) fn covers(id: Uuid, rows: &[Value], found: &mut Volumes) {
    for row in rows {
        let info = &row["attributes"];
        if let Some(n) = info["volume"].as_str().and_then(volume) {
            let cover = found.entry(n).or_default();
            // Prefer the original edition over translated covers.
            if cover.is_none() || info["locale"] == "ja" {
                *cover = image(id, &info["fileName"]).or(cover.take());
            }
        }
    }
}
pub(crate) fn chapters(data: &Value, found: &mut Volumes) {
    for n in data["volumes"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.keys())
        .filter_map(|n| volume(n))
    {
        found.entry(n).or_default();
    }
}
pub(crate) fn entries(found: Volumes) -> Vec<Entry> {
    found
        .into_iter()
        .map(|(n, image)| Entry {
            issue: Issue::Volume(n),
            name: None,
            image,
            date: None,
        })
        .collect()
}

pub async fn cover(manga: Uuid, file: &str) -> Option<Vec<u8>> {
    let _slot = tokio::time::timeout(Duration::from_secs(20), COVERS.acquire())
        .await
        .ok()?
        .ok()?;
    // The thumbnails are always JPEG.
    let url = format!("https://uploads.mangadex.org/covers/{manga}/{file}.512.jpg");
    // The cover CDN is not the rate-limited API, so skip the API pacing.
    let mut res = client()
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if body.len() + chunk.len() > LIMIT {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}
