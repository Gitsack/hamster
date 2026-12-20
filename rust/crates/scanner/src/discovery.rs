use crate::{MovieFile, Preview};
use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant},
};

const MAX_FILES: usize = 100;
const MAX_ENTRIES: usize = 4096;
const MAX_DEPTH: usize = 12;

pub(super) fn scan(root: &Path) -> io::Result<Preview> {
    if !root.is_absolute() || root.parent().is_none() || !root.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("invalid movie root"));
    }
    let mut walk = Walk {
        root,
        entries: 0,
        deadline: Instant::now() + Duration::from_secs(5),
        report: Preview::default(),
    };
    walk.visit(root, 0)?;
    walk.report
        .files
        .sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(walk.report)
}

struct Walk<'a> {
    root: &'a Path,
    entries: usize,
    deadline: Instant,
    report: Preview,
}

impl Walk<'_> {
    fn visit(&mut self, dir: &Path, depth: usize) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            if self.report.files.len() >= MAX_FILES
                || self.entries >= MAX_ENTRIES
                || Instant::now() >= self.deadline
            {
                self.report.truncated = true;
                break;
            }
            self.entries += 1;
            let Ok(entry) = entry else {
                self.report.skipped += 1;
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                self.report.skipped += 1;
                continue;
            };
            // DirEntry::file_type does not follow symlinks.
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() && !excluded(&name.to_string_lossy()) {
                if depth >= MAX_DEPTH {
                    self.report.truncated = true;
                } else if self.visit(&path, depth + 1).is_err() {
                    self.report.skipped += 1;
                }
            } else if kind.is_file()
                && let Ok(relative) = path.strip_prefix(self.root)
                && let Some(item) = parse(relative)
            {
                self.report.files.push(item);
            }
        }
        Ok(())
    }
}

fn excluded(name: &str) -> bool {
    const EXTRAS: &[&str] = &[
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
    ];
    let name = name.to_ascii_lowercase().replace(['.', ' ', '-', '_'], "");
    EXTRAS.contains(&name.as_str())
}

fn parse(relative: &Path) -> Option<MovieFile> {
    const VIDEO: &[&str] = &[
        "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts",
        "vob", "ogv",
    ];
    let ext = relative.extension()?.to_str()?.to_ascii_lowercase();
    if !VIDEO.contains(&ext.as_str()) {
        return None;
    }
    let stem = relative.file_stem()?.to_str()?;
    if stem.to_ascii_lowercase().contains("sample") {
        return None;
    }
    // Organized libraries often have a better name on the folder than
    // on the video (e.g. "The Matrix (1999)/disc1.mkv").
    let (title, year) = relative
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .map(parse_name)
        .filter(|(_, year)| year.is_some())
        .unwrap_or_else(|| parse_name(stem));
    if title.is_empty() {
        return None;
    }
    Some(MovieFile {
        path: relative.to_str()?.to_owned(),
        title,
        year,
        tmdb: None,
    })
}

fn parse_name(name: &str) -> (String, Option<u16>) {
    const QUALITY: &[&str] = &[
        "2160p", "4k", "1080p", "720p", "576p", "480p", "360p", "bluray", "blu-ray", "bdrip",
        "brrip", "remux", "webrip", "web-dl", "webdl", "hdtv", "hdrip", "dvdrip", "x264", "x265",
        "h264", "h265", "hevc", "avc", "xvid", "divx", "av1",
    ];
    let cleaned = name.replace(['.', '_', '(', ')', '[', ']'], " ");
    let mut title = Vec::new();
    let mut year = None;
    for token in cleaned.split_whitespace() {
        // A leading numeral can be the title ("1917", "2001: A Space Odyssey").
        if !title.is_empty() {
            if let Ok(n @ 1900..=2099) = token.parse::<u16>() {
                year = Some(n);
                break;
            }
            if QUALITY.contains(&token.to_ascii_lowercase().as_str()) {
                break;
            }
        }
        title.push(token);
    }
    (
        title.join(" ").trim_end_matches([' ', '-']).to_owned(),
        year,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_organized_and_flat_libraries() {
        for (path, title, year) in [
            ("The Matrix (1999)/disc1.mkv", "The Matrix", Some(1999)),
            ("Action/1917.2019.1080p.BluRay.MKV", "1917", Some(2019)),
            ("Die_Welle_[2008].m4v", "Die Welle", Some(2008)),
            ("Beasts.WEB-DL.x264.mp4", "Beasts", None),
            (
                "Le Fabuleux Destin d'Amélie Poulain.2001.mkv",
                "Le Fabuleux Destin d'Amélie Poulain",
                Some(2001),
            ),
        ] {
            let item = parse(Path::new(path)).unwrap();
            assert_eq!(item.path, path);
            assert_eq!(item.title, title);
            assert_eq!(item.year, year);
        }
    }

    #[test]
    fn filters_samples_extras_and_non_video_files() {
        for path in [
            "Movie-SAMPLE.mkv",
            "Cover.jpg",
            "Film.mkv.part",
            "Movie.srt",
        ] {
            assert!(parse(Path::new(path)).is_none());
        }
        assert!(excluded("Behind The Scenes"));
        assert!(excluded("Featurettes"));
        assert!(!excluded("Extras (2005)"));
    }

    #[test]
    fn entry_budget_truncates_even_when_no_movies_are_found() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut walk = Walk {
            root: &root,
            entries: MAX_ENTRIES,
            deadline: Instant::now() + Duration::from_secs(5),
            report: Preview::default(),
        };
        walk.visit(&root, 0).unwrap();
        assert!(walk.report.truncated);
        assert!(walk.report.files.is_empty());
    }
}
