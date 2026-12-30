//! Session and catalog-key authentication for existing Hamster accounts.
mod api_keys;
mod household;
mod local;
mod sessions;
pub use sessions::Sessions;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Extension, Json, Router,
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

type Key = [u8; 32];

/// Names a session without giving it away. A page sends it back with each request, because
/// its cookie may belong to someone else by then: another tab can sign out and in.
#[derive(Clone)]
struct SessionName(String);
const SESSION: &str = "x-hamster-session";

impl SessionName {
    fn new(key: &Key) -> Self {
        let digest = Sha256::new_with_prefix(b"hamster session name")
            .chain_update(key)
            .finalize();
        Self(URL_SAFE_NO_PAD.encode(&digest[..16]))
    }
    /// The account of a trusted network has no session of its own. An administrator can choose
    /// another account at any time, so the name says which one a page was opened for.
    fn local(account: Uuid) -> Self {
        Self(format!("local:{account}"))
    }
    /// Refuses a request that was meant for another session. Clients may leave the name out.
    fn expect(&self, headers: &HeaderMap) -> Result<(), StatusCode> {
        match headers.get(SESSION) {
            Some(name) if name.as_bytes() != self.0.as_bytes() => {
                Err(StatusCode::PRECONDITION_FAILED)
            }
            _ => Ok(()),
        }
    }
}

// Each verification requires about 16 MiB. Keep permits until blocking work finishes,
// including when the client disconnects.
static VERIFIERS: Semaphore = Semaphore::const_new(2);
const TTL: Duration = Duration::from_secs(8 * 3600);

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/login", post(login).layer(DefaultBodyLimit::max(8192)))
        .route("/logout", post(logout))
}

pub fn protected() -> Router<PgPool> {
    Router::new()
        .merge(household::router())
        .merge(local::router())
        .merge(api_keys::router())
        .route_layer(axum::middleware::from_fn(require_session))
        .route("/me", get(me))
}

// Stored hashes use n (cost), not ln (log2 of cost). Validate before allocating.
fn parse_hash(phc: &str) -> Option<([u8; 16], [u8; 64])> {
    let (salt, expected) = phc
        .strip_prefix("$scrypt$n=16384,r=8,p=1$")?
        .split_once('$')?;
    Some((
        STANDARD_NO_PAD.decode(salt).ok()?.try_into().ok()?,
        STANDARD_NO_PAD.decode(expected).ok()?.try_into().ok()?,
    ))
}

/// Write an compatible scrypt PHC hash using the same parameters as login.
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
async fn login(
    State(pool): State<PgPool>,
    Extension(sessions): Extension<Sessions>,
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
    let token = sessions.create(&pool, id, &phc).await?;
    let mut user = json!(User {
        id,
        full_name,
        email,
        is_admin,
    });
    user["session"] = json!(SessionName::new(&Sha256::digest(&token).into()).0);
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
        session_cookie(headers)
    }
    .filter(|value| value.len() == 43)
    .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Sha256::digest(token).into())
}

async fn logout(
    State(pool): State<PgPool>,
    Extension(sessions): Extension<Sessions>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let key = key(&headers)?;
    SessionName::new(&key).expect(&headers)?;
    sessions.revoke(&pool, key).await?;
    if headers.contains_key(SESSION) {
        // This answer may arrive after someone else signed in, and would take their cookie.
        // The one that stays behind here is worthless.
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie("", 0))],
    )
        .into_response())
}

/// Set on requests that a trusted network signed in, without a password.
#[derive(Clone)]
pub struct LocalAccess;

pub async fn require_session(req: Request, next: Next) -> Result<Response, StatusCode> {
    if req.extensions().get::<LocalAccess>().is_some() {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(req).await)
}

async fn me(
    Extension(user): Extension<User>,
    local: Option<Extension<LocalAccess>>,
    session: Option<Extension<SessionName>>,
) -> Json<serde_json::Value> {
    let mut data = json!(user);
    if let Some(Extension(session)) = session {
        data["session"] = json!(session.0);
    }
    if local.is_some() {
        data["localAccess"] = json!(true);
    }
    Json(data)
}

fn session_cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|s| s.trim().strip_prefix("hamster_session="))
}

pub async fn require_user(
    State(pool): State<PgPool>,
    Extension(sessions): Extension<Sessions>,
    mut req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let headers = req.headers();
    if headers.contains_key("x-api-key") {
        let user = api_keys::authenticate(&pool, req.method(), req.uri().path(), headers).await?;
        req.extensions_mut().insert(user);
        return Ok(next.run(req).await);
    }
    let cookie_present = session_cookie(headers).is_some();
    let bearer = headers.contains_key(header::AUTHORIZATION);
    if bearer || cookie_present {
        let result = match key(headers) {
            Ok(key) => sessions
                .authenticate(&pool, key)
                .await
                .map(|user| (user, SessionName::new(&key))),
            Err(status) => Err(status),
        };
        match result {
            Ok((user, session)) => {
                session.expect(headers)?;
                req.extensions_mut().insert(session);
                req.extensions_mut().insert(user);
                return Ok(next.run(req).await);
            }
            // Only the browser's identity check can recover from an old cookie.
            // Never replay an action, bearer or API key as the LAN account.
            Err(StatusCode::UNAUTHORIZED) if !bearer && req.uri().path() == "/me" => (),
            Err(status) => return Err(status),
        }
    }
    local::check(&req)?;
    let user = local::account(&pool).await?;
    let session = SessionName::local(user.id);
    session.expect(req.headers())?;
    let path = req.uri().path();
    if path == "/user/password"
        || (!req.method().is_safe() && (path == "/users" || path.starts_with("/users/")))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    req.extensions_mut().insert(LocalAccess);
    req.extensions_mut().insert(session);
    req.extensions_mut().insert(user);
    let mut response = next.run(req).await;
    if cookie_present {
        response.headers_mut().insert(
            header::SET_COOKIE,
            cookie("", 0).parse().expect("static cookie"),
        );
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fixture from a Hamster 1.x account.
    const PHC: &str = "$scrypt$n=16384,r=8,p=1$zJLi43K6lxjYeeJOpk1m1Q$ePVjiQfy/KpgONNtnBfH8n9eUgJChFIQmXaKymAKRmSkF2udkS6eWt3mD2zSAUhXUbwwE329hBNFFqTxXiPwNg";

    #[test]
    fn verifies_existing_password() {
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

    #[test]
    fn a_request_names_its_own_session_or_none() {
        let (mine, other) = (SessionName::new(&[1; 32]), SessionName::new(&[2; 32]));
        let mut headers = HeaderMap::new();
        assert_eq!(mine.expect(&headers), Ok(()));
        headers.insert(SESSION, mine.0.parse().unwrap());
        assert_eq!(mine.expect(&headers), Ok(()));
        let (sam, kim) = (Uuid::from_u128(1), Uuid::from_u128(2));
        for wrong in [other, SessionName::local(sam)] {
            assert_eq!(wrong.expect(&headers), Err(StatusCode::PRECONDITION_FAILED));
        }
        // The network's account can change too. A name without one is nobody's.
        headers.insert(SESSION, SessionName::local(sam).0.parse().unwrap());
        assert_eq!(SessionName::local(sam).expect(&headers), Ok(()));
        for stale in [SessionName::local(sam).0, "local".into()] {
            headers.insert(SESSION, stale.parse().unwrap());
            assert_eq!(
                SessionName::local(kim).expect(&headers),
                Err(StatusCode::PRECONDITION_FAILED)
            );
        }
    }

    #[test]
    fn rejects_missing_or_malformed_credentials() {
        let mut headers = HeaderMap::new();
        assert_eq!(key(&headers), Err(StatusCode::UNAUTHORIZED));
        headers.insert(
            header::COOKIE,
            format!("hamster_session={}", "x".repeat(43))
                .parse()
                .unwrap(),
        );
        assert!(key(&headers).is_ok());
        headers.insert(header::AUTHORIZATION, "invalid".parse().unwrap());
        assert_eq!(key(&headers), Err(StatusCode::UNAUTHORIZED));
    }
}
