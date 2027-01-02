//! Finds the one file of a finished download that belongs to its library entry.
//! Clients deliver folders, and release names carry more than title and year.
use super::*;
use std::io;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Media {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Every file of this kind in the download, which can be a single file or a folder.
pub(super) fn files(output: &Path, kind: Kind) -> io::Result<Vec<Media>> {
    if !output.symlink_metadata()?.is_dir() {
        let info = output.symlink_metadata()?;
        return Ok(if info.is_file() && kind.accepts(output) {
            vec![Media {
                path: output.to_owned(),
                bytes: info.len(),
            }]
        } else {
            vec![]
        });
    }
    let walk = scan::walk_formats(output, kind.spec().extensions)?;
    // A partial listing could hide the file that makes the choice ambiguous.
    if walk.truncated() || walk.skipped() > 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    walk.paths
        .into_iter()
        .map(|name| {
            let path = output.join(name);
            let bytes = path.symlink_metadata()?.len();
            Ok(Media { path, bytes })
        })
        .collect()
}

const EXTRAS: [&str; 10] = [
    "sample",
    "trailer",
    "trailers",
    "extra",
    "extras",
    "featurette",
    "featurettes",
    "proof",
    "partial",
    "incomplete",
];

/// Lowercase words. Apostrophes join, so "Ocean's" and "Oceans" agree.
fn words(s: &str) -> Vec<String> {
    s.replace(['\'', '’'], "")
        .replace('&', " and ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The main file, if there is exactly one. Samples and tiny promo clips don't count.
pub(super) fn main_file<'a>(files: &'a [Media], output: &Path, title: &str) -> Vec<&'a Media> {
    // A title such as "Trailer Park Boys" may contain one of these words.
    let title = words(title);
    let main: Vec<_> = files
        .iter()
        .filter(|f| {
            let inner = f
                .path
                .strip_prefix(output)
                .ok()
                .filter(|p| p.iter().count() > 0);
            let name = inner.unwrap_or_else(|| Path::new(f.path.file_name().unwrap_or_default()));
            !words(&name.to_string_lossy())
                .iter()
                .any(|w| EXTRAS.contains(&w.as_str()) && !title.contains(w))
        })
        .collect();
    let largest = main.iter().map(|f| f.bytes).max().unwrap_or(0);
    main.into_iter()
        .filter(|f| f.bytes.saturating_mul(20) >= largest)
        .collect()
}

/// Season and episode tokens such as s01e02, s01e02e03 or e03.
fn episode_token(word: &str) -> bool {
    let rest = word
        .strip_prefix('s')
        .map_or(word, |r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
    rest.strip_prefix('e')
        .and_then(|r| r.chars().next())
        .is_some_and(|c| c.is_ascii_digit())
}

fn year(word: &str) -> bool {
    word.len() == 4
        && word
            .parse::<i32>()
            .is_ok_and(|n| (1900..=2100).contains(&n))
}

/// What a release name must say: the title, then this year or this episode.
pub(super) struct Wanted<'a> {
    pub kind: Kind,
    pub title: &'a str,
    /// A movie's year, or an episode such as s01e02.
    pub detail: &'a str,
}

impl Wanted<'_> {
    fn names(&self, release: &str) -> bool {
        let (title, name) = (words(self.title), words(release));
        if title.is_empty() || self.detail.is_empty() || !name.starts_with(&title) {
            return false;
        }
        let mut rest = &name[title.len()..];
        if self.kind == Kind::Episode && rest.first().is_some_and(|w| year(w)) {
            rest = &rest[1..];
        }
        let Some((marker, rest)) = rest.split_first() else {
            return false;
        };
        marker == &self.detail.to_lowercase()
            && !rest.iter().any(|w| {
                episode_token(w) || EXTRAS.contains(&w.as_str()) || w == "pack" || w == "collection"
            })
    }

    /// The name states another episode or another year.
    fn contradicts(&self, name: &str) -> bool {
        let title = words(self.title);
        let name = words(name);
        let detail = self.detail.to_lowercase();
        if self.kind == Kind::Episode {
            return name.iter().any(|w| episode_token(w) && *w != detail);
        }
        let rest = name.strip_prefix(title.as_slice()).unwrap_or(&name);
        let mut years = rest.iter().filter(|w| year(w)).peekable();
        years.peek().is_some() && !years.any(|w| *w == detail)
    }

    /// Hamster requested this release for this entry. Its name or the file's must agree,
    /// and a file with a meaningless name must not say otherwise.
    pub fn accepts(&self, release: &str, file: &Path) -> bool {
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        matches!(self.kind, Kind::Movie | Kind::Episode)
            && !self.contradicts(stem)
            && (self.names(release) || self.names(stem))
    }

    /// A library name without the release's tags, such as `River (2022).mkv`.
    pub fn filename(&self, file: &Path) -> Option<String> {
        let title = self
            .title
            .replace(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c), " ");
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = title.trim_matches([' ', '.']);
        let ext = file.extension()?.to_str()?.to_lowercase();
        if title.is_empty() {
            return None;
        }
        Some(match (self.kind, self.detail) {
            (Kind::Movie, "") => format!("{title}.{ext}"),
            (Kind::Movie, year) => format!("{title} ({year}).{ext}"),
            (_, episode) => format!("{title} {}.{ext}", episode.to_uppercase()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie<'a>(title: &'a str, detail: &'a str) -> Wanted<'a> {
        Wanted {
            kind: Kind::Movie,
            title,
            detail,
        }
    }
    fn episode<'a>(title: &'a str, detail: &'a str) -> Wanted<'a> {
        Wanted {
            kind: Kind::Episode,
            title,
            detail,
        }
    }

    #[test]
    fn release_names_must_state_the_entry() {
        let river = movie("Silver River", "2022");
        assert!(river.accepts(
            "Silver.River.2022.REPACK.1080p.BluRay-GRP",
            Path::new("a8f3.mkv")
        ));
        assert!(river.accepts("unrelated", Path::new("silver.river.2022.1080p.mkv")));
        assert!(!river.accepts("Silver.River.Returns.2022.1080p", Path::new("a8f3.mkv")));
        assert!(!river.accepts(
            "Silver.River.2022.1080p",
            Path::new("Silver.River.2019.mkv")
        ));
        assert!(!river.accepts("Silver.River.2022.Collection", Path::new("a8f3.mkv")));
        assert!(
            movie("Blade 2049", "2017")
                .accepts("Blade.2049.2017.2160p", Path::new("Blade.2049.2017.mkv"))
        );
        assert!(movie("Ocean's Ten", "2001").accepts("Oceans.Ten.2001.1080p", Path::new("x.mkv")));
        assert!(!movie("Silver River", "").accepts("Silver.River.1080p", Path::new("x.mkv")));
    }

    #[test]
    fn episodes_never_cross() {
        let want = episode("Skyline", "s02e03");
        for name in [
            "Skyline.S02E03.1080p.WEB",
            "Skyline 2016 S02E03 Divine 1080p",
        ] {
            assert!(want.accepts(name, Path::new("b71c.mkv")), "{name}");
        }
        for name in [
            "Skyline.S02E04",
            "Skyline.S02E03E04",
            "Skyline.S02E03-E04",
            "Skyline.S02",
            "Skyline.Two.S02E03",
        ] {
            assert!(!want.accepts(name, Path::new("b71c.mkv")), "{name}");
        }
        assert!(!want.accepts("Skyline.S02E03.1080p", Path::new("skyline.s02e04.mkv")));
    }

    #[test]
    fn samples_and_promos_are_ignored_but_rivals_are_not() {
        let base = Path::new("/d/job");
        let file = |name: &str, bytes| Media {
            path: base.join(name),
            bytes,
        };
        let files = [
            file("RARBG.mp4", 1_000_000),
            file("Sample/show.mkv", 900_000_000),
            file("show.s01e01.mkv", 1_700_000_000),
        ];
        assert_eq!(main_file(&files, base, "Show"), [&files[2]]);
        let rivals = [file("cd1.avi", 700_000_000), file("cd2.avi", 690_000_000)];
        assert_eq!(main_file(&rivals, base, "Show").len(), 2);
        let park = [file("Trailer Park S01E01.mkv", 5)];
        assert_eq!(main_file(&park, base, "Trailer Park").len(), 1);
    }

    #[test]
    fn library_names_drop_release_tags() {
        let file = Path::new("x/the.silver.river.2022.MKV");
        assert_eq!(
            movie("Silver: River", "2022").filename(file).unwrap(),
            "Silver River (2022).mkv"
        );
        assert_eq!(
            episode("Skyline", "s02e03").filename(file).unwrap(),
            "Skyline S02E03.mkv"
        );
    }
}
