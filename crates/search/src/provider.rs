use super::*;
use reqwest::{Client, RequestBuilder, Url};

pub struct Source {
    pub id: Uuid,
    pub name: String,
    pub prowlarr: bool,
    pub cfg: Value,
}

pub struct Hit {
    pub title: String,
    pub size: Option<i64>,
    pub provider: String,
    pub torrent: bool,
    pub url: Option<Url>,
    pub stats: Stats,
}

/// What an indexer reports about a release. `None` means that it said nothing, which is
/// not the same as zero.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Stats {
    pub grabs: Option<i64>,
    pub seeders: Option<i64>,
    /// The date as the indexer wrote it, RFC 2822 or ISO 8601.
    pub published: Option<String>,
}
impl Stats {
    fn new(grabs: Option<i64>, seeders: Option<i64>, published: Option<&str>) -> Self {
        Self {
            grabs: grabs.filter(|n| *n >= 0),
            seeders: seeders.filter(|n| *n >= 0),
            published: published
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 40)
                .map(str::to_owned),
        }
    }
}

pub async fn sources(pool: &PgPool) -> Result<Vec<Source>, Error> {
    let rows = sqlx::query_as::<_,(Uuid,String,bool,Value)>(
        "SELECT id,name,false,settings FROM (
            SELECT id,name,settings FROM indexers WHERE enabled AND supports_search AND type='newznab'
            ORDER BY priority,id LIMIT 15
        ) direct
        UNION ALL
        (SELECT id,'Prowlarr',true,jsonb_build_object('baseUrl',base_url,'apiKey',api_key,'categories',sync_categories)
        FROM prowlarr_configs WHERE sync_enabled ORDER BY id LIMIT 1)"
    ).fetch_all(pool).await.map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(id, name, prowlarr, cfg)| Source {
            id,
            name,
            prowlarr,
            cfg: decode(cfg),
        })
        .collect())
}

pub fn http() -> Result<Client, ()> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| ())
}

pub async fn read(request: RequestBuilder, max: usize) -> Result<Vec<u8>, ()> {
    let mut resp = request.send().await.map_err(|_| ())?;
    if !resp.status().is_success() {
        return Err(());
    }
    let mut data = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| ())? {
        if data.len() + chunk.len() > max {
            return Err(());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

/// Newznab categories for media that share a library with other formats.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Categories {
    #[default]
    Configured,
    /// Also search here, unless the source is not limited to categories.
    Also(u64),
    Only(u64),
}
impl Categories {
    fn select(self, configured: &Value) -> String {
        let mut ids = configured
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect::<Vec<_>>();
        match self {
            Self::Only(id) => ids = vec![id],
            Self::Also(id) if !ids.is_empty() && !ids.contains(&id) => ids.push(id),
            _ => (),
        }
        ids.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
    }
}

impl Source {
    fn base(&self) -> Option<Url> {
        let raw = self.cfg["baseUrl"].as_str()?.trim_end_matches('/');
        let url = Url::parse(&format!("{raw}/")).ok()?;
        (matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none())
        .then_some(url)
    }

    fn link(&self, raw: &str) -> Option<Url> {
        if raw.is_empty() || raw.len() > 4096 {
            return None;
        }
        let base = self.base()?;
        let url = base.join(raw).ok()?;
        // Never follow a result onto a different origin, including redirectors.
        // Requests use a redirect-disabled client and an explicit base path.
        (url.origin() == base.origin()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path().starts_with(base.path())
            && !url.path().contains('%')
            && url.fragment().is_none())
        .then_some(url)
    }

    /// Try each query in turn. Keep the first copy of a release.
    pub async fn search_all(
        &self,
        queries: &[String],
        categories: Categories,
    ) -> Result<Vec<Hit>, ()> {
        let mut hits: Vec<Hit> = Vec::new();
        for (i, query) in queries.iter().enumerate() {
            match self.search(query, categories).await {
                Ok(more) => {
                    for hit in more {
                        if !hits
                            .iter()
                            .any(|h| h.title == hit.title && h.size == hit.size)
                        {
                            hits.push(hit)
                        }
                    }
                }
                Err(()) if i == 0 => return Err(()),
                Err(()) => break,
            }
        }
        Ok(hits)
    }

    pub async fn search(&self, query: &str, categories: Categories) -> Result<Vec<Hit>, ()> {
        let cats = categories.select(&self.cfg["categories"]);
        let base = hamster_integrations::service_url(self.base().ok_or(())?);
        let key = self.cfg["apiKey"].as_str().unwrap_or_default();
        let http = http()?;
        let request = if self.prowlarr {
            let mut r = http
                .get(base.join("api/v1/search").map_err(|_| ())?)
                .header("X-Api-Key", key)
                .query(&[("query", query), ("type", "search"), ("limit", "100")]);
            if !cats.is_empty() {
                r = r.query(&[("categories", cats)])
            }
            r
        } else {
            let url = if base.path().ends_with("/api/") {
                base.as_str().trim_end_matches('/').to_owned()
            } else {
                format!("{base}api")
            };
            let mut r = http.get(url).query(&[
                ("q", query),
                ("t", "search"),
                ("limit", "100"),
                // Many indexers leave out grabs and other attributes otherwise.
                ("extended", "1"),
                ("apikey", key),
            ]);
            if !cats.is_empty() {
                r = r.query(&[("cat", cats)])
            }
            r
        };
        let body = read(request, 2_097_152).await?;
        let mut hits = if self.prowlarr {
            self.json(&body)?
        } else {
            self.xml(std::str::from_utf8(&body).map_err(|_| ())?)?
        };
        hits.retain(|hit| {
            let title = hit.title.trim();
            !title.is_empty()
                && title.len() <= 500
                && hit.provider.len() <= 255
                && (key.is_empty() || (!title.contains(key) && !hit.provider.contains(key)))
        });
        Ok(hits)
    }

    fn json(&self, body: &[u8]) -> Result<Vec<Hit>, ()> {
        let rows: Vec<Value> = serde_json::from_slice(body).map_err(|_| ())?;
        Ok(rows
            .iter()
            .take(100)
            .filter_map(|row| {
                Some(Hit {
                    title: row["title"].as_str()?.to_owned(),
                    size: row["size"].as_i64(),
                    provider: row["indexer"].as_str().unwrap_or(&self.name).into(),
                    torrent: row["protocol"] == "torrent",
                    url: row["downloadUrl"].as_str().and_then(|v| self.link(v)),
                    stats: Stats::new(
                        row["grabs"].as_i64(),
                        row["seeders"].as_i64(),
                        row["publishDate"].as_str(),
                    ),
                })
            })
            .collect())
    }

    fn xml(&self, body: &str) -> Result<Vec<Hit>, ()> {
        let doc = roxmltree::Document::parse_with_options(
            body,
            roxmltree::ParsingOptions {
                nodes_limit: 60000,
                ..Default::default()
            },
        )
        .map_err(|_| ())?;
        let channel = doc
            .descendants()
            .find(|n| n.has_tag_name("channel"))
            .ok_or(())?;
        Ok(channel
            .children()
            .filter(|n| n.has_tag_name("item"))
            .take(100)
            .filter_map(|item| {
                let text = |tag: &str| item.children().find(|c| c.has_tag_name(tag))?.text();
                // Newznab and Torznab attributes: <newznab:attr name="grabs" value="12"/>.
                let attr = |name: &str| {
                    item.children()
                        .find(|c| {
                            c.attribute("name")
                                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                        })?
                        .attribute("value")
                };
                let number = |name: &str| {
                    attr(name)
                        .or_else(|| text(name))?
                        .trim()
                        .parse::<i64>()
                        .ok()
                };
                let enclosure = item.children().find(|c| c.has_tag_name("enclosure"));
                let size = enclosure
                    .and_then(|e| e.attribute("length"))
                    .or_else(|| text("size"))
                    .or_else(|| attr("size"));
                let torrent = enclosure
                    .and_then(|e| e.attribute("type"))
                    .is_some_and(|s| s.contains("torrent"));
                let url = enclosure
                    .and_then(|e| e.attribute("url"))
                    .or_else(|| text("link"))
                    .and_then(|s| self.link(s));
                Some(Hit {
                    title: text("title")?.into(),
                    size: size.and_then(|s| s.parse().ok()),
                    provider: self.name.clone(),
                    torrent,
                    url,
                    stats: Stats::new(
                        number("grabs"),
                        number("seeders"),
                        attr("usenetdate").or_else(|| text("pubDate")),
                    ),
                })
            })
            .collect())
    }

    pub async fn download(&self, url: Url, torrent: bool) -> Result<Vec<u8>, ()> {
        let url = self.link(url.as_str()).ok_or(())?;
        let mut request = http()?.get(hamster_integrations::service_url(url));
        if self.prowlarr {
            request = request.header("X-Api-Key", self.cfg["apiKey"].as_str().ok_or(())?)
        }
        let data = read(request, 8_388_608).await?;
        if torrent {
            if !data.starts_with(b"d") || !data.ends_with(b"e") {
                return Err(());
            }
        } else {
            let xml = std::str::from_utf8(&data).map_err(|_| ())?;
            // NZB 1.1 uses a public DOCTYPE. Never resolve external references
            // or allow the descriptor to introduce entity declarations.
            if xml.contains("<!ENTITY") {
                return Err(());
            }
            let doc = roxmltree::Document::parse_with_options(
                xml,
                roxmltree::ParsingOptions {
                    allow_dtd: true,
                    entity_resolver: None,
                    nodes_limit: 200000,
                },
            )
            .map_err(|_| ())?;
            if doc.root_element().tag_name().name() != "nzb" {
                return Err(());
            }
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_categories_per_format() {
        let configured = json!([2000, 5000]);
        assert_eq!(Categories::Configured.select(&configured), "2000,5000");
        assert_eq!(Categories::Also(5070).select(&configured), "2000,5000,5070");
        assert_eq!(Categories::Only(3030).select(&configured), "3030");
        // No configured limit already covers every category.
        assert_eq!(Categories::Also(5070).select(&Value::Null), "");
    }

    #[test]
    fn rejects_links_outside_the_configured_origin_and_prefix() {
        let src = Source {
            id: Uuid::new_v4(),
            name: "Index".into(),
            prowlarr: true,
            cfg: json!({"baseUrl":"https://index.invalid/sub"}),
        };
        for url in [
            "https://index.invalid.evil/sub/a",
            "//other.invalid/sub/d",
            "file:///sub/x",
            "https://u@Index.invalid/sub/x",
            "/sub/../d",
            "/sub/%2f..%2fother",
            "/admin",
        ] {
            assert!(src.link(url).is_none(), "{url}");
        }
        let rows=src.json(br#"[{"title":"Test","downloadUrl":"/sub/release?id=1","protocol":"torrent","size":12}]"#).unwrap();
        assert_eq!(
            rows[0].url.as_ref().unwrap().as_str(),
            "https://index.invalid/sub/release?id=1"
        );
        assert!(rows[0].torrent);
        assert_eq!(rows[0].stats, Stats::default());
        assert!(src.xml("<error code='100'/>").is_err());
    }

    #[test]
    fn keeps_what_indexers_report_and_never_turns_silence_into_zero() {
        let src = Source {
            id: Uuid::new_v4(),
            name: "Index".into(),
            prowlarr: false,
            cfg: json!({"baseUrl":"https://index.invalid"}),
        };
        let hits = src
            .xml(
                r#"<rss xmlns:newznab="n" xmlns:torznab="t"><channel>
 <item><title>Known</title><pubDate>Tue, 29 Dec 2026 10:00:00 +0000</pubDate>
  <newznab:attr name="grabs" value="1204"/></item>
 <item><title>Zero</title><newznab:attr name="Grabs" value="0"/></item>
 <item><title>Silent</title></item>
 <item><title>Broken</title><newznab:attr name="grabs" value="many"/><torznab:attr name="seeders" value="-1"/></item>
 <item><title>Torrent</title><grabs>7</grabs><torznab:attr name="seeders" value="41"/></item>
</channel></rss>"#,
            )
            .unwrap();
        let stats = |n: usize| (hits[n].stats.grabs, hits[n].stats.seeders);
        assert_eq!(stats(0), (Some(1204), None));
        assert_eq!(
            hits[0].stats.published.as_deref(),
            Some("Tue, 29 Dec 2026 10:00:00 +0000")
        );
        assert_eq!(stats(1), (Some(0), None));
        assert_eq!(stats(2), (None, None));
        assert_eq!(stats(3), (None, None));
        assert_eq!(stats(4), (Some(7), Some(41)));

        let hits = src
            .json(br#"[{"title":"A","grabs":12,"seeders":null,"publishDate":"2026-12-29T10:00:00Z"},{"title":"B"}]"#)
            .unwrap();
        assert_eq!(hits[0].stats.grabs, Some(12));
        assert_eq!(hits[0].stats.seeders, None);
        assert!(hits[0].stats.published.is_some());
        assert_eq!(hits[1].stats, Stats::default());
    }
}
