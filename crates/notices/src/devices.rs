//! Which browsers get Web Push. Off until an administrator allows it for the server and
//! a person turns it on in a browser. A browser belongs to one account at a time.
use crate::{Error, db, delivery, push, refuse};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    middleware,
    routing::{get, post},
};
use hamster_auth::{LocalAccess, User};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

const SETTING: &str = "webPush";
/// Matches the password a person has now. Sessions use the same check.
pub const CURRENT: &str = "d.password_fingerprint=sha256(convert_to(u.password,'UTF8'))";
const DEVICES: i64 = 20;

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/me/push", get(state).put(register).delete(remove))
        .route("/me/push/test", post(test))
        // People on a trusted network share one account, so it has no private notices.
        .route_layer(middleware::from_fn(hamster_auth::require_session))
        .route("/me/push/check", post(check))
}

/// Mounted behind the administrator check in main.rs.
pub fn admin_router() -> Router<PgPool> {
    Router::new().route("/settings/push", get(settings).put(save))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub contact: String,
    key: String,
}

impl Config {
    pub async fn load(conn: &mut PgConnection) -> Result<Self, sqlx::Error> {
        let value: Option<Value> =
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key=$1")
                .bind(SETTING)
                .fetch_optional(conn)
                .await?;
        Ok(value
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default())
    }
    /// None while push is off.
    pub fn identity(&self) -> Option<push::Identity> {
        push::Identity::new(&self.key, self.contact.clone()).filter(|_| self.enabled)
    }
}

async fn settings(State(pool): State<PgPool>) -> Result<Json<Value>, Error> {
    let config = Config::load(&mut *pool.acquire().await.map_err(db)?)
        .await
        .map_err(db)?;
    Ok(Json(
        json!({"enabled":config.enabled,"contact":config.contact}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    enabled: bool,
    contact: String,
}

/// Push services reject messages without a web or email address for the sender.
fn valid_contact(contact: &str) -> bool {
    if contact.len() > 255 {
        return false;
    }
    match contact.strip_prefix("mailto:") {
        Some(mail) => {
            !mail.contains(char::is_whitespace)
                && mail
                    .split_once('@')
                    .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))
        }
        None => {
            reqwest::Url::parse(contact).is_ok_and(|u| u.scheme() == "https" && u.host().is_some())
        }
    }
}

async fn save(
    State(pool): State<PgPool>,
    Json(input): Json<Settings>,
) -> Result<Json<Value>, Error> {
    let contact = input.contact.trim();
    if input.enabled && !valid_contact(contact) {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Enter an https:// address or mailto: followed by an email address.",
        ));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    // One writer at a time, or two could create different keys.
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES($1,'{}',now()) ON CONFLICT(key) DO NOTHING")
        .bind(SETTING).execute(&mut *tx).await.map_err(db)?;
    sqlx::query("SELECT FROM app_settings WHERE key=$1 FOR UPDATE")
        .bind(SETTING)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let mut config = Config::load(&mut tx).await.map_err(db)?;
    let resumed = input.enabled && !config.enabled;
    config.enabled = input.enabled;
    config.contact = contact.into();
    // Browsers subscribe to this key. Keep it, or every device has to ask again.
    if config.key.is_empty() && input.enabled {
        config.key = push::new_identity().map_err(|_| {
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not create a key. Try again.",
            )
        })?;
    }
    sqlx::query("UPDATE app_settings SET value=$2,updated_at=now() WHERE key=$1")
        .bind(SETTING)
        .bind(json!(config))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    if resumed {
        // What was answered meanwhile is in Hamster. Do not send it all at once.
        delivery::skip(&mut tx, None).await.map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({"enabled":config.enabled,"contact":config.contact}),
    ))
}

async fn state(State(pool): State<PgPool>) -> Result<Json<Value>, Error> {
    let config = Config::load(&mut *pool.acquire().await.map_err(db)?)
        .await
        .map_err(db)?;
    Ok(Json(json!({"key":config.identity().map(|i| i.public())})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Registration {
    endpoint: String,
    p256dh: String,
    auth: String,
    #[serde(default)]
    show_titles: bool,
}

/// Turns push on for this browser, or changes its choice. The last account to ask gets it.
async fn register(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(input): Json<Registration>,
) -> Result<StatusCode, Error> {
    if push::endpoint(&input.endpoint).is_none() || push::keys(&input.p256dh, &input.auth).is_none()
    {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "This browser uses a push service that Hamster does not support.",
        ));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    if !Config::load(&mut tx).await.map_err(db)?.enabled {
        return Err(refuse(
            StatusCode::CONFLICT,
            "Notifications are turned off on this server.",
        ));
    }
    sqlx::query("SELECT FROM users WHERE id=$1 FOR UPDATE")
        .bind(user.id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    // Unread answers are on the dashboard already. Only later ones are sent. With another
    // device those are sent as usual.
    let first: bool =
        sqlx::query_scalar("SELECT NOT EXISTS(SELECT FROM push_devices WHERE user_id=$1)")
            .bind(user.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    let saved = sqlx::query(
        "INSERT INTO push_devices(user_id,endpoint,p256dh,auth,show_titles,password_fingerprint)
         SELECT id,$2,$3,$4,$5,sha256(convert_to(password,'UTF8')) FROM users WHERE id=$1
             AND (SELECT count(*) FROM push_devices WHERE user_id=$1 AND endpoint<>$2)<$6
         ON CONFLICT(endpoint) DO UPDATE SET user_id=excluded.user_id,p256dh=excluded.p256dh,auth=excluded.auth,
             show_titles=excluded.show_titles,password_fingerprint=excluded.password_fingerprint",
    )
    .bind(user.id)
    .bind(&input.endpoint)
    .bind(&input.p256dh)
    .bind(&input.auth)
    .bind(input.show_titles)
    .bind(DEVICES)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    if saved.rows_affected() == 0 {
        return Err(refuse(
            StatusCode::CONFLICT,
            "Too many devices. Turn notifications off on one of them first.",
        ));
    }
    if first {
        delivery::skip(&mut tx, Some(user.id)).await.map_err(db)?;
    }
    tx.commit().await.map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The address is a secret between this browser and its push service.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Browser {
    endpoint: String,
}

async fn remove(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(input): Json<Browser>,
) -> Result<StatusCode, Error> {
    sqlx::query("DELETE FROM push_devices WHERE endpoint=$1 AND user_id=$2")
        .bind(input.endpoint)
        .bind(user.id)
        .execute(&pool)
        .await
        .map_err(db)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Asked whenever an account opens Hamster in a browser that has a subscription. If it
/// belongs to someone else, that person's notices stop arriving here.
async fn check(
    Extension(user): Extension<User>,
    local: Option<Extension<LocalAccess>>,
    State(pool): State<PgPool>,
    Json(input): Json<Browser>,
) -> Result<Json<Value>, Error> {
    let owner = local.is_none().then_some(user.id);
    let mut tx = pool.begin().await.map_err(db)?;
    sqlx::query(&format!(
        "DELETE FROM push_devices d USING users u WHERE d.endpoint=$1 AND u.id=d.user_id
             AND (d.user_id IS DISTINCT FROM $2 OR NOT {CURRENT})"
    ))
    .bind(&input.endpoint)
    .bind(owner)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let titles: Option<bool> =
        sqlx::query_scalar("SELECT show_titles FROM push_devices WHERE endpoint=$1")
            .bind(&input.endpoint)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(
        json!({"active":titles.is_some(),"showTitles":titles.unwrap_or(false)}),
    ))
}

async fn test(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(input): Json<Browser>,
) -> Result<StatusCode, Error> {
    if delivery::test(&pool, user.id, &input.endpoint)
        .await
        .map_err(db)?
    {
        return Ok(StatusCode::NO_CONTENT);
    }
    Err(refuse(
        StatusCode::BAD_GATEWAY,
        "The push service did not accept the message. Turn notifications off and on again, or ask an administrator.",
    ))
}
