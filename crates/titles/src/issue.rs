use super::{after_title, normalize, stem, year};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Series {
    Comic,
    Manga,
    Magazine,
}
impl Series {
    pub fn parse(kind: &str) -> Option<Self> {
        Some(match kind {
            "comic" => Self::Comic,
            "manga" => Self::Manga,
            "magazine" => Self::Magazine,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Comic => "comic",
            Self::Manga => "manga",
            Self::Magazine => "magazine",
        }
    }
}

/// Stored in books.issue as 125, v3, c1100, 2026-12, 2026-12-24 or 2026#52.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Issue {
    Number(i32),
    Volume(i32),
    Chapter(i32),
    Dated {
        year: i32,
        month: i32,
        day: Option<i32>,
    },
    /// A numbered issue within one year.
    Yearly {
        year: i32,
        number: i32,
    },
}
use Issue::*;

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Number(n) => write!(f, "{n}"),
            Volume(n) => write!(f, "v{n}"),
            Chapter(n) => write!(f, "c{n}"),
            Dated {
                year,
                month,
                day: Some(day),
            } => write!(f, "{year}-{month:02}-{day:02}"),
            Dated { year, month, .. } => write!(f, "{year}-{month:02}"),
            Yearly { year, number } => write!(f, "{year}#{number}"),
        }
    }
}

fn digits(s: &str) -> Option<i32> {
    (matches!(s.len(), 1..=4) && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}
fn dated(year: i32, month: i32, day: Option<i32>) -> Option<Issue> {
    let last = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    day.is_none_or(|d| (1..=last).contains(&d))
        .then_some(Dated { year, month, day })
}
fn yearly(year: i32, number: i32) -> Option<Issue> {
    (1..=366)
        .contains(&number)
        .then_some(Yearly { year, number })
}

fn month(word: &str) -> Option<i32> {
    const NAMES: [&[&str]; 12] = [
        &["jan", "january", "januar", "jänner"],
        &["feb", "february", "februar"],
        &["mar", "march", "mär", "märz", "maerz"],
        &["apr", "april"],
        &["may", "mai"],
        &["jun", "june", "juni"],
        &["jul", "july", "juli"],
        &["aug", "august"],
        &["sep", "sept", "september"],
        &["oct", "okt", "october", "oktober"],
        &["nov", "november"],
        &["dec", "dez", "december", "dezember"],
    ];
    NAMES
        .iter()
        .position(|n| n.contains(&word))
        .map(|i| i as i32 + 1)
}
fn marker(word: &str) -> bool {
    matches!(
        word,
        "no" | "nr" | "issue" | "heft" | "ausgabe" | "number" | "nummer"
    )
}

impl Issue {
    /// Read an administrator's entry or the stored form.
    pub fn parse(kind: Series, raw: &str) -> Option<Self> {
        let s = raw.trim().trim_start_matches('#').to_lowercase();
        if kind == Series::Magazine {
            if let Some((y, n)) = s.split_once('#') {
                return yearly(year(y)?, digits(n)?);
            }
            if let Some((n, y)) = s.split_once('/') {
                return yearly(year(y)?, digits(n)?);
            }
            let parts = s.split('-').collect::<Vec<_>>();
            return match parts.as_slice() {
                [y, m] => dated(year(y)?, digits(m)?, None),
                [y, m, d] => dated(year(y)?, digits(m)?, Some(digits(d)?)),
                [n] => digits(n).filter(|n| *n > 0).map(Number),
                _ => None,
            };
        }
        if let Some(n) = s.strip_prefix('v').and_then(digits) {
            return Some(Volume(n));
        }
        if let Some(n) = s.strip_prefix('c').and_then(digits) {
            return (kind == Series::Manga).then_some(Chapter(n));
        }
        digits(&s).map(|n| {
            if kind == Series::Manga {
                Volume(n)
            } else {
                Number(n)
            }
        })
    }

    /// Expand entries such as "1-12, 15" or "2026-12, 52/2026".
    pub fn parse_list(kind: Series, raw: &str) -> Option<Vec<Self>> {
        let mut list = Vec::new();
        for part in raw
            .split([',', '\n', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(one) = Self::parse(kind, part) {
                list.push(one);
            } else {
                let (a, b) = part.split_once('-')?;
                let (a, b) = (Self::parse(kind, a)?, Self::parse(kind, b)?);
                let (from, to, make): (_, _, fn(i32) -> Issue) = match (a, b) {
                    (Number(a), Number(b)) => (a, b, Number),
                    (Volume(a), Volume(b)) => (a, b, Volume),
                    (Chapter(a), Chapter(b)) => (a, b, Chapter),
                    _ => return None,
                };
                if from > to || to - from >= 500 {
                    return None;
                }
                list.extend((from..=to).map(make));
            }
            if list.len() > 500 {
                return None;
            }
        }
        list.sort_unstable();
        list.dedup();
        (!list.is_empty()).then_some(list)
    }

    pub fn title(self, series: &str) -> String {
        match self {
            Number(n) => format!("{series} #{n}"),
            Volume(n) => format!("{series} Vol. {n}"),
            Chapter(n) => format!("{series} Ch. {n}"),
            Dated { .. } => format!("{series} {self}"),
            Yearly { year, number } => format!("{series} {number}/{year}"),
        }
    }
    /// Terms an indexer is likely to find. The full match happens afterwards.
    pub fn queries(self, series: &str) -> Vec<String> {
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        match self {
            Number(n) => {
                let mut all = vec![format!("{series} {n:03}")];
                if n < 100 {
                    all.push(format!("{series} {n}"));
                }
                all
            }
            Volume(n) => vec![format!("{series} v{n:02}"), format!("{series} vol {n}")],
            Chapter(n) => vec![format!("{series} {n:03}"), format!("{series} c{n:03}")],
            Dated { year, month, day } => {
                let name = MONTHS[(month - 1) as usize];
                vec![
                    format!("{series} {name} {year}"),
                    match day {
                        Some(d) => format!("{series} {year} {month:02} {d:02}"),
                        None => format!("{series} {year} {month:02}"),
                    },
                ]
            }
            Yearly { year, number } => vec![
                format!("{series} {year} {number:02}"),
                format!("{series} {number:02} {year}"),
            ],
        }
    }
    /// Position within a series for sorting.
    pub fn position(self) -> f32 {
        match self {
            Number(n) | Volume(n) | Chapter(n) => n as f32,
            Dated { year, month, day } => (year * 372 + month * 31 + day.unwrap_or(0)) as f32,
            Yearly { year, number } => (year * 372 + number) as f32,
        }
    }
    pub fn date(self) -> Option<(i32, i32, i32)> {
        match self {
            Dated { year, month, day } => Some((year, month, day.unwrap_or(1))),
            _ => None,
        }
    }

    /// The only issue a release or file name can refer to.
    pub fn find(kind: Series, series: &str, name: &str) -> Option<Self> {
        let name = normalize(stem(name.trim()));
        let rest = after_title(&name, &normalize(series))?;
        let words = rest
            .split(' ')
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>();
        if kind == Series::Magazine {
            magazine(&words)
        } else {
            numbered(kind, &words)
        }
    }
    pub(super) fn matches(self, series: &str, name: &str) -> bool {
        let find = |kind| Self::find(kind, series, name);
        match self {
            Dated { day: None, .. } | Number(_) if find(Series::Magazine) == Some(self) => true,
            Dated { .. } => find(Series::Magazine) == Some(self),
            // "2026 07" can mean July or issue seven. The library knows which.
            Yearly { year, number } => find(Series::Magazine).is_some_and(|found| {
                found == self
                    || found
                        == Dated {
                            year,
                            month: number,
                            day: None,
                        }
            }),
            Number(_) => find(Series::Comic) == Some(self),
            Chapter(_) => find(Series::Manga) == Some(self),
            Volume(_) => find(Series::Manga) == Some(self),
        }
    }
}

fn numbered(kind: Series, words: &[&str]) -> Option<Issue> {
    let mut words = words;
    // A start year identifies the run: "Batman 2016 125".
    if words.len() > 1 && year(words[0]).is_some() && !words[1].starts_with("digital") {
        let next = words[1];
        if digits(next).is_some() || next.starts_with(['v', 'c']) {
            words = &words[1..];
        }
    }
    let prefixed = |w: &str, short: char| w.strip_prefix(short).and_then(digits);
    let (first, mut rest) = words.split_first()?;
    let bare = |rest: &[&str]| {
        rest.first()
            .and_then(|w| digits(w))
            .filter(|_| year(rest[0]).is_none())
    };
    let volume = prefixed(first, 'v').or_else(|| {
        matches!(*first, "vol" | "volume" | "band" | "bd" | "tome")
            .then(|| rest.first().and_then(|w| digits(w)))
            .flatten()
            .inspect(|_| rest = &rest[1..])
    });
    if let Some(volume) = volume {
        // "Batman v3 125" is an issue. "Naruto v01-10" is a batch.
        return match (kind, bare(rest)) {
            (_, None) if rest.first().is_some_and(|w| prefixed(w, 'v').is_some()) => None,
            (_, None) => Some(Volume(volume)),
            (Series::Comic, Some(n)) if bare(&rest[1..]).is_none() => Some(Number(n)),
            _ => None,
        };
    }
    let chapter = prefixed(first, 'c').or_else(|| {
        matches!(*first, "ch" | "chapter" | "kapitel")
            .then(|| rest.first().and_then(|w| digits(w)))
            .flatten()
            .inspect(|_| rest = &rest[1..])
    });
    if let Some(n) = chapter {
        return (kind == Series::Manga && bare(rest).is_none()).then_some(Chapter(n));
    }
    let n = if marker(first) {
        let (value, after) = rest.split_first()?;
        rest = after;
        digits(value)?
    } else {
        digits(first)?
    };
    if bare(rest).is_some() {
        return None;
    }
    Some(if kind == Series::Manga {
        Chapter(n)
    } else {
        Number(n)
    })
}

fn magazine(words: &[&str]) -> Option<Issue> {
    // Editions and filler between the name and the date. Anything else is
    // probably another publication, such as "Wired Style December 2026".
    let filler = |w: &str| {
        matches!(
            w,
            "magazine"
                | "magazin"
                | "us"
                | "usa"
                | "uk"
                | "de"
                | "germany"
                | "german"
                | "deutschland"
                | "international"
                | "europe"
                | "edition"
                | "vom"
                | "from"
                | "weekly"
                | "monthly"
        )
    };
    let skip = words.iter().take_while(|w| filler(w)).count();
    let w = &words[skip..];
    let at = |i: usize| w.get(i).copied().unwrap_or_default();
    let (y, m, n) = (|i| year(at(i)), |i| month(at(i)), |i| digits(at(i)));
    let short = |i| n(i).filter(|_| at(i).len() <= 2);
    // December 2026, December/January 2026 and 24 December 2026
    if let Some(first) = m(0) {
        if let Some(year) = y(1) {
            return dated(year, first, None);
        }
        if m(1).is_some() {
            return dated(y(2)?, first, None);
        }
        return dated(y(2)?, first, Some(short(1)?));
    }
    if let (Some(day), Some(month), Some(year)) = (short(0), m(1), y(2)) {
        return dated(year, month, Some(day));
    }
    if marker(at(0)) {
        let number = n(1)?;
        return match y(2) {
            Some(year) => yearly(year, number),
            None => (number > 0).then_some(Number(number)),
        };
    }
    if let Some(year) = y(0) {
        if marker(at(1)) {
            return yearly(year, n(2)?);
        }
        if let Some(month) = m(1) {
            return dated(year, month, short(2));
        }
        return match (short(1), short(2)) {
            (Some(month), Some(day)) => dated(year, month, Some(day)),
            (Some(month), None) => dated(year, month, None).or_else(|| yearly(year, month)),
            _ => None,
        };
    }
    if let (Some(day), Some(month), Some(year)) = (short(0), short(1), y(2)) {
        return dated(year, month, Some(day));
    }
    if let (Some(number), Some(year)) = (short(0), y(1)) {
        return dated(year, number, None).or_else(|| yearly(year, number));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use Series::*;

    #[test]
    fn stored_forms_round_trip() {
        for (kind, raw) in [
            (Comic, "125"),
            (Comic, "v3"),
            (Manga, "c1100"),
            (Magazine, "2026-12"),
            (Magazine, "2026-12-24"),
            (Magazine, "2026#52"),
        ] {
            assert_eq!(Issue::parse(kind, raw).unwrap().to_string(), raw);
        }
        assert_eq!(Issue::parse(Manga, "99"), Some(Volume(99)));
        assert_eq!(
            Issue::parse(Magazine, "52/2026").unwrap().to_string(),
            "2026#52"
        );
        for (kind, raw) in [
            (Comic, ""),
            (Comic, "c3"),
            (Magazine, "2026-13"),
            (Magazine, "2026-02-30"),
            (Comic, "1-3"),
        ] {
            assert!(Issue::parse(kind, raw).is_none(), "{raw}");
        }
        assert_eq!(Issue::parse_list(Comic, "1-3, 5,5").unwrap().len(), 4);
        assert_eq!(
            Issue::parse_list(Magazine, "2026-11, 2026-12")
                .unwrap()
                .len(),
            2
        );
        for raw in ["", "9-2", "1-9999", "x"] {
            assert!(Issue::parse_list(Comic, raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn comics_and_manga() {
        for (kind, series, name, want) in [
            (
                Comic,
                "Batman",
                "Batman 125 (2022) (Digital) (Zone-Empire).cbr",
                "125",
            ),
            (Comic, "Batman", "Batman #001 (2016)", "1"),
            (Comic, "Batman", "Batman (2016) 125 (digital)", "125"),
            (Comic, "Batman", "Batman v3 125 (2022)", "125"),
            (Comic, "Saga", "Saga v01 (2012) (Digital TPB)", "v1"),
            (Comic, "Watchmen", "Watchmen 01 of 12", "1"),
            (
                Manga,
                "One Piece",
                "One Piece v099 (2022) (Digital) (danke-Empire)",
                "v99",
            ),
            (Manga, "One Piece", "One.Piece.Vol.99.cbz", "v99"),
            (
                Manga,
                "One Piece",
                "One Piece 1100 (2023) (Digital)",
                "c1100",
            ),
        ] {
            let found = Issue::find(kind, series, name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(found.to_string(), want, "{name}");
            assert!(found.matches(series, name), "{name}");
        }
        for (kind, series, name) in [
            (Comic, "Batman", "Batman Beyond 001 (2016)"),
            (Comic, "Batman", "Batman 001-050 (2016)"),
            (Comic, "Batman", "Detective Batman 5"),
            (Manga, "Naruto", "Naruto v01-10 (Digital)"),
            (Manga, "Naruto", "Naruto v01-v10"),
        ] {
            assert!(Issue::find(kind, series, name).is_none(), "{name}");
        }
        assert!(!Volume(3).matches("Batman", "Batman v3 125 (2022)"));
        assert!(Volume(1).matches("Saga", "Saga v01 (2012)"));
    }

    #[test]
    fn magazine_dates_and_numbers() {
        for (series, name, want) in [
            (
                "The Economist",
                "The Economist - 24 December 2026",
                "2026-12-24",
            ),
            (
                "The Economist",
                "Economist USA 2026.12.24.pdf",
                "2026-12-24",
            ),
            ("Wired", "Wired.UK.January.February.2027", "2027-01"),
            ("Wired", "Wired US - Dec 2026", "2026-12"),
            ("Der Spiegel", "Der.Spiegel.Nr.52.2026.German", "2026#52"),
            ("Der Spiegel", "Der Spiegel 24.12.2026", "2026-12-24"),
            ("Der Spiegel", "Der Spiegel 2026-52", "2026#52"),
            ("PC Gamer", "PC Gamer Issue 401", "401"),
        ] {
            let found = Issue::find(Magazine, series, name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(found.to_string(), want, "{name}");
            assert!(found.matches(series, name), "{name}");
        }
        // The seventh issue of c't and the July issue share a name.
        assert!(
            Issue::parse(Magazine, "2026#7")
                .unwrap()
                .matches("c't", "c't 2026-07")
        );
        assert!(
            Issue::parse(Magazine, "2026-07")
                .unwrap()
                .matches("c't", "c't 2026-07")
        );
        for name in [
            "Wired Style December 2026",
            "Wired",
            "Wired 2026",
            "Wired 2026-02-31",
        ] {
            assert!(Issue::find(Magazine, "Wired", name).is_none(), "{name}");
        }
    }
}
