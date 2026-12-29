use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hamster_jobs::client::Remote;
use reqwest::multipart::{Form, Part};

pub fn supports(kind: &str, torrent: bool) -> bool {
    matches!(
        (kind, torrent),
        ("sabnzbd" | "nzbget", false) | ("transmission" | "deluge" | "qbittorrent", true)
    )
}

/// `again` repeats a release whose job failed in this client. The caller has made sure that
/// no copy of it is running or finished there.
pub async fn send(
    kind: &str,
    s: Value,
    data: Vec<u8>,
    title: &str,
    again: bool,
) -> Result<String, ()> {
    let mut remote = Remote::new(kind, &s).map_err(|_| ())?;
    remote.login().await.map_err(|_| ())?;
    let cat = s["category"].as_str().unwrap_or_default();
    let paused = s["addPaused"] == true;
    let filename: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " .-_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    let name = filename.trim_matches([' ', '.']);
    let name = if name.is_empty() { "release" } else { name };
    let id = match kind {
        "sabnzbd" => {
            let form = Form::new()
                .text("mode", "addfile")
                .text("output", "json")
                .text("apikey", s["apiKey"].as_str().ok_or(())?.to_owned())
                .text("cat", cat.to_owned())
                .part(
                    "nzbfile",
                    Part::bytes(data).file_name(format!("{name}.nzb")),
                );
            let body = provider::read(
                remote
                    .http
                    .post(format!("{}/api", remote.base))
                    .multipart(form),
                65536,
            )
            .await?;
            let result: Value = serde_json::from_slice(&body).map_err(|_| ())?;
            if result["status"] != true {
                return Err(());
            }
            result["nzo_ids"][0].as_str().ok_or(())?.to_owned()
        }
        "nzbget" => {
            let result = remote
                .rpc(
                    "append",
                    json!([
                        format!("{name}.nzb"),
                        STANDARD.encode(data),
                        cat,
                        0,
                        false,
                        paused,
                        "",
                        0,
                        // Otherwise NZBGet skips content that is in its history, failed or not.
                        if again { "FORCE" } else { "SCORE" },
                        []
                    ]),
                )
                .await
                .map_err(|_| ())?;
            result.as_i64().filter(|n| *n > 0).ok_or(())?.to_string()
        }
        "transmission" => {
            let mut args = json!({"metainfo":STANDARD.encode(data),"paused":paused});
            if let Some(dir) = s["downloadDirectory"].as_str().filter(|v| !v.is_empty()) {
                args["download-dir"] = json!(dir)
            }
            let result = remote.rpc("torrent-add", args).await.map_err(|_| ())?;
            result["torrent-added"]["hashString"]
                .as_str()
                .ok_or(())?
                .to_owned()
        }
        "deluge" => {
            let mut options = json!({"add_paused":paused});
            if let Some(dir) = s["downloadDirectory"].as_str().filter(|v| !v.is_empty()) {
                options["download_location"] = json!(dir)
            }
            remote
                .rpc(
                    "core.add_torrent_file",
                    json!([format!("{name}.torrent"), STANDARD.encode(data), options]),
                )
                .await
                .map_err(|_| ())?
                .as_str()
                .ok_or(())?
                .to_owned()
        }
        "qbittorrent" => qbit(&remote, data, cat, paused, s["downloadDirectory"].as_str()).await?,
        _ => return Err(()),
    };
    if id.is_empty() || id.len() > 255 {
        return Err(());
    }
    Ok(id)
}

// qBittorrent's add response does not return the hash. Use a unique tag
// rather than guessing by title or taking the latest item in another queue.
async fn qbit(
    remote: &Remote,
    data: Vec<u8>,
    cat: &str,
    paused: bool,
    dir: Option<&str>,
) -> Result<String, ()> {
    let tag = format!("hamster-{}", Uuid::new_v4());
    let prefix = format!("{}/api/v2/torrents", remote.base);
    let mut form = Form::new()
        .part("torrents", Part::bytes(data).file_name("release.torrent"))
        .text("category", cat.to_owned())
        .text("tags", tag.clone())
        .text("paused", paused.to_string())
        .text("stopped", paused.to_string());
    if let Some(dir) = dir.filter(|v| !v.is_empty()) {
        form = form.text("savepath", dir.to_owned())
    }
    let body = provider::read(
        remote
            .http
            .post(format!("{prefix}/add"))
            .header("Cookie", &remote.cookie)
            .multipart(form),
        65536,
    )
    .await?;
    // Since 5.2 the answer is JSON with counts instead of "Ok.".
    let added = serde_json::from_slice::<Value>(&body)
        .is_ok_and(|v| v["success_count"].as_u64() == Some(1));
    if !added && !body.starts_with(b"Ok.") {
        return Err(());
    }
    let mut hash = None;
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let req = remote
            .http
            .get(format!("{prefix}/info"))
            .header("Cookie", &remote.cookie)
            .query(&[("tag", &tag)]);
        let Ok(body) = provider::read(req, 262144).await else {
            break;
        };
        let Ok(rows) = serde_json::from_slice::<Vec<Value>>(&body) else {
            break;
        };
        if let [row] = rows.as_slice()
            && row["tags"]
                .as_str()
                .is_some_and(|tags| tags.split(',').any(|v| v.trim() == tag))
        {
            hash = row["hash"].as_str().map(str::to_owned);
            break;
        }
    }
    let cleanup = remote
        .http
        .post(format!("{prefix}/deleteTags"))
        .header("Cookie", &remote.cookie)
        .form(&[("tags", tag)]);
    let _ = provider::read(cleanup, 65536).await;
    hash.ok_or(())
}
