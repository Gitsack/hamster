use super::*;
use reqwest::{
    Client, RequestBuilder, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use std::time::Duration;

fn http() -> Result<Client, ()> {
    Client::builder()
        .no_proxy()
        .user_agent("Hamster/2")
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| ())
}
pub(super) fn host(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 255
            && (s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
                || s.parse::<std::net::Ipv6Addr>().is_ok())
    })
}
pub(super) fn url(raw: &str) -> Result<Url, ()> {
    let url = Url::parse(raw).map_err(|_| ())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
        || url.fragment().is_some()
    {
        return Err(());
    }
    Ok(url)
}
pub(super) fn headers(value: &Value) -> Result<HeaderMap, ()> {
    let mut result = HeaderMap::new();
    if value.is_null() {
        return Ok(result);
    }
    let entries = value.as_object().filter(|v| v.len() <= 64).ok_or(())?;
    for (name, value) in entries {
        let key = HeaderName::from_bytes(name.as_bytes()).map_err(|_| ())?;
        if matches!(
            key.as_str(),
            "host"
                | "connection"
                | "content-length"
                | "transfer-encoding"
                | "upgrade"
                | "proxy-authorization"
                | "proxy-connection"
                | "te"
                | "trailer"
        ) {
            return Err(());
        }
        let mut v = HeaderValue::from_str(value.as_str().ok_or(())?).map_err(|_| ())?;
        v.set_sensitive(true);
        result.insert(key, v);
    }
    Ok(result)
}
fn required<'a>(s: &'a Value, k: &str) -> Result<&'a str, ()> {
    s[k].as_str().filter(|v| !v.is_empty()).ok_or(())
}

pub(super) fn notification(kind: &str, s: &Value, msg: &str) -> Result<RequestBuilder, ()> {
    let client = http()?;
    let get = |key| required(s, key);
    Ok(match kind {
        "discord" | "slack" => {
            let mut payload = if kind == "discord" {
                json!({"content":msg,"allowed_mentions":{"parse":[]}})
            } else {
                json!({"text":msg,"mrkdwn":false})
            };
            for (key, field) in [
                ("username", "username"),
                ("channel", "channel"),
                ("avatarUrl", "avatar_url"),
                ("iconUrl", "icon_url"),
            ] {
                if let Some(value) = s[key].as_str() {
                    payload[field] = json!(value)
                }
            }
            client.post(url(get("webhookUrl")?)?).json(&payload)
        }
        "gotify" => {
            let mut base = url(get("serverUrl")?)?;
            base.path_segments_mut()?.pop_if_empty().push("message");
            client.post(base).header("X-Gotify-Key",get("appToken")?).json(&json!({"title":"Hamster","message":msg,"priority":s["priority"].as_i64().unwrap_or(5)}))
        }
        "ntfy" => {
            let mut base = url(s["serverUrl"].as_str().unwrap_or("https://ntfy.sh"))?;
            let topic = get("topic")?;
            if !topic
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            {
                return Err(());
            }
            base.path_segments_mut()?.pop_if_empty().push(topic);
            let mut req = client
                .post(base)
                .header("Title", "Hamster")
                .body(msg.to_owned());
            if let Some(priority) = s["priority"].as_i64() {
                req = req.header("Priority", priority.to_string())
            }
            if let Some(name) = s["username"].as_str() {
                req = req.basic_auth(name, s["password"].as_str())
            }
            req
        }
        "telegram" => {
            let mut api = url("https://api.telegram.org")?;
            api.path_segments_mut()?
                .push(&format!("bot{}", get("botToken")?))
                .push("sendMessage");
            client
                .post(api)
                .json(&json!({"chat_id":get("chatId")?,"text":msg}))
        }
        "pushover" => client
            .post("https://api.pushover.net/1/messages.json")
            .form(&[
                ("token", get("apiToken")?),
                ("user", get("userKey")?),
                ("message", msg),
            ]),
        _ => return Err(()),
    })
}

pub(super) async fn dispatch(
    kind: Kind,
    row: &Value,
    event: &str,
    data: &Value,
) -> Result<StatusCode, ()> {
    let req = if kind == Notification {
        notification(
            required(row, "type")?,
            &row["settings"],
            &[
                "Hamster",
                event,
                data["title"].as_str().unwrap_or("Library"),
            ]
            .into_iter()
            .chain(data["detail"].as_str())
            .collect::<Vec<_>>()
            .join(" · "),
        )?
    } else {
        let method = match row["method"].as_str() {
            Some("POST") => reqwest::Method::POST,
            Some("GET") => reqwest::Method::GET,
            Some("PUT") => reqwest::Method::PUT,
            Some("PATCH") => reqwest::Method::PATCH,
            _ => return Err(()),
        };
        let mut req = http()?
            .request(method.clone(), url(required(row, "url")?)?)
            .headers(headers(&row["headers"])?)
            .header("X-Hamster-Event", event);
        if method != reqwest::Method::GET {
            let timestamp = chrono::Utc::now().to_rfc3339();
            let payload = json!({"eventType":event,"timestamp":timestamp,"media":data,"mediaType":data["mediaType"]});
            if let Some(tpl) = row["payload_template"].as_str() {
                let mut rendered = tpl.to_owned();
                for (key, value) in [
                    ("eventType", event),
                    ("timestamp", &timestamp),
                    ("media.title", data["title"].as_str().unwrap_or("")),
                    ("media.id", data["id"].as_str().unwrap_or("")),
                    ("media.detail", data["detail"].as_str().unwrap_or("")),
                    ("mediaType", data["mediaType"].as_str().unwrap_or("")),
                ] {
                    let encoded = serde_json::to_string(value).map_err(|_| ())?;
                    rendered =
                        rendered.replace(&format!("{{{{{key}}}}}"), &encoded[1..encoded.len() - 1]);
                }
                req = req
                    .header("Content-Type", "application/json")
                    .body(rendered)
            } else {
                req = req.json(&payload)
            }
        }
        req
    };
    Ok(req.send().await.map_err(|_| ())?.status())
}

pub(super) async fn server(row: &Value, refresh: bool) -> Result<(), ()> {
    if !host(&row["host"]) {
        return Err(());
    }
    let name = required(row, "host")?;
    let host = if name.contains(':') {
        format!("[{name}]")
    } else {
        name.to_string()
    };
    let scheme = if row["use_ssl"] == true {
        "https"
    } else {
        "http"
    };
    let port = row["port"].as_u64().ok_or(())?;
    let base = super::service_url(url(&format!("{scheme}://{host}:{port}/"))?);
    let key = required(row, "api_key")?;
    let client = http()?;
    match required(row, "type")? {
        "jellyfin" | "emby" => {
            let req = if refresh {
                client.post(base.join("Library/Refresh").map_err(|_| ())?)
            } else {
                client.get(base.join("System/Info").map_err(|_| ())?)
            };
            let resp = req
                .header("X-Emby-Token", key)
                .send()
                .await
                .map_err(|_| ())?;
            if !resp.status().is_success() {
                return Err(());
            }
        }
        "plex" => {
            let get = |path: &str| {
                base.join(path)
                    .map(|u| {
                        client
                            .get(u)
                            .header("X-Plex-Token", key)
                            .header("Accept", "application/json")
                    })
                    .map_err(|_| ())
            };
            let mut ids = Vec::new();
            if let Some(sections) = row["library_sections"].as_array() {
                for section in sections {
                    ids.push(section.as_str().ok_or(())?.parse::<u32>().map_err(|_| ())?)
                }
            }
            if !refresh || ids.is_empty() {
                let mut resp = get("library/sections")?.send().await.map_err(|_| ())?;
                if !resp.status().is_success() {
                    return Err(());
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = resp.chunk().await.map_err(|_| ())? {
                    if bytes.len() + chunk.len() > 1024 * 1024 {
                        return Err(());
                    }
                    bytes.extend_from_slice(&chunk)
                }
                let data: Value = serde_json::from_slice(&bytes).map_err(|_| ())?;
                let sections = data["MediaContainer"]["Directory"].as_array().ok_or(())?;
                if !refresh {
                    return Ok(());
                }
                for section in sections {
                    ids.push(required(section, "key")?.parse::<u32>().map_err(|_| ())?)
                }
            }
            if ids.len() > 100 || ids.is_empty() {
                return Err(());
            }
            for id in ids {
                let resp = get(&format!("library/sections/{id}/refresh"))?
                    .send()
                    .await
                    .map_err(|_| ())?;
                if !resp.status().is_success() {
                    return Err(());
                }
            }
        }
        _ => return Err(()),
    }
    Ok(())
}
