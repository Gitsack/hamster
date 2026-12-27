//! Server-wide Simkl connection. Mount only behind admin and write-mode guards.
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;
use uuid::Uuid;
mod simkl;
use simkl::Api;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn error(status: StatusCode, text: &str) -> Error {
    (status, Json(json!({"error":text})))
}
fn invalid(message: &str) -> Error {
    error(StatusCode::BAD_REQUEST, message)
}
fn remote() -> Error {
    error(
        StatusCode::BAD_GATEWAY,
        "Simkl did not return a valid response. Try again.",
    )
}
fn db(_: sqlx::Error) -> Error {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "Cannot access connection settings.",
    )
}
fn busy() -> Error {
    error(
        StatusCode::CONFLICT,
        "Another Simkl operation is in progress.",
    )
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn supported(s: &str) -> Result<(), Error> {
    if s == "simkl" {
        Ok(())
    } else {
        Err(error(StatusCode::NOT_FOUND, "Unknown provider."))
    }
}
fn text<'a>(data: &'a Value, key: &str) -> Result<&'a str, Error> {
    data[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(remote)
}
struct Pending {
    owner: Uuid,
    device: String,
    client: String,
    deadline: Instant,
    next: Instant,
    interval: Duration,
}
#[derive(Clone, Default)]
struct Connection {
    pending: Arc<Mutex<Option<Pending>>>,
    api: Api,
}
pub fn router() -> Router<PgPool> {
    Router::new()
        .route(
            "/settings/accounts/{provider}",
            get(status).put(configure).delete(disconnect),
        )
        .route("/settings/accounts/{provider}/device", post(start))
        .route("/settings/accounts/{provider}/device/poll", post(poll))
        .route("/settings/accounts/{provider}/sync", post(sync))
        .layer(Extension(Connection::default()))
}
async fn load(conn: &mut PgConnection, key: &str) -> Result<Value, Error> {
    let value = sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key=$1")
        .bind(key)
        .fetch_optional(conn)
        .await
        .map_err(db)?
        .unwrap_or(Value::Null);
    if let Some(raw) = value.as_str()
        && raw.starts_with('{')
    {
        return serde_json::from_str(raw).map_err(|_| db_invalid());
    }
    Ok(value)
}
fn db_invalid() -> Error {
    invalid("Invalid stored Simkl configuration.")
}
async fn put(conn: &mut PgConnection, key: &str, value: Value) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO app_settings(key,value,created_at) VALUES($1,$2,now())
        ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()",
    )
    .bind(key)
    .bind(value)
    .execute(conn)
    .await
    .map_err(db)?;
    Ok(())
}
async fn lock(pool: &PgPool) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, Error> {
    let mut tx = pool.begin().await.map_err(db)?;
    if !sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_xact_lock(764812330)")
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?
    {
        return Err(busy());
    }
    Ok(tx)
}
async fn client(conn: &mut PgConnection) -> Result<String, Error> {
    load(conn, "simklClientId")
        .await?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid("Configure a Simkl AUTH V2 client ID first."))
}
async fn status(State(pool): State<PgPool>, Path(provider): Path<String>) -> Reply {
    supported(&provider)?;
    let mut c = pool.acquire().await.map_err(db)?;
    let configured = load(&mut c, "simklClientId")
        .await?
        .as_str()
        .is_some_and(|s| !s.is_empty());
    let session = load(&mut c, "simklSession").await?;
    let account = session["accessToken"]
        .as_str()
        .filter(|v| !v.is_empty())
        .map(|_| json!({"username":session["username"].as_str().unwrap_or("Simkl user")}));
    let checked = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT (value->>'checkedAt')::bigint FROM app_settings WHERE key='simklLibrary'",
    )
    .fetch_optional(&mut *c)
    .await
    .map_err(db)?
    .flatten();
    Ok(Json(
        json!({"configured":configured,"account":account,"checkedAt":checked}),
    ))
}
#[derive(Deserialize)]
struct Config {
    #[serde(rename = "clientId")]
    id: String,
}
async fn configure(
    State(pool): State<PgPool>,
    Extension(ctx): Extension<Connection>,
    Path(provider): Path<String>,
    Json(data): Json<Config>,
) -> Result<StatusCode, Error> {
    supported(&provider)?;
    let id = data.id.trim();
    if id.is_empty()
        || id.len() > 255
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(invalid("Invalid client ID."));
    }
    let mut pending = ctx.pending.try_lock().map_err(|_| busy())?;
    let mut tx = lock(&pool).await?;
    if load(&mut tx, "simklSession").await?["accessToken"].is_string() {
        return Err(invalid("Disconnect before replacing the client ID."));
    }
    put(&mut tx, "simklClientId", json!(id)).await?;
    tx.commit().await.map_err(db)?;
    *pending = None;
    Ok(StatusCode::NO_CONTENT)
}

async fn start(
    State(pool): State<PgPool>,
    Extension(ctx): Extension<Connection>,
    Extension(user): Extension<User>,
    Path(provider): Path<String>,
) -> Reply {
    supported(&provider)?;
    let mut pending = ctx.pending.try_lock().map_err(|_| busy())?;
    if pending
        .as_ref()
        .is_some_and(|p| p.owner != user.id && p.deadline > Instant::now())
    {
        return Err(busy());
    }
    let mut tx = lock(&pool).await?;
    let client = client(&mut tx).await?;
    if load(&mut tx, "simklSession").await?["accessToken"].is_string() {
        return Err(invalid("Already connected."));
    }
    tx.commit().await.map_err(db)?;
    let data = ctx
        .api
        .call(&client, "/oauth2/device", &[("scope", "media:read")], None)
        .await?;
    if data["error"].is_string() {
        return Err(invalid(
            "Simkl rejected sign-in. Check the AUTH V2 client ID.",
        ));
    }
    let expires = data["expires_in"]
        .as_u64()
        .filter(|n| (1..=86400).contains(n))
        .ok_or_else(remote)?;
    let interval = data["interval"].as_u64().unwrap_or(5).clamp(1, 120);
    let url = simkl::verify_link(&data["verification_uri"]).ok_or_else(remote)?;
    let complete = simkl::verify_link(&data["verification_uri_complete"]);
    let code = text(&data, "user_code")?;
    let now = Instant::now();
    *pending = Some(Pending {
        owner: user.id,
        device: text(&data, "device_code")?.into(),
        client,
        deadline: now + Duration::from_secs(expires),
        next: now + Duration::from_secs(interval),
        interval: Duration::from_secs(interval),
    });
    Ok(Json(
        json!({"verificationUrl":url,"verificationUrlComplete":complete,"userCode":code,"interval":interval,"expiresIn":expires}),
    ))
}
async fn poll(
    State(pool): State<PgPool>,
    Extension(ctx): Extension<Connection>,
    Extension(user): Extension<User>,
    Path(provider): Path<String>,
) -> Reply {
    supported(&provider)?;
    let mut slot = ctx.pending.try_lock().map_err(|_| busy())?;
    let Some(pending) = slot.as_mut().filter(|p| p.owner == user.id) else {
        return Ok(Json(json!({"status":"no-flow"})));
    };
    let instant = Instant::now();
    if pending.deadline <= instant {
        *slot = None;
        return Ok(Json(json!({"status":"expired"})));
    }
    if pending.next > instant {
        return Ok(Json(json!({"status":"pending"})));
    }
    pending.next = instant + pending.interval;
    let mut tx = lock(&pool).await?;
    if load(&mut tx, "simklSession").await?["accessToken"].is_string()
        || client(&mut tx).await? != pending.client
    {
        *slot = None;
        return Ok(Json(json!({"status":"invalid"})));
    }
    let data = ctx
        .api
        .call(
            &pending.client,
            "/oauth2/token",
            &[
                ("device_code", &pending.device),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
            None,
        )
        .await?;
    if let Some(reason) = data["error"].as_str() {
        let status = match reason {
            "authorization_pending" => "pending",
            "slow_down" => {
                pending.interval += Duration::from_secs(5);
                pending.next = Instant::now() + pending.interval;
                "slow_down"
            }
            "expired_token" => {
                *slot = None;
                "expired"
            }
            _ => {
                *slot = None;
                "invalid"
            }
        };
        return Ok(Json(json!({"status":status})));
    }
    let profile = ctx
        .api
        .call(
            &pending.client,
            "/users/settings",
            &[],
            Some(text(&data, "access_token")?),
        )
        .await
        .unwrap_or_default();
    let username = profile["user"]["name"].as_str().unwrap_or("Simkl user");
    put(&mut tx, "simklSession", simkl::session(&data, username)?).await?;
    put(&mut tx, "simklLibrary", Value::Null).await?;
    invalidate(&mut tx).await?;
    tx.commit().await.map_err(db)?;
    *slot = None;
    Ok(Json(json!({"status":"authorized","username":username})))
}
async fn invalidate(conn: &mut PgConnection) -> Result<(), Error> {
    sqlx::query("UPDATE for_you_pools SET stale=true WHERE NOT stale")
        .execute(conn)
        .await
        .map_err(db)?;
    Ok(())
}
async fn sync(
    State(pool): State<PgPool>,
    Extension(ctx): Extension<Connection>,
    Path(provider): Path<String>,
) -> Reply {
    supported(&provider)?;
    let _guard = ctx.pending.try_lock().map_err(|_| busy())?;
    let mut tx = lock(&pool).await?;
    let id = client(&mut tx).await?;
    let mut session = load(&mut tx, "simklSession").await?;
    if !session["accessToken"].is_string() {
        return Err(invalid("Connect Simkl first."));
    }
    if session["expiresAt"].as_u64().unwrap_or(0) < now() + 86_400_000 {
        let token = ctx
            .api
            .call(
                &id,
                "/oauth2/token",
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", text(&session, "refreshToken")?),
                ],
                None,
            )
            .await?;
        if token["error"].is_string() {
            return Err(invalid("Refresh failed. Disconnect and link Simkl again."));
        }
        session = simkl::session(&token, session["username"].as_str().unwrap_or("Simkl user"))?;
        put(&mut tx, "simklSession", session.clone()).await?;
        // Simkl rotates refresh tokens. Persist the grant before any further calls.
        tx.commit().await.map_err(db)?;
        tx = lock(&pool).await?;
        if load(&mut tx, "simklSession").await? != session {
            return Err(busy());
        }
    }
    let data = ctx
        .api
        .call(
            &id,
            "/sync/all-items",
            &[],
            Some(text(&session, "accessToken")?),
        )
        .await?;
    let snapshot = simkl::snapshot(data)?;
    let count = snapshot["items"].as_object().map_or(0, |m| m.len());
    put(&mut tx, "simklLibrary", snapshot).await?;
    invalidate(&mut tx).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"items":count})))
}
async fn disconnect(
    State(pool): State<PgPool>,
    Extension(ctx): Extension<Connection>,
    Path(provider): Path<String>,
) -> Result<StatusCode, Error> {
    supported(&provider)?;
    let mut pending = ctx.pending.try_lock().map_err(|_| busy())?;
    let mut tx = lock(&pool).await?;
    let session = load(&mut tx, "simklSession").await?;
    if let Some(token) = session["refreshToken"].as_str()
        && let Ok(client) = client(&mut tx).await
    {
        let _ = ctx
            .api
            .call(&client, "/oauth2/revoke", &[("token", token)], None)
            .await;
    }
    put(&mut tx, "simklSession", Value::Null).await?;
    put(&mut tx, "simklLibrary", Value::Null).await?;
    invalidate(&mut tx).await?;
    tx.commit().await.map_err(db)?;
    *pending = None;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_verification_links() {
        assert_eq!(
            simkl::verify_link(&json!("https://simkl.com/pin")),
            Some("https://simkl.com/pin")
        );
        for url in [
            "http://simkl.com",
            "https://simkl.com.evil.example",
            "https://name@simkl.com",
            "javascript:void(0)",
        ] {
            assert!(simkl::verify_link(&json!(url)).is_none())
        }
        assert!(supported("unregistered").is_err());
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn device_poll_and_disconnect() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql("SET search_path=pg_temp,pg_catalog;
            CREATE TEMP TABLE app_settings (LIKE public.app_settings INCLUDING DEFAULTS INCLUDING INDEXES);
            CREATE TEMP TABLE for_you_pools (LIKE public.for_you_pools INCLUDING DEFAULTS)").execute(&pool).await?;
        let ctx = Connection::default();
        ctx.api.mocks.lock().await.extend([
            ("/oauth2/device",json!({"verification_uri":"https://simkl.com/pin","device_code":"test-device","user_code":"ABC123","expires_in":300,"interval":5})),
            ("/oauth2/token",json!({"error":"slow_down"})),
            ("/oauth2/token",json!({"access_token":"test-access","refresh_token":"test-refresh","expires_in":120})),
            ("/users/settings",json!({"user":{"name":"Test"}})),
            ("/oauth2/token",json!({"access_token":"new-access","refresh_token":"new-refresh","expires_in":604800})),
            ("/sync/all-items",json!({"movies":[{"status":"plantowatch","movie":{"title":"Title","ids":{"simkl":42,"tmdb":"98"}}}]})),
            ("/oauth2/revoke",Value::Null)
        ]);
        let provider = || Path("simkl".to_owned());
        let pool_state = || State(pool.clone());
        let context = || Extension(ctx.clone());
        let user = User {
            id: Uuid::new_v4(),
            email: "admin@localhost".into(),
            full_name: None,
            is_admin: true,
        };
        configure(
            pool_state(),
            context(),
            provider(),
            Json(Config {
                id: "test-client".into(),
            }),
        )
        .await
        .unwrap();
        let data = start(pool_state(), context(), Extension(user.clone()), provider())
            .await
            .unwrap()
            .0;
        assert_eq!(data["userCode"], "ABC123");
        assert!(!data.to_string().contains("test-device"));
        let check = |u| poll(pool_state(), context(), Extension(u), provider());
        assert_eq!(
            check(User {
                id: Uuid::new_v4(),
                ..user.clone()
            })
            .await
            .unwrap()
            .0["status"],
            "no-flow"
        );
        assert_eq!(check(user.clone()).await.unwrap().0["status"], "pending");
        for expected in ["slow_down", "authorized"] {
            ctx.pending.lock().await.as_mut().unwrap().next = Instant::now();
            let result = check(user.clone()).await.unwrap().0;
            assert_eq!(result["status"], expected);
            assert!(!result.to_string().contains("test-access"));
        }
        let info = status(pool_state(), provider()).await.unwrap().0;
        assert_eq!(info["account"]["username"], "Test");
        assert!(!info.to_string().contains("test-"));
        assert_eq!(
            sync(pool_state(), context(), provider()).await.unwrap().0["items"],
            1
        );
        let mut c = pool.acquire().await?;
        assert_eq!(
            load(&mut c, "simklLibrary").await.unwrap()["items"]["movie:42"]["tmdbId"],
            98
        );
        assert_eq!(
            load(&mut c, "simklSession").await.unwrap()["refreshToken"],
            "new-refresh"
        );
        drop(c);
        disconnect(pool_state(), context(), provider())
            .await
            .unwrap();
        let info = status(pool_state(), provider()).await.unwrap().0;
        assert!(info["account"].is_null() && info["checkedAt"].is_null());
        assert!(ctx.api.mocks.lock().await.is_empty());
        Ok(())
    }
}
