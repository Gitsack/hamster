//! Subtitle files from disk or the internet, rewritten as WebVTT.
//!
//! Nothing from the source is passed through: bytes are decoded, cues are
//! parsed, and a new file is written from times and plain text. Styles,
//! scripts, links and unknown markup do not survive.
use super::language;
use std::fmt::Write;

/// Text subtitles of a long film stay far below this.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_CUES: usize = 20_000;
/// Longest accepted position. Also keeps the numbers small.
const MAX_MS: u64 = 48 * 3600 * 1000;

#[derive(Debug, PartialEq)]
pub enum Problem {
    TooLarge,
    /// Binary data, an archive or a web page instead of subtitles.
    NotSubtitles,
}

#[derive(Debug, PartialEq)]
struct Cue {
    start: u64,
    end: u64,
    text: String,
}

fn decode(bytes: &[u8], language: &str) -> Result<String, Problem> {
    let text = if let Some((encoding, skip)) = encoding_rs::Encoding::for_bom(bytes) {
        encoding.decode_without_bom_handling(&bytes[skip..]).0
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        text.into()
    } else {
        language::legacy(language)
            .decode_without_bom_handling(bytes)
            .0
    };
    if text.contains('\0') {
        return Err(Problem::NotSubtitles);
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// `01:02:03,456`, `02:03.456` or `1:02:03.45`.
fn time(text: &str) -> Option<u64> {
    let (clock, fraction) = text.trim().split_once([',', '.'])?;
    let digits = |s: &str| -> Option<u64> {
        ((1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())?
    };
    let ms = digits(fraction)? * 10u64.pow(3 - fraction.len() as u32);
    let mut seconds = 0;
    let mut parts = 0;
    for part in clock.split(':') {
        seconds = seconds * 60 + digits(part)?;
        parts += 1;
    }
    let total = seconds * 1000 + ms;
    ((2..=3).contains(&parts) && total <= MAX_MS).then_some(total)
}

/// Escape text and keep only plain italic, bold and underline tags.
fn clean(line: &str, out: &mut String) {
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let kept = ["<i>", "</i>", "<b>", "</b>", "<u>", "</u>"]
                .into_iter()
                .find(|tag| {
                    rest.get(..tag.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(tag))
                });
            if let Some(tag) = kept {
                out.push_str(tag);
                rest = &rest[tag.len()..];
                continue;
            }
            // Drop anything that looks like a tag, keep a lone "<".
            let tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
            if let Some(end) = rest.find('>').filter(|_| tag) {
                rest = &rest[end + 1..];
                continue;
            }
        }
        // Position overrides such as {\an8}, also common in SubRip files.
        if rest.starts_with("{\\")
            && let Some(end) = rest.find('}')
        {
            rest = &rest[end + 1..];
            continue;
        }
        match c {
            '&' => {
                let entity = ["&amp;", "&lt;", "&gt;", "&nbsp;", "&lrm;", "&rlm;"]
                    .into_iter()
                    .find(|e| rest.starts_with(e));
                if let Some(entity) = entity {
                    out.push_str(entity);
                    rest = &rest[entity.len()..];
                    continue;
                }
                out.push_str("&amp;");
            }
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
}

fn push(cues: &mut Vec<Cue>, start: u64, end: u64, lines: &[&str]) {
    let mut text = String::new();
    for line in lines {
        let mut cleaned = String::new();
        clean(line.trim(), &mut cleaned);
        if !cleaned.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&cleaned);
        }
    }
    if end > start && !text.is_empty() && cues.len() < MAX_CUES {
        cues.push(Cue { start, end, text });
    }
}

/// SubRip and WebVTT share their structure.
fn timed(text: &str) -> Vec<Cue> {
    let lines: Vec<&str> = text.lines().collect();
    let range = |line: &str| {
        let (start, rest) = line.split_once("-->")?;
        // WebVTT settings and SubRip coordinates follow the end time.
        Some((time(start)?, time(rest.split_whitespace().next()?)?))
    };
    let mut cues = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let Some((start, end)) = range(lines[at]) else {
            at += 1;
            continue;
        };
        let first = at + 1;
        at = first;
        while at < lines.len() && !lines[at].trim().is_empty() && range(lines[at]).is_none() {
            at += 1;
        }
        let mut last = at;
        // Without a blank line in between, the next cue's number is not text.
        if at < lines.len()
            && range(lines[at]).is_some()
            && last > first
            && lines[last - 1].trim().bytes().all(|b| b.is_ascii_digit())
        {
            last -= 1;
        }
        push(&mut cues, start, end, &lines[first..last]);
    }
    cues
}

/// Dialogue of SubStation Alpha files, without styles and drawings.
fn substation(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut events = false;
    let (mut start, mut end, mut body, mut fields) = (1, 2, 9, 10);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            events = line.eq_ignore_ascii_case("[events]");
        } else if events && let Some(format) = line.strip_prefix("Format:") {
            let names: Vec<_> = format.split(',').map(str::trim).collect();
            let find = |name: &str| names.iter().position(|n| n.eq_ignore_ascii_case(name));
            if let (Some(s), Some(e), Some(t)) = (find("Start"), find("End"), find("Text")) {
                (start, end, body, fields) = (s, e, t, names.len());
            }
        } else if events && let Some(row) = line.strip_prefix("Dialogue:") {
            let values: Vec<_> = row.splitn(fields, ',').collect();
            let (Some(s), Some(e), Some(text)) =
                (values.get(start), values.get(end), values.get(body))
            else {
                continue;
            };
            // {\p1} starts vector drawing commands instead of words.
            if text.contains("\\p1") {
                continue;
            }
            if let (Some(s), Some(e)) = (time(s), time(e)) {
                let mut plain = String::new();
                let mut rest: &str = text;
                while let Some((before, after)) = rest.split_once('{') {
                    plain.push_str(before);
                    match after.split_once('}') {
                        Some((_, after)) => rest = after,
                        None => {
                            rest = "";
                            break;
                        }
                    }
                }
                plain.push_str(rest);
                let plain = plain
                    .replace("\\N", "\n")
                    .replace("\\n", "\n")
                    .replace("\\h", " ");
                push(&mut cues, s, e, &plain.lines().collect::<Vec<_>>());
            }
        }
    }
    cues
}

fn stamp(ms: u64) -> String {
    let s = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        ms % 1000
    )
}

/// Decode and rewrite a SubRip, WebVTT or SubStation Alpha file.
pub fn webvtt(bytes: &[u8], language: &str) -> Result<String, Problem> {
    if bytes.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    let text = decode(bytes, language)?;
    let mut cues = if text
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case("[events]"))
    {
        substation(&text)
    } else {
        timed(&text)
    };
    if cues.is_empty() {
        return Err(Problem::NotSubtitles);
    }
    cues.sort_by_key(|cue| (cue.start, cue.end));
    let mut out = String::from("WEBVTT\n");
    for cue in cues {
        let _ = write!(
            out,
            "\n{} --> {}\n{}\n",
            stamp(cue.start),
            stamp(cue.end),
            cue.text
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subrip_becomes_clean_webvtt() {
        let source = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Open</i> the {\\an8}<font color=\"red\">gate</font>\r\n\r\n2\r\n0:00:03,5 --> 00:00:04,000 X1:1\r\nR&D <3 &amp; <script>x</script>\r\n3\r\n00:00:05,000 --> 00:00:06,000\r\nThree\r\n";
        assert_eq!(
            webvtt(source.as_bytes(), "en").unwrap(),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\n<i>Open</i> the gate\n\n00:00:03.500 --> 00:00:04.000\nR&amp;D &lt;3 &amp; x\n\n00:00:05.000 --> 00:00:06.000\nThree\n"
        );
    }

    #[test]
    fn substation_and_webvtt() {
        let ass = "[Script Info]\n[Events]\nFormat: Layer, Start, End, Style, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Main,{\\i1}One, two\\Nthree\nDialogue: 0,0:00:01.00,0:00:02.00,Main,{\\p1}m 0 0 l 9 9\n";
        assert_eq!(
            webvtt(ass.as_bytes(), "en").unwrap(),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nOne, two\nthree\n"
        );
        let vtt = "WEBVTT\n\nSTYLE\n::cue { background: url(https://example.test) }\n\nid\n00:01.000 --> 00:02.000 line:0\nHi\n";
        let out = webvtt(vtt.as_bytes(), "en").unwrap();
        assert!(out.ends_with("00:00:01.000 --> 00:00:02.000\nHi\n") && !out.contains("url"));
    }

    #[test]
    fn old_encodings_follow_the_language() {
        let line = |text: &[u8]| [b"1\n00:00:01,000 --> 00:00:02,000\n", text].concat();
        assert!(
            webvtt(&line(b"Gr\xfc\xdfe"), "de")
                .unwrap()
                .contains("Grüße")
        );
        assert!(
            webvtt(&line(b"\xcf\xf0\xe8\xe2\xe5\xf2"), "ru")
                .unwrap()
                .contains("Привет")
        );
        let wide: Vec<u8> = std::iter::once(0xfeffu16)
            .chain("1\n00:00:01,000 --> 00:00:02,000\nHé\n".encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(webvtt(&wide, "fr").unwrap().contains("Hé"));
    }

    #[test]
    fn anything_else_is_refused() {
        for bytes in [
            &b"PK\x03\x04\0\0"[..],
            b"<!doctype html><script>alert(1)</script>",
            b"",
            b"1\n99:99:99,000 --> 00:00:01,000\nx",
            b"1\n00:00:09,000 --> 00:00:01,000\nbackwards",
        ] {
            assert_eq!(webvtt(bytes, "en"), Err(Problem::NotSubtitles));
        }
        assert_eq!(
            webvtt(&vec![b'a'; MAX_BYTES + 1], "en"),
            Err(Problem::TooLarge)
        );
    }
}
