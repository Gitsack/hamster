//! Administrative endpoints mounted behind the server's administrator middleware.
mod backups;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, time::timeout};

type Error = (StatusCode, Json<Value>);
fn error(status: StatusCode, message: &str) -> Error {
    (status, Json(json!({"error":message})))
}
static START: OnceLock<Instant> = OnceLock::new();
fn uptime() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_secs()
}
pub fn router() -> Router<PgPool> {
    START.get_or_init(Instant::now);
    Router::new()
        .route("/system/info", get(info))
        .route("/system/health-summary", get(report))
        .route("/system/health/check", post(report))
        .route("/system/tasks", get(tasks))
        .route("/system/tasks/{id}", put(update))
        .route("/system/tasks/{id}/run", post(run))
        .route("/system/backup", get(backups::list).post(backups::create))
        .route(
            "/system/backup/{name}",
            axum::routing::delete(backups::remove),
        )
        .route(
            "/system/backup/{name}/restore",
            axum::routing::post(backups::restore),
        )
        .route("/system/backup/{name}/download", get(backups::download))
}
async fn info() -> Json<Value> {
    Json(
        json!({"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"uptime":uptime()}),
    )
}
pub async fn health(State(pool): State<PgPool>) -> (StatusCode, Json<Value>) {
    let ok = matches!(
        timeout(
            Duration::from_secs(3),
            sqlx::query("SELECT 1").execute(&pool)
        )
        .await,
        Ok(Ok(_))
    );
    let (code, status) = if ok {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "error")
    };
    (
        code,
        Json(
            json!({"status":status,"uptime":uptime(),"timestamp":chrono::Utc::now(),"checks":[{"name":"database","status":status}]}),
        ),
    )
}

async fn tasks(State(pool): State<PgPool>) -> Result<Json<Value>, Error> {
    let legacy:Vec<Value>=sqlx::query_scalar("SELECT json_build_object('id',id,'name',name,'type',type,'intervalMinutes',interval_minutes,'enabled',enabled,'lastRunAt',last_run_at,'nextRunAt',next_run_at,'lastStatus',last_status,'lastDurationMs',last_duration_ms) FROM scheduled_tasks ORDER BY name").fetch_all(&pool).await.map_err(|_|error(StatusCode::SERVICE_UNAVAILABLE,"Could not load task history"))?;
    Ok(Json(
        json!({"tasks":[hamster_jobs::monitor_status()],"legacyTasks":legacy}),
    ))
}
#[derive(Deserialize)]
struct Change {
    enabled: bool,
}
async fn ensure_monitor(pool: &PgPool, id: &str) -> Result<(), Error> {
    if id == "download-monitor" {
        return Ok(());
    }
    let kind =
        sqlx::query_scalar::<_, String>("SELECT type::text FROM scheduled_tasks WHERE id::text=$1")
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "Cannot load task"))?;
    match kind.as_deref() {
        Some("download_monitor") => Ok(()),
        Some(_) => Err(error(
            StatusCode::CONFLICT,
            "This task runs in the legacy service",
        )),
        None => Err(error(StatusCode::NOT_FOUND, "Unknown task")),
    }
}
async fn update(
    State(pool): State<PgPool>,
    Path(id): Path<String>,
    Json(input): Json<Change>,
) -> Result<Json<Value>, Error> {
    ensure_monitor(&pool, &id).await?;
    if hamster_jobs::monitor_status()["enabled"] != true {
        return Err(error(
            StatusCode::CONFLICT,
            "Start the server with HAMSTER_JOBS=1 to enable monitoring",
        ));
    }
    hamster_jobs::pause_monitor(!input.enabled);
    Ok(Json(json!({"task":hamster_jobs::monitor_status()})))
}
async fn run(State(pool): State<PgPool>, Path(id): Path<String>) -> Result<Json<Value>, Error> {
    ensure_monitor(&pool, &id).await?;
    hamster_jobs::refresh_now(&pool).await.map_err(|s| {
        error(
            s,
            if s == StatusCode::CONFLICT {
                "Another refresh is in progress"
            } else {
                "Could not refresh all clients"
            },
        )
    })?;
    Ok(Json(json!({"task":hamster_jobs::monitor_status()})))
}

static CHECKS: Semaphore = Semaphore::const_new(1);
async fn report(State(pool): State<PgPool>) -> Result<Json<Value>, Error> {
    let _guard = CHECKS
        .try_acquire()
        .map_err(|_| error(StatusCode::CONFLICT, "A folder check is already running"))?;
    let started = Instant::now();
    let data = timeout(
        Duration::from_secs(3),
        sqlx::query_as::<_, (String, String, Vec<String>)>(hamster_storage::FOLDERS)
            .fetch_all(&pool),
    )
    .await;
    let Ok(Ok(roots)) = data else {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Database unavailable",
        ));
    };
    let latency = started.elapsed().as_millis();
    // Check every folder at once, so one stalled share cannot hide the others.
    let mut checks = tokio::task::JoinSet::new();
    for (index, (name, path, known)) in roots.into_iter().enumerate() {
        let pool = pool.clone();
        checks.spawn(async move {
            let wait = Duration::from_secs(5);
            let mut problem = hamster_storage::check(&path, known, wait).await.err();
            if problem == Some(hamster_storage::Offline::Unmounted)
                && let Ok(Ok(known)) = timeout(wait, hamster_storage::wider(&pool, &path)).await
            {
                problem = hamster_storage::check(&path, known, wait).await.err();
            }
            let status = if problem.is_none() { "ok" } else { "error" };
            (index, json!({"name":name,"path":path,"status":status,"problem":problem.map(|p| p.code())}))
        });
    }
    let mut folders = checks.join_all().await;
    folders.sort_by_key(|(index, _)| *index);
    let folders = folders.into_iter().map(|(_, v)| v).collect::<Vec<_>>();
    let status = if folders.iter().all(|v| v["status"] == "ok") {
        "ok"
    } else {
        "error"
    };
    Ok(Json(
        json!({"level":status,"checkedAt":chrono::Utc::now(),"checks":[{"name":"database","status":"ok","latencyMs":latency},{"name":"rootFolders","status":status}],"rootFolders":folders}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing at a migrated test database"]
    async fn database_and_storage_health() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TEMP TABLE root_folders(id uuid,name text,path text); INSERT INTO root_folders(name,path) VALUES('Unreachable','/hamster-missing-system-test-93648')").execute(&pool).await.unwrap();
        assert_eq!(health(State(pool.clone())).await.0, StatusCode::OK);
        let checks = report(State(pool.clone())).await.unwrap().0;
        assert_eq!(checks["level"], "error");
        assert_eq!(checks["rootFolders"][0]["name"], "Unreachable");
        assert_eq!(checks["rootFolders"][0]["problem"], "unreadable");
        let status = tasks(State(pool.clone())).await.unwrap().0;
        assert_eq!(status["tasks"][0]["id"], "download-monitor");
        assert!(status["legacyTasks"].is_array());
        pool.close().await;
        assert_eq!(health(State(pool)).await.0, StatusCode::SERVICE_UNAVAILABLE);
    }
}
mod database;
pub use database::database_url;
