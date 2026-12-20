//! Admin-only, explicit movie and episode copy creation. No automatic backfill, promotion
//! or removal of original files. The server applies its write guard.
mod encode;
mod queue;
mod swap;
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
        .route(
            "/tvshows/{id}/versions",
            get(queue::episodes).post(queue::tv),
        )
        .route(
            "/versionprofiles/{id}/backfill",
            axum::routing::post(queue::backfill),
        )
        .route("/movies/{id}/versions", get(list).post(start))
        .route("/versions/{id}/download", get(download))
        .route("/versions/{id}/promote", axum::routing::post(swap::movie))
        .route(
            "/tvshows/{id}/versions/promote",
            axum::routing::post(swap::episode),
        )
        .route("/versions/{id}", axum::routing::delete(swap::unlink))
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
    #[serde(default)]
    for_movies: Option<bool>,
    #[serde(default)]
    for_tv: Option<bool>,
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
    let (movies, tv) = if let Some(id) = id {
        let (movies, tv) = sqlx::query_as::<_, (bool, bool)>(
            "SELECT for_movies,for_tv FROM version_profiles WHERE id=$1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
        (p.for_movies.unwrap_or(movies), p.for_tv.unwrap_or(tv))
    } else {
        (p.for_movies.unwrap_or(true), p.for_tv.unwrap_or(false))
    };
    if !movies && !tv {
        return Err(bad("Select movies or TV."));
    }
    let sql = if id.is_some() {
        "UPDATE version_profiles SET name=$1,max_height=$3,quality=$4,audio=$5,subtitles=$6,for_movies=$8,for_tv=$9,updated_at=now() WHERE label=$2 AND id=$7"
    } else {
        "INSERT INTO version_profiles(name,label,max_height,quality,audio,subtitles,id,for_movies,for_tv,auto,created_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,false,now())"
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
        .bind(movies)
        .bind(tv)
        .execute(pool)
        .await
        .map_err(db)?;
    if result.rows_affected() == 0 {
        return Err(bad("Check the movie profile and keep its existing label."));
    }
    load(pool, false)
        .await?
        .into_iter()
        .find(|row| row["id"] == json!(id))
        .map(Json)
        .ok_or_else(missing)
}
async fn remove(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let result=sqlx::query("DELETE FROM version_profiles WHERE id=$1 AND NOT auto
        AND NOT EXISTS(SELECT 1 FROM media_versions WHERE profile_id=$1 AND status IN ('queued','encoding'))")
        .bind(id).execute(&pool).await.map_err(db)?;
    if result.rows_affected() == 0 {
        return Err(error(
            StatusCode::CONFLICT,
            "Only inactive, manual profiles can be removed.",
        ));
    }
    Ok(Json(json!({"id":id,"deleted":true})))
}
async fn list(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let versions=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'profileId',profile_id,'label',label,
        'status',status,'path',relative_path,'size',size_bytes,'error',error,'encoder',encoder,'completedAt',completed_at,
        'downloadUrl',CASE WHEN status='ready' THEN '/api/v1/versions/'||id||'/download' END,
        'retry',status='failed' OR (status IN ('encoding','queued') AND encoder IN ('libx264','rust-queue') AND heartbeat_at < now()-interval '10 minutes'))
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
    queue::launch(pool, make.profile_id, queue::Scope::Movie(movie), 1).await
}
async fn process(
    pool: &PgPool,
    id: Uuid,
    root: String,
    path: String,
    profile: Profile,
    jobs: &[Uuid],
) {
    let work = tokio::time::timeout(Duration::from_secs(86400), encode::run(root, path, profile));
    tokio::pin!(work);
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _=tick.tick()=>{
                if !matches!(sqlx::query_scalar::<_,bool>("WITH alive AS (
                    UPDATE media_versions SET heartbeat_at=now()
                    WHERE id=ANY($1) AND ((id=$2 AND status='encoding' AND encoder='libx264') OR
                        (status='queued' AND encoder='rust-queue')) RETURNING id)
                    SELECT EXISTS(SELECT 1 FROM alive WHERE id=$2)")
                    .bind(jobs).bind(id).fetch_one(pool).await,Ok(true)){break}
            }
            result=&mut work=>{
                match result.unwrap_or(Err("Encoding timed out")){
                    Ok((path,size,info))=>{
                        let _=sqlx::query("UPDATE media_versions SET status='ready',relative_path=$2,size_bytes=$3,media_info=$4,
                            heartbeat_at=null,completed_at=now(),updated_at=now() WHERE id=$1 AND status='encoding'")
                            .bind(id).bind(path).bind(size).bind(info).execute(pool).await;
                    }
                    Err(reason)=>{
                        let _=sqlx::query("UPDATE media_versions SET status='failed',error=$2,heartbeat_at=null,updated_at=now()
                            WHERE id=$1 AND status='encoding'").bind(id).bind(reason).execute(pool).await;
                    }
                }
                break
            }
        }
    }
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
    let (root,path)=sqlx::query_as::<_,(String,String)>("SELECT r.path,v.relative_path FROM media_versions v LEFT JOIN movies m ON m.id=v.movie_id LEFT JOIN tv_shows t ON t.id=v.tv_show_id
        JOIN root_folders r ON r.id=coalesce(m.root_folder_id,t.root_folder_id) WHERE v.id=$1 AND v.status='ready' AND v.relative_path IS NOT NULL")
        .bind(id).fetch_optional(&pool).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
    let file = hamster_playback::file::open(root, path).await?;
    if opts.play && method != Method::HEAD {
        return hamster_transcode::stream(file.file, false, 0.0).await;
    }
    file.serve(headers, method == Method::HEAD, !opts.play)
        .await
}
