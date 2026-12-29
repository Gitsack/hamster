use super::*;
pub(super) fn decode(row: &mut Value) {
    for field in ["headers", "settings", "library_sections"] {
        if let Some(raw) = row[field].as_str() {
            row[field] = serde_json::from_str(raw).unwrap_or_default();
        }
    }
}

pub(super) async fn list(State(pool): State<PgPool>, Extension(kind): Extension<Kind>) -> Reply {
    let rows = sqlx::query_scalar::<_, Value>(&format!(
        "SELECT to_jsonb(c) FROM {} c ORDER BY name,id",
        kind.table()
    ))
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .map(|mut row| {
                decode(&mut row);
                public(&row, kind)
            })
            .collect(),
    )))
}
pub(super) async fn find(pool: &PgPool, kind: Kind, id: Uuid) -> Result<Value, Error> {
    let mut row = sqlx::query_scalar::<_, Value>(&format!(
        "SELECT to_jsonb(c) FROM {} c WHERE id=$1",
        kind.table()
    ))
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(missing)?;
    decode(&mut row);
    Ok(row)
}
pub(super) async fn show(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
) -> Reply {
    Ok(Json(public(&find(&pool, kind, id).await?, kind)))
}
pub(super) async fn remove(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
) -> Reply {
    let row = sqlx::query(&format!("DELETE FROM {} WHERE id=$1", kind.table()))
        .bind(id)
        .execute(&pool)
        .await
        .map_err(db)?;
    if row.rows_affected() == 0 {
        return Err(missing());
    }
    result(true)
}
pub(super) async fn create(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Json(body): Json<Value>,
) -> Reply {
    save(&pool, kind, None, body).await
}
pub(super) async fn update(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Reply {
    save(&pool, kind, Some(id), body).await
}

fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str().map(str::trim).filter(|s| !s.is_empty())
}

pub(super) async fn save(pool: &PgPool, kind: Kind, id: Option<Uuid>, b: Value) -> Reply {
    let mut tx = pool.begin().await.map_err(db)?;
    let mut old = if let Some(id) = id {
        sqlx::query_scalar::<_, Value>(&format!(
            "SELECT to_jsonb(c) FROM {} c WHERE id=$1 FOR UPDATE",
            kind.table()
        ))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(missing)?
    } else {
        json!({})
    };
    decode(&mut old);
    let name = text(&b, "name")
        .or_else(|| text(&old, "name"))
        .filter(|v| v.len() <= 255)
        .ok_or_else(|| bad("Enter a name"))?;
    let enabled = b["enabled"]
        .as_bool()
        .or(old["enabled"].as_bool())
        .unwrap_or(false);
    let provider = text(&old, "type")
        .or_else(|| text(&b, "type"))
        .unwrap_or_default();
    let new = id.is_none();
    let id = id.unwrap_or_else(Uuid::new_v4);
    match kind {
        Webhook => {
            let url = text(&b, "url")
                .or_else(|| text(&old, "url"))
                .ok_or_else(|| bad("Enter a webhook URL"))?;
            delivery::url(url)
                .map_err(|_| bad("Enter an HTTP(S) URL without embedded user credentials"))?;
            let method = text(&b, "method")
                .or_else(|| text(&old, "method"))
                .unwrap_or("POST");
            if !matches!(method, "POST" | "PUT" | "GET" | "PATCH") {
                return Err(bad("Unsupported method"));
            }
            let mut headers = old["headers"].clone();
            let mut template = text(&old, "payload_template");
            if !new && text(&old, "url") != Some(url) {
                // Old secrets must never follow an edited destination.
                headers = Value::Null;
                template = None;
            }
            if let Some(value) = b.get("headers") {
                delivery::headers(value).map_err(|_| bad("Invalid webhook headers"))?;
                headers = value.clone();
            }
            if b.get("payloadTemplate").is_some() {
                template = text(&b, "payloadTemplate")
            }
            let sql = if new {
                "INSERT INTO webhooks(id,name,enabled,url,method,headers,payload_template,events,created_at)
                VALUES($1,$2,$3,$4,$5,$6,$7,'[]',now())"
            } else {
                "UPDATE webhooks SET name=$2,enabled=$3,url=$4,method=$5,headers=$6,payload_template=$7,updated_at=now() WHERE id=$1"
            };
            sqlx::query(sql)
                .bind(id)
                .bind(name)
                .bind(enabled)
                .bind(url)
                .bind(method)
                .bind(headers)
                .bind(template)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }
        Notification => {
            let settings = b.get("settings").unwrap_or(&old["settings"]);
            if new || b.get("settings").is_some() {
                // Replace a complete credential bundle, never merge it into an edited server URL.
                let _ = delivery::notification(provider, settings, "Test")
                    .map_err(|_| bad("Check the provider and all required connection fields"))?;
            }
            if !new && !PROVIDERS.contains(&provider) {
                sqlx::query("UPDATE notification_providers SET name=$2,enabled=$3,updated_at=now() WHERE id=$1")
                    .bind(id).bind(name).bind(enabled).execute(&mut *tx).await.map_err(db)?;
            } else {
                let sql = if new {
                    "INSERT INTO notification_providers(id,name,enabled,settings,type,created_at) VALUES($1,$2,$3,$4,$5,now())"
                } else {
                    "UPDATE notification_providers SET name=$2,enabled=$3,settings=$4,updated_at=now() WHERE id=$1 AND type=$5"
                };
                sqlx::query(sql)
                    .bind(id)
                    .bind(name)
                    .bind(enabled)
                    .bind(settings)
                    .bind(provider)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
            }
        }
        Server => {
            if !matches!(provider, "plex" | "jellyfin" | "emby") {
                return Err(bad("Choose a media server"));
            }
            let host = text(&b, "host")
                .or_else(|| text(&old, "host"))
                .ok_or_else(|| bad("Enter a host"))?;
            if !delivery::host(&json!(host)) {
                return Err(bad("Use a hostname without protocol, path or port"));
            }
            let port = b["port"]
                .as_i64()
                .or(old["port"].as_i64())
                .filter(|p| (1..=65535).contains(p))
                .ok_or_else(|| bad("Invalid port"))?;
            let ssl = b["useSsl"]
                .as_bool()
                .or(old["use_ssl"].as_bool())
                .unwrap_or(false);
            let changed = old["host"] != host || old["port"] != port || old["use_ssl"] != ssl;
            let key = text(&b, "apiKey")
                .or_else(|| if changed { None } else { text(&old, "api_key") })
                .filter(|s| s.len() <= 500)
                .ok_or_else(|| bad("Enter a new API key when changing the destination"))?;
            let sections = b
                .get("librarySections")
                .cloned()
                .or_else(|| old.get("library_sections").cloned())
                .unwrap_or(json!([]));
            if !sections.as_array().is_some_and(|v| {
                v.len() <= 100
                    && v.iter()
                        .all(|i| i.as_str().is_some_and(|s| s.parse::<u32>().is_ok()))
            }) {
                return Err(bad("Enter numeric Plex library sections"));
            }
            let sql = if new {
                "INSERT INTO media_server_configs(id,name,enabled,host,port,use_ssl,api_key,library_sections,type,created_at)
                VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,now())"
            } else {
                "UPDATE media_server_configs SET name=$2,enabled=$3,host=$4,port=$5,use_ssl=$6,api_key=$7,library_sections=$8,updated_at=now() WHERE id=$1 AND type=$9"
            };
            sqlx::query(sql)
                .bind(id)
                .bind(name)
                .bind(enabled)
                .bind(host)
                .bind(port as i32)
                .bind(ssl)
                .bind(key)
                .bind(sections)
                .bind(provider)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }
    }
    if kind != Server
        && let Some(events) = b.get("events")
    {
        let list = events
            .as_array()
            .ok_or_else(|| bad("Expected event list"))?;
        if list.iter().any(|e| !EVENTS.iter().any(|(key, _)| e == key)) {
            return Err(bad("Unknown delivery event"));
        }
        let mut sets = EVENTS
            .iter()
            .enumerate()
            .map(|(i, (_, col))| format!("{col}=${}", i + 2))
            .collect::<Vec<_>>();
        if kind == Webhook {
            sets.push(format!("events=${}", EVENTS.len() + 2))
        }
        let sql = format!("UPDATE {} SET {} WHERE id=$1", kind.table(), sets.join(","));
        let mut q = sqlx::query(&sql).bind(id);
        for (key, _) in EVENTS {
            q = q.bind(list.iter().any(|e| e == key))
        }
        if kind == Webhook {
            q = q.bind(events)
        }
        q.execute(&mut *tx).await.map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    Ok(Json(public(&find(pool, kind, id).await?, kind)))
}
