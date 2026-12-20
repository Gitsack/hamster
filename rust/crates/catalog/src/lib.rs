pub mod media;
use serde_json::{Value, json};

// Some older imports stored serialized JSON inside a JSON string.
pub fn decode_legacy(value: &mut Value) {
    if let Some(text) = value.as_str() {
        *value = serde_json::from_str(text).unwrap_or_default();
    }
}

pub fn normalize(item: &mut Value, omit_if_null: &[&str]) {
    if let Some(object) = item.as_object_mut() {
        object.retain(|key, value| !value.is_null() || !omit_if_null.contains(&key.as_str()));
    }
    let genres = &mut item["genres"];
    match genres {
        Value::Array(_) => (),
        Value::String(raw) if !raw.is_empty() => {
            *genres = match serde_json::from_str(raw) {
                Ok(list @ Value::Array(_)) => list,
                Ok(_) => json!([raw]),
                Err(_) => json!(raw.split(',').map(str::trim).collect::<Vec<_>>()),
            };
        }
        _ => *genres = json!([]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_legacy_genres_without_dropping_nullable_fields() {
        for raw in [
            json!(["Drama", "Sci-Fi"]),
            json!("[\"Drama\",\"Sci-Fi\"]"),
            json!("Drama, Sci-Fi"),
        ] {
            let mut item = json!({"genres": raw, "qualityProfile": null, "year": null});
            normalize(&mut item, &["qualityProfile"]);
            assert_eq!(item, json!({"genres":["Drama","Sci-Fi"], "year":null}));
        }
        let mut item = json!({"genres":null});
        normalize(&mut item, &[]);
        assert_eq!(item["genres"], json!([]));
    }

    #[test]
    fn metadata_accepts_both_pg_json_and_double_encoded_values() {
        let expected = json!({"width":1920});
        for mut info in [expected.clone(), json!(expected.to_string())] {
            decode_legacy(&mut info);
            assert_eq!(info, expected);
        }
        let mut invalid = json!("legacy incomplete JSON");
        decode_legacy(&mut invalid);
        assert!(invalid.is_null());
    }
}
