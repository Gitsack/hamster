use crate::{MovieFile, Preview};
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Serialize, Deserialize)]
pub(super) struct Suggestion {
    id: u64,
    title: String,
}

#[derive(Deserialize)]
struct Search {
    results: Vec<Suggestion>,
}

// Only the movie title and year leave the server. No path, even in errors.
fn query(client: &Client, key: &str, file: &MovieFile) -> reqwest::RequestBuilder {
    let mut request = client
        .get("https://api.themoviedb.org/3/search/movie")
        .query(&[("api_key", key), ("query", &file.title)]);
    if let Some(year) = file.year {
        request = request.query(&[("year", year)]);
    }
    request
}

async fn search(client: &Client, key: &str, file: &MovieFile) -> Result<Option<Suggestion>, ()> {
    let mut response = query(client, key, file)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| ())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
        if bytes.len() + chunk.len() > 256 * 1024 {
            return Err(());
        }
        bytes.extend_from_slice(&chunk);
    }
    let data: Search = serde_json::from_slice(&bytes).map_err(|_| ())?;
    Ok(data.results.into_iter().next())
}

pub(super) async fn suggest(report: &mut Preview, key: &str) {
    let Ok(client) = Client::builder()
        .timeout(Duration::from_secs(2))
        .redirect(Policy::none())
        .build()
    else {
        report.failures += 1;
        return;
    };
    for file in report.files.iter_mut().take(4) {
        report.lookups += 1;
        match search(&client, key, file).await {
            Ok(result) => file.tmdb = result,
            Err(()) => {
                report.failures += 1;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_title_query_without_disclosing_the_relative_path() {
        let file = MovieFile {
            path: "Family/This & That (2020).mkv".into(),
            title: "This & That".into(),
            year: Some(2020),
            tmdb: None,
        };
        let request = query(&Client::new(), "test", &file).build().unwrap();
        let url = request.url();
        assert_eq!(url.host_str(), Some("api.themoviedb.org"));
        assert_eq!(url.path(), "/3/search/movie");
        assert_eq!(
            url.query(),
            Some("api_key=test&query=This+%26+That&year=2020")
        );
    }
}
