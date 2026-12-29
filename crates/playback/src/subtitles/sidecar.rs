//! Subtitle files that already lie next to a video. They are only ever read.
use super::language;
use std::path::Path;

const EXTENSIONS: [&str; 4] = ["srt", "vtt", "ass", "ssa"];
const MAX: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Sidecar {
    pub name: String,
    pub language: String,
    pub label: Option<String>,
    pub forced: bool,
    pub hearing_impaired: bool,
}

fn split(name: &str) -> Option<(&str, &str)> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some((stem, extension))
}
fn is_video(name: &str) -> bool {
    crate::file::content_type(Path::new(name)).starts_with("video/")
}

/// The rest of `stem` when it starts with `video` and a separator follows.
fn suffix<'a>(stem: &'a str, video: &str) -> Option<&'a str> {
    let start = stem.get(..video.len())?;
    let rest = &stem[video.len()..];
    (start.to_lowercase() == video.to_lowercase()
        && (rest.is_empty() || rest.starts_with(['.', '-', '_', ' '])))
    .then_some(rest)
}

/// Read language and flags from words such as `en.forced` or `German (SDH)`.
/// `trailing` stops at the first other word from the end, because the start is a title.
fn describe(name: &str, words: &str, trailing: bool) -> Sidecar {
    let mut found = Sidecar {
        name: name.to_owned(),
        language: "und".to_owned(),
        label: None,
        forced: false,
        hearing_impaired: false,
    };
    let mut label = Vec::new();
    let mut hi = false;
    // Dots separate first, so that "pt-BR" stays one word.
    let mut parts = Vec::new();
    for part in words.split(['.', ' ', '_', '(', ')', '[', ']']) {
        if language::known(part).is_some() {
            parts.push(part);
        } else {
            parts.extend(part.split('-'));
        }
    }
    for word in parts.into_iter().rev().filter(|w| !w.is_empty()) {
        match word.to_ascii_lowercase().as_str() {
            "forced" | "foreign" => found.forced = true,
            "sdh" | "cc" => found.hearing_impaired = true,
            // Hearing impaired next to a language, otherwise Hindi.
            "hi" => hi = true,
            "default" => {}
            _ => match language::known(word) {
                Some(code) if found.language == "und" => found.language = code,
                _ if trailing => break,
                _ => label.push(word),
            },
        }
    }
    if hi && found.language == "und" {
        found.language = "hi".to_owned();
    } else {
        found.hearing_impaired |= hi;
    }
    if !label.is_empty() {
        label.reverse();
        found.label = Some(label.join(" ").chars().take(80).collect());
    }
    found
}

/// Pick the sidecars of `video` from the names in its folder. `own_folder` is
/// false in the library root, which no title has for itself.
pub fn matching(video: &str, names: &[String], own_folder: bool) -> Vec<Sidecar> {
    let Some((stem, _)) = split(video) else {
        return Vec::new();
    };
    let videos: Vec<&str> = names
        .iter()
        .filter(|n| is_video(n))
        .filter_map(|n| Some(split(n)?.0))
        .collect();
    let alone = own_folder && videos.len() == 1;
    let mut found: Vec<_> = names
        .iter()
        .filter_map(|name| {
            let (own, extension) = split(name)?;
            if name.starts_with('.')
                || !EXTENSIONS.iter().any(|e| extension.eq_ignore_ascii_case(e))
            {
                return None;
            }
            match suffix(own, stem) {
                // "Film.Extended.en.srt" belongs to "Film.Extended.mkv", not "Film.mkv".
                Some(rest) => (!videos
                    .iter()
                    .any(|v| v.len() > stem.len() && suffix(own, v).is_some()))
                .then(|| describe(name, rest, false)),
                None => alone.then(|| describe(name, own, true)),
            }
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found.truncate(MAX);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(video: &str, names: &[&str], own: bool) -> Vec<Sidecar> {
        let names: Vec<_> = names.iter().map(|n| n.to_string()).collect();
        matching(video, &names, own)
    }
    fn names(found: &[Sidecar]) -> Vec<&str> {
        found.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn reads_language_and_flags() {
        let one = |name: &str| find("Film.mkv", &["Film.mkv", name], true).remove(0);
        assert_eq!(one("Film.srt").language, "und");
        assert_eq!(one("film.GER.SRT").language, "de");
        assert_eq!(one("Film.pt-BR.srt").language, "pt-br");
        let forced = one("Film.en.forced.srt");
        assert!(forced.forced && forced.language == "en");
        let sdh = one("Film.English (SDH).srt");
        assert!(sdh.hearing_impaired && sdh.language == "en");
        assert_eq!(one("Film.hi.srt").language, "hi");
        assert!(one("Film.en.hi.srt").hearing_impaired);
        assert_eq!(
            one("Film.en.Commentary.ass").label.as_deref(),
            Some("Commentary")
        );
    }

    #[test]
    fn belongs_to_the_longest_matching_video() {
        let folder = [
            "Film.mkv",
            "Film.Extended.mkv",
            "Film.en.srt",
            "Film.Extended.en.srt",
            "Film 2.srt",
            "Filmed.srt",
            ".Film.srt",
            "Film.txt",
            "Film.sub",
        ];
        assert_eq!(
            names(&find("Film.mkv", &folder, true)),
            ["Film 2.srt", "Film.en.srt"]
        );
        assert_eq!(
            names(&find("Film.Extended.mkv", &folder, true)),
            ["Film.Extended.en.srt"]
        );
    }

    #[test]
    fn a_renamed_video_keeps_the_files_in_its_own_folder() {
        let folder = ["Film (2020).mkv", "Old.Name.2020.eng.srt"];
        let found = find("Film (2020).mkv", &folder, true);
        assert_eq!((found.len(), found[0].language.as_str()), (1, "en"));
        assert!(find("Film (2020).mkv", &folder, false).is_empty());
        assert!(find("A.mkv", &["A.mkv", "B.mkv", "Other.srt"], true).is_empty());
    }
}
