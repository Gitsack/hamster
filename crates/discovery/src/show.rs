//! Series details needed to recognize anime releases.
use super::*;
use sqlx::PgConnection;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Details {
    original: Option<String>,
    language: Option<String>,
    genres: Vec<String>,
    titles: Vec<String>,
}

/// Names for Japan first, then English. Other translations rarely appear in
/// release names, and native scripts never do.
pub fn alternate_titles(raw: &Value) -> Vec<String> {
    let rows = raw["alternative_titles"]["results"].as_array();
    let mut titles: Vec<String> = Vec::new();
    for countries in [["JP", "JP", "JP"], ["US", "GB", "AU"]] {
        for row in rows.into_iter().flatten() {
            let title = row["title"].as_str().unwrap_or_default().trim();
            if countries.iter().any(|c| row["iso_3166_1"] == *c)
                && title.is_ascii()
                && (2..=255).contains(&title.len())
                && !titles.iter().any(|t| t.eq_ignore_ascii_case(title))
            {
                titles.push(title.to_owned())
            }
        }
    }
    titles.truncate(12);
    titles
}

impl Details {
    pub fn parse(raw: &Value) -> Self {
        let text = |key: &str| raw[key].as_str().map(str::to_owned);
        Self {
            original: text("original_name"),
            language: text("original_language"),
            genres: raw["genres"]
                .as_array()
                .into_iter()
                .flatten()
                .take(30)
                .filter_map(|g| g["name"].as_str().map(str::to_owned))
                .collect(),
            titles: alternate_titles(raw),
        }
    }
    fn anime(&self) -> bool {
        self.language.as_deref() == Some("ja") && self.genres.iter().any(|g| g == "Animation")
    }
    /// Decide the type once, before the language is known. An administrator can change it afterwards.
    pub async fn save(&self, conn: &mut PgConnection, id: Uuid) -> Result<(), Error> {
        sqlx::query(
            "UPDATE tv_shows SET
                series_type=CASE WHEN $2 AND coalesce(series_type,'standard')='standard'
                    AND original_language IS NULL THEN 'anime' ELSE series_type END,
                original_title=coalesce(left($3,255),original_title),
                original_language=coalesce(left($4,10),original_language),
                genres=coalesce(nullif($5::json::text,'[]')::json,genres),
                alternate_titles=CASE WHEN btrim(coalesce(alternate_titles::text,'[]'),chr(34))='[]' THEN $6::json ELSE alternate_titles END
             WHERE id=$1",
        )
        .bind(id)
        .bind(self.anime())
        .bind(&self.original)
        .bind(&self.language)
        .bind(json!(self.genres))
        .bind(json!(self.titles))
        .execute(conn)
        .await
        .map_err(db)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_anime_and_romanized_titles() {
        let raw = json!({"original_name":"進撃の巨人","original_language":"ja",
            "genres":[{"name":"Animation"},{"name":"Drama"}],
            "alternative_titles":{"results":[
                {"iso_3166_1":"US","title":"AoT"},
                {"iso_3166_1":"DE","title":"Angriff auf Titan"},
                {"iso_3166_1":"JP","title":"進撃の巨人"},
                {"iso_3166_1":"JP","title":"Shingeki no Kyojin","type":"romaji"},
                {"iso_3166_1":"JP","title":"shingeki no kyojin"}]}});
        let show = Details::parse(&raw);
        assert!(show.anime());
        assert_eq!(show.titles, ["Shingeki no Kyojin", "AoT"]);
        assert!(!Details::parse(&json!({"original_language":"ja","genres":[]})).anime());
        assert!(!Details::parse(&json!({})).anime());
    }
}
