//! Mount under the admin/write guard. Never serialize stored connection records.
mod delivery;
mod mapping;
pub use mapping::service_url;
mod store;

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::Semaphore;
use uuid::Uuid;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn bad(message: &str) -> Error {
    (StatusCode::BAD_REQUEST, Json(json!({"error":message})))
}
fn db(_: sqlx::Error) -> Error {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Integration database unavailable"})),
    )
}
fn missing() -> Error {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error":"Connection not found"})),
    )
}

#[derive(Copy, Clone, PartialEq)]
enum Kind {
    Webhook,
    Notification,
    Server,
}
use Kind::*;
impl Kind {
    fn table(self) -> &'static str {
        match self {
            Webhook => "webhooks",
            Notification => "notification_providers",
            Server => "media_server_configs",
        }
    }
}
const EVENTS: [(&str, &str); 10] = [
    ("grab", "on_grab"),
    ("download.completed", "on_download_complete"),
    ("import.completed", "on_import_complete"),
    ("import.failed", "on_import_failed"),
    ("upgrade", "on_upgrade"),
    ("rename", "on_rename"),
    ("delete", "on_delete"),
    ("health.issue", "on_health_issue"),
    ("health.restored", "on_health_restored"),
    ("problem.reported", "on_problem_reported"),
];
const PROVIDERS: [&str; 6] = ["discord", "slack", "gotify", "ntfy", "telegram", "pushover"];
pub fn router() -> Router<PgPool> {
    let mut router = Router::new().route("/notifications/types", get(|| async { Json(PROVIDERS) }));
    for (kind, path) in [
        (Webhook, "/webhooks"),
        (Notification, "/notifications"),
        (Server, "/mediaservers"),
    ] {
        let mut r = Router::new()
            .route(path, get(store::list).post(store::create))
            .route(
                &format!("{path}/{{id}}"),
                get(store::show).put(store::update).delete(store::remove),
            )
            .route(&format!("{path}/{{id}}/test"), post(test));
        if kind == Server {
            r = r.route("/mediaservers/{id}/refresh", post(refresh));
        } else {
            r = r
                .route(&format!("{path}/history"), get(history).delete(clear_all))
                .route(
                    &format!("{path}/{{id}}/history"),
                    get(one_history).delete(clear_one),
                );
        }
        router = router.merge(r.layer(Extension(kind)));
    }
    router
}

fn public(row: &Value, kind: Kind) -> Value {
    let mut item =
        json!({"id":row["id"],"name":row["name"],"type":row["type"],"enabled":row["enabled"]});
    if kind == Server {
        item["host"] = if delivery::host(&row["host"]) {
            row["host"].clone()
        } else {
            Value::Null
        };
        item["port"] = row["port"].clone();
        item["useSsl"] = row["use_ssl"].clone();
        item["librarySections"] = row["library_sections"].clone();
    } else {
        item["events"] = json!(
            EVENTS
                .iter()
                .filter(|(_, col)| row[*col] == true)
                .map(|(event, _)| event)
                .collect::<Vec<_>>()
        );
        if kind == Webhook {
            item["method"] = row["method"].clone();
        }
    }
    item
}

async fn test(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
) -> Reply {
    let row = store::find(&pool, kind, id).await?;
    let success = if kind == Server {
        delivery::server(&row, false).await.is_ok()
    } else {
        deliver(
            &pool,
            kind,
            &row,
            "test",
            &json!({"title":"Hamster connection test"}),
        )
        .await?
    };
    result(success)
}
async fn refresh(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    let row = store::find(&pool, Server, id).await?;
    result(delivery::server(&row, true).await.is_ok())
}
fn result(ok: bool) -> Reply {
    if ok {
        Ok(Json(json!({"success":true})))
    } else {
        Err((
            StatusCode::BAD_GATEWAY,
            Json(json!({"error":"Delivery failed. Verify the destination and credentials."})),
        ))
    }
}

async fn history(State(pool): State<PgPool>, Extension(kind): Extension<Kind>) -> Reply {
    log(&pool, kind, None).await
}
async fn one_history(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
) -> Reply {
    log(&pool, kind, Some(id)).await
}
async fn clear_all(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Json(body): Json<Value>,
) -> Reply {
    clear_log(&pool, kind, None, body).await
}
async fn clear_one(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Reply {
    clear_log(&pool, kind, Some(id), body).await
}
async fn clear_log(pool: &PgPool, kind: Kind, id: Option<Uuid>, body: Value) -> Reply {
    if body["confirm"] != "clear-history" {
        return Err(bad("Confirm clearing delivery history"));
    }
    let sql = match kind {
        Webhook => "DELETE FROM webhook_history WHERE $1::uuid IS NULL OR webhook_id=$1",
        Notification => "DELETE FROM notification_history WHERE $1::uuid IS NULL OR provider_id=$1",
        Server => return Err(missing()),
    };
    let count = sqlx::query(sql)
        .bind(id)
        .execute(pool)
        .await
        .map_err(db)?
        .rows_affected();
    Ok(Json(json!({"deleted":count})))
}
async fn log(pool: &PgPool, kind: Kind, id: Option<Uuid>) -> Reply {
    let (table, fk) = if kind == Webhook {
        ("webhook_history", "webhook_id")
    } else {
        ("notification_history", "provider_id")
    };
    let rows=sqlx::query_scalar::<_,Value>(&format!("SELECT jsonb_build_object('id',h.id,'name',c.name,'eventType',h.event_type,'success',h.success,'createdAt',h.created_at)
        FROM {table} h LEFT JOIN {} c ON c.id=h.{fk} WHERE ($1::uuid IS NULL OR h.{fk}=$1)
        ORDER BY h.created_at DESC LIMIT 100",kind.table())).bind(id).fetch_all(pool).await.map_err(db)?;
    Ok(Json(Value::Array(rows)))
}

async fn deliver(
    pool: &PgPool,
    kind: Kind,
    row: &Value,
    event: &str,
    data: &Value,
) -> Result<bool, Error> {
    let id = Uuid::parse_str(row["id"].as_str().ok_or_else(missing)?).map_err(|_| missing())?;
    let status = delivery::dispatch(kind, row, event, data).await.ok();
    let ok = status.is_some_and(|s| s.is_success());
    // Do not retain response bodies, headers, URLs or media details in history.
    if kind == Webhook {
        sqlx::query("INSERT INTO webhook_history(webhook_id,event_type,payload,response_status,success,created_at)
            VALUES($1,$2,'{}',$3,$4,now())").bind(id).bind(event).bind(status.map(|s|s.as_u16() as i32))
            .bind(ok).execute(pool).await.map_err(db)?;
    } else {
        sqlx::query(
            "INSERT INTO notification_history(provider_id,event_type,title,success,created_at)
            VALUES($1,$2,'Hamster',$3,now())",
        )
        .bind(id)
        .bind(event)
        .bind(ok)
        .execute(pool)
        .await
        .map_err(db)?;
    }
    Ok(ok)
}

pub async fn emit(pool: &PgPool, event: &str, data: Value) {
    if std::env::var("HAMSTER_NOTIFICATIONS").as_deref() != Ok("true") {
        return;
    }
    broadcast(pool, event, data).await;
}
async fn broadcast(pool: &PgPool, event: &str, data: Value) {
    static SLOTS: Semaphore = Semaphore::const_new(4);
    let Ok(_slot) = SLOTS.try_acquire() else {
        return;
    };
    let Some((_, flag)) = EVENTS.iter().find(|(e, _)| *e == event) else {
        return;
    };
    let mut media = json!({"id":data["id"],"title":data["title"].as_str().unwrap_or("Hamster").chars().take(500).collect::<String>(),"mediaType":data["mediaType"]});
    if let Some(detail) = data["detail"].as_str() {
        media["detail"] = json!(detail);
    }
    for kind in [Webhook, Notification] {
        let Ok(rows) = sqlx::query_scalar::<_, Value>(&format!(
            "SELECT to_jsonb(c) FROM {} c WHERE enabled AND {flag}",
            kind.table()
        ))
        .fetch_all(pool)
        .await
        else {
            continue;
        };
        for mut row in rows {
            if kind == Notification {
                let filter = match media["mediaType"].as_str() {
                    Some("music") => "include_music",
                    Some("movies") => "include_movies",
                    Some("tv" | "tvshows") => "include_tv",
                    Some("books") => "include_books",
                    _ => "",
                };
                if row[filter] == false
                    || !PROVIDERS.contains(&row["type"].as_str().unwrap_or_default())
                {
                    continue;
                }
            }
            store::decode(&mut row);
            let _ = deliver(pool, kind, &row, event, &media).await;
        }
    }
}

#[cfg(test)]
mod tests;
