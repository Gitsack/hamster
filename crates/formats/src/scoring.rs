use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::sync::LazyLock;
macro_rules! re {
    ($pattern:literal) => {{
        static PATTERN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(concat!("(?i)", $pattern)).unwrap());
        &*PATTERN
    }};
}
macro_rules! first {
 ($title:expr, $($pattern:literal => $value:expr),+ $(,)?)=>{
 [$( (re!($pattern),$value) ),+].into_iter().find(|(re,_)|re.is_match($title)).map(|(_,value)|value)
 }
}

#[derive(Default)]
struct Languages {
    audio: Vec<&'static str>,
    subs: Vec<&'static str>,
    multi: bool,
    dubbed: bool,
}
fn languages(title: &str) -> Languages {
    let mut tags = Languages::default();
    let marker = re!(
        r"\b(?:19|20)\d{2}\b|\bs\d{1,2}(?:e\d{1,3})?\b|\b(?:2160p|1080p|720p|480p|4k|uhd|blu[\s._-]?ray|bdrip|brrip|web[\s._-]?dl|webrip|web|hdtv|dvdrip|dvd|remux)\b"
    );
    let mut tail = match marker.find(title) {
        None => title.to_string(),
        Some(m) => {
            let previous = title[..m.start()]
                .rsplit([' ', '.', '-'])
                .find(|s| !s.is_empty())
                .unwrap_or_default();
            format!("{previous}.{}", &title[m.start()..])
        }
    };
    for (pattern, code) in [
        (re!(r"\bvo?st[\s._-]?fr\b|\bvostfr\b"), "fr"),
        (re!(r"\bvo?st[\s._-]?en\b|\bvosten\b"), "en"),
        (re!(r"\beng?[\s._-]?subs?\b|\benglish[\s._-]?subs?\b"), "en"),
        (re!(r"\bger[\s._-]?subs?\b|\bgerman[\s._-]?subs?\b"), "de"),
        (re!(r"\bspa?[\s._-]?subs?\b|\bspanish[\s._-]?subs?\b"), "es"),
        (re!(r"\bita[\s._-]?subs?\b|\bitalian[\s._-]?subs?\b"), "it"),
        (
            re!(r"\bmulti[\s._-]?subs?\b|\bmsubs?\b|\besubs?\b|\bsubbed\b|\bhardsubs?\b"),
            "",
        ),
    ] {
        if pattern.is_match(&tail) {
            if !code.is_empty() && !tags.subs.contains(&code) {
                tags.subs.push(code)
            }
            tail = pattern.replace_all(&tail, " ").into_owned();
        }
    }
    for (pattern, code) in [
        (re!(r"\benglish\b|\beng\b"), "en"),
        (re!(r"\bgerman\b|\bdeutsch\b|\bger\b|\bdeu\b"), "de"),
        (
            re!(r"\bfrench\b|\btrue[\s._-]?french\b|\bfra\b|\bfre\b|\bvff\b|\bvfq\b|\bvfi\b"),
            "fr",
        ),
        (
            re!(r"\bspanish\b|\bcastellano\b|\bespanol\b|\bspa\b|\besp\b"),
            "es",
        ),
        (re!(r"\bitalian\b|\bitaliano\b|\bita\b"), "it"),
        (
            re!(r"\bportuguese\b|\bportugues\b|\bpor\b|\bptbr\b|\bpt[\s._-]?br\b"),
            "pt",
        ),
        (re!(r"\bdutch\b|\bnederlands\b|\bnld\b|\bdut\b"), "nl"),
        (re!(r"\bdanish\b|\bdansk\b|\bdan\b"), "da"),
        (re!(r"\bswedish\b|\bsvenska\b|\bswe\b"), "sv"),
        (re!(r"\bnorwegian\b|\bnorsk\b|\bnor\b"), "no"),
        (re!(r"\bfinnish\b|\bsuomi\b|\bfin\b"), "fi"),
        (re!(r"\bicelandic\b|\bisl\b"), "is"),
        (re!(r"\bpolish\b|\bpolski\b|\bpldub\b|\bpol\b"), "pl"),
        (re!(r"\bczech\b|\bcesky\b|\bcze\b|\bces\b"), "cs"),
        (re!(r"\bslovak\b|\bslo\b|\bslk\b"), "sk"),
        (re!(r"\bhungarian\b|\bmagyar\b|\bhun\b"), "hu"),
        (re!(r"\bromanian\b|\brum\b|\bron\b|\bron?a\b"), "ro"),
        (re!(r"\bgreek\b|\bell\b|\bgre\b"), "el"),
        (re!(r"\bturkish\b|\bturkce\b|\btur\b"), "tr"),
        (re!(r"\brussian\b|\brus\b"), "ru"),
        (re!(r"\bukrainian\b|\bukr\b"), "uk"),
        (re!(r"\bjapanese\b|\bjpn\b|\bjap\b"), "ja"),
        (re!(r"\bkorean\b|\bkor\b"), "ko"),
        (
            re!(r"\bchinese\b|\bmandarin\b|\bcantonese\b|\bchi\b|\bzho\b|\bchs\b|\bcht\b"),
            "zh",
        ),
        (re!(r"\bhindi\b|\bhin\b"), "hi"),
        (re!(r"\btamil\b|\btam\b"), "ta"),
        (re!(r"\btelugu\b|\btel\b"), "te"),
        (re!(r"\barabic\b|\bara\b"), "ar"),
        (re!(r"\bhebrew\b|\bheb\b"), "he"),
        (re!(r"\bthai\b|\btha\b"), "th"),
    ] {
        if pattern.is_match(&tail) {
            tags.audio.push(code)
        }
    }
    tags.multi = re!(r"\b(multi([ .-]?audio)?|dual([ .-]?audio)?|nordic)\b").is_match(&tail)
        || (tags.audio.contains(&"de") && re!(r"\bdl\b").is_match(&tail));
    tags.dubbed = re!(r"\bdub(bed)?\b").is_match(&tail);
    tags
}

fn junk(title: &str) -> Option<&'static str> {
    let stripped = re!(r"-[A-Za-z0-9_.]{2,20}$").replace(title, "");
    first!(&stripped,
    r"\bcam(?:rip)?\b|\bhd[\s._-]?cam\b|\bhq[\s._-]?cam\b"=>"CAM",
    r"\bts\b|\bts[\s._-]?rip\b|\bhd[\s._-]?ts\b|\btelesync\b|\bpdvd\b"=>"TELESYNC",
    r"\bhd[\s._-]?tc\b|\btelecine\b"=>"TELECINE",
    r"\bdvd[\s._-]?scr\b|\bbd[\s._-]?scr\b|\bscreener\b"=>"SCREENER",
    r"\bwork[\s._-]?print\b"=>"WORKPRINT",
    r"\br5\b|\br5[\s._-]?line\b"=>"R5",
    r"\bmic[\s._-]?dubbed\b|\bline[\s._-]?dubbed\b"=>"DUBBED CAM",
    )
}
fn audio_codec(t: &str) -> Option<&'static str> {
    first!(t,
    r"\batmos([^a-z]|$)"=>"Atmos",
    r"\bdts[\s._-]?x([^a-z]|$)"=>"DTS-X",
    r"\btrue[\s._-]?hd([^a-z]|$)"=>"TrueHD",
    r"\bdts[\s._-]?hd[\s._-]?ma([^a-z]|$)"=>"DTS-HD MA",
    r"\bdts[\s._-]?hd([^a-z]|$)"=>"DTS-HD",
    r"\bdts([^a-z]|$)"=>"DTS",
    r"\bflac([^a-z]|$)"=>"FLAC",
    r"\bl?pcm([^a-z]|$)"=>"PCM",
    r"\bdd[\s._-]?p\b|\bddp\d?|\bdd\+|\be[\s._-]?ac[\s._-]?3\b|\beac3\b"=>"EAC3",
    r"\bac[\s._-]?3\b|\bdd\d|\bdd[\s._-]?\d[\s._]\d\b|\bdolby[\s._-]?digital\b"=>"AC3",
    r"\baac([^a-z]|$)"=>"AAC",
    r"\bopus([^a-z]|$)"=>"Opus",
    r"\bvorbis([^a-z]|$)"=>"Vorbis",
    r"\bmp3([^a-z]|$)"=>"MP3",
    )
}
fn resolution(t: &str) -> Option<&'static str> {
    first!(t,r"\b2160p\b"=>"2160p",r"\b1080[pi]\b"=>"1080p",r"\b720p\b"=>"720p",r"\b(480p|576p)\b"=>"480p",r"\b(4k|uhd)\b"=>"2160p",r"\bsd\b"=>"480p")
}
fn source_matches(t: &str, value: &str) -> bool {
    match value {
        "bluray" => re!(r"\b(blu[ .-]?ray|bd[ .-]?remux|b[dr][ .-]?rip)\b").is_match(t),
        "web" => re!(r"\b(web([ .-]?(dl|rip|cap))?|amzn|nf|dsnp|hmax|atvp)\b").is_match(t),
        "dvd" => re!(r"\b(dvd([ .-]?(rip|scr))?|r5)\b").is_match(t),
        "hdtv" => re!(r"\bhdtv\b").is_match(t),
        "remux" => re!(r"\bremux\b").is_match(t),
        "cam" => matches!(
            junk(t),
            Some("CAM" | "TELESYNC" | "TELECINE" | "DUBBED CAM")
        ),
        _ => false,
    }
}
fn codec_matches(t: &str, value: &str) -> bool {
    match value {
        "x264" => re!(r"\b([xh][ .]?264|avc)\b").is_match(t),
        "x265" => re!(r"\b([xh][ .]?265|hevc)\b").is_match(t),
        "av1" => re!(r"\bav1\b").is_match(t),
        "vp9" => re!(r"\bvp9\b").is_match(t),
        "xvid" => re!(r"\bxvid\b").is_match(t),
        "divx" => re!(r"\bdivx\b").is_match(t),
        _ => false,
    }
}
/// Keep compiled user patterns only for the lifetime of a single search.
/// Cache unsupported expressions too, since those use literal matching.
#[derive(Default)]
pub struct ReleaseScorer {
    patterns: std::collections::HashMap<String, Option<Regex>>,
}
impl ReleaseScorer {
    fn pattern_matches(&mut self, pattern: String, title: &str) -> Option<bool> {
        if let Some(compiled) = self.patterns.get(&pattern) {
            return compiled.as_ref().map(|re| re.is_match(title));
        }
        let compiled = RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .size_limit(1024 * 1024)
            .dfa_size_limit(128 * 1024)
            .build()
            .ok();
        let result = compiled.as_ref().map(|re| re.is_match(title));
        if self.patterns.len() < 64 {
            self.patterns.insert(pattern, compiled);
        }
        result
    }
    fn check_rule(&mut self, title: &str, t: &str, r: &Value) -> bool {
        let Some(raw) = r["value"].as_str().filter(|v| !v.is_empty()) else {
            return false;
        };
        let value = raw.to_lowercase();
        let kind = r["implementation"].as_str().unwrap_or_default();
        let result = match kind {
            "contains" | "notContains" | "releaseGroup" => {
                let group = kind == "releaseGroup";
                let pattern = if group {
                    format!("-(?:{raw})$")
                } else {
                    raw.to_owned()
                };
                let found = self.pattern_matches(pattern, title).unwrap_or_else(|| {
                    if group {
                        title.to_lowercase().ends_with(&format!("-{value}"))
                    } else {
                        title.to_lowercase().contains(&value)
                    }
                });
                found != (kind == "notContains")
            }
            "resolution" => resolution(t) == Some(&value),
            "source" => source_matches(t, &value),
            "codec" => codec_matches(t, &value),
            "language" => {
                let l = languages(t);
                l.audio.contains(&value.as_str()) || (l.multi && value == "multi")
            }
            _ => return false,
        };
        result != (r["negate"] == true)
    }
    fn matches_format(&mut self, title: &str, f: &Value) -> bool {
        let rules = array(&f["specifications"]);
        let t = title.replace('_', ".");
        let mut optional = None;
        for r in rules {
            let yes = self.check_rule(title, &t, r);
            if r["required"] == true {
                if !yes {
                    return false;
                }
            } else {
                optional = Some(yes || optional.unwrap_or(false));
            }
        }
        !rules.is_empty() && optional.unwrap_or(true)
    }
    fn custom_scores(&mut self, title: &str, formats: &[Value]) -> (Vec<Value>, i64) {
        let mut total = 0;
        let matches = formats
            .iter()
            .filter(|f| self.matches_format(title, f))
            .map(|f| {
                total += f["score"].as_i64().unwrap_or(0);
                json!({"customFormatId":f["id"],"name":f["name"],"score":f["score"]})
            })
            .collect();
        (matches, total)
    }
}
pub(super) fn matches_format(title: &str, f: &Value) -> bool {
    ReleaseScorer::default().matches_format(title, f)
}
pub(super) fn custom_scores(title: &str, formats: &[Value]) -> (Vec<Value>, i64) {
    ReleaseScorer::default().custom_scores(title, formats)
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn bucket(
    media: &str,
    t: &str,
    source: Option<&str>,
    res: Option<&str>,
) -> (usize, Option<&'static str>) {
    let (names, id): (&[&str], usize) = match media {
        "books" => (
            &[
                "EPUB", "PDF", "MOBI", "AZW3", "CBZ", "CBR", "M4B", "MP3", "FLAC",
            ],
            first!(t,
                r"\bepub\b" => 1,
                r"\bmobi\b" => 3,
                r"\bazw3\b" => 4,
                r"\bcbz\b" => 5,
                r"\bcbr\b" => 6,
                r"\bpdf\b" => 2,
                r"\bm4b\b" => 7,
                r"\bmp3\b" => 8,
                r"\bflac\b" => 9,
            )
            .unwrap_or(0),
        ),
        "music" => (
            &[
                "FLAC",
                "ALAC",
                "WAV",
                "MP3 320",
                "MP3 V0",
                "MP3 256",
                "MP3 192",
                "AAC 256",
                "OGG Vorbis",
            ],
            first!(t,
                r"\b(flac|lossless)\b" => 1,
                r"\balac\b" => 2,
                r"\bwav\b" => 3,
                r"\b(ogg|vorbis)\b" => 9,
                r"\baac\b" => 8,
                r"\b320\b" => 4,
                r"\b(v0|vbr[ .-]?0)\b" => 5,
                r"\b(v2|vbr[ .-]?2)\b" => 4,
                r"\b256\b" => 6,
                r"\b192\b" => 7,
                r"\b(mp3|128)\b" => 4,
            )
            .unwrap_or(0),
        ),
        _ => (
            &[
                "Bluray 2160p",
                "Bluray 1080p",
                "Bluray 720p",
                "Web 2160p",
                "Web 1080p",
                "Web 720p",
                "HDTV 1080p",
                "HDTV 720p",
                "DVD",
            ],
            match (source, res) {
                (Some("DVD"), _) => 9,
                (Some("BluRay"), Some("2160p")) => 1,
                (Some("BluRay"), Some("1080p")) => 2,
                (Some("BluRay"), Some("720p")) => 3,
                (Some("WEB") | None, Some("2160p")) => 4,
                (Some("WEB") | None, Some("1080p")) => 5,
                (Some("WEB"), Some("720p")) => 6,
                (Some("HDTV"), Some("1080p")) => 7,
                (Some("HDTV") | None, Some("720p")) => 8,
                _ => 0,
            },
        ),
    };
    (id, id.checked_sub(1).and_then(|i| names.get(i)).copied())
}
fn channels(t: &str, audio: Option<&str>) -> Option<i64> {
    if let Some(c) = re!(r"(?:^|[\s.-]|[a-z])([1-9])[.]([01])(?:\D|$)").captures(t) {
        return Some(c[1].parse::<i64>().ok()? + c[2].parse::<i64>().ok()?);
    }
    if let Some(c) = re!(r"\b([1-9])[\s.-]?ch\b").captures(t) {
        return c[1].parse().ok();
    }
    first!(t,r"\bmono\b"=>1,r"\bstereo\b"=>2).or(matches!(
        audio,
        Some("Atmos" | "DTS-X" | "TrueHD")
    )
    .then_some(6))
}
const TIERS: [&str; 5] = [
    "unknown",
    "lossy-sd",
    "lossy-hd",
    "lossless",
    "lossless-object",
];
fn quality(raw: &str, media: &str) -> (usize, Value) {
    let normalized = raw.replace('_', ".");
    let t = if matches!(media, "movies" | "tv") {
        normalized.as_str()
    } else {
        ""
    };
    let l = languages(&normalized);
    let res = resolution(t);
    let bad = junk(t);
    let remux = re!(r"\b(bd[ .-]?)?remux\b").is_match(t);
    let source = if bad.is_some() {
        Some("CAM")
    } else if remux || source_matches(t, "bluray") {
        Some("BluRay")
    } else {
        first!(t,r"\bweb([ .-]?(dl|rip))?\b"=>"WEB",r"\b[hp]dtv\b"=>"HDTV",r"\bdvd(rip)?\b"=>"DVD")
    };
    let (id, name) = bucket(media, &normalized, source, res);
    let codec = ["x264", "x265", "AV1", "VP9", "XviD", "DivX"]
        .into_iter()
        .find(|k| codec_matches(t, &k.to_lowercase()))
        .map(|s| if s == "DivX" { "XviD" } else { s });
    let audio = audio_codec(t);
    let rank = match audio {
        Some("Atmos" | "DTS-X") => 4,
        Some("TrueHD" | "DTS-HD MA" | "FLAC" | "PCM") => 3,
        Some("DTS-HD" | "DTS" | "EAC3") => 2,
        Some(_) => 1,
        None => 0,
    };
    let hdr = first!(t,r"\b(do?vi|dolby[ .-]?vision|dv)\b"=>"DV",r"\bhdr(10\+|10plus|plus)"=>"HDR10+",r"\b(hdr10|hdr|pq)\b"=>"HDR10",r"\bhlg\b"=>"HLG");
    let depth = re!(r"\b(8|10|12)[ .-]?bits?\b")
        .captures(t)
        .and_then(|c| c[1].parse::<i32>().ok());
    let clean = re!(r"\.(mkv|mp4|avi|nzb|torrent)$").replace(t, "");
    let group = re!(r"-([a-z0-9.]{2,20})$")
        .captures(&clean)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .filter(|g| g.chars().any(|c| c.is_alphabetic()) && !g.eq_ignore_ascii_case("dl"));
    (
        id,
        json!({
        "name":name,"resolution":res,"source":source,"codec":codec,"audioCodec":audio,"audioChannels":channels(t,audio),"audioTier":(!t.is_empty()).then_some(TIERS[rank]),"hdr":hdr,"bitDepth":depth,
        // Streaming services stand for Web.
        "isSourceStated":source.is_some() || source_matches(t, "web"),
        "isRemux":remux,"isProper":re!(r"\bproper\b").is_match(t),"isRepack":re!(r"\b(repack|rerip)\b").is_match(t),
        "isUpscaled":re!(r"\bupscal(e|ed|ing)\b|\bai[ .-]?upscal").is_match(t),
        "hasHardcodedSubs":re!(r"\b(hc|hard[ .-]?(sub|subbed|subs|coded))\b").is_match(t),
        "isJunkSource":bad.is_some(),"junkSourceLabel":bad,"releaseGroup":group,
        "languages":l.audio,"subtitleLanguages":l.subs,"isMultiAudio":l.multi,"isDubbed":l.dubbed
        }),
    )
}
fn language_score(q: &Value, r: &Value, errors: &mut Vec<String>) -> i64 {
    let stated = array(&q["languages"]);
    let multi = q["isMultiAudio"] == true;
    // This title-only preview has no original language metadata.
    let required = array(&r["requiredAudioLanguages"])
        .iter()
        .filter(|v| *v != "original")
        .collect::<Vec<_>>();
    let present = required.iter().filter(|v| stated.contains(v)).count();
    let mut score = 0;
    if !stated.is_empty() && !multi {
        if stated
            .iter()
            .all(|v| array(&r["blockedAudioLanguages"]).contains(v))
        {
            errors.push("All declared audio languages are blocked".into())
        }
        if present < required.len() && (present == 0 || r["requireAllAudioLanguages"] == true) {
            errors.push("Required audio language missing".into())
        }
    }
    if !required.is_empty() {
        score += if present == required.len() {
            25
        } else if present > 0 {
            12
        } else if stated.is_empty() {
            -10
        } else {
            0
        };
    }
    score += array(&r["preferredAudioLanguages"])
        .iter()
        .filter(|v| stated.contains(v))
        .count() as i64
        * 10;
    score + if multi { 6 } else { 0 }
}
fn audio_score(q: &Value, r: &Value, errors: &mut Vec<String>) -> i64 {
    let rank = |v: &Value| TIERS.iter().position(|t| v == *t).unwrap_or_default() as i64;
    let tier = rank(&q["audioTier"]);
    let channels = q["audioChannels"].as_i64().unwrap_or_default();
    let mut score = if tier == 0 { -5 } else { tier * 6 };
    score += (channels - 2).clamp(0, 6) * 3;
    if tier > 0 && tier < rank(&r["minAudioTier"]) {
        errors.push("Audio below minimum tier".into())
    }
    if channels > 0 && channels < r["minAudioChannels"].as_i64().unwrap_or_default() {
        errors.push("Too few audio channels".into())
    }
    if array(&r["preferredAudioCodecs"]).contains(&q["audioCodec"]) {
        score += 15
    }
    score
}
fn video_score(q: &Value, r: &Value, errors: &mut Vec<String>) -> i64 {
    for (attr, key) in [
        ("codec", "blockedVideoCodecs"),
        ("audioCodec", "blockedAudioCodecs"),
    ] {
        if let Some(codec) = q[attr].as_str()
            && array(&r[key]).contains(&q[attr])
        {
            errors.push(format!("{codec} is blocked"))
        }
    }
    if q["hdr"].is_null() && q["resolution"] == "2160p" && r["requireHdr"] == true {
        errors.push("HDR required at 2160p".into())
    }
    let mut score = match q["hdr"].as_str() {
        Some("DV" | "HDR10+") => 8,
        Some(_) => 5,
        None => 0,
    };
    if q["bitDepth"].as_i64().unwrap_or_default() >= 10 {
        score += 2
    }
    if q["isRemux"] == true {
        score += 8
    }
    if q["isProper"] == true || q["isRepack"] == true {
        score += 8
    }
    if let Some(bad) = q["junkSourceLabel"].as_str() {
        score -= 1000;
        errors.push(format!("Release is a {bad} rip"))
    }
    if q["isUpscaled"] == true {
        score -= 30;
        if r["blockUpscaled"] != false {
            errors.push("Release is upscaled".into())
        }
    }
    if q["hasHardcodedSubs"] == true {
        score -= 20;
        if r["blockHardcodedSubs"] == true {
            errors.push("Subtitles are burned in".into())
        }
    }
    score
}
/// More than all attributes together can add, and less than one step of the profile. A release
/// without a source keeps its place in the order of the profile, but ends up last within it.
const UNSTATED_SOURCE: i64 = 400;
/// Size is in bytes. Zero means the size is unknown.
pub fn evaluate_release(
    title: &str,
    media: &str,
    size: u64,
    profile: &Value,
    formats: &[Value],
) -> Value {
    ReleaseScorer::default().evaluate(title, media, size, profile, formats)
}
impl ReleaseScorer {
    pub fn evaluate(
        &mut self,
        title: &str,
        media: &str,
        size: u64,
        profile: &Value,
        formats: &[Value],
    ) -> Value {
        let (id, q) = quality(title, media);
        let requirements = &profile["requirements"];
        let mut errors = vec![];
        // Shown to people. Unlike an error, a note never rejects a release.
        let mut notes = vec![];
        let allowed: Vec<_> = array(&profile["items"])
            .iter()
            .filter(|item| item["allowed"] == true)
            .collect();
        let (mut score, mut source, mut audio) = (0, 0, 0);
        if id == 0 {
            if requirements["blockUnknownQuality"] != false && q["isJunkSource"] != true {
                errors.push("Unknown quality".into())
            }
        } else if let Some(pos) = allowed.iter().position(|v| v["id"] == id) {
            score = (allowed.len() - pos) as i64 * 1000;
            if matches!(media, "movies" | "tv")
                && q["isSourceStated"] == false
                && let Some(assumed) = q["name"].as_str().and_then(|n| n.split(' ').next())
            {
                source = -UNSTATED_SOURCE;
                notes.push(format!(
                    "Source not stated. Ranked below releases that name {assumed} as their source."
                ))
            }
        } else {
            errors.push(format!(
                "{} is disabled in this profile",
                q["name"].as_str().unwrap_or("Quality")
            ))
        }
        if size > 0 {
            let mb = size as f64 / 1048576.;
            if profile["minSizeMb"].as_f64().is_some_and(|min| mb < min) {
                errors.push("File too small".into())
            }
            if profile["maxSizeMb"]
                .as_f64()
                .is_some_and(|max| max > 0. && mb > max)
            {
                errors.push("File too large".into())
            }
        }
        // Kept apart, so a choice can be explained.
        let quality = score;
        let language = language_score(&q, requirements, &mut errors);
        score += source + language;
        if matches!(media, "movies" | "tv") {
            audio = audio_score(&q, requirements, &mut errors);
            score += audio + video_score(&q, requirements, &mut errors)
        }
        let (matches, total) = self.custom_scores(title, formats);
        let min = requirements["minCustomFormatScore"]
            .as_i64()
            .unwrap_or_default();
        if total < min {
            errors.push(format!("Custom format score {total} is below {min}"))
        }
        json!({"title":title,"quality":q,"accepted":errors.is_empty(),"rejections":errors,"notes":notes,"points":{"quality":quality,"source":source,"audio":audio,"language":language,"formats":total},"customFormats":matches,"score":score+total,"customFormatScore":total})
    }
}
