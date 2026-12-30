//! What a file says about itself: movie or episode, title, year and episode numbers.
//! Prefer an open question over a guess. Nothing here leaves the server except the
//! title and year, which are looked up on TMDB.
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Default, PartialEq, Clone)]
pub(super) struct Name {
    pub title: String,
    pub year: Option<i32>,
    /// From a tag such as `{tmdb-603}` in a folder or file name.
    pub tmdb: Option<String>,
}

#[derive(Debug, PartialEq, Clone)]
pub(super) struct Numbers {
    pub season: Option<i32>,
    /// More than one for a file that holds several episodes.
    pub episodes: Vec<i32>,
    /// Read from the season folder and a leading number instead of `S01E02`.
    pub guessed: bool,
}

#[derive(Debug, PartialEq, Clone)]
pub(super) enum Found {
    Movie(Name),
    Episode(Name, Numbers),
}

/// Compare titles without case, punctuation or the way accents are stored.
pub(super) fn key(title: &str) -> String {
    let plain: String = title
        .nfc()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´'))
        .collect();
    hamster_titles::normalize(&plain.replace('&', " and "))
}

fn is_year(token: &str) -> Option<i32> {
    token
        .parse()
        .ok()
        .filter(|n| token.len() == 4 && (1900..=2099).contains(n))
}

fn release_word(token: &str) -> bool {
    const WORDS: &[&str] = &[
        "2160p", "4k", "1080p", "1080i", "720p", "576p", "480p", "360p", "uhd", "bluray", "bdrip",
        "brrip", "remux", "webrip", "web", "webdl", "hdtv", "hdrip", "dvdrip", "dvd", "x264",
        "x265", "h264", "h265", "hevc", "avc", "xvid", "divx", "av1", "proper", "repack",
    ];
    WORDS.contains(&token.to_lowercase().replace('-', "").as_str())
}

/// Take `{tmdb-603}`, `[tmdbid-603]` and the like out of a name.
fn tag(name: &str) -> (String, Option<String>) {
    let mut rest = String::new();
    let mut id = None;
    let mut text = name;
    while let Some(start) = text.find(['{', '[']) {
        let close = if text[start..].starts_with('{') {
            '}'
        } else {
            ']'
        };
        let Some(end) = text[start..].find(close).map(|n| start + n) else {
            break;
        };
        let inner = text[start + 1..end].to_ascii_lowercase();
        let provider = ["tmdbid", "tmdb", "imdbid", "imdb", "tvdbid", "tvdb"]
            .iter()
            .find_map(|p| Some((*p, inner.strip_prefix(p)?.strip_prefix(['-', '='])?)));
        if let Some((provider, value)) = provider {
            rest.push_str(&text[..start]);
            rest.push(' ');
            if provider.starts_with("tmdb") && value.parse::<u32>().is_ok_and(|n| n > 0) {
                id = Some(value.to_owned())
            }
        } else {
            rest.push_str(&text[..=end]);
        }
        text = &text[end + 1..];
    }
    rest.push_str(text);
    (rest, id)
}

fn tidy(text: &str) -> String {
    text.split(['.', '_', ' '])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches([' ', '-', '(', '[', ')', ']'])
        .to_owned()
}

/// Title and year of `Brass Weather (2009)` or `Brass.Weather.2009.720p.WEB`.
pub(super) fn name(raw: &str) -> Name {
    let (text, tmdb) = tag(raw);
    // A year in brackets is one, even behind a number such as in "Harbor 2049 (2017)".
    for (open, close) in [('(', ')'), ('[', ']')] {
        for (start, _) in text.match_indices(open) {
            let after = &text[start + 1..];
            if let Some(year) = after
                .find(close)
                .and_then(|end| is_year(after[..end].trim()))
            {
                let title = tidy(&text[..start]);
                if !title.is_empty() {
                    return Name {
                        title,
                        year: Some(year),
                        tmdb,
                    };
                }
            }
        }
    }
    let spaced = text.replace(['.', '_', '(', ')', '[', ']'], " ");
    let words: Vec<_> = spaced.split_whitespace().collect();
    let end = (1..words.len())
        .find(|i| release_word(words[*i]))
        .unwrap_or(words.len());
    // A leading number can be the title ("1917"), and so can one before the year.
    let year = (1..end).rev().find(|i| is_year(words[*i]).is_some());
    Name {
        title: tidy(&words[..year.unwrap_or(end)].join(" ")),
        year: year.and_then(|i| is_year(words[i])),
        tmdb,
    }
}

fn digits(text: &str) -> (Option<i32>, &str) {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    if end > 4 {
        return (None, text);
    }
    (text[..end].parse().ok(), &text[end..])
}

/// More episodes behind the first: `E03`, `-E03`, `-03` or ` E03`.
fn following(mut rest: &str, first: i32, code: impl Fn(&str) -> Option<&str>) -> (Vec<i32>, usize) {
    let total = rest.len();
    let mut found = vec![first];
    loop {
        let (joined, dashed) = match rest.strip_prefix(['-', '+', '&']) {
            Some(next) => (next.trim_start_matches(' '), true),
            None => (rest.trim_start_matches(['.', ' ', '_']), false),
        };
        let coded = code(joined);
        if coded.is_none() && !dashed {
            break;
        }
        let (Some(n), next) = digits(coded.unwrap_or(joined)) else {
            break;
        };
        // "S01E02-1080p" and "S01E02-2019" name a quality and a year.
        if next.starts_with(|c: char| c.is_alphanumeric() && !matches!(c, 'e' | 'E'))
            || n <= *found.last().unwrap()
            || (coded.is_none() && n - first > 30)
        {
            break;
        }
        // "E01-E04" covers everything between them.
        if dashed && n - found.last().unwrap() <= 30 {
            found.extend(found.last().unwrap() + 1..n);
        }
        found.push(n);
        rest = next;
    }
    (found, total - rest.len())
}

/// The text before `S01E02` or `1x02`, and the numbers.
fn code(stem: &str) -> Option<(&str, Numbers)> {
    let boundary = |at: usize| {
        stem[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    };
    let numbers = |season, episodes| Numbers {
        season: Some(season),
        episodes,
        guessed: false,
    };
    let episode = |text: &str| -> Option<usize> { text.starts_with(['e', 'E']).then_some(1) };
    for (at, _) in stem.match_indices(['s', 'S']) {
        if !boundary(at) {
            continue;
        }
        let (Some(season), rest) = digits(&stem[at + 1..]) else {
            continue;
        };
        let rest = rest.trim_start_matches(['.', ' ', '_', '-']);
        let Some(skip) = episode(rest) else { continue };
        let (Some(first), rest) = digits(&rest[skip..]) else {
            continue;
        };
        let (episodes, _) = following(rest, first, |t| episode(t).map(|n| &t[n..]));
        return Some((&stem[..at], numbers(season, episodes)));
    }
    for (at, _) in stem.match_indices(['x', 'X']) {
        let start = stem[..at]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |i| i + stem[i..].chars().next().unwrap().len_utf8());
        // "1920x1080" is a size.
        if start == at || at - start > 2 || !boundary(start) {
            continue;
        }
        let season: i32 = stem[start..at].parse().ok()?;
        let (Some(first), rest) = digits(&stem[at + 1..]) else {
            continue;
        };
        if rest.starts_with(|c: char| c.is_alphanumeric()) || first > 999 {
            continue;
        }
        let again = format!("{season}x");
        let (episodes, _) = following(rest, first, |t| {
            t.strip_prefix(again.as_str())
                .or_else(|| t.strip_prefix(&format!("{season:02}x")))
        });
        return Some((&stem[..start], numbers(season, episodes)));
    }
    None
}

/// `Season 1`, `S01`, `Staffel 2` or `Specials`.
fn season_folder(name: &str) -> Option<i32> {
    let words = key(name);
    if matches!(words.as_str(), "specials" | "special") {
        return Some(0);
    }
    if let Some(n) = words.strip_prefix('s').and_then(|n| n.parse().ok()) {
        return Some(n);
    }
    let (label, number) = words.split_once(' ')?;
    if !matches!(
        label,
        "season" | "series" | "staffel" | "saison" | "temporada"
    ) {
        return None;
    }
    number.split(' ').next()?.parse().ok().filter(|n| *n <= 999)
}

/// `Harbor.Watch.S01.1080p.WEB` holds one season of a show.
fn season_pack(name: &str) -> Option<&str> {
    let at = name.match_indices(['s', 'S']).find(|(at, _)| {
        let (n, rest) = digits(&name[at + 1..]);
        *at > 0
            && n.is_some()
            && name[..*at].ends_with(['.', ' ', '_', '-'])
            && !rest.starts_with(|c: char| c.is_alphanumeric())
    })?;
    Some(&name[..at.0])
}

/// Samples, trailers and bonus material next to a title.
pub(super) fn extra(relative: &str) -> bool {
    const FOLDERS: &[&str] = &[
        "sample",
        "samples",
        "sub",
        "subs",
        "subtitle",
        "subtitles",
        "extra",
        "extras",
        "featurette",
        "featurettes",
        "behindthescenes",
        "deletedscenes",
        "trailer",
        "trailers",
        "interviews",
        "bonus",
    ];
    let mut parts: Vec<_> = relative.split('/').collect();
    let file = parts.pop().unwrap_or_default();
    // At the top level such a name can only be a title.
    if parts.iter().skip(1).any(|part| {
        let part = part.to_ascii_lowercase().replace(['.', ' ', '-', '_'], "");
        FOLDERS.contains(&part.as_str())
    }) {
        return true;
    }
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let words = key(stem);
    let lower = stem.to_lowercase();
    words == "trailer"
        || words.split(' ').next_back() == Some("sample")
        || lower.starts_with("sample-")
        || [
            "-trailer",
            "-behindthescenes",
            "-deleted",
            "-featurette",
            "-interview",
            "-scene",
            "-short",
        ]
        .iter()
        .any(|end| lower.ends_with(end))
}

/// `media` is the type of the library folder, or none if it holds everything.
pub(super) fn read(relative: &str, media: Option<&str>) -> Found {
    let path = Path::new(relative);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut folders: Vec<&str> = relative.split('/').collect();
    folders.pop();
    // The closest tag wins.
    let id = tag(stem)
        .1
        .or_else(|| folders.iter().rev().find_map(|part| tag(part).1));
    let tagged = |own: Name| Name {
        tmdb: id.or(own.tmdb),
        ..own
    };
    let (text, _) = tag(stem);
    let coded = code(&text);
    let season = folders.last().and_then(|part| season_folder(part));
    if coded.is_none() && media != Some("tv") && (season.is_none() || media == Some("movies")) {
        let folder = folders.last().map(|part| name(part));
        return Found::Movie(tagged(
            folder
                .filter(|n| n.year.is_some() && !n.title.is_empty())
                .unwrap_or_else(|| name(stem)),
        ));
    }
    if season.is_some() {
        folders.pop();
    }
    let folder = folders.last().map(|part| {
        let (part, _) = tag(part);
        name(season_pack(&part).unwrap_or(&part))
    });
    let (before, numbers) = match coded {
        Some((before, numbers)) => (name(before), numbers),
        None => {
            // "Season 1/02 - Tide.mkv"
            let bare = text.trim_start_matches(['e', 'E']);
            let (first, rest) = digits(bare);
            let first = first
                .filter(|_| season.is_some() && !rest.starts_with(|c: char| c.is_alphanumeric()));
            (
                Name::default(),
                Numbers {
                    season,
                    guessed: first.is_some(),
                    episodes: first.into_iter().collect(),
                },
            )
        }
    };
    let same = |a: &Name, b: &Name| key(&a.title) == key(&b.title);
    let show = match folder.filter(|n| !n.title.is_empty()) {
        Some(folder) if before.title.is_empty() || same(&folder, &before) => Name {
            year: folder.year.or(before.year),
            ..folder
        },
        Some(folder) if folder.year.is_some() => folder,
        _ => before,
    };
    Found::Episode(tagged(show), numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movies_take_the_folder_when_it_has_a_year() {
        for (path, title, year, tmdb) in [
            (
                "Brass Weather (2009)/disc1.mkv",
                "Brass Weather",
                Some(2009),
                None,
            ),
            ("Favourites/Brass Weather.mkv", "Brass Weather", None, None),
            (
                "Action/1917.2019.1080p.BluRay.mkv",
                "1917",
                Some(2019),
                None,
            ),
            (
                "Harbor.2049.2017.1080p.WEB.mkv",
                "Harbor 2049",
                Some(2017),
                None,
            ),
            ("Harbor 2049 (2017).mkv", "Harbor 2049", Some(2017), None),
            ("Die_Welle_[2008].m4v", "Die Welle", Some(2008), None),
            ("Ember {tmdb-603}/Ember.mkv", "Ember", None, Some("603")),
            (
                "Ember (2016) [tmdbid=12]/x.mkv",
                "Ember",
                Some(2016),
                Some("12"),
            ),
            ("Ember {imdb-tt12} (2016).mkv", "Ember", Some(2016), None),
            ("old rips/movie_final2.avi", "movie final2", None, None),
        ] {
            let Found::Movie(found) = read(path, None) else {
                panic!("{path}")
            };
            assert_eq!(found.title, title, "{path}");
            assert_eq!((found.year, found.tmdb.as_deref()), (year, tmdb), "{path}");
        }
        assert_eq!(key("The Cartographer’s Dog"), key("the cartographers.dog"));
        assert_eq!(key("Ame\u{301}lie & Co"), key("Amélie and co"));
        assert_ne!(key("Ember"), key("Ember 2"));
    }

    #[test]
    fn episodes_name_their_show_season_and_number() {
        for (path, title, year, season, episodes, guessed) in [
            (
                "Harbor Watch (2023)/Season 01/Harbor.Watch.S01E02.Tide.1080p.mkv",
                "Harbor Watch",
                Some(2023),
                Some(1),
                vec![2],
                false,
            ),
            (
                "TV/Harbor Watch/harbor.watch.1x03.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![3],
                false,
            ),
            (
                "Harbor.Watch.2023.S02E10.mkv",
                "Harbor Watch",
                Some(2023),
                Some(2),
                vec![10],
                false,
            ),
            (
                "Downloads/Harbor.Watch.S01E01.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![1],
                false,
            ),
            (
                "Harbor.Watch.S01.1080p.WEB/Harbor.Watch.S01E04.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![4],
                false,
            ),
            (
                "Harbor Watch (2023)/Specials/Harbor Watch S00E01.mkv",
                "Harbor Watch",
                Some(2023),
                Some(0),
                vec![1],
                false,
            ),
            (
                "Harbor Watch (2023)/Season 1/02 - Tide.mkv",
                "Harbor Watch",
                Some(2023),
                Some(1),
                vec![2],
                true,
            ),
            (
                "Harbor Watch (2023)/Season 1/Tide.mkv",
                "Harbor Watch",
                Some(2023),
                Some(1),
                vec![],
                false,
            ),
            (
                "Harbor Watch (2023)/S01E05-1080p.mkv",
                "Harbor Watch",
                Some(2023),
                Some(1),
                vec![5],
                false,
            ),
            (
                "Harbor Watch (2023)/S01E05 1920x1080.mkv",
                "Harbor Watch",
                Some(2023),
                Some(1),
                vec![5],
                false,
            ),
            // Several episodes in one file.
            (
                "Harbor Watch/S01E01E02.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![1, 2],
                false,
            ),
            (
                "Harbor Watch/S01E01-E03.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![1, 2, 3],
                false,
            ),
            (
                "Harbor Watch/S01E01-02.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![1, 2],
                false,
            ),
            (
                "Harbor Watch/S01E01.E02.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![1, 2],
                false,
            ),
            (
                "Harbor Watch/1x01-1x02.mkv",
                "Harbor Watch",
                None,
                Some(1),
                vec![1, 2],
                false,
            ),
        ] {
            let Found::Episode(name, numbers) = read(path, Some("tv")) else {
                panic!("{path}")
            };
            assert_eq!((name.title.as_str(), name.year), (title, year), "{path}");
            assert_eq!(
                (numbers.season, numbers.episodes, numbers.guessed),
                (season, episodes, guessed),
                "{path}"
            );
        }
        // Without a number a TV folder leaves the episode open, a mixed one sees a movie.
        assert!(
            matches!(read("Harbor Watch/Tide.mkv", Some("tv")), Found::Episode(_, n) if n.episodes.is_empty())
        );
        assert!(matches!(
            read("Harbor Watch/Tide.mkv", None),
            Found::Movie(_)
        ));
        assert!(matches!(
            read("Harbor Watch/Season 1/Tide.mkv", None),
            Found::Episode(..)
        ));
        assert!(matches!(
            read("Harbor Watch/S01E01.mkv", Some("movies")),
            Found::Episode(..)
        ));
    }

    #[test]
    fn samples_and_bonus_material_are_no_titles() {
        for path in [
            "Ember (2016)/Sample/ember.mkv",
            "Ember (2016)/ember-sample.mkv",
            "Ember (2016)/Ember-trailer.mkv",
            "Harbor Watch/Season 1/Featurettes/Making of.mkv",
        ] {
            assert!(extra(path), "{path}");
        }
        for path in [
            "Extras/Season 1/Extras S01E01.mkv",
            "Sample People (2000).mkv",
            "Trailer Park.mkv",
        ] {
            assert!(!extra(path), "{path}");
        }
    }
}
