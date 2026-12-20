//! Admin-only, explicit movie copy creation. No automatic backfill, promotion
//! or removal of original files. The server applies its write guard.
mod encode;
#[cfg(test)]
mod tests;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, Method, StatusCode},
    response::Response,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;
use tokio::sync::Semaphore;
use uuid::Uuid;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/versionprofiles", get(profiles).post(create))
        .route(
            "/versionprofiles/{id}",
            axum::routing::put(update).delete(remove),
        )
        .route("/movies/{id}/versions", get(list).post(start))
        .route("/versions/{id}/download", get(download))
}

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn error(code: StatusCode, text: &str) -> Error {
    (code, Json(json!({"error":text})))
}
fn bad(text: &str) -> Error {
    error(StatusCode::BAD_REQUEST, text)
}
fn missing() -> Error {
    error(StatusCode::NOT_FOUND, "Not found")
}
fn db(e: sqlx::Error) -> Error {
    if e.as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        return error(StatusCode::CONFLICT, "That label is already in use.");
    }
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Version database unavailable",
    )
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Profile {
    name: String,
    label: String,
    max_height: i32,
    quality: String,
    audio: String,
    subtitles: bool,
}
impl Profile {
    fn validate(&self) -> Result<(), Error> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || !encode::safe_label(&self.label)
        {
            return Err(bad(
                "Names and file labels must be 1–64 characters. Use a simple label without punctuation.",
            ));
        }
        if !matches!(self.max_height, 480 | 720 | 1080 | 2160)
            || !matches!(self.quality.as_str(), "small" | "balanced" | "high")
            || !matches!(self.audio.as_str(), "stereo" | "surround")
        {
            return Err(bad("Unsupported profile settings"));
        }
        Ok(())
    }
}
async fn load(pool: &PgPool, movies: bool) -> Result<Vec<Value>, Error> {
    sqlx::query_scalar("SELECT jsonb_build_object('id',p.id,'name',name,'label',label,'maxHeight',max_height,
        'quality',quality,'audio',audio,'subtitles',subtitles,'auto',auto,'forMovies',for_movies,'forTv',for_tv,
        'counts',coalesce((SELECT jsonb_object_agg(status,n) FROM (SELECT status,count(*) n FROM media_versions v
            WHERE v.label=p.label GROUP BY status) counts),'{}'::jsonb))
        FROM version_profiles p WHERE NOT $1 OR for_movies ORDER BY created_at,id")
        .bind(movies).fetch_all(pool).await.map_err(db)
}
async fn profiles(State(pool): State<PgPool>) -> Reply {
    Ok(Json(json!({"profiles":load(&pool,false).await?})))
}
async fn create(State(pool): State<PgPool>, Json(p): Json<Profile>) -> Reply {
    save(&pool, None, p).await
}
async fn update(State(pool): State<PgPool>, Path(id): Path<Uuid>, Json(p): Json<Profile>) -> Reply {
    save(&pool, Some(id), p).await
}
async fn save(pool: &PgPool, id: Option<Uuid>, p: Profile) -> Reply {
    p.validate()?;
    let sql = if id.is_some() {
        "UPDATE version_profiles SET name=$1,max_height=$3,quality=$4,audio=$5,subtitles=$6,updated_at=now() WHERE label=$2 AND id=$7 AND for_movies"
    } else {
        "INSERT INTO version_profiles(name,label,max_height,quality,audio,subtitles,id,for_movies,for_tv,auto,created_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,true,false,false,now())"
    };
    let id = id.unwrap_or_else(Uuid::new_v4);
    let result = sqlx::query(sql)
        .bind(p.name.trim())
        .bind(p.label)
        .bind(p.max_height)
        .bind(p.quality)
        .bind(p.audio)
        .bind(p.subtitles)
        .bind(id)
        .execute(pool)
        .await
        .map_err(db)?;
    if result.rows_affected() == 0 {
        return Err(bad("Check the movie profile and keep its existing label."));
    }
    load(pool, true)
        .await?
        .into_iter()
        .find(|row| row["id"] == json!(id))
        .map(Json)
        .ok_or_else(missing)
}
async fn remove(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let result=sqlx::query("DELETE FROM version_profiles WHERE id=$1 AND for_movies AND NOT for_tv AND NOT auto
        AND NOT EXISTS(SELECT 1 FROM media_versions WHERE profile_id=$1 AND status IN ('queued','encoding'))")
        .bind(id).execute(&pool).await.map_err(db)?;
    if result.rows_affected() == 0 {
        return Err(error(
            StatusCode::CONFLICT,
            "Only inactive, manual movie profiles can be removed.",
        ));
    }
    Ok(Json(json!({"id":id,"deleted":true})))
}
async fn list(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let versions=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'profileId',profile_id,'label',label,
        'status',status,'path',relative_path,'size',size_bytes,'error',error,'encoder',encoder,'completedAt',completed_at,
        'downloadUrl',CASE WHEN status='ready' THEN '/api/v1/versions/'||id||'/download' END,
        'retry',status='failed' OR (status='encoding' AND encoder='libx264' AND heartbeat_at < now()-interval '10 minutes'))
        FROM media_versions WHERE movie_id=$1 ORDER BY created_at").bind(id).fetch_all(&pool).await.map_err(db)?;
    Ok(Json(
        json!({"versions":versions,"profiles":load(&pool,true).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Make {
    profile_id: Uuid,
}
static ENCODER: Semaphore = Semaphore::const_new(1);
async fn start(
    State(pool): State<PgPool>,
    Path(movie): Path<Uuid>,
    Json(make): Json<Make>,
) -> Reply {
    let slot = ENCODER.try_acquire().map_err(|_| {
        error(
            StatusCode::TOO_MANY_REQUESTS,
            "Another copy is being encoded.",
        )
    })?;
    let p = load(&pool, true)
        .await?
        .into_iter()
        .find(|v| v["id"] == json!(make.profile_id))
        .ok_or_else(missing)?;
    let profile: Profile = serde_json::from_value(p).map_err(|_| bad("Invalid profile"))?;
    profile.validate()?;
    let (root,path)=sqlx::query_as::<_,(String,String)>("SELECT r.path,f.relative_path FROM movie_files f
        JOIN movies m ON f.movie_id=m.id JOIN root_folders r ON r.id=m.root_folder_id
        WHERE m.id=$1 AND f.version_label IS NULL ORDER BY coalesce(f.date_added,f.created_at) DESC,f.id LIMIT 1")
        .bind(movie).fetch_optional(&pool).await.map_err(db)?.ok_or_else(||bad("No original movie file available."))?;
    let id=sqlx::query_scalar::<_,Uuid>("INSERT INTO media_versions(movie_id,profile_id,label,status,encoder,heartbeat_at,created_at)
        VALUES($1,$2,$3,'encoding','libx264',now(),now()) ON CONFLICT(movie_id,label) DO UPDATE SET
        profile_id=$2,status='encoding',encoder='libx264',heartbeat_at=now(),updated_at=now(),error=null
        WHERE media_versions.relative_path IS NULL AND NOT media_versions.keep_only AND media_versions.staged_source_path IS NULL
          AND (media_versions.status='failed' OR (media_versions.status='encoding' AND media_versions.encoder='libx264'
             AND media_versions.heartbeat_at < now()-interval '10 minutes'))
        RETURNING id").bind(movie).bind(make.profile_id).bind(&profile.label).fetch_optional(&pool).await.map_err(db)?
        .ok_or_else(||error(StatusCode::CONFLICT,"A copy already exists or is in progress."))?;
    tokio::spawn(async move {
        let _slot = slot;
        let work =
            tokio::time::timeout(Duration::from_secs(86400), encode::run(root, path, profile));
        tokio::pin!(work);
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                _=tick.tick()=>{
                    if !matches!(sqlx::query("UPDATE media_versions SET heartbeat_at=now() WHERE id=$1 AND status='encoding'")
                        .bind(id).execute(&pool).await,Ok(r) if r.rows_affected()==1){break}
                }
                result=&mut work=>{
                    match result.unwrap_or(Err("Encoding timed out")){
                        Ok((path,size,info))=>{
                            let _=sqlx::query("UPDATE media_versions SET status='ready',relative_path=$2,size_bytes=$3,media_info=$4,
                                heartbeat_at=null,completed_at=now(),updated_at=now() WHERE id=$1 AND status='encoding'")
                                .bind(id).bind(path).bind(size).bind(info).execute(&pool).await;
                        }
                        Err(reason)=>{
                            let _=sqlx::query("UPDATE media_versions SET status='failed',error=$2,heartbeat_at=null,updated_at=now()
                                WHERE id=$1 AND status='encoding'").bind(id).bind(reason).execute(&pool).await;
                        }
                    }
                    break
                }
            }
        }
    });
    Ok(Json(json!({"id":id,"queued":true,"status":"encoding"})))
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Options {
    play: bool,
}
async fn download(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Query(opts): Query<Options>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let (root,path)=sqlx::query_as::<_,(String,String)>("SELECT r.path,v.relative_path FROM media_versions v JOIN movies m ON m.id=v.movie_id
        JOIN root_folders r ON r.id=m.root_folder_id WHERE v.id=$1 AND v.status='ready' AND v.relative_path IS NOT NULL")
        .bind(id).fetch_optional(&pool).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
    let file = hamster_playback::file::open(root, path).await?;
    if opts.play && method != Method::HEAD {
        return hamster_transcode::stream(file.file, false, 0.0).await;
    }
    file.serve(headers, method == Method::HEAD, !opts.play)
        .await
}
