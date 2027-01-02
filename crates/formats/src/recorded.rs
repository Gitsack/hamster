//! The quality a release or file name states, for keeping with an imported file.
//! Nothing is measured and nothing is guessed: a name without a source keeps
//! only its resolution, and a name with neither gives nothing.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Debug, PartialEq)]
pub struct StatedQuality {
    /// What to store, such as "Web 1080p", "1080p" or "CAM 720p".
    pub text: String,
    pub source: Option<String>,
    pub resolution: Option<String>,
}

/// Everything before the year or episode number is the title, not a tag. The number stays, so
/// that a tag directly behind it is not taken for a title.
fn tags(name: &str) -> &str {
    static MARK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(?:19|20)\d{2}|s\d{1,4}(?:[ ._-]?e\d+)*)\b").unwrap()
    });
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:2160p|1080[pi]|720p|576p|480p|4k|uhd|web[ .-]?(?:dl|rip)|blu[ .-]?ray|b[dr]rip|hdtv|dvdrip|[xh][ .]?26[45]|hevc|xvid)\b").unwrap()
    });
    let marks: Vec<_> = MARK.find_iter(name).filter(|m| m.start() > 0).collect();
    // The format follows the title. Behind it, "-S8" or "-2024" is the release group.
    let format = FORMAT.find(name).map_or(name.len(), |m| m.start());
    marks
        .iter()
        .rfind(|m| m.start() < format)
        .or(marks.last())
        .map_or(name, |m| &name[m.start()..])
}

pub fn stated_quality(name: &str, media: &str) -> Option<StatedQuality> {
    let name = name.replace('_', ".");
    let verdict = crate::evaluate_release(tags(&name), media, 0, &Value::Null, &[]);
    let q = &verdict["quality"];
    let text = |key: &str| q[key].as_str().map(str::to_owned);
    let resolution = text("resolution");
    // A lone "Web" or "Cam" can be a word in an episode title.
    let source = text("source").filter(|s| {
        resolution.is_some() || !q["codec"].is_null() || matches!(s.as_str(), "DVD" | "HDTV")
    });
    let label = match (&source, text("junkSourceLabel"), text("name")) {
        (None, ..) => resolution.clone()?,
        (Some(_), None, Some(bucket)) => bucket,
        (Some(source), junk, _) => [
            Some(junk.unwrap_or_else(|| source.clone())),
            resolution.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" "),
    };
    Some(StatedQuality {
        text: label,
        source,
        resolution,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_only_what_the_name_states() {
        for (name, media, expected) in [
            (
                "Silver.River.2022.1080p.WEB-DL.H.264-GRP",
                "movies",
                Some("Web 1080p"),
            ),
            (
                "Silver.River.2022.2160p.BluRay.x265-GRP",
                "movies",
                Some("Bluray 2160p"),
            ),
            ("Silver.River.2022.1080p.x264-GRP", "movies", Some("1080p")),
            (
                "Silver.River.2022.480p.WEBRip.x264-GRP",
                "movies",
                Some("WEB 480p"),
            ),
            ("Silver.River.2022.DVDRip.XviD-GRP", "movies", Some("DVD")),
            (
                "Silver_River_2022_720p_HDTV.mkv",
                "movies",
                Some("HDTV 720p"),
            ),
            (
                "North.Sea.S01E02.1080p.WEB.h264-GRP",
                "tv",
                Some("Web 1080p"),
            ),
            (
                "North.Sea.S01.720p.BluRay.x264-GRP",
                "tv",
                Some("Bluray 720p"),
            ),
            // A tag directly behind the year or the number, and a group like a season.
            ("North.Harbor.2026.CAM.1080p", "movies", Some("CAM 1080p")),
            (
                "North.Harbor.2026.CAM.1080p.x264-S8",
                "movies",
                Some("CAM 1080p"),
            ),
            ("North.Harbor.S01E02.CAM.1080p", "tv", Some("CAM 1080p")),
            (
                "North.Harbor.2026.1080p.WEB-DL.H.264-S8",
                "movies",
                Some("Web 1080p"),
            ),
            (
                "North.Harbor.2026.1080p.WEB-DL.H.264-S8.mkv",
                "movies",
                Some("Web 1080p"),
            ),
            (
                "North.Harbor.2026.1080p.BluRay.x264-2024",
                "movies",
                Some("Bluray 1080p"),
            ),
            (
                "North.Harbor.S01E02.1080p.WEB.h264-S8",
                "tv",
                Some("Web 1080p"),
            ),
            ("North-Harbor-S01E02.mkv", "tv", None),
            // Titles are not tags.
            ("Web.2013.1080p.x264-GRP", "movies", Some("1080p")),
            ("Web (2013).mkv", "movies", None),
            ("North Sea S01E02 The Web.mkv", "tv", None),
            ("Silver River (2022).mkv", "movies", None),
            ("Silver River", "movies", None),
        ] {
            assert_eq!(
                stated_quality(name, media).map(|q| q.text).as_deref(),
                expected,
                "{name}"
            );
        }
        let cam = stated_quality("Silver.River.2022.1080p.HDCAM.x264-GRP", "movies").unwrap();
        assert!(cam.text.ends_with(" 1080p"), "{}", cam.text);
        assert_eq!(cam.source.as_deref(), Some("CAM"));
        // Scored again later, a saved recording from a cinema is still one.
        for tag in ["CAM", "TS", "HDCAM", "HDTS"] {
            let saved = stated_quality(&format!("North.Harbor.2026.{tag}.1080p"), "movies");
            let text = saved.unwrap().text;
            let read = crate::evaluate_release(&text, "movies", 0, &Value::Null, &[]);
            assert_eq!(read["quality"]["isJunkSource"], true, "{tag}: {text}");
            assert_eq!(read["quality"]["resolution"], "1080p", "{tag}: {text}");
        }
        let bare = stated_quality("Silver.River.2022.1080p.x264-GRP", "movies").unwrap();
        assert_eq!(
            (bare.source, bare.resolution.as_deref()),
            (None, Some("1080p"))
        );
    }
}
