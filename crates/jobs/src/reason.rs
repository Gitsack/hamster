//! Turns what a download client says about a job into one safe, readable line.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const LONGEST: usize = 300;

fn pattern(raw: &str) -> Regex {
    Regex::new(raw).expect("valid pattern")
}

/// Client texts can quote an indexer or tracker address, which carries API keys and
/// passkeys. Drop every address, anything that looks like a credential and the
/// client's own secrets before the text is stored.
pub(crate) fn clean(raw: &str, settings: &Value) -> Option<String> {
    static HELP: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\s+-\s+https?://\S+\s*$"));
    static URL: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)\b(?:[a-z][a-z0-9+.-]*://|magnet:)\S+"));
    static TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"</?[A-Za-z][^>]*>"));
    static PAIR: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)\b(api_?key|[a-z_]*pass(?:key|word|wd)?|auth(?:key|orization)?|token|secret|user(?:name)?)\s*[=:]\s*(?:(?:basic|bearer)\s+)?\S+",
        )
    });
    static HEX: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\b[0-9a-f]{32,}\b"));
    let mut text = raw.to_owned();
    for key in ["password", "apiKey"] {
        if let Some(secret) = settings[key].as_str().filter(|s| s.len() > 3) {
            text = text.replace(secret, "[hidden]");
        }
    }
    let text = TAG.replace_all(&text, " ");
    let text = HELP.replace(&text, "");
    let text = URL.replace_all(&text, "[address hidden]");
    let text = PAIR.replace_all(&text, "$1=[hidden]");
    let text = HEX.replace_all(&text, "[hidden]");
    let text = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() > LONGEST {
        return Some(text.chars().take(LONGEST - 1).chain(['…']).collect());
    }
    (!text.is_empty()).then_some(text)
}

pub(crate) fn label(kind: &str) -> &'static str {
    match kind {
        "sabnzbd" => "SABnzbd",
        "nzbget" => "NZBGet",
        "transmission" => "Transmission",
        "deluge" => "Deluge",
        "qbittorrent" => "qBittorrent",
        _ => "The download client",
    }
}

pub(crate) fn fallback(kind: &str) -> String {
    format!(
        "{} marked this download as failed without giving a reason.",
        label(kind)
    )
}

/// NZBGet has status codes instead of messages. The wording feeds the severity
/// rules in classified.sql, so keep the two in step.
pub(crate) fn nzbget(status: &str) -> Option<String> {
    Some(
        match status {
            "FAILURE/PAR" => "Repair failed. The download is damaged.",
            "FAILURE/UNPACK" => "Unpack failed. The archive is damaged or incomplete.",
            "FAILURE/HEALTH" | "DELETED/HEALTH" => "Too many missing articles to finish.",
            "FAILURE/MOVE" => "NZBGet could not move the files to their destination folder.",
            "FAILURE/SCRIPT" => "An NZBGet post-processing script failed.",
            "FAILURE/DISK" | "WARNING/SPACE" => "NZBGet ran out of disk space.",
            "FAILURE/FETCH" => "Fetch failed. NZBGet could not load the NZB file.",
            "FAILURE/BAD" | "DELETED/BAD" => "Marked as bad in NZBGet.",
            "WARNING/PASSWORD" => "The archive requires a password.",
            "WARNING/DAMAGED" | "WARNING/REPAIRABLE" => {
                "The download is damaged and was not repaired."
            }
            "DELETED/DUPE" | "DELETED/COPY" => "NZBGet skipped this download as a duplicate.",
            "DELETED/MANUAL" => "Removed in NZBGet.",
            _ => {
                let code = status.split_once('/')?.1;
                return code
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c == b'_')
                    .then(|| format!("NZBGet reported the failure code {code}."));
            }
        }
        .into(),
    )
}

/// "2 hours", "1 day", "45 minutes".
pub(crate) fn duration(seconds: i64) -> String {
    let minutes = seconds.max(60) / 60;
    let (n, unit) = match minutes {
        0..120 if minutes != 60 => (minutes, "minute"),
        0..2880 if minutes != 1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_the_reason_and_drops_credentials() {
        let settings = json!({"password":"hunter22","apiKey":"client-key"});
        for (raw, expected) in [
            (
                "Aborted, cannot be completed - https://sabnzbd.org/not-complete",
                "Aborted, cannot be completed",
            ),
            (
                "Unpacking failed, archive requires a password",
                "Unpacking failed, archive requires a password",
            ),
            (
                "URL Fetching failed; https://idx.example/api?t=get&apikey=abc123 Unauthorized",
                "URL Fetching failed; [address hidden] Unauthorized",
            ),
            (
                "Tracker gave HTTP response code 403 for http://t.example/9f8e7d/announce",
                "Tracker gave HTTP response code 403 for [address hidden]",
            ),
            (
                "bad login hunter22 passkey=9f8e Authorization: Basic YTpi",
                "bad login [hidden] passkey=[hidden] Authorization=[hidden]",
            ),
            (
                "<b>Repair failed</b>,\n not enough  repair blocks",
                "Repair failed , not enough repair blocks",
            ),
            (
                "unknown hash 0123456789abcdef0123456789ABCDEF",
                "unknown hash [hidden]",
            ),
        ] {
            assert_eq!(clean(raw, &settings).as_deref(), Some(expected));
        }
        assert_eq!(clean(" \n\t", &settings), None);
        let long = clean(&"é".repeat(900), &settings).unwrap();
        assert_eq!(long.chars().count(), 300);
    }

    #[test]
    fn durations_read_naturally() {
        for (seconds, text) in [
            (0, "1 minute"),
            (2700, "45 minutes"),
            (3600, "1 hour"),
            (7260, "2 hours"),
            (86400, "1 day"),
            (259200, "3 days"),
        ] {
            assert_eq!(duration(seconds), text);
        }
    }
}
