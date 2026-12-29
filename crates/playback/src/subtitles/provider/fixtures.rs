//! A provider that reads a folder instead of the internet, for tests and
//! development. Debug builds offer it when `HAMSTER_SUBTITLE_FIXTURES` names a
//! folder with `found.json`, `quota.json` and one `ID.srt` per result.
use super::*;
use std::path::PathBuf;

pub struct Fixtures {
    pub folder: PathBuf,
    pub key: String,
}

pub fn service() -> Option<Service> {
    std::env::var_os("HAMSTER_SUBTITLE_FIXTURES").filter(|v| !v.is_empty())?;
    Some(Service {
        id: "fixtures",
        name: "Test subtitles",
        fields: &[
            Field {
                name: "username",
                label: "Username",
                secret: false,
            },
            Field {
                name: "apiKey",
                label: "API key",
                secret: true,
            },
        ],
        open: |credentials| {
            Box::new(Fixtures {
                folder: std::env::var_os("HAMSTER_SUBTITLE_FIXTURES")
                    .unwrap_or_default()
                    .into(),
                key: credentials.get("apiKey").cloned().unwrap_or_default(),
            })
        },
    })
}

impl Fixtures {
    fn read<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, Refusal> {
        if self.key == "wrong" {
            return Err(Refusal::Credentials);
        }
        let bytes = std::fs::read(self.folder.join(name)).map_err(|_| Refusal::Offline)?;
        serde_json::from_slice(&bytes).map_err(|_| Refusal::Invalid)
    }
}

impl Provider for Fixtures {
    fn search<'a>(&'a self, wanted: &'a Wanted) -> Answer<'a, Vec<Found>> {
        Box::pin(async move {
            let mut found: Vec<Found> = self.read("found.json")?;
            found.retain(|f| wanted.languages.contains(&language::code(&f.language)));
            Ok(found)
        })
    }
    fn download<'a>(&'a self, id: &'a str) -> Answer<'a, (Vec<u8>, Option<Quota>)> {
        Box::pin(async move {
            let mut quota: Quota = self.read("quota.json")?;
            let left = quota.remaining.unwrap_or(0);
            if left == 0 {
                return Err(Refusal::Quota(quota.resets_at));
            }
            if !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(Refusal::Invalid);
            }
            let bytes =
                std::fs::read(self.folder.join(format!("{id}.srt"))).map_err(|_| Refusal::Gone)?;
            quota.remaining = Some(left - 1);
            std::fs::write(self.folder.join("quota.json"), json!(quota).to_string())
                .map_err(|_| Refusal::Offline)?;
            Ok((bytes, Some(quota)))
        })
    }
    fn quota(&self) -> Answer<'_, Option<Quota>> {
        Box::pin(async move { self.read("quota.json").map(Some) })
    }
}
