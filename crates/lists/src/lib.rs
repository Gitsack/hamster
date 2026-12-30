//! Admin-only, manually triggered video list sync. No scheduler or background writes.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
mod held;
mod provider;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn bad(message: &str) -> Error {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"error":message})),
    )
}
fn missing() -> Error {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error":"Import list not found"})),
    )
}
fn db(e: sqlx::Error) -> Error {
    tracing::error!(%e,"list query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Import list operation failed"})),
    )
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/import-lists", get(index).post(create))
        .route("/import-lists/{id}", get(show).put(update).delete(remove))
        .route("/import-lists/{id}/sync", post(sync))
        .route("/import-lists/sync-all", post(sync_all))
}

const SELECT:&str="SELECT jsonb_build_object(
    'id',l.id,'name',l.name,'type',l.type,'enabled',l.enabled,
    'settings',jsonb_strip_nulls(jsonb_build_object('imdbListId',l.settings->>'imdbListId')),
    'mediaType',l.media_type,'qualityProfileId',l.quality_profile_id,'rootFolderId',l.root_folder_id,
    'qualityProfile',CASE WHEN p.id IS NOT NULL THEN jsonb_build_object('id',p.id,'name',p.name) END,
    'rootFolder',CASE WHEN r.id IS NOT NULL THEN jsonb_build_object('id',r.id,'path',r.path) END,
    'autoAdd',l.auto_add,'syncIntervalMinutes',l.sync_interval_minutes,
    'lastSyncedAt',l.last_synced_at,'updatedAt',l.updated_at)
    FROM import_lists l LEFT JOIN quality_profiles p ON p.id=l.quality_profile_id
    LEFT JOIN root_folders r ON r.id=l.root_folder_id";

async fn index(State(pool): State<PgPool>) -> Reply {
    sqlx::query_scalar::<_, Value>(&format!("{SELECT} ORDER BY l.name,l.id"))
        .fetch_all(&pool)
        .await
        .map(|rows| Json(Value::Array(rows)))
        .map_err(db)
}
async fn show(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    sqlx::query_scalar(&format!("{SELECT} WHERE l.id=$1"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(db)?
        .map(Json)
        .ok_or_else(missing)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    media_type: String,
    settings: Option<Value>,
    root_folder_id: Option<Uuid>,
    quality_profile_id: Option<Uuid>,
    enabled: Option<bool>,
    auto_add: Option<bool>,
    sync_interval_minutes: Option<i32>,
}
async fn create(
    State(pool): State<PgPool>,
    Json(data): Json<Config>,
) -> Result<(StatusCode, Json<Value>), Error> {
    save(pool, None, data)
        .await
        .map(|row| (StatusCode::CREATED, row))
}
async fn update(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(data): Json<Config>,
) -> Reply {
    save(pool, Some(id), data).await
}
async fn save(pool: PgPool, id: Option<Uuid>, data: Config) -> Reply {
    let name = data.name.trim();
    if name.is_empty()
        || name.chars().count() > 255
        || !matches!(data.media_type.as_str(), "movies" | "tv")
    {
        return Err(bad("Enter a name and choose movies or TV."));
    }
    let settings = match data.kind.as_str() {
        "imdb_list" => {
            json!({"imdbListId":data.settings.as_ref().and_then(|v|v["imdbListId"].as_str()).and_then(provider::imdb_id).ok_or_else(||bad("Enter an IMDb list ID like ls123456789."))?})
        }
        "simkl_watchlist" => json!({}),
        _ => return Err(bad("Unsupported provider")),
    };
    if data
        .sync_interval_minutes
        .is_some_and(|n| !(15..=10080).contains(&n))
    {
        return Err(bad("Interval out of range."));
    }
    if data.auto_add == Some(true) && data.root_folder_id.is_none() {
        return Err(bad("Select a folder to add titles."));
    }
    let compatible=sqlx::query_scalar::<_,bool>("SELECT ($1::uuid IS NULL OR EXISTS (SELECT FROM root_folders WHERE id=$1 AND (media_type IS NULL OR media_type=$3))) AND ($2::uuid IS NULL OR EXISTS (SELECT FROM quality_profiles WHERE id=$2 AND (media_type IS NULL OR media_type=$3)))")
        .bind(data.root_folder_id).bind(data.quality_profile_id).bind(&data.media_type).fetch_one(&pool).await.map_err(db)?;
    if !compatible {
        return Err(bad("Choose a compatible folder and quality profile."));
    }
    let sql = if id.is_some() {
        "UPDATE import_lists SET name=$2,type=$3::text::public.import_list_type,media_type=$4::text::public.import_list_media_type,settings=$5,
        root_folder_id=$6,quality_profile_id=$7,enabled=coalesce($8,enabled),auto_add=coalesce($9,auto_add),
        sync_interval_minutes=coalesce($10,sync_interval_minutes),updated_at=now() WHERE id=$1 RETURNING id"
    } else {
        "INSERT INTO import_lists(id,name,type,media_type,settings,root_folder_id,quality_profile_id,enabled,auto_add,sync_interval_minutes,created_at)
        VALUES($1,$2,$3::text::public.import_list_type,$4::text::public.import_list_media_type,$5,$6,$7,coalesce($8,true),coalesce($9,false),coalesce($10,360),now()) RETURNING id"
    };
    let key = sqlx::query_scalar::<_, Uuid>(sql)
        .bind(id.unwrap_or_else(Uuid::new_v4))
        .bind(name)
        .bind(&data.kind)
        .bind(data.media_type)
        .bind(settings)
        .bind(data.root_folder_id)
        .bind(data.quality_profile_id)
        .bind(data.enabled)
        .bind(data.auto_add)
        .bind(data.sync_interval_minutes)
        .fetch_optional(&pool)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    Ok(Json(json!({"id":key,"type":data.kind,"name":name})))
}
async fn remove(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Result<StatusCode, Error> {
    let n = sqlx::query("DELETE FROM import_lists WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .map_err(db)?
        .rows_affected();
    if n == 0 {
        return Err(missing());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Trigger {
    csv: Option<String>,
    preview: bool,
}
async fn sync(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    body: Option<Json<Trigger>>,
) -> Reply {
    run(&pool, id, body.map(|b| b.0).unwrap_or_default()).await
}
async fn run(pool: &PgPool, id: Uuid, input: Trigger) -> Reply {
    let Json(list) = show(State(pool.clone()), Path(id)).await?;
    if !matches!(list["mediaType"].as_str(), Some("movies" | "tv")) {
        return Err(bad("Only movie and TV lists are supported."));
    }
    if list["enabled"] != true {
        return Err(bad("Enable the list before syncing."));
    }
    let preview = input.preview || list["autoAdd"] != true;
    let items = provider::items(pool, &list, input.csv.as_deref()).await?;
    let count = items.len();
    let sample: Vec<_> = items.iter().take(6).map(|v| v.title.clone()).collect();
    let mut added = 0;
    let mut existing = 0;
    let mut held = Vec::new();
    let (mut deferred, mut reason) = (Vec::new(), None);
    if !preview {
        if count > 500 {
            return Err(bad("Split this list into groups of 500 titles or fewer."));
        }
        let cfg: Config =
            serde_json::from_value(list.clone()).map_err(|_| bad("Invalid list settings."))?;
        let root = cfg
            .root_folder_id
            .ok_or_else(|| bad("Select a destination folder."))?;
        let show = cfg.media_type == "tv";
        // Shows come without episodes, so a list never makes one of those wanted.
        let looks = if show {
            items.iter().map(|_| None).collect()
        } else {
            held::look(pool, &items).await?
        };
        let mut tx = pool.begin().await.map_err(db)?;
        // Do not import data fetched under stale settings.
        let current =
            sqlx::query_scalar::<_, Value>(&format!("{SELECT} WHERE l.id=$1 FOR UPDATE OF l"))
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?
                .ok_or_else(missing)?;
        if current != list {
            return Err(bad("The list changed. Reload and retry."));
        }
        for (mut item, look) in items.into_iter().zip(looks) {
            let looked = look.is_some();
            let look = look.unwrap_or_default();
            if let Some(why) = look.deferred {
                // Nothing is saved, so the next sync asks again.
                deferred.push(json!({"title":item.title,"year":item.year}));
                reason.get_or_insert(why);
                continue;
            }
            if look.owned {
                existing += 1;
                continue;
            }
            let found = look.left;
            // So that a check of the folder tells films apart, whatever IMDb calls them.
            item.tmdb_id = item.tmdb_id.or(look.tmdb);
            let title = item.title.clone();
            let Some(id) = hamster_discovery::import_video(
                &mut tx,
                item,
                show,
                root,
                cfg.quality_profile_id,
                found.is_none(),
            )
            .await?
            else {
                existing += 1;
                continue;
            };
            if !show && !looked {
                // Gone since, for example by an undo. Nobody has looked for its file.
                return Err((
                    StatusCode::CONFLICT,
                    Json(json!({"error":"The library changed. Sync the list again."})),
                ));
            }
            added += 1;
            held.extend(found.map(|found| {
                json!({"id":id,"title":title,"state":found.state,"unsure":found.unsure,"folders":found.folders})
            }));
        }
        sqlx::query("UPDATE import_lists SET last_synced_at=now(),updated_at=now() WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
    }
    Ok(Json(
        json!({"listId":id,"listName":list["name"],"itemsFound":count,"itemsAdded":added,"itemsExisting":existing,"errors":[],"preview":preview,"sample":sample,"held":held,"deferred":deferred,"deferredReason":reason}),
    ))
}
async fn sync_all(State(pool): State<PgPool>) -> Reply {
    let ids = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM import_lists WHERE enabled ORDER BY name,id LIMIT 21",
    )
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    if ids.len() > 20 {
        return Err(bad("More than 20 lists enabled. Sync individually."));
    }
    let mut results = Vec::new();
    let mut total = 0;
    let mut errors = 0;
    for id in ids {
        match run(&pool, id, Trigger::default()).await {
            Ok(Json(v)) => {
                total += v["itemsAdded"].as_u64().unwrap_or_default();
                results.push(v)
            }
            Err((_, Json(e))) => {
                errors += 1;
                results.push(json!({"listId":id,"errors":[e["error"]]}))
            }
        }
    }
    Ok(Json(
        json!({"results":results,"totalAdded":total,"totalErrors":errors}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn manual_lists() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::query("SET search_path=pg_temp,pg_catalog")
            .execute(&pool)
            .await?;
        for name in [
            "import_lists",
            "quality_profiles",
            "root_folders",
            "movies",
            "tv_shows",
            "app_settings",
        ] {
            sqlx::query(&format!(
                "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
            ))
            .execute(&pool)
            .await?;
        }
        let root:Uuid=sqlx::query_scalar("INSERT INTO root_folders(name,path,created_at) VALUES('Library','/media',now()) RETURNING id").fetch_one(&pool).await?;
        let config = |media, provider| {
            serde_json::from_value(json!({"name":"Collection","type":provider,"mediaType":media,"settings":{"imdbListId":"ls1234"},"autoAdd":true,"rootFolderId":root})).unwrap()
        };
        let data = save(pool.clone(), None, config("movies", "imdb_list"))
            .await
            .unwrap()
            .0;
        let key = serde_json::from_value(data["id"].clone()).unwrap();
        let upload = |preview| Trigger {
            csv: Some("Const,Title,Title Type,Year\ntt123,Movie One,Movie,2024".into()),
            preview,
        };
        let result = run(&pool, key, upload(true)).await.unwrap();
        assert_eq!(result.0["itemsFound"], 1);
        assert_eq!(result.0["itemsAdded"], 0);
        assert_eq!(
            run(&pool, key, upload(false)).await.unwrap().0["itemsAdded"],
            1
        );
        assert_eq!(
            run(&pool, key, upload(false)).await.unwrap().0["itemsExisting"],
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT imdb_id FROM movies")
                .fetch_one(&pool)
                .await?,
            "tt123"
        );
        let _ = save(pool.clone(), Some(key), config("tv", "simkl_watchlist"))
            .await
            .unwrap();
        sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('simklLibrary',$1,now())").bind(json!({"items":{"a":{"title":"Pilot","kind":"tv","status":"plantowatch","tmdbId":123}}})).execute(&pool).await?;
        assert_eq!(
            sync_all(State(pool.clone())).await.unwrap().0["totalAdded"],
            1
        );
        remove(State(pool.clone()), Path(key)).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT tmdb_id FROM tv_shows")
                .fetch_one(&pool)
                .await?,
            "123"
        );
        Ok(())
    }
}
