//! Releases that hold more than one episode, such as "S01E01-E03" or "S01E01E02".
use regex::Regex;
use std::sync::LazyLock;

static FIRST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(?:s0*(\d{1,4})[ ._-]*e|0*(\d{1,2})x)0*(\d{1,4})").unwrap()
});
/// "-E03", "E02", ".S01E02", " to E03", "-1x03" and "x02". A tag such as "x264" needs a
/// separator, so it is never an episode.
static CODED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:([ ._]*(?:[-~+&,]|to|and)?[ ._]*)(?:(?:s\d{1,4}[ ._-]*)?e|\d{1,2}x)|x)0*(\d{1,4})",
    )
    .unwrap()
});
/// "-03" and "+02" directly behind the number, but not "-1080p" or " - 10 Things".
static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([-~+&])0*(\d{1,3})").unwrap());

/// Whether a release holds this episode together with others.
pub fn has_more_episodes(name: &str, season: i32, episode: i32) -> bool {
    FIRST.captures_iter(name).any(|found| {
        let number = |n: usize| found.get(n).and_then(|m| m.as_str().parse::<i32>().ok());
        let (Some(first), Some(end)) = (number(3), found.get(0).map(|m| m.end())) else {
            return false;
        };
        if number(1).or(number(2)) != Some(season) {
            return false;
        }
        let mut rest = &name[end..];
        let mut last = first;
        let (mut held, mut several) = (first == episode, false);
        loop {
            let coded = CODED.captures(rest).filter(|c| {
                let next = rest[c[0].len()..].chars().next();
                !next.is_some_and(|c| c.is_ascii_digit())
            });
            let next = coded.or_else(|| {
                BARE.captures(rest).filter(|c| {
                    let next = rest[c[0].len()..].chars().next();
                    !next.is_some_and(|c| c.is_alphanumeric())
                        && c[2].parse::<i32>().is_ok_and(|n| n > last)
                })
            });
            let Some(next) = next else {
                return held && several;
            };
            let Ok(number) = next[2].parse::<i32>() else {
                return held && several;
            };
            let joint = next.get(1).map_or("", |m| m.as_str()).to_lowercase();
            let range = joint.contains(['-', '~']) || joint.contains("to");
            held |= number == episode || (range && (last..=number).contains(&episode));
            several |= number != first;
            last = number;
            rest = &rest[next[0].len()..];
        }
    })
}

#[cfg(test)]
mod tests {
    use super::has_more_episodes;

    #[test]
    fn ranges_and_double_episodes() {
        for name in [
            "North.S01E01-E03.1080p.WEB",
            "North.S01E01-03.1080p.WEB",
            "North.S01E01-S01E03.1080p.WEB",
            "North S01E01 - E03 1080p",
            "North S01E01 to E03 1080p",
            "North.S01E01E02.1080p.WEB",
            "North.S01E01.E02.1080p.WEB",
            "North.S01E01+02.1080p.WEB",
            "North.S01E01.S01E02.1080p.WEB",
            "north.s01e001e002e003.720p",
            "North.1x01-03.HDTV",
            "North.1x01x02.HDTV",
            "North - 1x01-1x03 - HDTV",
        ] {
            assert!(has_more_episodes(name, 1, 1), "{name}");
            // Part of the release, although its name does not start with this episode.
            assert!(has_more_episodes(name, 1, 2), "{name}");
            assert!(!has_more_episodes(name, 1, 4), "{name}");
            assert!(!has_more_episodes(name, 2, 1), "{name}");
        }
        assert!(has_more_episodes("North.S01E01-E03.1080p", 1, 3));
        // Two episodes that are listed, not a range.
        assert!(!has_more_episodes("North.S01E01E03.1080p", 1, 2));
    }

    #[test]
    fn single_episodes_keep_their_tags() {
        for name in [
            "North.S01E01.1080p.WEB.x264-GRP",
            "North.S01E01-1080p.WEB",
            "North.S01E01-720p",
            "North.S01E01-2160p",
            "North.S01E01.x265.10bit",
            "North.1x01.x264",
            "North.S01E01-10bit",
            "North.S01E01.1920x1080.WEB",
            "North S01E01 - 10 Things 1080p",
            "North S01E01 24 Hours 1080p",
            "North.S01E01.EAC3.5.1",
            "North.S01E01.E-AC-3",
            "North.S01E01.2024.WEB",
            "North.S01E01.S01E01.WEB",
            "North.S01.1080p.WEB",
            "North.S01E01",
        ] {
            assert!(!has_more_episodes(name, 1, 1), "{name}");
        }
    }
}
