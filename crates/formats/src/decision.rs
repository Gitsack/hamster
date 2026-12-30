//! Says in one sentence why Best match chose a release over the next one.
use serde_json::Value;

fn number(row: &Value, key: &str) -> i64 {
    row["points"][key].as_i64().unwrap_or_default()
}
/// The format with the most points in the direction of `sign` that only the first list has.
fn only<'a>(of: &'a Value, other: &Value, sign: i64) -> Option<(&'a str, i64)> {
    let has = |name: &Value| {
        other["customFormats"]
            .as_array()
            .is_some_and(|list| list.iter().any(|f| f["name"] == *name))
    };
    of["customFormats"]
        .as_array()?
        .iter()
        .filter(|f| !has(&f["name"]))
        .filter_map(|f| Some((f["name"].as_str()?, f["score"].as_i64()?)))
        .filter(|(_, points)| points * sign > 0)
        .max_by_key(|(_, points)| points * sign)
}
/// The custom format that did most for the lead: one only the winner has, or one it avoids.
fn format(winner: &Value, next: &Value) -> Option<String> {
    let (good, bad) = (only(winner, next, 1), only(next, winner, -1));
    match (good, bad) {
        (Some((_, up)), Some((name, down))) if -down > up => Some((name, down)),
        (None, bad) => bad,
        _ => None,
    }
    .map(|(name, points)| format!("The next best has the less wanted format {name} ({points:+})."))
    .or_else(|| good.map(|(name, points)| format!("Preferred format {name} ({points:+}).")))
}

/// Names the part of the score with the biggest lead over `next`, the runner-up. Both rows come
/// from the same search, so their `points` add up to their scores.
pub fn decision(winner: &Value, next: Option<&Value>, profile: &str) -> String {
    let Some(next) = next else {
        return "The only release that qualifies.".into();
    };
    let score = |row: &Value| row["score"].as_i64().unwrap_or_default();
    if score(winner) <= score(next) {
        return "Same score as the next best. It was listed first, or its indexer has the higher priority.".into();
    }
    let lead = |key: &str| number(winner, key) - number(next, key);
    let known = [
        "quality", "source", "bitrate", "formats", "audio", "language",
    ];
    let other = score(winner) - score(next) - known.iter().map(|key| lead(key)).sum::<i64>();
    let (mut key, mut most) = ("other", other);
    for part in known {
        // On a tie the more general preference is the better explanation.
        if lead(part) > most || (lead(part) == most && key == "other") {
            (key, most) = (part, lead(part))
        }
    }
    let quality = |row: &Value| row["quality"]["name"].as_str().map(str::to_owned);
    let mut text = match key {
        "quality" => match (quality(winner), quality(next)) {
            (Some(ours), Some(theirs)) => format!("{ours} ranks above {theirs} in {profile}."),
            _ => format!("Its quality ranks higher in {profile}."),
        },
        "source" => "It names its source. The next best does not.".into(),
        "bitrate" if winner["bitrate"]["low"] == true => {
            "Its estimated bitrate is low too, but closer to the usual than that of the next best."
                .into()
        }
        "bitrate" => "The next best has a low estimated bitrate.".into(),
        "formats" => {
            format(winner, next).unwrap_or_else(|| "Its custom formats score higher.".into())
        }
        "audio" => "Better audio than the next best.".into(),
        "language" => format!("Its audio languages fit {profile} better."),
        _ => "Its name states better details than the next best, such as HDR or a repack.".into(),
    };
    if lead("bitrate") < 0 {
        text.push_str(" That outweighs its low estimated bitrate.")
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitrate::{Footage, judge};
    use crate::evaluate_release;
    use serde_json::json;

    fn row(rest: &str, mbps: f64) -> Value {
        let items: Vec<_> = [1, 2, 4, 5, 7]
            .map(|id| json!({"id":id,"allowed":true}))
            .into();
        let rule = |value: &str| json!([{"name":"r","implementation":"contains","value":value,"required":true}]);
        let formats = [
            json!({"id":"a","name":"Prefer WEB-DL","score":200,"specifications":rule("web-dl")}),
            json!({"id":"b","name":"Dub","score":-30,"specifications":rule("dub")}),
        ];
        let profile = json!({"items":items,"requirements":{"preferredAudioLanguages":["en"]}});
        let bytes = (mbps * 900e6) as u64;
        let name = format!("North.Harbor.2026.{rest}-GRP");
        let mut row = evaluate_release(&name, "movies", bytes, &profile, &formats);
        let film = Footage {
            minutes: Some(120),
            animated: false,
        };
        judge(&mut row, bytes, film);
        row
    }

    #[test]
    fn names_the_preference_that_decided() {
        const LOW: &str = " That outweighs its low estimated bitrate.";
        for (winner, next, reason, outweighs) in [
            (
                ("2160p.WEB-DL.x265", 3.),
                ("1080p.WEB-DL.x264", 8.),
                "Web 2160p ranks above Web 1080p in Good.",
                true,
            ),
            (
                ("2160p.WEBRip.x265", 16.),
                ("1080p.WEB-DL.x264", 8.),
                "Web 2160p ranks above Web 1080p in Good.",
                false,
            ),
            (
                ("1080p.WEB-DL.x264", 4.),
                ("1080p.WEBRip.x264", 8.),
                "Preferred format Prefer WEB-DL (+200).",
                true,
            ),
            (
                ("1080p.WEBRip.x264", 8.),
                ("1080p.WEBRip.DUB.x264", 8.),
                "The next best has the less wanted format Dub (-30).",
                false,
            ),
            (
                ("1080p.WEBRip.x264", 8.),
                ("1080p.WEB-DL.x264", 1.5),
                "The next best has a low estimated bitrate.",
                false,
            ),
            (
                ("1080p.WEBRip.x264", 3.),
                ("1080p.WEBRip.x264", 1.),
                "Its estimated bitrate is low too, but closer to the usual than that of the next best.",
                false,
            ),
            (
                ("1080p.WEBRip.x264", 1.5),
                ("1080p.x264", 8.),
                "It names its source. The next best does not.",
                true,
            ),
            (
                ("1080p.WEB-DL.DDP5.1.Atmos.x264", 4.9),
                ("1080p.WEB-DL.AAC2.0.x264", 5.1),
                "Better audio than the next best.",
                true,
            ),
            (
                ("1080p.WEBRip.English.x264", 8.),
                ("1080p.WEBRip.x264", 8.),
                "Its audio languages fit Good better.",
                false,
            ),
            (
                ("1080p.WEBRip.PROPER.x264", 8.),
                ("1080p.WEBRip.x264", 8.),
                "Its name states better details than the next best, such as HDR or a repack.",
                false,
            ),
        ] {
            let (a, b) = (row(winner.0, winner.1), row(next.0, next.1));
            assert!(a["score"].as_i64() > b["score"].as_i64(), "{a}\n{b}");
            let expected = format!("{reason}{}", if outweighs { LOW } else { "" });
            assert_eq!(decision(&a, Some(&b), "Good"), expected);
        }
        let one = row("1080p.WEB-DL.x264", 1.);
        assert_eq!(
            decision(&one, None, "Good"),
            "The only release that qualifies."
        );
        assert!(decision(&one, Some(&one), "Good").starts_with("Same score"));
    }
}
