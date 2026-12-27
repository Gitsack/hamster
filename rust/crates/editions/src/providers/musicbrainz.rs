use super::*;

static PACE: Mutex<Option<Instant>> = Mutex::const_new(None);

/// Match every word against the song or the artist.
pub(crate) fn query(q: &str) -> Option<String> {
    let words = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| {
            let w = w.to_lowercase();
            format!("(recording:{w} OR artist:{w})")
        })
        .collect::<Vec<_>>();
    (!words.is_empty()).then(|| format!("video:true AND {}", words.join(" AND ")))
}

pub async fn search(q: &str) -> Result<Vec<Match>, Error> {
    let query = query(q).ok_or_else(|| bad("Enter a short search term."))?;
    let _slot = slot().await?;
    let c = client()?;
    pace(&PACE, 1100).await;
    let data = get(c.get("https://musicbrainz.org/ws/2/recording/").query(&[
        ("query", query.as_str()),
        ("limit", "25"),
        ("fmt", "json"),
    ]))
    .await?;
    parse(&data).ok_or_else(upstream)
}

pub(crate) fn parse(data: &Value) -> Option<Vec<Match>> {
    Some(
        data["recordings"]
            .as_array()?
            .iter()
            .filter(|r| r["video"] != false)
            .filter_map(|r| {
                Some(Match {
                    title: text(&r["title"])?,
                    provider_id: text(&r["id"]).filter(|id| Uuid::parse_str(id).is_ok())?,
                    creator: Some(text(&r["artist-credit"][0]["name"])?),
                    year: year(&r["first-release-date"]),
                    duration_minutes: r["length"]
                        .as_i64()
                        .filter(|ms| *ms > 0)
                        .map(|ms| ((ms + 30_000) / 60_000).max(1)),
                    image: text(&r["releases"][0]["id"])
                        .filter(|id| Uuid::parse_str(id).is_ok())
                        .map(|id| format!("https://coverartarchive.org/release/{id}/front-500")),
                    ..Default::default()
                })
            })
            .collect(),
    )
}
