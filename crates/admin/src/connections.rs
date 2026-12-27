use super::*;

pub(super) fn safe_url(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}
pub(super) fn safe_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        || host.parse::<std::net::Ipv6Addr>().is_ok()
}
pub(super) async fn store(
    c: &mut PgConnection,
    r: Resource,
    id: Uuid,
    update: bool,
    name: &str,
    b: &Value,
) -> Result<(), Error> {
    let table = r.table();
    let (kind, mut settings) = if update {
        sqlx::query_as::<_, (String, Value)>(&format!(
            "SELECT type,settings FROM {table} WHERE id=$1"
        ))
        .bind(id)
        .fetch_one(&mut *c)
        .await
        .map_err(db)?
    } else if r == Indexer {
        ("newznab".into(), json!({}))
    } else {
        let kind = b["type"]
            .as_str()
            .filter(|s| {
                matches!(
                    *s,
                    "sabnzbd" | "nzbget" | "transmission" | "qbittorrent" | "deluge" | "rtorrent"
                )
            })
            .ok_or_else(|| bad("Choose a client"))?;
        (kind.to_owned(), json!({}))
    };
    if let Some(raw) = settings.as_str() {
        settings = serde_json::from_str(raw).map_err(|_| bad("Invalid stored settings"))?
    }
    if !settings.is_object() {
        return Err(bad("Invalid stored settings"));
    }
    let priority = b["priority"]
        .as_i64()
        .unwrap_or(if r == Indexer { 25 } else { 1 });
    if !(0..=1000).contains(&priority) {
        return Err(bad("Priority must be between 0 and 1000"));
    }
    let changed = if r == Indexer {
        let url = b["url"]
            .as_str()
            .filter(|s| safe_url(s))
            .ok_or_else(|| bad("Use an HTTP(S) URL without credentials or query"))?;
        let changed = settings["baseUrl"] != url;
        settings["baseUrl"] = json!(url);
        if let Some(categories) = b.get("categories").filter(|s| !s.is_null()) {
            if !categories
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_u64))
            {
                return Err(bad("Invalid categories"));
            }
            settings["categories"] = categories.clone();
        }
        changed
    } else {
        let host = b["host"]
            .as_str()
            .filter(|s| safe_host(s))
            .ok_or_else(|| bad("Use a hostname without protocol or port"))?;
        let port = b["port"]
            .as_u64()
            .filter(|n| (1..=65535).contains(n))
            .ok_or_else(|| bad("Invalid port"))?;
        let ssl = b["useSsl"].as_bool().unwrap_or(false);
        let changed = settings["host"] != host
            || settings["port"] != port
            || settings["useSsl"].as_bool().unwrap_or(false) != ssl;
        settings["host"] = json!(host);
        settings["port"] = json!(port);
        settings["useSsl"] = json!(ssl);
        for key in ["username", "category"] {
            if b[key].is_string() {
                settings[key] = b[key].clone();
            }
        }
        changed
    };
    // Never forward an existing secret to a different host.
    for field in ["apiKey", "password"] {
        if let Some(value) = b[field].as_str().filter(|s| !s.is_empty()) {
            settings[field] = json!(value);
        } else if changed && settings[field].as_str().is_some_and(|s| !s.is_empty()) {
            return Err(bad("Re-enter credentials when changing the endpoint"));
        }
    }
    if r == Indexer && settings["apiKey"].as_str().is_none_or(str::is_empty) {
        return Err(bad("Enter an API key"));
    }
    let sql = if update {
        format!(
            "UPDATE {table} SET name=$2,type=$3,settings=$4,enabled=$5,priority=$6,updated_at=now() WHERE id=$1"
        )
    } else {
        format!(
            "INSERT INTO {table}(id,name,type,settings,enabled,priority,created_at) VALUES($1,$2,$3,$4,$5,$6,now())"
        )
    };
    sqlx::query(&sql)
        .bind(id)
        .bind(name)
        .bind(kind)
        .bind(settings)
        .bind(b["enabled"].as_bool().unwrap_or(true))
        .bind(priority as i32)
        .execute(c)
        .await
        .map_err(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints() {
        assert!(safe_host("media-server"));
        assert!(!safe_host("user:secret@remote"));
        assert!(safe_url("http://indexer:9980/api"));
        for bad in [
            "https://user:pass@remote",
            "http://host?key=secret",
            "file:///tmp/foo",
        ] {
            assert!(!safe_url(bad));
        }
    }
}
