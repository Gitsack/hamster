//! Session and catalog-key authentication for existing Hamster accounts.
mod api_keys;
pub mod household;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: Uuid,
    pub full_name: Option<String>,
    pub email: String,
    pub is_admin: bool,
}

#[derive(Deserialize)]
struct Credentials {
    email: String,
    password: String,
}

struct Session {
    household: Option<Uuid>,
    user_id: Uuid,
    password_fingerprint: [u8; 32],
    expires: Instant,
}

type Key = [u8; 32];
type Sessions = HashMap<Key, Session>;

static SESSIONS: LazyLock<Mutex<Sessions>> = LazyLock::new(Mutex::default);
// Each verification requires about 16 MiB. Keep permits until blocking work finishes,
// including when the client disconnects.
static VERIFIERS: Semaphore = Semaphore::const_new(2);
const TTL: Duration = Duration::from_secs(8 * 3600);

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/login", post(login).layer(DefaultBodyLimit::max(8192)))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .merge(api_keys::router())
}

// Adonis uses n (cost), not ln (log2 of cost). Support exactly the parameters in
// config/hash.ts and reject unrecognized PHC strings before allocating memory.
fn parse_hash(phc: &str) -> Option<([u8; 16], [u8; 64])> {
    let (salt, expected) = phc
        .strip_prefix("$scrypt$n=16384,r=8,p=1$")?
        .split_once('$')?;
    Some((
        STANDARD_NO_PAD.decode(salt).ok()?.try_into().ok()?,
        STANDARD_NO_PAD.decode(expected).ok()?.try_into().ok()?,
    ))
}

/// Write an Adonis-compatible scrypt PHC hash using the same parameters as login.
pub async fn hash_password(password: String) -> Result<String, StatusCode> {
    if password.chars().count() < 12 || password.len() > 1024 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let permit = VERIFIERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let params = scrypt::Params::new(14, 8, 1, 64).expect("fixed scrypt parameters");
        let mut hash = [0; 64];
        scrypt::scrypt(password.as_bytes(), &salt, &params, &mut hash)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(format!(
            "$scrypt$n=16384,r=8,p=1${}${}",
            STANDARD_NO_PAD.encode(salt),
            STANDARD_NO_PAD.encode(hash)
        ))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

pub fn verify(phc: Option<&str>, password: &str) -> bool {
    let parsed = phc.and_then(parse_hash);
    // Perform the same scrypt work even for unknown accounts.
    let (salt, expected) = parsed.unwrap_or(([0; 16], [0; 64]));
    let params = scrypt::Params::new(14, 8, 1, 64).expect("fixed scrypt parameters");
    let mut actual = [0; 64];
    scrypt::scrypt(password.as_bytes(), &salt, &params, &mut actual).is_ok()
        && bool::from(actual.ct_eq(&expected))
        && parsed.is_some()
}

fn unavailable(error: sqlx::Error) -> StatusCode {
    tracing::error!(%error, "account lookup failed");
    StatusCode::SERVICE_UNAVAILABLE
}

fn random_token() -> Result<String, StatusCode> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
fn new_session(id: Uuid, phc: &str) -> Result<String, StatusCode> {
    let token = random_token()?;
    let now = Instant::now();
    let mut sessions = SESSIONS.lock().expect("session lock");
    sessions.retain(|_, s| now < s.expires);
    if sessions.len() >= 4096 {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    sessions.insert(
        Sha256::digest(&token).into(),
        Session {
            household: None,
            user_id: id,
            password_fingerprint: Sha256::digest(phc).into(),
            expires: now + TTL,
        },
    );
    Ok(token)
}

async fn login(
    State(pool): State<PgPool>,
    Json(credentials): Json<Credentials>,
) -> Result<Response, StatusCode> {
    let permit = VERIFIERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let account = sqlx::query_as::<_, (Uuid, Option<String>, String, bool, String)>(
        "SELECT id, full_name, email, is_admin, password FROM users WHERE email = $1",
    )
    .bind(credentials.email.trim())
    .fetch_optional(&pool)
    .await
    .map_err(unavailable)?;

    let (id, full_name, email, is_admin, phc) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if verify(
            account.as_ref().map(|row| row.4.as_str()),
            &credentials.password,
        ) {
            account
        } else {
            None
        }
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::UNAUTHORIZED)?;
    let token = new_session(id, &phc)?;
    let user = User {
        id,
        full_name,
        email,
        is_admin,
    };
    Ok((
        [
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::SET_COOKIE, cookie(&token, TTL.as_secs())),
        ],
        Json(json!({ "user": user, "token": token })),
    )
        .into_response())
}

fn cookie(token: &str, max_age: u64) -> String {
    let secure = if std::env::var("SECURE_COOKIES").as_deref() == Ok("true") {
        "; Secure"
    } else {
        ""
    };
    format!(
        "hamster_session={token}; Max-Age={max_age}; Path=/api/v1; HttpOnly; SameSite=Strict{secure}"
    )
}

fn key(headers: &HeaderMap) -> Result<Key, StatusCode> {
    let token = if let Some(auth) = headers.get(header::AUTHORIZATION) {
        auth.to_str().ok().and_then(|v| v.strip_prefix("Bearer "))
    } else {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .find_map(|s| s.trim().strip_prefix("hamster_session="))
    }
    .filter(|value| value.len() == 43)
    .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Sha256::digest(token).into())
}

async fn logout(headers: HeaderMap) -> Result<Response, StatusCode> {
    let key = key(&headers)?;
    SESSIONS.lock().expect("session lock").remove(&key);
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie("", 0))],
    )
        .into_response())
}

fn session(key: Key) -> Result<(Uuid, Key, Option<Uuid>), StatusCode> {
    let mut sessions = SESSIONS.lock().expect("session lock");
    let session = sessions.get(&key).ok_or(StatusCode::UNAUTHORIZED)?;
    if Instant::now() >= session.expires {
        sessions.remove(&key);
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok((
        session.user_id,
        session.password_fingerprint,
        session.household,
    ))
}

async fn authenticated(pool: &PgPool, headers: &HeaderMap) -> Result<User, StatusCode> {
    let (id, fingerprint, household) = session(key(headers)?)?;
    // Recheck the account and its privileges on each request. Password changes
    // and account deletion invalidate outstanding tokens without a schema change.
    let (full_name, email, is_admin, phc) =
        sqlx::query_as::<_, (Option<String>, String, bool, String)>(
            "SELECT full_name, email, is_admin, password FROM users WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(unavailable)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if let Some(rev) = household
        && (is_admin || household::revision(pool, id).await? != Some(rev))
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if fingerprint != Key::from(Sha256::digest(phc)) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(User {
        id,
        full_name,
        email,
        is_admin,
    })
}

async fn me(State(pool): State<PgPool>, headers: HeaderMap) -> Result<Json<User>, StatusCode> {
    authenticated(&pool, &headers).await.map(Json)
}

pub async fn require_user(State(pool): State<PgPool>, mut req: Request, next: Next) -> Response {
    let user = if req.headers().contains_key("x-api-key") {
        api_keys::authenticate(&pool, req.method(), req.uri().path(), req.headers()).await
    } else {
        authenticated(&pool, req.headers()).await
    };
    match user {
        Ok(user) => {
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Err(status) => status.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Generated by @adonisjs/hash 10.0.0 Scrypt.make with Hamster's config.
    const PHC: &str = "$scrypt$n=16384,r=8,p=1$zJLi43K6lxjYeeJOpk1m1Q$ePVjiQfy/KpgONNtnBfH8n9eUgJChFIQmXaKymAKRmSkF2udkS6eWt3mD2zSAUhXUbwwE329hBNFFqTxXiPwNg";

    #[test]
    fn verifies_adonis_password() {
        assert!(verify(Some(PHC), "Hamster test 🐹"));
        assert!(!verify(Some(PHC), "incorrect"));
        assert!(!verify(None, "Hamster test 🐹"));
    }

    #[test]
    fn rejects_invalid_phc() {
        assert!(parse_hash(&PHC.replace("16384", "99999999")).is_none());
        assert!(parse_hash(&PHC[..PHC.len() - 2]).is_none());
        assert!(parse_hash("$scrypt$n=16384,r=8,p=1$bad$!").is_none());
    }

    #[tokio::test]
    async fn rejects_expired_and_revoked_bearers() {
        assert_eq!(key(&HeaderMap::new()), Err(StatusCode::UNAUTHORIZED));
        let id = Uuid::new_v4();
        for expired in [true, false] {
            let token = new_session(id, PHC).unwrap();
            let mut headers = HeaderMap::new();
            headers.insert(
                header::AUTHORIZATION,
                format!("Bearer {token}").parse().unwrap(),
            );
            let k = key(&headers).unwrap();
            assert_eq!(session(k).unwrap().0, id);
            if expired {
                SESSIONS.lock().unwrap().get_mut(&k).unwrap().expires = Instant::now();
            } else {
                assert_eq!(
                    logout(headers).await.unwrap().status(),
                    StatusCode::NO_CONTENT
                );
            }
            assert_eq!(session(k), Err(StatusCode::UNAUTHORIZED));
        }
    }
}
