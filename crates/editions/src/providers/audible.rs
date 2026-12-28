//! Audible's public catalog. It needs no account but is not documented by
//! Audible, so every field is optional.
use super::*;

/// Marketplaces by the country code the client derives from its language.
fn host(region: &str) -> &'static str {
    match region {
        "de" => "api.audible.de",
        "uk" => "api.audible.co.uk",
        "fr" => "api.audible.fr",
        "it" => "api.audible.it",
        "es" => "api.audible.es",
        "ca" => "api.audible.ca",
        "au" => "api.audible.com.au",
        "jp" => "api.audible.co.jp",
        _ => "api.audible.com",
    }
}

pub async fn search(q: &str, region: &str) -> Result<Vec<Match>, Error> {
    let data = get(
        Provider::Audible,
        client()
            .get(format!("https://{}/1.0/catalog/products", host(region)))
            .query(&[
                ("keywords", q),
                ("num_results", "20"),
                ("products_sort_by", "Relevance"),
                ("image_sizes", "500"),
                (
                    "response_groups",
                    "contributors,media,product_attrs,product_desc",
                ),
            ]),
    )
    .await?;
    parse(&data).ok_or_else(|| Provider::Audible.unexpected())
}

fn names(v: &Value) -> Option<String> {
    let names = v
        .as_array()?
        .iter()
        .take(4)
        .filter_map(|p| text(&p["name"]))
        .collect::<Vec<_>>()
        .join(", ");
    (!names.is_empty()).then_some(names)
}

pub(crate) fn parse(data: &Value) -> Option<Vec<Match>> {
    Some(
        data["products"]
            .as_array()?
            .iter()
            .filter_map(|p| {
                Some(Match {
                    title: text(&p["title"])?,
                    provider_id: text(&p["asin"])?,
                    // One author owns the book. Others stay out of the name.
                    creator: Some(text(&p["authors"][0]["name"])?),
                    narrator: names(&p["narrators"]),
                    duration_minutes: p["runtime_length_min"].as_i64().filter(|n| *n > 0),
                    year: year(&p["release_date"]).or_else(|| year(&p["issue_date"])),
                    image: text(&p["product_images"]["500"]),
                    overview: plain(&p["publisher_summary"])
                        .or_else(|| plain(&p["merchandising_summary"])),
                    issues: None,
                })
            })
            .collect(),
    )
}
