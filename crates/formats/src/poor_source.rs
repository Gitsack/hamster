//! Recognizes recordings from a cinema and other poor sources in a release name.
//!
//! Compound tags such as `HDCAM` count anywhere. Short ones such as `CAM`, `TS` and `TC` are
//! also words of film titles, a file extension and group names, so they only count after the
//! title. A name never proves the real source: it can also leave the tag out.
use regex::Regex;
use std::ops::Range;

/// The words of a library title, to tell them apart from tags.
#[derive(Default, Clone)]
pub(super) struct Title(Vec<String>);
impl Title {
    pub(super) fn new(title: &str) -> Self {
        Self(words(title).map(|(word, _)| word).collect())
    }
    /// Where this title sits at the start of a release name, after at most one `[Group]`.
    fn find(&self, name: &str) -> Option<Range<usize>> {
        let count = self.0.len();
        if count == 0 {
            return None;
        }
        let found: Vec<_> = words(name).collect();
        (0..=1)
            .filter_map(|skip| found.get(skip..skip + count))
            .find(|part| part.iter().map(|(word, _)| word).eq(&self.0))
            .map(|part| part[0].1.start..part[count - 1].1.end)
    }
}
fn words(text: &str) -> impl Iterator<Item = (String, Range<usize>)> {
    re!(r"[\p{L}\p{N}]+")
        .find_iter(text)
        .map(|m| (m.as_str().to_lowercase(), m.range()))
}

/// The kind of poor source that a name states. Expects `.` in place of `_`.
pub(super) fn poor_source(name: &str, title: &Title) -> Option<&'static str> {
    if let Some(label) = saved(name) {
        return Some(label);
    }
    let name = without_group(without_extension(name));
    let known = title.find(name);
    // A film may be called "Telecine". Look at both sides of its title.
    let sides = match &known {
        Some(at) => [&name[..at.start], &name[at.end..]],
        None => [name, ""],
    };
    sides
        .into_iter()
        .find_map(compound)
        .or_else(|| short(tail(name, known.as_ref().map(|at| at.end))))
        .or_else(|| squeezed(name, known.map(|at| at.end)))
}

/// The text that Hamster saves for the quality of a file, such as "CAM 1080p". It has no title.
fn saved(text: &str) -> Option<&'static str> {
    let label = re!(r" (2160p|1080p|720p|480p)$").replace(text, "");
    [
        "CAM",
        "TELESYNC",
        "TELECINE",
        "SCREENER",
        "WORKPRINT",
        "R5",
        "DUBBED CAM",
    ]
    .into_iter()
    .find(|known| *known == label)
}

const SEPARATORS: [char; 8] = ['.', ' ', '-', '(', ')', '[', ']', '+'];

/// A tag that stands alone where a longer title could also be: between the title of the library
/// and the year, or between the number of an episode and the format.
fn squeezed(name: &str, title_end: Option<usize>) -> Option<&'static str> {
    let rest = &name[title_end.unwrap_or_default()..];
    let format = format_start(rest).unwrap_or(rest.len());
    if let Some(at) = episode(rest) {
        let gap = rest.get(at.end..format)?.trim_matches(SEPARATORS);
        // An episode can be called "Cam", so expect a tag in capitals and no source that
        // contradicts it. At the very end TS is a file extension.
        let tag = ["CAM", "TS", "TC", "SCR", "R5"].contains(&gap)
            && !(gap == "TS" && rest.ends_with("TS"));
        let source = clean_source(&rest[at.end..]) || re!(r"\b[hp]dtv\b").is_match(rest);
        return if tag && !source { short(gap) } else { None };
    }
    title_end?;
    let gap = &rest[..last_year(&rest[..format])?.start];
    let gap = gap.trim_matches(SEPARATORS);
    let tag = re!(r"^(cam|ts|tc|scr|r5)$").is_match(gap);
    // The source follows the year, so read both together.
    tag.then(|| short(&format!("{gap}.{}", &rest[format..])))?
}

/// `.ts` is a recording of a broadcast when the name already states a source or codec, or
/// ends in a group. Otherwise it can be the tag of a name that has nothing else to say.
fn without_extension(name: &str) -> &str {
    if let Some(m) = re!(r"\.(mkv|mp4|m4v|avi|mov|wmv|webm|mpe?g|m2ts|nzb|torrent)$").find(name) {
        return &name[..m.start()];
    }
    let Some(stem) = name.len().checked_sub(3).and_then(|end| name.get(..end)) else {
        return name;
    };
    let extension = &name[stem.len()..];
    let format = re!(
        r"\b(web([ .-]?(dl|rip))?|[hps]dtv|dvb|blu[ .-]?ray|b[dr]rip|dvd(rip)?|[xh][ .]?26[45]|avc|hevc|mpeg[ .-]?[24])\b"
    );
    let group = re!(r"-([a-z0-9]{2,20})$")
        .captures(stem)
        .is_some_and(|c| !re!(r"^(dl|rip|hd|ma|ray|26[45])$").is_match(&c[1]));
    if (extension == ".ts" && format.is_match(stem))
        || (extension.eq_ignore_ascii_case(".ts") && group)
    {
        stem
    } else {
        name
    }
}

/// `-TS` at the end is a group. `-HDTS` is not: nobody else uses that word.
fn without_group(name: &str) -> &str {
    match re!(r"-[a-z0-9]{2,20}$").find(name) {
        Some(m) if compound(m.as_str()).is_none() => &name[..m.start()],
        _ => name,
    }
}

/// The number of an episode. Its title follows.
fn episode(text: &str) -> Option<Range<usize>> {
    re!(r"\bs\d{1,3}(?:[ .-]?e\d{1,4})+\b|\b\d{1,2}x\d{2,3}\b")
        .find(text)
        .map(|m| m.range())
}
fn format_start(text: &str) -> Option<usize> {
    re!(
        r"\b(2160p|1080[pi]|720p|576p|480p|4k|uhd|web[ .-]?(dl|rip)|blu[ .-]?ray|b[dr]rip|hdtv|dvdrip|[xh][ .]?26[45]|hevc|xvid)\b"
    )
    .find(text)
    .map(|m| m.start())
}
fn last_year(text: &str) -> Option<Range<usize>> {
    re!(r"\b(19|20)\d{2}\b")
        .find_iter(text)
        .last()
        .map(|m| m.range())
}
/// A source that a recording from a cinema does not have.
fn clean_source(tail: &str) -> bool {
    re!(r"\b(web([ .-]?(dl|rip))?|blu[ .-]?ray|b[dr][ .-]?rip|remux)\b").is_match(tail)
}

/// The part after the title, where tags are. Without a year or a resolution there is no way
/// to tell them apart, so the whole name counts.
fn tail(name: &str, title_end: Option<usize>) -> &str {
    let start = title_end.unwrap_or_default();
    let rest = &name[start..];
    let format = format_start(rest);
    if let Some(number) = episode(rest) {
        return match format {
            Some(at) if at >= number.end => &rest[at..],
            _ => "",
        };
    }
    // A title can hold a year too, so the last one before the format is the release year.
    let year = last_year(&rest[..format.unwrap_or(rest.len())]).map(|at| at.end);
    match year.or(if title_end.is_some() { None } else { format }) {
        Some(at) => &rest[at..],
        None => rest,
    }
}

fn compound(text: &str) -> Option<&'static str> {
    first!(text,
    r"\bh[dq][\s._-]?cam([\s._-]?rip)?\b|\bcam[\s._-]?rip\b"=>"CAM",
    r"\bh[dq][\s._-]?ts([\s._-]?rip)?\b|\bts[\s._-]?rip\b|\btelesync\b|\bpdvd([\s._-]?rip)?\b|\bpre[\s._-]?dvd([\s._-]?rip)?\b"=>"TELESYNC",
    r"\bh[dq][\s._-]?tc([\s._-]?rip)?\b|\btc[\s._-]?rip\b|\btelecine\b"=>"TELECINE",
    r"\b(dvd|bd|web|hd)[\s._-]?scr(eener)?\b"=>"SCREENER",
    r"\bwork[\s._-]?print\b"=>"WORKPRINT",
    r"\br5[\s._-]?line\b"=>"R5",
    r"\b(mic|line)[\s._-]?dubbed\b"=>"DUBBED CAM",
    )
}
/// "Clean" alone is an edited cut or a word of the title, so it is no hint.
fn short(tail: &str) -> Option<&'static str> {
    // SC and TC side by side are simplified and traditional Chinese subtitles.
    let chinese: &Regex = re!(r"\b(sc[ .&+_-]+tc|tc[ .&+_-]+sc)\b");
    let tail = chinese.replace_all(tail, "");
    let found = first!(&tail,
    r"\bcam\b"=>"CAM",
    r"\bts\b"=>"TELESYNC",
    r"\bscr(eener)?\b"=>"SCREENER",
    r"\br5\b"=>"R5",
    r"\b(line|clean(ed)?)[\s._-]?audio\b|\bcleaned\b"=>"DUBBED CAM",
    );
    // TC is also traditional Chinese, and Line a word. Alone they do not outweigh a stated source.
    found.or_else(|| {
        (!clean_source(&tail))
            .then(|| first!(&tail, r"\btc\b"=>"TELECINE", r"\bline\b"=>"DUBBED CAM"))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str) -> Option<&'static str> {
        poor_source(&name.replace('_', "."), &Title::default())
    }
    fn read_for(title: &str, name: &str) -> Option<&'static str> {
        poor_source(&name.replace('_', "."), &Title::new(title))
    }

    #[test]
    fn tags_are_found_wherever_they_stand() {
        for (name, label) in [
            ("North.Harbor.2026.1080p.CAM.x264-GRP", "CAM"),
            ("North.Harbor.2026.HDCAMRip.1080p.x264-GRP", "CAM"),
            ("North_Harbor_2026_English_HDCAMRip_-_1080p_-_x264", "CAM"),
            ("North.Harbor.HDCAMRip.1080p.x264-GRP", "CAM"),
            ("North.Harbor.2026.1080p.WEB-DL.HDTS", "TELESYNC"),
            ("North.Harbor.2026.HDTS.1080p.WEB-DL", "TELESYNC"),
            ("North.Harbor.2026.1080p.x264-HDTS.mkv", "TELESYNC"),
            ("North.Harbor.2026.1080p.HDTSRip.x264-GRP", "TELESYNC"),
            ("North.Harbor.2026.1080p.PreDVDRip.x264-GRP", "TELESYNC"),
            ("North.Harbor.2026.1080p.WEB-DL.TS", "TELESYNC"),
            ("North.Harbor.2026.TS", "TELESYNC"),
            ("North.Harbor.2026.1080p.TC.x264-GRP", "TELECINE"),
            ("North.Harbor.1080p.TC.x264-GRP", "TELECINE"),
            ("North.Harbor.2026.1080p.SCR.x264-GRP", "SCREENER"),
            ("North.Harbor.2026.1080p.WEBSCR.x264-GRP", "SCREENER"),
            ("North.Harbor.2026.1080p.LiNE.x264-GRP", "DUBBED CAM"),
            (
                "North.Harbor.2026.english.cleaned.1080p.web.h264-GRP",
                "DUBBED CAM",
            ),
            (
                "North.Harbor.2026.1080p.WEB-DL.Clean.Audio.x264-GRP",
                "DUBBED CAM",
            ),
            ("North.Harbor.2026.1080p.R5.x264-GRP", "R5"),
        ] {
            assert_eq!(read(name), Some(label), "{name}");
            assert_eq!(read_for("North Harbor", name), Some(label), "{name}");
        }
    }

    #[test]
    fn titles_extensions_groups_and_editions_are_not_tags() {
        for name in [
            "Cam.2018.1080p.WEB-DL.H.264-GRP",
            "Cam.1080p.WEB-DL.H.264-GRP",
            "The.Cam.Affair.2026.1080p.WEB-DL.H.264-GRP",
            "2012.A.Cam.Harbor.2026.1080p.WEB-DL.H.264-GRP",
            "The.Screener.2026.1080p.BluRay.x264-GRP",
            "The.Thin.Line.2026.1080p.BluRay.x264-GRP",
            "Webcam.Harbor.2026.1080p.WEB-DL.H.264-GRP",
            "Camera.Harbor.2026.1080p.WEB-DL.H.264-GRP",
            "Clean.2021.1080p.WEB-DL.H.264-GRP",
            "North.Harbor.2026.1080p.WEB-DL.Clean.Version.H.264-GRP",
            "North.Harbor.2026.1080p.WEB-DL.H.264-TS",
            "North.Harbor.2026.1080p.WEB-DL.H.264-CAM",
            "North.Harbor.2026.1080p.HDTV.H.264.ts",
            "North.Harbor.2026.1080p.HDTV.H.264-GRP.ts",
            "North.Harbor.2026.1080p.HDTV.H.264-GRP.TS",
            "North.Harbor.2026.1080p.BluRay.DTS-HD.MA.x264-GRP.m2ts",
            "North.Harbor.S01E02.The.Cam.1080p.WEB-DL.H.264-GRP",
            "North.Harbor.S01E02.Line.of.Sight.1080p.WEB-DL.H.264-GRP",
            "North.Harbor.2026.1080p.WEB-DL.SC.TC.H.264-GRP",
        ] {
            assert_eq!(read(name), None, "{name}");
        }
    }

    #[test]
    fn the_library_title_settles_names_without_a_year() {
        // Nothing marks where the title ends, so the name alone does not decide it.
        assert_eq!(read("North.Harbor.TC.1080p.x264-GRP"), None);
        assert_eq!(
            read_for("North Harbor", "North.Harbor.TC.1080p.x264-GRP"),
            Some("TELECINE")
        );
        assert_eq!(
            read_for("The Harbor Cam", "The.Harbor.Cam.1080p.WEB-DL-GRP"),
            None
        );
        // The title is cut out once. A second "Cam" is a tag.
        assert_eq!(read_for("Cam", "Cam.2018.CAM.1080p.x264-GRP"), Some("CAM"));
        assert_eq!(read_for("Cam", "[GRP] Cam 2018 1080p WEB-DL"), None);
        assert_eq!(read_for("Telecine", "Telecine.2026.1080p.WEB-DL-GRP"), None);
        assert_eq!(
            read_for("Telecine", "Telecine.2026.TELESYNC.1080p.x264-GRP"),
            Some("TELESYNC")
        );
        // The title of an episode stays a title.
        assert_eq!(
            read_for(
                "North Harbor",
                "North.Harbor.S01E02.Cam.1080p.WEB-DL.H.264-GRP"
            ),
            None
        );
    }

    #[test]
    fn a_tag_can_stand_between_the_title_and_the_year() {
        for (name, label) in [
            ("North.Harbor.CAM.2026.1080p.x264-GRP", Some("CAM")),
            ("North.Harbor.TS.2026.1080p.x264-GRP", Some("TELESYNC")),
            ("North Harbor cam (2026) 1080p", Some("CAM")),
            ("North.Harbor.CAM.2026.1080p.WEB-DL.H.264-GRP", Some("CAM")),
            // Longer titles, here of another film or with a subtitle.
            (
                "North.Harbor.The.Last.Cam.2026.1080p.WEB-DL.H.264-GRP",
                None,
            ),
            ("North.Harbor.Line.2026.1080p.WEB-DL.H.264-GRP", None),
        ] {
            assert_eq!(read_for("North Harbor", name), label, "{name}");
        }
        for (title, name, label) in [
            ("The Harbor Cam", "The.Harbor.Cam.2026.1080p.x264-GRP", None),
            ("Cam", "Cam.2018.1080p.x264-GRP", None),
            ("Cam", "Cam.CAM.2018.1080p.x264-GRP", Some("CAM")),
        ] {
            assert_eq!(read_for(title, name), label, "{name}");
        }
        // Without the title it could be its last word.
        assert_eq!(read("The.Harbor.Cam.2026.1080p.x264-GRP"), None);
    }

    #[test]
    fn a_lone_tc_or_line_does_not_outweigh_a_stated_source() {
        for name in [
            "North.Harbor.2026.1080p.WEB-DL.TC.H.264-GRP",
            "North.Harbor.2026.TC.1080p.WEBRip.x264-GRP",
            "North.Harbor.2026.1080p.BluRay.TC.x264-GRP",
            "North.Harbor.2026.LiNE.1080p.BluRay.x264-GRP",
            "North.Harbor.2026.1080p.WEB-DL.LINE.H.264-GRP",
        ] {
            assert_eq!(read(name), None, "{name}");
            assert_eq!(read_for("North Harbor", name), None, "{name}");
        }
        for (name, label) in [
            ("North.Harbor.2026.1080p.WEB-DL.CAM.TC-GRP", "CAM"),
            (
                "North.Harbor.2026.1080p.WEB-DL.TS.LiNE.x264-GRP",
                "TELESYNC",
            ),
            ("North.Harbor.2026.1080p.WEB-DL.HDTC.x264-GRP", "TELECINE"),
            (
                "North.Harbor.2026.1080p.WEB-DL.Line.Audio-GRP",
                "DUBBED CAM",
            ),
            ("North.Harbor.2026.1080p.HDTV.TC.x264-GRP", "TELECINE"),
            // The title is no source.
            ("Web.Harbor.2026.1080p.TC.x264-GRP", "TELECINE"),
        ] {
            assert_eq!(read(name), Some(label), "{name}");
        }
    }

    #[test]
    fn a_tag_right_after_the_episode_number() {
        for (name, label) in [
            ("North.Harbor.S01E02.CAM.1080p.x264-GRP", Some("CAM")),
            ("North.Harbor.S01E02.CAM.1080p", Some("CAM")),
            ("North.Harbor.S01E02.TS.1080p.x264-GRP", Some("TELESYNC")),
            ("North.Harbor.S01E02E03.CAM.1080p.x264-GRP", Some("CAM")),
            // A file extension, a title, or next to a source that contradicts it.
            ("North.Harbor.S01E02.TS", None),
            ("North.Harbor.S01E02.Cam.1080p.x264-GRP", None),
            ("North.Harbor.S01E02.CAM.1080p.WEB-DL.H.264-GRP", None),
            ("North.Harbor.S01E02E03.The.Cam.1080p.x264-GRP", None),
        ] {
            assert_eq!(read(name), label, "{name}");
            assert_eq!(read_for("North Harbor", name), label, "{name}");
        }
    }

    #[test]
    fn a_group_can_look_like_a_season() {
        for (name, label) in [
            ("North.Harbor.2026.1080p.WEB-DL.H.264-S8", None),
            ("North.Harbor.2026.CAM.1080p.x264-S8", Some("CAM")),
        ] {
            assert_eq!(read(name), label, "{name}");
        }
    }

    /// Hamster saves the quality of a file as such a text and scores it again later.
    #[test]
    fn a_saved_quality_keeps_its_source() {
        for label in [
            "CAM",
            "TELESYNC",
            "TELECINE",
            "SCREENER",
            "WORKPRINT",
            "R5",
            "DUBBED CAM",
        ] {
            assert_eq!(read(label), Some(label));
            assert_eq!(read(&format!("{label} 1080p")), Some(label));
        }
        for name in ["Web 1080p", "1080p", "Cam 1080p"] {
            assert_eq!(read(name), None, "{name}");
        }
    }

    /// What a name cannot settle.
    #[test]
    fn known_limits() {
        // TC sits where the group belongs.
        assert_eq!(read("North.Harbor.2026.1080p.x264-TC"), None);
        // Nothing marks the end of the title, and nothing else is known.
        assert_eq!(read("The.Cam.Affair"), Some("CAM"));
    }
}
