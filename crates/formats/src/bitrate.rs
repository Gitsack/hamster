//! Estimates the bitrate of a release from its size and the runtime in the library.
//!
//! The estimate only ranks and explains. It never rejects a release: the runtime can be that of
//! another cut, and a good encoder needs less than a poor one.
use serde_json::{Value, json};

/// What the library knows about the film or episode.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Footage {
    pub minutes: Option<i32>,
    pub animated: bool,
}

/// The lowest usual bitrate in Mbps for H.264 and filmed material.
fn usual(resolution: &str) -> Option<f64> {
    Some(match resolution {
        "2160p" => 15.,
        "1080p" => 5.,
        "720p" => 2.5,
        "480p" => 1.,
        _ => return None,
    })
}
/// Bitrate for the same picture, compared to H.264.
fn efficiency(codec: Option<&str>) -> f64 {
    match codec {
        Some("x264") => 1.,
        Some("XviD") => 1.5,
        Some("VP9") => 0.7,
        Some("AV1") => 0.5,
        // Without a codec, assume an efficient one instead of warning about nothing.
        _ => 0.65,
    }
}
const ANIMATED: f64 = 0.6;
/// Points for a release with no bitrate at all. Half the usual bitrate costs half of them.
const MOST: f64 = 400.;
/// The most a release loses for its bitrate and a missing source together, so that it keeps its
/// place in the order of the profile.
const TOGETHER: i64 = 650;

fn mbps(value: f64) -> f64 {
    (value * 10.).round() / 10.
}

/// Adds `bitrate` to a scored video release and ranks it lower when it is unusually small for
/// its runtime, resolution and codec. `bytes` is 0 when the size is unknown.
pub fn judge(row: &mut Value, bytes: u64, footage: Footage) {
    let q = row["quality"].clone();
    // DVD releases rarely state a resolution.
    let resolution = q["resolution"]
        .as_str()
        .or((q["source"] == "DVD").then_some("480p"));
    let codec = q["codec"].as_str();
    let missing = if bytes == 0 {
        Some("size")
    } else if footage.minutes.is_none_or(|m| m < 1) {
        Some("runtime")
    } else {
        None
    };
    if let Some(missing) = missing {
        row["bitrate"] = json!({"missing":missing});
        return;
    }
    let seconds = f64::from(footage.minutes.unwrap_or(1)) * 60.;
    let actual = bytes as f64 * 8. / seconds / 1e6;
    row["bitrate"] = json!({"mbps":mbps(actual)});
    let Some((resolution, usual)) = resolution.and_then(|r| Some((r, usual(r)?))) else {
        return;
    };
    let expected = usual * efficiency(codec) * if footage.animated { ANIMATED } else { 1. };
    if actual >= expected {
        return;
    }
    let kind = [
        Some(resolution),
        codec,
        footage.animated.then_some("animation"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    // Just below the limit, both numbers would round to the same.
    let shown = mbps(actual).min(mbps(mbps(expected) - 0.1)).max(0.);
    let mut note = format!(
        "Low estimated bitrate: about {shown:.1} Mbps. {kind} usually has at least {:.1} Mbps.",
        mbps(expected)
    );
    if codec.is_none() {
        note.push_str(" The codec is not stated.")
    }
    row["bitrate"]["mbps"] = json!(shown);
    row["bitrate"]["low"] = json!(true);
    row["bitrate"]["usual"] = json!(mbps(expected));
    if let Some(notes) = row["notes"].as_array_mut() {
        notes.push(json!(note))
    }
    let shortfall = 1. - actual / expected;
    let source = -row["points"]["source"].as_i64().unwrap_or_default();
    let penalty = ((MOST * shortfall).round() as i64).min(TOGETHER - source);
    row["points"]["bitrate"] = json!(-penalty);
    row["score"] = json!(row["score"].as_i64().unwrap_or_default() - penalty);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluate_release;

    const FILM: Footage = Footage {
        minutes: Some(120),
        animated: false,
    };
    fn check(rest: &str, mb: u64, footage: Footage) -> Value {
        let items: Vec<_> = [1, 2, 4, 5, 7]
            .map(|id| json!({"id":id,"allowed":true}))
            .into();
        let name = format!("North.Harbor.2026.{rest}-GRP");
        let bytes = mb * 1_000_000;
        let mut row = evaluate_release(&name, "movies", bytes, &json!({"items":items}), &[]);
        judge(&mut row, bytes, footage);
        row
    }
    fn low(rest: &str, mb: u64, footage: Footage) -> bool {
        check(rest, mb, footage)["bitrate"]["low"] == true
    }

    #[test]
    fn codecs_and_animation_need_different_bitrates() {
        // 3,600 MB in two hours are 4 Mbps.
        assert!(low("1080p.WEB-DL.H.264", 3600, FILM));
        assert!(!low("1080p.WEB-DL.H.265", 3600, FILM));
        assert!(!low("1080p.WEB-DL.AV1", 2400, FILM));
        assert!(low("1080p.WEB-DL.H.265", 2400, FILM));
        assert!(low("2160p.WEB-DL.H.265", 3600, FILM));
        assert!(!low("720p.WEB-DL.H.264", 3600, FILM));
        assert!(low("DVDRip.XviD", 700, FILM));
        let cartoon = Footage {
            animated: true,
            ..FILM
        };
        assert!(!low("1080p.WEB-DL.H.264", 3600, cartoon));
        assert!(low("1080p.WEB-DL.H.264", 2400, cartoon));
        // An unknown codec gets the benefit of the doubt.
        assert!(!low("1080p.WEB-DL", 3600, FILM));
        let row = check("1080p.WEB-DL", 1800, FILM);
        assert_eq!(
            row["notes"],
            json!([
                "Low estimated bitrate: about 2.0 Mbps. 1080p usually has at least 3.3 Mbps. The codec is not stated."
            ])
        );
        let row = check("1080p.WEB-DL.H.264", 2400, cartoon);
        assert_eq!(
            row["notes"],
            json!([
                "Low estimated bitrate: about 2.7 Mbps. 1080p x264 animation usually has at least 3.0 Mbps."
            ])
        );
    }

    #[test]
    fn missing_facts_change_nothing() {
        let plain = |mb: u64| {
            let mut row = check("1080p.WEB-DL.H.264", mb, FILM);
            row["score"].take().as_i64().unwrap()
        };
        let full = plain(8000);
        for (mb, minutes, missing) in [
            (0, Some(120), "size"),
            (900, None, "runtime"),
            (900, Some(0), "runtime"),
        ] {
            let row = check(
                "1080p.WEB-DL.H.264",
                mb,
                Footage {
                    minutes,
                    animated: false,
                },
            );
            assert_eq!(row["bitrate"], json!({"missing":missing}));
            assert_eq!((&row["score"], &row["notes"]), (&json!(full), &json!([])));
        }
        // More than enough earns nothing, so size alone never wins.
        assert_eq!(plain(8000), plain(20000));
    }

    #[test]
    fn the_deduction_grows_evenly_below_the_limit() {
        // At 120 minutes, 5 Mbps are 4,500 MB.
        let cost = |rest: &str, mb| {
            let row = check(rest, mb, FILM);
            let points: i64 = [
                "quality", "source", "bitrate", "audio", "language", "formats",
            ]
            .iter()
            .map(|key| row["points"][key].as_i64().unwrap_or_default())
            .sum();
            assert_eq!(row["score"], points, "nothing is left out: {row}");
            -row["points"]["bitrate"].as_i64().unwrap_or_default()
        };
        for (mb, points) in [
            (9000, 0),
            (4501, 0),
            (4500, 0),
            (4489, 1),
            (4050, 40),
            (3375, 100),
            (2250, 200),
            (1125, 300),
            (1, 400),
        ] {
            assert_eq!(cost("1080p.WEB-DL.H.264", mb), points, "{mb} MB");
        }
        let near = check("1080p.WEB-DL.H.264", 4499, FILM);
        assert_eq!(near["bitrate"], json!({"mbps":4.9,"low":true,"usual":5.0}));
        assert!(!low("1080p.WEB-DL.H.264", 4500, FILM));
        // A missing source already costs 400, so 250 are left.
        for (mb, points) in [(3375, 100), (1700, 249), (1600, 250), (1, 250)] {
            assert_eq!(cost("1080p.H.264", mb), points, "{mb} MB without a source");
        }
    }

    #[test]
    fn a_low_estimate_ranks_lower_but_keeps_the_quality_and_the_verdict() {
        let score = |rest: &str, mb| check(rest, mb, FILM)["score"].as_i64().unwrap();
        assert!(score("1080p.WEB-DL.H.264", 1000) < score("1080p.WEB-DL.H.264", 3600));
        assert!(score("1080p.WEB-DL.H.264", 3600) < score("1080p.WEB-DL.H.264", 5000));
        // The worst case is still above the next quality of the profile.
        let worst = check("2160p", 100, FILM);
        assert_eq!(worst["accepted"], true);
        assert!(
            worst["score"].as_i64().unwrap() > score("1080p.WEB-DL.Atmos.TrueHD.7.1.H.264", 8000)
        );
    }
}
