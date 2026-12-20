//! File labels from stored metadata, mirroring describeMediaInfoParts.
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

static RESOLUTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:\d{3,4}[pi]|4k|uhd|fullhd|sd)\b").unwrap());

fn join(parts: &[&str], sep: &str) -> Option<String> {
    let line = parts
        .iter()
        .copied()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(sep);
    (!line.is_empty()).then_some(line)
}

pub fn describe(file: &mut Value) {
    let info = &file["mediaInfo"];
    let label = file["quality"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .replace('_', " ");
    let source = RESOLUTION.replace_all(&label, "");
    let source = source.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '-');
    let source = if source.eq_ignore_ascii_case("unknown") {
        ""
    } else {
        source
    };

    let height = info["height"].as_u64().unwrap_or_default();
    let width = info["width"].as_u64().unwrap_or_default();
    let resolution = if height > 0 && width > 0 {
        format!("{width} × {height}")
    } else if height > 0 {
        format!("{height}p")
    } else if let Some(res) = info["resolution"].as_str().filter(|s| !s.is_empty()) {
        res.to_owned()
    } else {
        RESOLUTION
            .find(&label)
            .map(|m| format!("{} (filename)", m.as_str()))
            .unwrap_or_default()
    };
    let codec = info["codec"].as_str().unwrap_or_default();
    let channels = match info["audioChannels"].as_u64() {
        Some(6) => "5.1",
        Some(8) => "7.1",
        Some(2) => "2.0",
        _ => "",
    };
    let audio = join(&[audio_codec(info), channels], " ");
    let mut codes = Vec::new();
    if let Some(languages) = info["audioLanguages"].as_array() {
        codes.extend(languages.iter().filter_map(Value::as_str));
    } else if let Some(tracks) = info["audioTracks"].as_array() {
        for code in tracks.iter().filter_map(|t| t["language"].as_str()) {
            if !code.is_empty() && !codes.contains(&code) {
                codes.push(code);
            }
        }
    }
    let languages = codes
        .iter()
        .map(|code| language_name(code))
        .collect::<Vec<_>>();
    let tags = codes.join("/").to_uppercase();
    let summary = join(
        &[
            &resolution,
            source,
            codec,
            audio.as_deref().unwrap_or_default(),
            &tags,
        ],
        " · ",
    );
    let video = join(&[&resolution, codec], " ");
    file["source"] = json!((!source.is_empty()).then_some(source));
    file["video"] = json!(video);
    file["audio"] = json!(audio);
    file["languages"] = json!((!languages.is_empty()).then(|| languages.join(", ")));
    file["summary"] = json!(summary);
}

fn audio_codec(info: &Value) -> &str {
    let codec = info["audioCodec"].as_str().unwrap_or_default();
    let profile = info["audioProfile"]
        .as_str()
        .unwrap_or_default()
        .to_lowercase();
    let base = match codec.to_lowercase().as_str() {
        "truehd" | "mlp" => "TrueHD",
        "eac3" => "EAC3",
        "ac3" => "AC3",
        "dts" | "dca" => "DTS",
        "aac" | "aac_latm" => "AAC",
        "flac" | "alac" => "FLAC",
        "mp3" | "mp2" => "MP3",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        key if key.starts_with("pcm_") => "PCM",
        _ => return codec,
    };
    if profile.contains("atmos") {
        return "Atmos";
    }
    match base {
        "DTS" if profile.contains("dts-x") || profile.contains("dts:x") => "DTS-X",
        "DTS" if profile.contains("ma") => "DTS-HD MA",
        "DTS" if profile.contains("hd") => "DTS-HD",
        _ => base,
    }
}

fn language_name(code: &str) -> String {
    match code {
        "en" => "English",
        "de" => "German",
        "fr" => "French",
        "es" => "Spanish",
        "it" => "Italian",
        "pt" => "Portuguese",
        "nl" => "Dutch",
        "da" => "Danish",
        "sv" => "Swedish",
        "no" => "Norwegian",
        "fi" => "Finnish",
        "is" => "Icelandic",
        "pl" => "Polish",
        "cs" => "Czech",
        "sk" => "Slovak",
        "hu" => "Hungarian",
        "ro" => "Romanian",
        "el" => "Greek",
        "tr" => "Turkish",
        "ru" => "Russian",
        "uk" => "Ukrainian",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" => "Chinese",
        "hi" => "Hindi",
        "ta" => "Tamil",
        "te" => "Telugu",
        "ar" => "Arabic",
        "he" => "Hebrew",
        "th" => "Thai",
        _ => return code.to_uppercase(),
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_real_dimensions_and_distinct_track_languages() {
        let mut file = json!({"quality": "WEB-DL-720p", "mediaInfo": {
            "width": 1920, "height": 800, "codec": "hevc",
            "audioCodec": "dts", "audioProfile": "DTS-HD MA", "audioChannels": 6,
            "audioTracks": [{"language":"de"},{"language":"de"},{"language":"en"}]
        }});
        describe(&mut file);
        assert_eq!(
            file["summary"],
            "1920 × 800 · WEB-DL · hevc · DTS-HD MA 5.1 · DE/EN"
        );
        assert_eq!(file["languages"], "German, English");
    }

    #[test]
    fn unprobed_file_only_claims_filename_resolution() {
        let mut file = json!({"quality":"2160p BluRay", "mediaInfo":null});
        describe(&mut file);
        assert_eq!(file["summary"], "2160p (filename) · BluRay");
        assert_eq!(file["audio"], Value::Null);
    }
}
