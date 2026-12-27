//! Tag links and reversible library edits. The host enforces global write mode.
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;
mod bulk;
type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn problem(status: StatusCode, text: &str) -> Error {
    (status, Json(json!({"error":text})))
}
fn invalid(text: &str) -> Error {
    problem(StatusCode::UNPROCESSABLE_ENTITY, text)
}
fn missing() -> Error {
    problem(StatusCode::NOT_FOUND, "Tag or library item not found")
}
fn duplicate() -> Error {
    problem(StatusCode::CONFLICT, "This tag already exists")
}
fn db(e: sqlx::Error) -> Error {
    if e.as_database_error()
        .is_some_and(|err| err.is_unique_violation())
    {
        return duplicate();
    }
    tracing::error!(%e,"tag operation failed");
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not update library tags",
    )
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Movie,
    Tvshow,
    Artist,
    Author,
    Album,
    Book,
}
use Kind::*;
impl Kind {
    fn table(self) -> &'static str {
        match self {
            Movie => "movies",
            Tvshow => "tv_shows",
            Artist => "artists",
            Author => "authors",
            Book => "books",
            Album => "albums",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Movie => "movie",
            Tvshow => "tvshow",
            Artist => "artist",
            Author => "author",
            Book => "book",
            Album => "album",
        }
    }
    fn media(self) -> &'static str {
        match self {
            Movie => "movies",
            Tvshow => "tv",
            Artist | Album => "music",
            Author | Book => "books",
        }
    }
}

async fn permission(
    Extension(user): Extension<User>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !req.method().is_safe() && !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(req).await)
}
pub fn router() -> Router<PgPool> {
    let mut routes = Router::new()
        .route("/tags", get(index).post(create))
        .route("/tags/media", get(item))
        .route("/tags/catalog", get(bulk::catalog))
        .route("/tags/{id}", get(show).put(rename).delete(remove))
        .route("/tags/{id}/media", get(media))
        .route("/tags/{id}/assign", post(assign))
        .route("/tags/{id}/unassign", post(unassign))
        .route("/tags/{id}/bulk-assign", post(assign_many))
        .route("/tags/{id}/bulk-unassign", post(unassign_many));
    for kind in [Movie, Tvshow, Album, Book, Artist, Author] {
        routes = routes.route(
            &format!("/{}s/bulk", kind.key()),
            post(bulk::edit).layer(Extension(kind)),
        );
    }
    routes.route_layer(middleware::from_fn(permission))
}
async fn index(State(pool): State<PgPool>) -> Reply {
    let rows=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',t.id,'name',t.name,'createdAt',t.created_at,'updatedAt',t.updated_at,'mediaCount',coalesce(m.n,0)) FROM tags t LEFT JOIN (SELECT tag_id,count(*) n FROM media_tags GROUP BY tag_id) m ON m.tag_id=t.id ORDER BY lower(t.name),t.id").fetch_all(&pool).await.map_err(db)?;
    Ok(Json(Value::Array(rows)))
}
async fn show(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    sqlx::query_scalar("SELECT jsonb_build_object('id',t.id,'name',t.name,'createdAt',t.created_at,'updatedAt',t.updated_at,'media',
        coalesce((SELECT jsonb_object_agg(kind,ids) FROM (SELECT media_type kind,jsonb_agg(media_id ORDER BY created_at DESC) ids FROM media_tags WHERE tag_id=t.id GROUP BY media_type) m),'{}'))
        FROM tags t WHERE t.id=$1").bind(id).fetch_optional(&pool).await.map_err(db)?.map(Json).ok_or_else(missing)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filter {
    media_type: Option<Kind>,
}
async fn media(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Query(filter): Query<Filter>,
) -> Reply {
    let rows=sqlx::query_scalar::<_,Value>("SELECT (SELECT coalesce(jsonb_agg(jsonb_build_object('id',id,'tagId',tag_id,'mediaType',media_type,'mediaId',media_id,'createdAt',created_at) ORDER BY created_at DESC),'[]') FROM media_tags WHERE tag_id=$1 AND ($2::text IS NULL OR media_type=$2)) FROM tags WHERE id=$1")
        .bind(id).bind(filter.media_type.map(Kind::key)).fetch_optional(&pool).await.map_err(db)?.ok_or_else(missing)?;
    Ok(Json(rows))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    media_type: Kind,
    media_id: Uuid,
}
async fn item(State(pool): State<PgPool>, Query(link): Query<Item>) -> Reply {
    let rows=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',t.id,'name',t.name) FROM tags t JOIN media_tags m ON m.tag_id=t.id WHERE m.media_type=$1 AND m.media_id=$2 ORDER BY lower(t.name)")
        .bind(link.media_type.key()).bind(link.media_id).fetch_all(&pool).await.map_err(db)?;
    Ok(Json(Value::Array(rows)))
}
#[derive(Deserialize)]
struct Name {
    name: String,
}
async fn create(
    State(pool): State<PgPool>,
    Json(input): Json<Name>,
) -> Result<(StatusCode, Json<Value>), Error> {
    save(pool, None, input.name.trim())
        .await
        .map(|row| (StatusCode::CREATED, row))
}
async fn rename(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(input): Json<Name>,
) -> Reply {
    save(pool, Some(id), input.name.trim()).await
}
async fn save(pool: PgPool, id: Option<Uuid>, name: &str) -> Reply {
    if name.is_empty() || name.chars().count() > 255 {
        return Err(invalid("Enter a name of up to 255 characters"));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("LOCK TABLE tags IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM tags WHERE lower(name)=lower($1) AND id IS DISTINCT FROM $2)",
    )
    .bind(name)
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?
    {
        return Err(duplicate());
    }
    let sql = if id.is_some() {
        "UPDATE tags SET name=$2,updated_at=now() WHERE id=$1 RETURNING id"
    } else {
        "INSERT INTO tags(id,name,created_at) VALUES($1,$2,now()) RETURNING id"
    };
    let key = sqlx::query_scalar::<_, Uuid>(sql)
        .bind(id.unwrap_or_else(Uuid::new_v4))
        .bind(name)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":key,"name":name})))
}
async fn remove(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Result<StatusCode, Error> {
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("SELECT id FROM tags WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM indexer_tags WHERE tag_id=$1) OR EXISTS(SELECT 1 FROM download_client_tags WHERE tag_id=$1)").bind(id).fetch_one(&mut *tx).await.map_err(db)?{
        return Err(problem(StatusCode::CONFLICT,"This tag is used by a connection"))
    }
    sqlx::query("DELETE FROM tags WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Batch {
    media_type: Kind,
    media_ids: Vec<Uuid>,
}
async fn assign(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(link): Json<Item>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let result = links(
        pool,
        id,
        Batch {
            media_type: link.media_type,
            media_ids: vec![link.media_id],
        },
        true,
    )
    .await?;
    let status = if result.0["assigned"] == 1 {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(result.0["first"].clone())))
}
async fn unassign(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(link): Json<Item>,
) -> Result<StatusCode, Error> {
    let result = links(
        pool,
        id,
        Batch {
            media_type: link.media_type,
            media_ids: vec![link.media_id],
        },
        false,
    )
    .await?;
    if result.0["removed"] == 0 {
        return Err(missing());
    }
    Ok(StatusCode::NO_CONTENT)
}
async fn assign_many(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(batch): Json<Batch>,
) -> Reply {
    links(pool, id, batch, true).await
}
async fn unassign_many(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(batch): Json<Batch>,
) -> Reply {
    links(pool, id, batch, false).await
}

async fn lock_items(c: &mut PgConnection, kind: Kind, ids: &mut Vec<Uuid>) -> Result<(), Error> {
    if !(1..=500).contains(&ids.len()) {
        return Err(invalid("Select between 1 and 500 items"));
    }
    ids.sort_unstable();
    ids.dedup();
    let sql = format!(
        "SELECT id FROM {} WHERE id=ANY($1) ORDER BY id FOR UPDATE",
        kind.table()
    );
    let rows = sqlx::query(&sql)
        .bind(&*ids)
        .fetch_all(c)
        .await
        .map_err(db)?;
    if rows.len() != ids.len() {
        return Err(missing());
    }
    Ok(())
}
async fn links(pool: PgPool, id: Uuid, mut batch: Batch, add: bool) -> Reply {
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query("SELECT id FROM tags WHERE id=$1 FOR KEY SHARE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    lock_items(&mut tx, batch.media_type, &mut batch.media_ids).await?;
    let sql = if add {
        "INSERT INTO media_tags(tag_id,media_type,media_id,created_at) SELECT $1,$2,unnest($3::uuid[]),now() ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM media_tags WHERE tag_id=$1 AND media_type=$2 AND media_id=ANY($3)"
    };
    let count = sqlx::query(sql)
        .bind(id)
        .bind(batch.media_type.key())
        .bind(&batch.media_ids)
        .execute(&mut *tx)
        .await
        .map_err(db)?
        .rows_affected();
    let first = if add && batch.media_ids.len() == 1 {
        sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'tagId',tag_id,'mediaType',media_type,'mediaId',media_id,'createdAt',created_at) FROM media_tags WHERE tag_id=$1 AND media_type=$2 AND media_id=$3").bind(id).bind(batch.media_type.key()).bind(batch.media_ids[0]).fetch_one(&mut *tx).await.map_err(db)?
    } else {
        Value::Null
    };
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({(if add{"assigned"}else{"removed"}):count,"skipped":batch.media_ids.len() as u64-count,"first":first}),
    ))
}
