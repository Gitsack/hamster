//! Administrative review of existing scan records. No file operations.
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode as Status,
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
type Reply = Result<Json<Value>, Status>;
fn db(_: sqlx::Error) -> Status {
    Status::INTERNAL_SERVER_ERROR
}
pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/unmatched", get(list))
        .route("/unmatched/stats", get(stats))
        .route("/unmatched/{id}", get(show).put(update).delete(remove))
        .route("/unmatched/{id}/ignore", post(ignore))
        .route("/unmatched/bulk-update", post(bulk))
        .route("/unmatched/bulk-delete", post(drop_rows))
        .route("/blacklist", get(blocked))
        .route("/blacklist/{id}", delete(unblock))
        .route("/blacklist/media/{kind}/{id}", delete(clear))
        .route("/blacklist/cleanup", post(clean))
}
#[derive(Deserialize)]
struct Filter {
    status: Option<String>,
    offset: Option<u32>,
}
const FILES: &str = "SELECT json_build_object('id',id,'fileName',file_name,'relativePath',relative_path,'rootFolderId',root_folder_id,'mediaType',media_type,'size',file_size_bytes::text,'status',status,'parsedInfo',parsed_info) FROM unmatched_files";
async fn list(State(pool): State<PgPool>, Query(f): Query<Filter>) -> Reply {
    let rows:Vec<Value>=sqlx::query_scalar(&format!("{FILES} WHERE $1::text IS NULL OR status=$1 ORDER BY created_at DESC,id LIMIT 100 OFFSET $2")).bind(f.status).bind(i64::from(f.offset.unwrap_or_default())).fetch_all(&pool).await.map_err(db)?;
    Ok(Json(json!(rows)))
}
async fn show(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    sqlx::query_scalar(&format!("{FILES} WHERE id=$1"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(db)?
        .map(Json)
        .ok_or(Status::NOT_FOUND)
}
async fn stats(State(pool): State<PgPool>) -> Reply {
    sqlx::query_scalar("SELECT json_build_object('pending',count(*) FILTER(WHERE status='pending'),'matched',count(*) FILTER(WHERE status='matched'),'ignored',count(*) FILTER(WHERE status='ignored')) FROM unmatched_files").fetch_one(&pool).await.map(Json).map_err(db)
}
#[derive(Deserialize)]
struct Change {
    status: String,
}
#[derive(Deserialize)]
struct Batch {
    ids: Vec<Uuid>,
    status: String,
}
#[derive(Deserialize)]
struct Selection {
    ids: Vec<Uuid>,
}
async fn update(pool: State<PgPool>, Path(id): Path<Uuid>, Json(change): Json<Change>) -> Reply {
    bulk(
        pool,
        Json(Batch {
            ids: vec![id],
            status: change.status,
        }),
    )
    .await
}
async fn ignore(pool: State<PgPool>, id: Path<Uuid>) -> Reply {
    update(
        pool,
        id,
        Json(Change {
            status: "ignored".into(),
        }),
    )
    .await
}
async fn bulk(State(pool): State<PgPool>, Json(b): Json<Batch>) -> Reply {
    if b.ids.is_empty()
        || b.ids.len() > 500
        || !matches!(b.status.as_str(), "ignored" | "matched" | "pending")
    {
        return Err(Status::UNPROCESSABLE_ENTITY);
    }
    let n = sqlx::query("UPDATE unmatched_files SET status=$1,updated_at=now() WHERE id=ANY($2)")
        .bind(b.status)
        .bind(b.ids)
        .execute(&pool)
        .await
        .map_err(db)?
        .rows_affected();
    if n == 0 {
        return Err(Status::NOT_FOUND);
    }
    Ok(Json(json!({"updated":n})))
}
async fn remove(pool: State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    drop_rows(pool, Json(Selection { ids: vec![id] })).await
}
async fn drop_rows(State(pool): State<PgPool>, Json(b): Json<Selection>) -> Reply {
    if b.ids.is_empty() || b.ids.len() > 500 {
        return Err(Status::UNPROCESSABLE_ENTITY);
    }
    let n = sqlx::query("DELETE FROM unmatched_files WHERE id=ANY($1)")
        .bind(b.ids)
        .execute(&pool)
        .await
        .map_err(db)?
        .rows_affected();
    if n == 0 {
        return Err(Status::NOT_FOUND);
    }
    Ok(Json(json!({"deleted":n})))
}
async fn blocked(State(pool): State<PgPool>, Query(f): Query<Filter>) -> Reply {
    let rows:Vec<Value>=sqlx::query_scalar("SELECT json_build_object('id',id,'title',title,'indexer',indexer,'type',failure_type,'expiresAt',expires_at) FROM blacklisted_releases ORDER BY expires_at DESC,id LIMIT 100 OFFSET $1").bind(i64::from(f.offset.unwrap_or_default())).fetch_all(&pool).await.map_err(db)?;
    Ok(Json(json!(rows)))
}
async fn unblock(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let n = sqlx::query("DELETE FROM blacklisted_releases WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .map_err(db)?
        .rows_affected();
    if n == 0 {
        return Err(Status::NOT_FOUND);
    }
    Ok(Json(json!({"deleted":n})))
}
async fn clear(State(pool): State<PgPool>, Path((kind, id)): Path<(String, Uuid)>) -> Reply {
    let col = match kind.as_str() {
        "movie" => "movie_id",
        "album" => "album_id",
        "book" => "book_id",
        "episode" => "episode_id",
        _ => return Err(Status::BAD_REQUEST),
    };
    let n = sqlx::query(&format!("DELETE FROM blacklisted_releases WHERE {col}=$1"))
        .bind(id)
        .execute(&pool)
        .await
        .map_err(db)?
        .rows_affected();
    Ok(Json(json!({"deleted":n})))
}
async fn clean(State(pool): State<PgPool>) -> Reply {
    let n = sqlx::query("DELETE FROM blacklisted_releases WHERE expires_at<=now()")
        .execute(&pool)
        .await
        .map_err(db)?
        .rows_affected();
    Ok(Json(json!({"deleted":n})))
}
