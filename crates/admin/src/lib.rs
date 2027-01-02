//! Settings management. The server applies the administrator and write-mode guards.
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

mod accounts;
mod connections;
mod filesystem;
type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn bad(message: &str) -> Error {
    (StatusCode::BAD_REQUEST, Json(json!({"error":message})))
}
/// A move into or out of this library folder is running: its path must stay.
fn moving(r: Resource, id: Option<Uuid>) -> Result<(), Error> {
    if matches!(r, Resource::Folder) && id.is_some_and(hamster_storage::moving::root_busy) {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"error": hamster_storage::moving::ROOT_BUSY})),
        ));
    }
    Ok(())
}
fn conflict() -> Error {
    (
        StatusCode::CONFLICT,
        Json(json!({"error":"Already exists or still referenced by another record"})),
    )
}
fn missing() -> Error {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error":"Record not found"})),
    )
}
fn db(e: sqlx::Error) -> Error {
    if let Some(err) = e.as_database_error() {
        if err.is_unique_violation() || err.is_foreign_key_violation() {
            return conflict();
        }
        if err.is_check_violation() {
            return bad("Invalid setting");
        }
    }
    tracing::error!(code=?e.as_database_error().and_then(|e|e.code()),"settings query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Settings unavailable"})),
    )
}
#[derive(Clone, Copy, PartialEq)]
enum Resource {
    Folder,
    Profile,
    Indexer,
    Client,
}
use Resource::*;
impl Resource {
    fn table(self) -> &'static str {
        match self {
            Folder => "root_folders",
            Profile => "quality_profiles",
            Indexer => "indexers",
            Client => "download_clients",
        }
    }
    fn fields(self) -> &'static str {
        match self {
            Folder => "'path',path,'mediaType',media_type",
            Profile => {
                // Installations from 1.x can hold the requirements as a JSON string.
                "'items',items,'cutoff',cutoff,'upgradeAllowed',upgrade_allowed,'mediaType',media_type,'minSizeMb',min_size_mb,'maxSizeMb',max_size_mb,
                'minSizesMb',coalesce((CASE jsonb_typeof(requirements) WHEN 'string' THEN (requirements#>>'{}')::jsonb ELSE requirements END)->'minSizesMb','{}')"
            }
            Indexer => {
                "'type',type,'priority',priority,'enabled',enabled,'url',settings->>'baseUrl','categories',settings->'categories'"
            }
            Client => {
                "'type',type,'priority',priority,'enabled',enabled,'host',settings->>'host','port',settings->'port','useSsl',settings->'useSsl','username',settings->>'username','category',settings->>'category'"
            }
        }
    }
}
pub fn router() -> Router<PgPool> {
    let mut r = Router::new()
        .merge(accounts::router())
        .merge(filesystem::router())
        .route("/settings", get(settings).put(update_settings))
        .route("/settings/overview", get(overview))
        .route("/settings/media-type", axum::routing::post(toggle));
    for (path, resource) in [
        ("/rootfolders", Folder),
        ("/qualityprofiles", Profile),
        ("/indexers", Indexer),
        ("/downloadclients", Client),
    ] {
        r = r.merge(
            Router::new()
                .route(path, get(index).post(create))
                .route(
                    &format!("{path}/{{id}}"),
                    get(show).put(update).delete(remove),
                )
                .layer(Extension(resource)),
        );
    }
    r
}
async fn load(pool: &PgPool, r: Resource, id: Option<Uuid>) -> Result<Vec<Value>, Error> {
    // Only static identifiers and explicit response fields. Never serialize credentials.
    let sql = format!(
        "SELECT jsonb_build_object('id',id,'name',name,{}) FROM {} WHERE ($1::uuid IS NULL OR id=$1) ORDER BY {}name,id",
        r.fields(),
        r.table(),
        if matches!(r, Indexer | Client) {
            "priority,"
        } else {
            ""
        }
    );
    let mut rows = sqlx::query_scalar::<_, Value>(&sql)
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    for item in &mut rows {
        if r == Indexer
            && item["url"]
                .as_str()
                .is_some_and(|s| !connections::safe_url(s))
        {
            item["url"] = Value::Null;
        }
        if r == Client
            && item["host"]
                .as_str()
                .is_some_and(|s| !connections::safe_host(s))
        {
            item["host"] = Value::Null;
        }
        if let Some(s) = item["items"].as_str() {
            item["items"] = serde_json::from_str(s).unwrap_or(json!([]));
        }
    }
    Ok(rows)
}
async fn index(State(pool): State<PgPool>, Extension(r): Extension<Resource>) -> Reply {
    Ok(Json(Value::Array(load(&pool, r, None).await?)))
}
async fn show(
    State(pool): State<PgPool>,
    Extension(r): Extension<Resource>,
    Path(id): Path<Uuid>,
) -> Reply {
    load(&pool, r, Some(id))
        .await?
        .pop()
        .map(Json)
        .ok_or_else(missing)
}
async fn create(
    State(pool): State<PgPool>,
    Extension(r): Extension<Resource>,
    Json(body): Json<Value>,
) -> Reply {
    save(pool, r, None, body).await
}
async fn update(
    State(pool): State<PgPool>,
    Extension(r): Extension<Resource>,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Reply {
    save(pool, r, Some(id), body).await
}

const MEDIA: [&str; 4] = ["music", "movies", "tv", "books"];
fn media(body: &Value) -> Result<Option<&str>, Error> {
    match body.get("mediaType") {
        Some(Value::String(s)) if MEDIA.contains(&s.as_str()) => Ok(Some(s)),
        None | Some(Value::Null) => Ok(None),
        _ => Err(bad("Unknown media type")),
    }
}
/// Optional smallest sizes in MB by resolution. Empty entries are left out.
fn minimum_sizes(sizes: &Value) -> Result<Value, Error> {
    let sizes = sizes
        .as_object()
        .ok_or_else(|| bad("Invalid minimum size"))?;
    let mut kept = serde_json::Map::new();
    for (resolution, size) in sizes {
        if !matches!(resolution.as_str(), "2160p" | "1080p" | "720p" | "480p") {
            return Err(bad("Unknown resolution"));
        }
        if size.is_null() {
            continue;
        }
        if !size
            .as_i64()
            .is_some_and(|mb| (1..=1_000_000).contains(&mb))
        {
            return Err(bad("Enter a minimum size between 1 and 1,000,000 MB"));
        }
        kept.insert(resolution.clone(), size.clone());
    }
    Ok(Value::Object(kept))
}
async fn save(pool: PgPool, r: Resource, id: Option<Uuid>, body: Value) -> Reply {
    moving(r, id)?;
    let name = body["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 255)
        .ok_or_else(|| bad("Enter a name"))?;
    let mut tx = pool.begin().await.map_err(db)?;
    if let Some(key) = id {
        lock(&mut tx, r, key).await?;
    }
    let key = id.unwrap_or_else(Uuid::new_v4);
    match r {
        Folder => {
            let path = body["path"]
                .as_str()
                .ok_or_else(|| bad("Enter a folder path"))?;
            let old: Option<String> =
                sqlx::query_scalar("SELECT path FROM root_folders WHERE id=$1")
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(db)?;
            let path = if old.as_deref() == Some(path) {
                path.to_owned()
            } else {
                if id.is_some() {
                    ensure_unused(&mut tx, r, key).await?
                }
                filesystem::directory(path).await?
            };
            let sql = if id.is_some() {
                "UPDATE root_folders SET name=$2,path=$3,media_type=$4,updated_at=now() WHERE id=$1"
            } else {
                "INSERT INTO root_folders(id,name,path,media_type,created_at) VALUES($1,$2,$3,$4,now())"
            };
            sqlx::query(sql)
                .bind(key)
                .bind(name)
                .bind(path)
                .bind(media(&body)?)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
        }
        Profile => {
            let cutoff = body["cutoff"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| bad("Enter a cutoff"))?;
            let items = body["items"]
                .as_array()
                .ok_or_else(|| bad("Choose qualities"))?;
            if items
                .iter()
                .any(|i| !i["id"].is_i64() || !i["name"].is_string() || !i["allowed"].is_boolean())
            {
                return Err(bad("Invalid quality"));
            }
            let sql = if id.is_some() {
                "UPDATE quality_profiles SET name=$2,media_type=$3,cutoff=$4,items=$5,upgrade_allowed=$6,updated_at=now() WHERE id=$1"
            } else {
                "INSERT INTO quality_profiles(id,name,media_type,cutoff,items,upgrade_allowed,created_at) VALUES($1,$2,$3,$4,$5,$6,now())"
            };
            sqlx::query(sql)
                .bind(key)
                .bind(name)
                .bind(media(&body)?)
                .bind(cutoff)
                .bind(&body["items"])
                .bind(body["upgradeAllowed"].as_bool().unwrap_or(true))
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            // Without this field, the saved sizes and all other requirements stay as they are.
            if let Some(sizes) = body.get("minSizesMb") {
                let sizes = minimum_sizes(sizes)?;
                let max = sqlx::query_scalar::<_, Option<i32>>(
                    "UPDATE quality_profiles p SET requirements=CASE WHEN $2='{}'::jsonb THEN r.value-'minSizesMb'
                        ELSE coalesce(r.value,'{}')||jsonb_build_object('minSizesMb',$2) END
                    FROM (SELECT id,nullif(CASE jsonb_typeof(requirements) WHEN 'string' THEN (requirements#>>'{}')::jsonb ELSE requirements END,'null') value
                        FROM quality_profiles) r
                    WHERE p.id=$1 AND r.id=p.id RETURNING p.max_size_mb",
                )
                .bind(key)
                .bind(&sizes)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
                if let Some(max) = max.filter(|max| *max > 0)
                    && sizes
                        .as_object()
                        .into_iter()
                        .flatten()
                        .any(|(_, min)| min.as_i64() > Some(max.into()))
                {
                    return Err(bad(&format!(
                        "A minimum size is above the {max} MB maximum of this profile"
                    )));
                }
            }
        }
        Client | Indexer => connections::store(&mut tx, r, key, id.is_some(), name, &body).await?,
    }
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":key})))
}
async fn lock(c: &mut PgConnection, r: Resource, id: Uuid) -> Result<(), Error> {
    sqlx::query(&format!(
        "SELECT id FROM {} WHERE id=$1 FOR UPDATE",
        r.table()
    ))
    .bind(id)
    .fetch_optional(c)
    .await
    .map_err(db)?
    .ok_or_else(missing)?;
    Ok(())
}
// Reject every incoming reference, including ON DELETE CASCADE and SET NULL.
// The row lock prevents new references while checking and deleting.
async fn ensure_unused(c: &mut PgConnection, r: Resource, id: Uuid) -> Result<(), Error> {
    let checks=sqlx::query_scalar::<_,String>("SELECT format('SELECT EXISTS(SELECT 1 FROM %s WHERE %I=$1)',f.conrelid::regclass,a.attname)
        FROM pg_constraint f JOIN pg_attribute a ON a.attrelid=f.conrelid AND a.attnum=f.conkey[1]
        WHERE f.contype='f' AND f.confrelid=to_regclass($1)").bind(r.table()).fetch_all(&mut *c).await.map_err(db)?;
    for sql in checks {
        if sqlx::query_scalar::<_, bool>(&sql)
            .bind(id)
            .fetch_one(&mut *c)
            .await
            .map_err(db)?
        {
            return Err(conflict());
        }
    }
    Ok(())
}
async fn remove(
    State(pool): State<PgPool>,
    Extension(r): Extension<Resource>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    moving(r, Some(id))?;
    let mut tx = pool.begin().await.map_err(db)?;
    lock(&mut tx, r, id).await?;
    ensure_unused(&mut tx, r, id).await?;
    sqlx::query(&format!("DELETE FROM {} WHERE id=$1", r.table()))
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn enabled_media(pool: &PgPool) -> Result<Value, StatusCode> {
    let mut value = sqlx::query_scalar::<_, Value>(
        "SELECT value FROM app_settings WHERE key='enabledMediaTypes'",
    )
    .fetch_optional(pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .unwrap_or(json!(MEDIA));
    if let Some(s) = value.as_str() {
        value = serde_json::from_str(s).unwrap_or(json!(["movies"]))
    }
    Ok(value)
}
async fn overview(State(pool): State<PgPool>) -> Reply {
    let Json(mut summary) = settings(State(pool.clone())).await?;
    let counts = sqlx::query_scalar::<_, Value>(include_str!("overview.sql"))
        .fetch_one(&pool)
        .await
        .map_err(db)?;
    summary["counts"] = counts;
    Ok(Json(summary))
}
async fn settings(State(pool): State<PgPool>) -> Reply {
    let value = enabled_media(&pool)
        .await
        .map_err(|status| (status, Json(json!({"error":"Settings unavailable"}))))?;
    let stored:bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM app_settings WHERE key='tmdbApiKey' AND length(value #>> '{}')>0)").fetch_one(&pool).await.map_err(db)?;
    let managed = std::env::var("TMDB_API_KEY").is_ok_and(|s| !s.trim().is_empty());
    let comics:bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM app_settings WHERE key='comicVineApiKey' AND length(value #>> '{}')>0)").fetch_one(&pool).await.map_err(db)?;
    let comics_managed = std::env::var("COMICVINE_API_KEY").is_ok_and(|s| !s.trim().is_empty());
    Ok(Json(
        json!({"enabledMediaTypes":value,"hasTmdbApiKey": stored || managed, "tmdbManaged": managed,
            "hasComicVineApiKey": comics || comics_managed, "comicVineManaged": comics_managed}),
    ))
}
#[derive(Deserialize)]
struct General {
    #[serde(rename = "enabledMediaTypes")]
    enabled: Vec<String>,
    #[serde(rename = "tmdbApiKey")]
    tmdb_key: Option<String>,
    #[serde(rename = "comicVineApiKey")]
    comicvine_key: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Toggle {
    media_type: String,
    enabled: bool,
}
async fn toggle(State(pool): State<PgPool>, Json(t): Json<Toggle>) -> Reply {
    if !MEDIA.contains(&t.media_type.as_str()) {
        return Err(bad("Unknown media type"));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('enabledMediaTypes',$1,now()) ON CONFLICT DO NOTHING").bind(json!(MEDIA)).execute(&mut *tx).await.map_err(db)?;
    let raw: Value = sqlx::query_scalar(
        "SELECT value FROM app_settings WHERE key='enabledMediaTypes' FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    let mut types: Vec<String> = if let Some(str) = raw.as_str() {
        serde_json::from_str(str)
    } else {
        serde_json::from_value(raw)
    }
    .map_err(|_| bad("Invalid media settings"))?;
    if t.enabled {
        if !types.contains(&t.media_type) {
            types.push(t.media_type)
        }
    } else {
        types.retain(|v| *v != t.media_type)
    }
    if types.is_empty() {
        return Err(bad("Keep at least one library enabled"));
    }
    sqlx::query("UPDATE app_settings SET value=$1,updated_at=now() WHERE key='enabledMediaTypes'")
        .bind(json!(types))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"enabledMediaTypes":types})))
}
async fn update_settings(State(pool): State<PgPool>, Json(g): Json<General>) -> Reply {
    if g.enabled.is_empty() || g.enabled.iter().any(|s| !MEDIA.contains(&s.as_str())) {
        return Err(bad("Select at least one supported media type"));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    for (name, key, message) in [
        ("tmdbApiKey", &g.tmdb_key, "Enter a TMDB API key."),
        (
            "comicVineApiKey",
            &g.comicvine_key,
            "Enter a ComicVine API key.",
        ),
    ] {
        let Some(key) = key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "********")
        else {
            continue;
        };
        if key.len() > 255 || !key.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return Err(bad(message));
        }
        sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES($1,$2,now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()")
            .bind(name).bind(json!(key)).execute(&mut *tx).await.map_err(db)?;
    }
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('enabledMediaTypes',$1,now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()")
        .bind(json!(g.enabled)).execute(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"enabledMediaTypes":g.enabled})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_library_folder_a_move_uses_cannot_change() {
        // Refused before any database work, so a pool that never connects will do.
        let pool = PgPool::connect_lazy("postgres://127.0.0.1:1/none").unwrap();
        let root = Uuid::new_v4();
        let moving = hamster_storage::moving::begin("movies", Uuid::new_v4()).unwrap();
        moving.hold(&[root]);
        let edit = json!({"name": "Archive", "path": "/media/elsewhere"});
        let (status, Json(error)) = save(pool.clone(), Folder, Some(root), edit)
            .await
            .unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"], hamster_storage::moving::ROOT_BUSY);
        let (status, _) = remove(State(pool), Extension(Folder), Path(root))
            .await
            .unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT);
        drop(moving);
        assert!(!hamster_storage::moving::root_busy(root));
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn settings_crud() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql("SET search_path=pg_temp,pg_catalog;
            CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
            CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
            CREATE TEMP TABLE download_clients (LIKE public.download_clients INCLUDING DEFAULTS);
            CREATE TEMP TABLE indexers (LIKE public.indexers INCLUDING DEFAULTS);
            CREATE TEMP TABLE app_settings (LIKE public.app_settings INCLUDING DEFAULTS INCLUDING INDEXES);
            ALTER TABLE indexers ADD PRIMARY KEY(id);
            CREATE TEMP TABLE link (ref uuid REFERENCES indexers(id) ON DELETE CASCADE);
            INSERT INTO root_folders(name,path,created_at) VALUES('Films','/movies',now())").execute(&pool).await?;
        let root = load(&pool, Folder, None).await.unwrap().pop().unwrap();
        let root_id = serde_json::from_value(root["id"].clone()).unwrap();
        let _ = save(pool.clone(), Folder, Some(root_id), root)
            .await
            .unwrap();
        for (resource, mut data) in [
            (
                Profile,
                json!({"name":"Any","items":[],"cutoff":1,"mediaType":"music"}),
            ),
            (
                Indexer,
                json!({"name":"Indexer","url":"https://indexer","apiKey":"test-secret"}),
            ),
            (
                Client,
                json!({"name":"Download","host":"sab","port":8080,"type":"sabnzbd","password":"test-secret"}),
            ),
        ] {
            let result = save(pool.clone(), resource, None, data.clone())
                .await
                .unwrap()
                .0;
            let key: Uuid = serde_json::from_value(result["id"].clone()).unwrap();
            let row = load(&pool, resource, Some(key))
                .await
                .unwrap()
                .pop()
                .unwrap();
            assert!(!row.to_string().contains("test-secret"));
            data["name"] = json!("Renamed");
            data["apiKey"] = json!("");
            data["password"] = json!("");
            let _ = save(pool.clone(), resource, Some(key), data.clone())
                .await
                .unwrap();
            if resource == Indexer {
                data["url"] = json!("https://other");
                assert!(save(pool.clone(), resource, Some(key), data).await.is_err());
                sqlx::query("INSERT INTO link VALUES($1)")
                    .bind(key)
                    .execute(&pool)
                    .await?;
                assert_eq!(
                    remove(State(pool.clone()), Extension(resource), Path(key))
                        .await
                        .unwrap_err()
                        .0,
                    StatusCode::CONFLICT
                );
                sqlx::query("DELETE FROM link").execute(&pool).await?;
            }
            remove(State(pool.clone()), Extension(resource), Path(key))
                .await
                .unwrap();
        }
        // Minimum sizes live beside requirements that this editor does not show.
        let old = json!({"blockUpscaled":true,"minAudioChannels":6});
        for stored in [old.clone(), json!(old.to_string())] {
            let id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO quality_profiles(name,media_type,cutoff,items,max_size_mb,requirements,created_at)
                VALUES('Good','movies',1,'[]',25000,$1,now()) RETURNING id",
            )
            .bind(&stored)
            .fetch_one(&pool)
            .await?;
            let put = |sizes: Option<Value>| {
                let mut body = json!({"name":"Good","items":[],"cutoff":1,"mediaType":"movies"});
                if let Some(sizes) = sizes {
                    body["minSizesMb"] = sizes
                }
                save(pool.clone(), Profile, Some(id), body)
            };
            let saved = || async {
                sqlx::query_as::<_, (Value, Option<i32>, Option<i32>)>(
                    "SELECT requirements,min_size_mb,max_size_mb FROM quality_profiles WHERE id=$1",
                )
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
            };
            // A client that does not know the field changes nothing.
            assert!(put(None).await.is_ok());
            assert_eq!(saved().await, (stored.clone(), None, Some(25000)));
            assert!(put(Some(json!({"1080p":4000,"720p":null}))).await.is_ok());
            let mut with = old.clone();
            with["minSizesMb"] = json!({"1080p":4000});
            assert_eq!(saved().await, (with.clone(), None, Some(25000)));
            let row = load(&pool, Profile, Some(id)).await.unwrap().remove(0);
            assert_eq!(row["minSizesMb"], json!({"1080p":4000}));
            for wrong in [
                json!({"1080p":0}),
                json!({"1080p":"4000"}),
                json!({"4320p":1}),
                json!({"2160p":25001}),
                json!([]),
            ] {
                assert!(put(Some(wrong)).await.is_err());
                assert_eq!(saved().await.0, with);
            }
            assert!(put(None).await.is_ok());
            assert_eq!(saved().await.0, with);
            assert!(put(Some(json!({}))).await.is_ok());
            assert_eq!(saved().await.0, old);
        }
        let _ = update_settings(
            State(pool.clone()),
            Json(General {
                enabled: vec!["tv".into()],
                tmdb_key: Some("Secret123".into()),
                comicvine_key: None,
            }),
        )
        .await
        .unwrap();
        let Json(output) = settings(State(pool)).await.unwrap();
        assert_eq!(output["hasTmdbApiKey"], true);
        assert!(!output.to_string().contains("Secret123"));
        assert_eq!(output["enabledMediaTypes"], json!(["tv"]));
        Ok(())
    }
}
