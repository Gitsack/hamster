use super::*;
use hamster_jobs::client::Remote;
use provider::{http, read};
use reqwest::Url;

type Reply = Result<Json<Value>, Error>;
pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/prowlarr", get(show).put(save))
        .route("/prowlarr/test", post(test))
        .route("/prowlarr/status", get(status))
        .route("/prowlarr/indexers", get(indexers))
        .route("/prowlarr/sync", post(sync))
        .route("/indexers/test", post(test_indexer))
        .route("/downloadclients/test", post(test_client))
}
fn invalid(reason: &str) -> Error {
    error(StatusCode::BAD_REQUEST, reason)
}
fn failed() -> Error {
    error(
        StatusCode::BAD_GATEWAY,
        "Connection failed. Check the address and credentials.",
    )
}
fn base(raw: &str) -> Result<Url, Error> {
    let url = Url::parse(&format!("{}/", raw.trim().trim_end_matches('/')))
        .map_err(|_| invalid("Invalid URL"))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid("Use an HTTP(S) URL without credentials or query."));
    }
    Ok(url)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    url: String,
    api_key: Option<String>,
    enabled: bool,
    sync_categories: Option<Vec<i32>>,
}

async fn show(State(pool): State<PgPool>) -> Reply {
    let mut public=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('configured',true,'id',id,'url',base_url,'enabled',sync_enabled,
        'syncCategories',sync_categories,'lastSyncedAt',last_synced_at) FROM prowlarr_configs ORDER BY id LIMIT 1")
        .fetch_optional(&pool).await.map_err(db)?.unwrap_or_else(||json!({"configured":false,"url":"","enabled":false,"syncCategories":[]}));
    if base(public["url"].as_str().unwrap_or_default()).is_err() {
        public["url"] = json!("")
    }
    Ok(Json(public))
}

async fn save(State(pool): State<PgPool>, Json(input): Json<Settings>) -> Reply {
    let url = base(&input.url)?;
    let url = url.as_str().trim_end_matches('/');
    let key = input
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if key.is_some_and(|s| s.len() > 1024 || !s.bytes().all(|c| c.is_ascii_graphic())) {
        return Err(invalid("Invalid API key"));
    }
    if input
        .sync_categories
        .as_ref()
        .is_some_and(|v| v.len() > 100 || v.iter().any(|id| *id < 1))
    {
        return Err(invalid("Use positive numeric categories"));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("LOCK TABLE prowlarr_configs IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let current = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id,base_url FROM prowlarr_configs ORDER BY id LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    if let Some((id, old)) = current {
        if old.trim_end_matches('/') != url && key.is_none() {
            return Err(invalid("Enter a new API key when changing the URL."));
        }
        sqlx::query(
            "UPDATE prowlarr_configs SET base_url=$2,api_key=coalesce($3,api_key),sync_enabled=$4,
            sync_categories=coalesce($5,sync_categories),updated_at=now(),
            last_synced_at=CASE WHEN base_url=$2 THEN last_synced_at END WHERE id=$1",
        )
        .bind(id)
        .bind(url)
        .bind(key)
        .bind(input.enabled)
        .bind(input.sync_categories)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    } else {
        sqlx::query(
            "INSERT INTO prowlarr_configs(base_url,api_key,sync_enabled,sync_categories,created_at)
            VALUES($1,$2,$3,$4,now())",
        )
        .bind(url)
        .bind(key.ok_or_else(|| invalid("Enter an API key"))?)
        .bind(input.enabled)
        .bind(input.sync_categories.unwrap_or_default())
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    show(State(pool)).await
}

struct Config {
    id: Uuid,
    url: String,
    key: String,
    enabled: bool,
}
async fn load(pool: &PgPool) -> Result<Config, Error> {
    let (id, url, key, enabled) = sqlx::query_as::<_, (Uuid, String, String, bool)>(
        "SELECT id,base_url,api_key,sync_enabled FROM prowlarr_configs ORDER BY id LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(|| invalid("Save Prowlarr first."))?;
    Ok(Config {
        id,
        url,
        key,
        enabled,
    })
}

impl Config {
    async fn get(&self, route: &str) -> Result<Value, Error> {
        let url = base(&self.url)?.join(route).map_err(|_| failed())?;
        let req = http()
            .map_err(|_| failed())?
            .get(hamster_integrations::service_url(url))
            .header("X-Api-Key", &self.key);
        let data = read(req, 4 * 1024 * 1024).await.map_err(|_| failed())?;
        serde_json::from_slice(&data).map_err(|_| failed())
    }
    async fn list(&self) -> Result<Vec<Value>, Error> {
        let data = self.get("api/v1/indexer").await?;
        let rows = data
            .as_array()
            .filter(|v| v.len() <= 1000)
            .ok_or_else(failed)?;
        let mut ids = std::collections::HashSet::new();
        let mut out = Vec::new();
        for row in rows {
            let id = row["id"]
                .as_i64()
                .filter(|id| *id > 0 && *id <= i32::MAX as i64 && ids.insert(*id))
                .ok_or_else(failed)?;
            let name = row["name"]
                .as_str()
                .filter(|v| !v.is_empty() && v.len() <= 255 && !v.contains(&self.key))
                .ok_or_else(failed)?;
            let protocol = row["protocol"]
                .as_str()
                .filter(|v| matches!(*v, "usenet" | "torrent"))
                .ok_or_else(failed)?;
            let enable = row["enable"].as_bool().ok_or_else(failed)?;
            // Never proxy remote fields, which can include passwords and API keys.
            out.push(json!({"id":id,"name":name,"protocol":protocol,"enable":enable}));
        }
        Ok(out)
    }
}

async fn test(State(pool): State<PgPool>) -> Reply {
    let data = load(&pool).await?.get("api/v1/system/status").await?;
    if !data["version"].is_string() {
        return Err(failed());
    }
    Ok(Json(json!({"success":true})))
}
async fn status(State(pool): State<PgPool>) -> Reply {
    let config = load(&pool).await?;
    let rows = config.list().await?;
    let enabled = rows.iter().filter(|v| v["enable"] == true).count();
    let usenet = rows
        .iter()
        .filter(|v| v["enable"] == true && v["protocol"] == "usenet")
        .count();
    Ok(Json(
        json!({"configured":true,"enabled":config.enabled,"reachable":true,
        "indexers":{"total":rows.len(),"enabled":enabled,"usenet":usenet,"torrent":enabled-usenet}}),
    ))
}
async fn indexers(State(pool): State<PgPool>) -> Reply {
    Ok(Json(Value::Array(load(&pool).await?.list().await?)))
}
async fn sync(State(pool): State<PgPool>) -> Reply {
    let config = load(&pool).await?;
    if !config.enabled {
        return Err(invalid("Enable Prowlarr before syncing."));
    }
    let rows = config.list().await?;
    let mut tx = pool.begin().await.map_err(db)?;
    let locked = sqlx::query(
        "UPDATE prowlarr_configs SET last_synced_at=now(),updated_at=now()
        WHERE id=$1 AND sync_enabled AND base_url=$2 AND api_key=$3",
    )
    .bind(config.id)
    .bind(&config.url)
    .bind(&config.key)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if locked.rows_affected() != 1 {
        return Err(error(StatusCode::CONFLICT, "Settings changed. Sync again."));
    }
    // Refresh a non-secret local snapshot. Live searches still use the
    // Prowlarr endpoint once. Retire stale rows without losing historical links.
    let mut added = 0;
    let mut ids = Vec::new();
    for row in &rows {
        let id = row["id"].as_i64().ok_or_else(failed)? as i32;
        ids.push(id);
        let name = row["name"].as_str().ok_or_else(failed)?;
        let enabled = row["enable"] == true;
        let settings = json!({"protocol":row["protocol"],"managed":true});
        let update=sqlx::query("UPDATE indexers SET name=$2,enabled=$3,settings=CASE WHEN settings->>'managed'='true' THEN $4 ELSE settings END,updated_at=now()
            WHERE type='prowlarr' AND prowlarr_indexer_id=$1")
            .bind(id).bind(name).bind(enabled).bind(&settings).execute(&mut *tx).await.map_err(db)?;
        if update.rows_affected() == 0 {
            sqlx::query(
                "INSERT INTO indexers(type,prowlarr_indexer_id,name,enabled,settings,created_at)
                VALUES('prowlarr',$1,$2,$3,$4,now())",
            )
            .bind(id)
            .bind(name)
            .bind(enabled)
            .bind(settings)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            added += 1;
        }
    }
    let retired = sqlx::query(
        "UPDATE indexers SET enabled=false,updated_at=now() WHERE type='prowlarr'
        AND enabled AND settings->>'managed'='true' AND NOT (prowlarr_indexer_id=ANY($1))",
    )
    .bind(ids)
    .execute(&mut *tx)
    .await
    .map_err(db)?
    .rows_affected();
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({"success":true,"added":added,"updated":rows.len()-added,"disabled":retired,"indexers":rows}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    id: Uuid,
}

async fn test_indexer(State(pool): State<PgPool>, Json(saved): Json<Saved>) -> Reply {
    let (kind, settings) =
        sqlx::query_as::<_, (String, Value)>("SELECT type,settings FROM indexers WHERE id=$1")
            .bind(saved.id)
            .fetch_optional(&pool)
            .await
            .map_err(db)?
            .ok_or_else(|| invalid("Unknown indexer"))?;
    if kind == "prowlarr" {
        return test(State(pool)).await;
    }
    let settings = decode(settings);
    let mut url = base(settings["baseUrl"].as_str().ok_or_else(failed)?)?;
    if !url.path().ends_with("/api/") {
        url = url.join("api").map_err(|_| failed())?
    } else {
        url.path_segments_mut()
            .map_err(|_| failed())?
            .pop_if_empty();
    }
    let req = http().map_err(|_| failed())?.get(url).query(&[
        ("t", "caps"),
        ("apikey", settings["apiKey"].as_str().unwrap_or_default()),
    ]);
    let data = read(req, 1024 * 1024).await.map_err(|_| failed())?;
    let caps = roxmltree::Document::parse(std::str::from_utf8(&data).map_err(|_| failed())?)
        .map_err(|_| failed())?;
    if caps.root_element().tag_name().name() != "caps" {
        return Err(failed());
    }
    Ok(Json(json!({"success":true})))
}

async fn test_client(State(pool): State<PgPool>, Json(saved): Json<Saved>) -> Reply {
    let (kind, settings) = sqlx::query_as::<_, (String, Value)>(
        "SELECT type,settings FROM download_clients WHERE id=$1",
    )
    .bind(saved.id)
    .fetch_optional(&pool)
    .await
    .map_err(db)?
    .ok_or_else(|| invalid("Unknown client"))?;
    let cfg = decode(settings);
    let mut remote =
        Remote::new(&kind, &cfg).map_err(|_| invalid("Unsupported client or invalid settings"))?;
    remote.login().await.map_err(|_| failed())?;
    let valid = match kind.as_str() {
        "sabnzbd" => {
            let req = remote.http.get(format!("{}/api", remote.base)).query(&[
                ("mode", "queue"),
                ("limit", "1"),
                ("output", "json"),
                ("apikey", cfg["apiKey"].as_str().ok_or_else(failed)?),
            ]);
            let data = read(req, 1024 * 1024).await.map_err(|_| failed())?;
            serde_json::from_slice::<Value>(&data).is_ok_and(|v| v["queue"].is_object())
        }
        "nzbget" => remote
            .rpc("version", json!([]))
            .await
            .is_ok_and(|v| v.is_string()),
        "transmission" => remote
            .rpc("session-get", json!({}))
            .await
            .is_ok_and(|v| v.is_object()),
        "qbittorrent" | "deluge" => !remote.cookie.is_empty(),
        _ => false,
    };
    if !valid {
        return Err(failed());
    }
    Ok(Json(json!({"success":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_credentials_and_url_query() {
        for value in [
            "file:///etc",
            "http://key@host",
            "https://host/path?apiKey=private",
            "http://host/#private",
        ] {
            assert!(base(value).is_err());
        }
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn managed_connections() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql(
            "SET search_path TO pg_temp,pg_catalog;
            CREATE TEMP TABLE prowlarr_configs (LIKE public.prowlarr_configs INCLUDING DEFAULTS);
            CREATE TEMP TABLE indexers (LIKE public.indexers INCLUDING DEFAULTS);
            CREATE TEMP TABLE download_clients (LIKE public.download_clients INCLUDING DEFAULTS);",
        )
        .execute(&pool)
        .await?;
        let mock=Router::new()
            .route("/api/v1/indexer",get(|headers:axum::http::HeaderMap|async move{
                assert_eq!(headers["x-api-key"],"private");
                Json(json!([{"id":32,"name":"Alpha","protocol":"torrent","enable":true,"fields":[{"value":"private"}]}]))
            }))
            .route("/api/v1/system/status",get(||async{Json(json!({"version":"2.1"}))}))
            .route("/api",get(|Query(v):Query<std::collections::HashMap<String,String>>|async move{
                if v.contains_key("t"){ "<caps/>" }else{r#"{"queue":{}}"#}
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}");
        let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let cfg = |url, key| {
            Json(Settings {
                url,
                api_key: key,
                enabled: true,
                sync_categories: Some(vec![3000]),
            })
        };
        let state = || State(pool.clone());
        let Json(saved) = save(state(), cfg(url.clone(), Some("private".into())))
            .await
            .unwrap();
        assert!(!saved.to_string().contains("private"));
        assert!(
            save(state(), cfg(format!("{url}/other"), None))
                .await
                .is_err()
        );
        assert!(test(state()).await.is_ok());
        let Json(snapshot) = sync(state()).await.unwrap();
        assert!(!snapshot.to_string().contains("private"));
        assert_eq!(snapshot["added"], 1);
        assert_eq!(sync(state()).await.unwrap().0["updated"], 1);
        let id=sqlx::query_scalar("INSERT INTO indexers(name,type,settings,created_at) VALUES('Local','newznab',$1,now()) RETURNING id")
            .bind(json!({"baseUrl":url,"apiKey":"private"})).fetch_one(&pool).await?;
        assert!(test_indexer(state(), Json(Saved { id })).await.is_ok());
        let id=sqlx::query_scalar("INSERT INTO download_clients(name,type,settings,created_at) VALUES('Local','sabnzbd',$1,now()) RETURNING id")
            .bind(json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"private"})).fetch_one(&pool).await?;
        assert!(test_client(state(), Json(Saved { id })).await.is_ok());
        server.abort();
        Ok(())
    }
}
