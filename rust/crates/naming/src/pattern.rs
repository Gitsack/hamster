use super::{Error, bad};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Movies,
    Tv,
    Music,
    Books,
}

pub(super) const KINDS: [Kind; 4] = [Kind::Movies, Kind::Tv, Kind::Music, Kind::Books];

impl Kind {
    pub fn fields(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Movies => ("movies", "movieFile", "{movie_title} ({year})"),
            Self::Tv => (
                "tv",
                "episodeFile",
                "{show_title} - S{season_number}E{episode_number} - {episode_title}",
            ),
            Self::Music => ("music", "trackFile", "{track_number} - {track_title}"),
            Self::Books => ("books", "bookFile", "{book_title} ({year})"),
        }
    }

    pub fn pattern(self, stored: &Value) -> &str {
        let (media, field, default) = self.fields();
        stored[media][field].as_str().unwrap_or(default)
    }

    fn sample(self) -> Value {
        match self {
            Self::Movies => json!({"movie_title":"The Matrix","year":"1999","quality":"1080p"}),
            Self::Tv => {
                json!({"show_title":"Breaking Bad","episode_title":"Pilot","season_number":"01","episode_number":"01"})
            }
            Self::Music => json!({"track_number":"05","disc_number":"1","track_title":"Beat It"}),
            Self::Books => json!({"book_title":"The Shining","year":"1977"}),
        }
    }

    pub fn settings(self, stored: &Value) -> Value {
        let (media, field, default) = self.fields();
        let sample = self.sample();
        json!({"mediaType":media,"field":field,"pattern":self.pattern(stored),"default":default,"variables":sample})
    }

    pub fn validate(self, pattern: &str) -> Result<(), Error> {
        if pattern.is_empty()
            || pattern.len() > 180
            || pattern.starts_with('.')
            || pattern.trim() != pattern
            || pattern.chars().any(unsafe_char)
        {
            return Err(bad(
                "Use a file name pattern up to 180 bytes, without path separators or leading dots.",
            ));
        }
        render(pattern, &self.sample())?;
        Ok(())
    }
}

fn unsafe_char(c: char) -> bool {
    c.is_control() || r#"/\:*?"<>|"#.contains(c)
}

// Expand placeholders once. A title containing braces is ordinary filename data.
pub(super) fn render(mut pattern: &str, values: &Value) -> Result<String, Error> {
    let mut name = String::new();
    let mut variable = false;
    while let Some((before, rest)) = pattern.split_once('{') {
        name.push_str(before);
        let (key, after) = rest
            .split_once('}')
            .ok_or_else(|| bad("Unclosed placeholder."))?;
        let value = values
            .get(key)
            .filter(|_| !before.contains('}'))
            .ok_or_else(|| bad("Use only the listed placeholders."))?;
        if let Some(text) = value.as_str() {
            name.push_str(&text.replace(unsafe_char, "-"));
        } else if let Some(number) = value.as_i64() {
            if matches!(key, "season_number" | "episode_number" | "track_number") {
                name.push_str(&format!("{number:02}"));
            } else {
                name.push_str(&number.to_string());
            }
        }
        variable = true;
        pattern = after;
    }
    if !variable || pattern.contains('}') {
        return Err(bad(
            "Include at least one valid placeholder and check the braces.",
        ));
    }
    name.push_str(pattern);
    let name = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("()", "")
        .replace("[]", "");
    let name = name.trim().trim_end_matches(['.', ' ', '-']);
    if name.is_empty() || name.starts_with('.') || name.chars().any(unsafe_char) {
        return Err(bad(
            "Pattern produces an empty or unsafe name. Check the metadata and file naming settings.",
        ));
    }
    Ok(name.into())
}
