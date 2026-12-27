use super::{after_title, normalize, year};

#[derive(Clone, Debug, PartialEq)]
pub struct Episode {
    /// Main, original and alternate titles in any order.
    pub titles: Vec<String>,
    pub season: i32,
    pub episode: i32,
    /// Position across all regular seasons. Unknown for specials.
    pub absolute: Option<i32>,
}

#[derive(Debug, PartialEq)]
struct Parsed {
    season: Option<i32>,
    episode: i32,
}

/// Remove leading "[Group]" labels. Trailing tags stay behind the number.
fn ungrouped(mut name: &str) -> &str {
    loop {
        name = name.trim_start_matches([' ', '_', '.']);
        let Some((_, rest)) = name.strip_prefix('[').and_then(|s| s.split_once(']')) else {
            return name;
        };
        name = rest;
    }
}

fn number(token: &str) -> Option<i32> {
    let digits = ["episode", "folge", "ep", "e"]
        .iter()
        .find_map(|p| token.strip_prefix(p))
        .unwrap_or(token);
    // "05v2" is a corrected release of episode 5.
    let digits = digits
        .split_once('v')
        .filter(|(_, v)| v.len() == 1 && v.bytes().all(|b| b.is_ascii_digit()))
        .map_or(digits, |(n, _)| n);
    (matches!(digits.len(), 1..=4) && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

fn season_code(token: &str) -> Option<(i32, Option<i32>)> {
    let rest = token.strip_prefix('s')?;
    match rest.split_once('e') {
        Some((s, e)) => Some((s.parse().ok()?, Some(number(e)?))),
        None => Some((rest.parse().ok()?, None)),
    }
}

fn ordinal(token: &str) -> Option<i32> {
    match token {
        "ii" => Some(2),
        "iii" => Some(3),
        "iv" => Some(4),
        _ => ["st", "nd", "rd", "th"]
            .iter()
            .find_map(|s| token.strip_suffix(s))
            .and_then(|n| n.parse().ok()),
    }
}

fn parse(rest: &str) -> Option<Parsed> {
    let mut words = rest.split(' ').filter(|w| !w.is_empty()).peekable();
    let mut season = None;
    let mut token = words.next()?;
    // "Title 2019 S01E02" and "Title 2nd Season 05"
    if year(token).is_some()
        && words
            .peek()
            .is_some_and(|w| season_code(w).is_some() || number(w).is_some())
    {
        token = words.next()?;
    }
    if let Some((s, episode)) = season_code(token) {
        if let Some(episode) = episode {
            // S01E01E02 and S01E01-02 are more than one episode.
            if words
                .peek()
                .is_some_and(|w| w.starts_with('e') && number(w).is_some() || plain(w))
            {
                return None;
            }
            return Some(Parsed {
                season: Some(s),
                episode,
            });
        }
        season = Some(s);
        token = words.next()?;
    } else if token == "season" {
        season = Some(words.next()?.parse().ok()?);
        token = words.next()?;
    } else if let Some(n) = ordinal(token) {
        season = Some(n);
        token = words.next()?;
        if token == "season" {
            token = words.next()?;
        }
    }
    if matches!(token, "episode" | "ep" | "e" | "folge") {
        token = words.next()?;
    }
    let episode = number(token)?;
    // A second bare number marks a batch such as "01-24" or a recap like "06.5".
    if words.peek().is_some_and(|w| plain(w)) {
        return None;
    }
    Some(Parsed { season, episode })
}
fn plain(token: &str) -> bool {
    year(token).is_none() && token.len() <= 4 && token.bytes().all(|b| b.is_ascii_digit())
}

impl Episode {
    pub(super) fn matches(&self, name: &str) -> bool {
        let name = normalize(ungrouped(name));
        let found = self
            .titles
            .iter()
            .map(|t| normalize(t))
            .filter(|t| !t.is_empty())
            .filter_map(|title| parse(after_title(&name, &title)?))
            .collect::<Vec<_>>();
        // Titles such as "Show" and "Show 2" can read the same name differently.
        !found.is_empty() && found.iter().all(|p| self.is(p))
    }
    fn is(&self, p: &Parsed) -> bool {
        match p.season {
            Some(season) => {
                (season, p.episode) == (self.season, self.episode)
                    || (season == 1 && self.season > 1 && self.absolute == Some(p.episode))
            }
            None => self.absolute == Some(p.episode),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn episode(titles: &[&str], season: i32, episode: i32, absolute: Option<i32>) -> Episode {
        Episode {
            titles: titles.iter().map(|s| s.to_string()).collect(),
            season,
            episode,
            absolute,
        }
    }

    #[test]
    fn absolute_and_seasonal_names() {
        let ep = episode(&["Attack on Titan", "Shingeki no Kyojin"], 2, 5, Some(30));
        for name in [
            "[SubsPlease] Shingeki no Kyojin - 30 (1080p) [A1B2C3D4]",
            "[Group][Fansub] Attack_on_Titan_-_30v2_[720p]",
            "Attack.on.Titan.S02E05.1080p.WEB.H264-GRP",
            "[Group] Shingeki no Kyojin S2 - 05 [1080p]",
            "[Group] Shingeki no Kyojin 2nd Season - 05 [1080p]",
            "[Group] Shingeki no Kyojin II - 05",
            "Attack on Titan Episode 30 1080p",
            "Attack on Titan 2013 S02E05",
        ] {
            assert!(ep.matches(name), "{name}");
        }
        for name in [
            // Without a season, 05 is the fifth episode overall.
            "[SubsPlease] Shingeki no Kyojin - 05 (1080p)",
            "[Group] Shingeki no Kyojin - 25-37 [BD]",
            "[Group] Shingeki no Kyojin - 30.5 [1080p]",
            "Attack.on.Titan.S02E05E06.1080p",
            "Attack.on.Titan.S02E05-06.1080p",
            "Attack.on.Titan.S02.1080p",
            "[Group] Shingeki no Kyojin The Final Season - 30",
            "[Group] Other Show - 30",
        ] {
            assert!(!ep.matches(name), "{name}");
        }
    }

    #[test]
    fn titles_with_numbers_and_long_runners() {
        assert!(episode(&["86"], 1, 3, Some(3)).matches("[Grp] 86 - 03 [1080p]"));
        assert!(episode(&["Mob Psycho 100"], 1, 5, Some(5)).matches("Mob Psycho 100 - 05"));
        let piece = episode(&["One Piece"], 21, 1100, Some(1100));
        assert!(piece.matches("[SubsPlease] One Piece - 1100 (1080p) [ABCD1234]"));
        assert!(piece.matches("One.Piece.S01E1100.1080p"));
        assert!(!piece.matches("One Piece - 1101"));
        assert!(!episode(&["Show"], 0, 1, None).matches("Show - 01"));
    }
}
