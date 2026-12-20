use super::*;
use hamster_discovery::ListVideo;
use std::time::Duration;

pub(super) fn imdb_id(input: &str) -> Option<&str> {
    let s = input.trim();
    let id = s
        .strip_prefix("https://www.imdb.com/list/")
        .or_else(|| s.strip_prefix("https://imdb.com/list/"))
        .map(|v| v.split(['/', '?', '#']).next().unwrap_or_default())
        .unwrap_or(s);
    id.strip_prefix("ls")
        .filter(|n| !n.is_empty() && n.len() <= 20 && n.bytes().all(|c| c.is_ascii_digit()))
        .map(|_| id)
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "Const")]
    id: String,
    #[serde(rename = "Title")]
    title: String,
    #[serde(rename = "Title Type")]
    kind: String,
    #[serde(rename = "Year", default)]
    year: Option<i32>,
}

fn csv_items(data: &[u8], show: bool) -> Result<Vec<ListVideo>, Error> {
    let malformed = || bad("Expected an IMDb CSV export with Const, Title and Title Type columns.");
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(data);
    let headers = reader.headers().map_err(|_| malformed())?;
    if !["Const", "Title", "Title Type"]
        .iter()
        .all(|column| headers.iter().any(|h| h == *column))
    {
        return Err(malformed());
    }
    let mut out = Vec::new();
    for row in reader.deserialize::<Record>() {
        let row = row.map_err(|_| malformed())?;
        let is_show = match row.kind.to_ascii_lowercase().as_str() {
            "tv series" | "tv mini series" | "tv mini-series" | "tvseries" | "tvminiseries" => true,
            "movie" | "tv movie" | "tvmovie" | "short" | "tv special" | "video" => false,
            _ => continue,
        };
        if show != is_show {
            continue;
        }
        if !row.id.strip_prefix("tt").is_some_and(|s| {
            !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit())
        }) {
            return Err(malformed());
        }
        out.push(ListVideo {
            title: row.title,
            year: row.year,
            imdb_id: Some(row.id),
            tmdb_id: None,
        });
    }
    Ok(out)
}

fn snapshot(mut snapshot: Value, show: bool) -> Result<Vec<ListVideo>, Error> {
    let invalid =
        || bad("No cached Simkl watchlist. Refresh the connected account in Adonis first.");
    if let Some(s) = snapshot.as_str() {
        snapshot = serde_json::from_str(s).map_err(|_| invalid())?
    }
    let items = snapshot["items"].as_object().ok_or_else(invalid)?;
    let kind = if show { "tv" } else { "movie" };
    items
        .values()
        .filter(|v| v["kind"] == kind && v["status"] == "plantowatch")
        .map(|v| {
            Ok(ListVideo {
                title: v["title"].as_str().ok_or_else(invalid)?.into(),
                year: v["year"].as_i64().and_then(|n| i32::try_from(n).ok()),
                tmdb_id: v["tmdbId"].as_u64().map(|n| n.to_string()),
                imdb_id: None,
            })
        })
        .collect()
}

pub(super) async fn items(
    pool: &PgPool,
    list: &Value,
    upload: Option<&str>,
) -> Result<Vec<ListVideo>, Error> {
    let show = list["mediaType"] == "tv";
    match list["type"].as_str() {
        Some("simkl_watchlist") => {
            if upload.is_some() {
                return Err(bad("CSV upload is for IMDb lists only."));
            }
            let data = sqlx::query_scalar::<_, Value>(
                "SELECT value FROM app_settings WHERE key='simklLibrary'",
            )
            .fetch_optional(pool)
            .await
            .map_err(db)?
            .unwrap_or(Value::Null);
            snapshot(data, show)
        }
        Some("imdb_list") => {
            if let Some(data) = upload {
                return csv_items(data.as_bytes(), show);
            }
            let id = list["settings"]["imdbListId"]
                .as_str()
                .and_then(imdb_id)
                .ok_or_else(|| bad("Enter a valid IMDb list ID."))?;
            let failure = || bad("IMDb export unavailable. Supply an exported CSV file instead.");
            let client = reqwest::Client::builder()
                .user_agent("Hamster Media Manager")
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(12))
                .build()
                .map_err(|_| failure())?;
            let mut response = client
                .get(format!("https://www.imdb.com/list/{id}/export"))
                .send()
                .await
                .map_err(|_| failure())?;
            if !response.status().is_success() {
                return Err(failure());
            }
            let mut data = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| failure())? {
                if data.len() + chunk.len() > 4 * 1024 * 1024 {
                    return Err(bad("IMDb export exceeds 4 MiB."));
                }
                data.extend_from_slice(&chunk);
            }
            csv_items(&data, show).map_err(|_| failure())
        }
        _ => Err(bad("Unsupported provider")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_fixtures() {
        let csv=b"Const,Title,Title Type,Year\ntt123,\"Once, Again\",Movie,2012\ntt234,Studio,TV Series,\ntt345,Pilot,TV Episode,2025";
        let movies = csv_items(csv, false).unwrap();
        assert_eq!(movies.len(), 1);
        assert_eq!(movies[0].title, "Once, Again");
        assert_eq!(csv_items(csv, true).unwrap().len(), 1);
        assert!(csv_items(b"<html>Login</html>", false).is_err());
        assert_eq!(
            imdb_id("https://www.imdb.com/list/ls12345/?ref=foo"),
            Some("ls12345")
        );
        assert!(imdb_id("https://elsewhere.test/list/ls12345").is_none());
        let snapshot=snapshot(json!({"items":{"a":{"kind":"tv","status":"plantowatch","title":"Series","tmdbId":345},"b":{"kind":"tv","status":"completed","title":"Other"}}}),true).unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].tmdb_id.as_deref(), Some("345"));
    }
}
