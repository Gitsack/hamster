use super::*;
use hamster_providers::{Provider, client};
use serde::Serialize;
use store::Entry;

pub(super) mod audible;
pub(super) mod comicvine;
pub(super) mod mangadex;
pub(super) mod musicbrainz;

const LIMIT: usize = 8 * 1024 * 1024;

#[derive(Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Match {
    pub title: String,
    pub provider_id: String,
    pub creator: Option<String>,
    pub year: Option<i32>,
    pub image: Option<String>,
    pub overview: Option<String>,
    pub narrator: Option<String>,
    pub duration_minutes: Option<i64>,
    pub issues: Option<i64>,
}

async fn get(provider: Provider, req: reqwest::RequestBuilder) -> Result<Value, Error> {
    hamster_providers::json(provider, req, LIMIT).await
}
fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn year(v: &Value) -> Option<i32> {
    v.as_str()?.get(..4)?.parse().ok()
}
fn date(v: &Value) -> Option<String> {
    let raw = v.as_str()?.get(..10)?;
    let parts = raw.split('-').collect::<Vec<_>>();
    let [y, m, d] = parts.as_slice() else {
        return None;
    };
    // Providers use 00 for an unknown day, which no calendar accepts.
    matches!(
        Issue::parse(Series::Magazine, raw),
        Some(Issue::Dated { day: Some(_), .. })
    )
    .then(|| format!("{y}-{m}-{d}"))
}
/// Provider descriptions contain simple HTML. The client shows plain text.
fn plain(v: &Value) -> Option<String> {
    let mut out = String::new();
    let mut tag = false;
    for c in v.as_str()?.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                out.push(' ');
            }
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!out.is_empty()).then(|| out.chars().take(4000).collect())
}

/// Validate a provider ID such as mangadex:<uuid> or comicvine:<number>.
pub(super) fn check(kind: Series, id: &str) -> Result<(), Error> {
    let ok = match (kind, id.split_once(':')) {
        (Series::Manga, Some(("mangadex", id))) => Uuid::parse_str(id).is_ok(),
        (Series::Comic | Series::Manga, Some(("comicvine", id))) => {
            id.parse::<u32>().is_ok_and(|n| n > 0)
        }
        _ => false,
    };
    ok.then_some(())
        .ok_or_else(|| bad("Invalid provider identifier."))
}

pub(super) async fn issues(pool: &PgPool, id: &str) -> Result<Vec<Entry>, Error> {
    match id.split_once(':') {
        Some(("mangadex", id)) => {
            mangadex::volumes(Uuid::parse_str(id).map_err(|_| bad("Invalid provider identifier."))?)
                .await
        }
        Some(("comicvine", id)) => {
            comicvine::issues(
                pool,
                id.parse()
                    .map_err(|_| bad("Invalid provider identifier."))?,
            )
            .await
        }
        _ => Err(bad("Invalid provider identifier.")),
    }
}
