//! Optional, request-only access using the original 1.x localAccess policy.
use super::*;
use axum::extract::ConnectInfo;
use serde_json::Value;
use std::net::{IpAddr, SocketAddr};

pub(super) fn router() -> Router<PgPool> {
    // The Rust /settings/local-access endpoint already controls browser enrollment.
    Router::new().route("/settings/network-access", get(settings).put(save))
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Policy {
    enabled: bool,
    user_id: Option<Uuid>,
}

async fn config(pool: &PgPool) -> Result<Policy, StatusCode> {
    let value =
        sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key='localAccess'")
            .fetch_optional(pool)
            .await
            .map_err(unavailable)?;
    Ok(value
        // Legacy auto-selection was stored as an explicit null. A malformed
        // setting must never silently select an administrator.
        .filter(|v| v.get("userId").is_some())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

async fn settings(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, StatusCode> {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(Json(json!({"options":config(&pool).await?})))
}

async fn save(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Json(policy): Json<Policy>,
) -> Result<Json<Value>, StatusCode> {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    // New choices must name an account explicitly. Only legacy policies can default to an admin.
    if policy.enabled
        && !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM users WHERE id=$1)")
            .bind(policy.user_id)
            .fetch_one(&pool)
            .await
            .map_err(unavailable)?
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    sqlx::query(
        "INSERT INTO app_settings(key,value,created_at) VALUES('localAccess',$1,now())
        ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()",
    )
    .bind(json!(policy))
    .execute(&pool)
    .await
    .map_err(unavailable)?;
    Ok(Json(json!({"options":policy})))
}

fn private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

fn local_address(value: &str) -> bool {
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value);
    value
        .parse::<IpAddr>()
        .or_else(|_| value.parse::<SocketAddr>().map(|a| a.ip()))
        .or_else(|_| {
            value
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
                .unwrap_or(value)
                .parse()
        })
        .is_ok_and(private)
}

fn forwarded(entry: &str) -> bool {
    let mut found = false;
    for field in entry.split(';') {
        let Some((name, value)) = field.trim().split_once('=') else {
            return false;
        };
        if name.trim().eq_ignore_ascii_case("for") {
            if found || !local_address(value) {
                return false;
            }
            found = true;
        }
    }
    found
}

// Forwarding headers can only disqualify an already-local socket peer.
fn trusted(peer: IpAddr, headers: &HeaderMap) -> bool {
    let client_headers = [
        "x-forwarded-for",
        "x-real-ip",
        "forwarded",
        "cf-connecting-ip",
        "true-client-ip",
    ];
    let proxied = [
        "via",
        "x-forwarded-host",
        "x-forwarded-proto",
        "x-forwarded-port",
    ]
    .iter()
    .any(|name| headers.contains_key(*name));
    if proxied
        && !client_headers
            .iter()
            .any(|name| headers.contains_key(*name))
    {
        return false;
    }
    private(peer)
        && client_headers.iter().all(|&name| {
            headers.get_all(name).iter().all(|value| {
                value.to_str().is_ok_and(|s| {
                    s.split(',').all(if name == "forwarded" {
                        forwarded
                    } else {
                        local_address
                    })
                })
            })
        })
}

pub(super) fn check(req: &Request) -> Result<(), StatusCode> {
    let headers = req.headers();
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if !trusted(peer.0.ip(), headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if headers
        .get("sec-fetch-site")
        .is_some_and(|s| s != "same-origin" && s != "none")
        || (!req.method().is_safe() && !headers.get("x-hamster").is_some_and(|s| s == "1"))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

pub(super) async fn account(pool: &PgPool) -> Result<User, StatusCode> {
    let policy = config(pool).await?;
    if !policy.enabled {
        return Err(StatusCode::UNAUTHORIZED);
    }
    // A deleted member never falls back to an administrator.
    let (id, full_name, email, is_admin) = sqlx::query_as(
        "SELECT id,full_name,email,is_admin FROM users
         WHERE id=$1 OR ($1 IS NULL AND is_admin) ORDER BY created_at,id LIMIT 1",
    )
    .bind(policy.user_id)
    .fetch_optional(pool)
    .await
    .map_err(unavailable)?
    .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(User {
        id,
        full_name,
        email,
        is_admin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_peer_and_every_forwarded_hop() {
        let peer = "192.168.10.1".parse().unwrap();
        let mut headers = HeaderMap::new();
        for ip in [
            "127.0.0.1",
            "::1",
            "fc00::42",
            "fe80::1",
            "::ffff:10.1.1.2",
            "172.31.0.1",
            "169.254.1.1",
        ] {
            assert!(trusted(ip.parse().unwrap(), &headers));
        }
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(!trusted(peer, &headers));
        headers.insert(
            "forwarded",
            r#"for="[fd00::1]:443";proto=https, For=10.1.1.1"#.parse().unwrap(),
        );
        headers.insert(
            "x-forwarded-for",
            "192.168.0.5, 172.16.0.1:8080".parse().unwrap(),
        );
        assert!(trusted(peer, &headers));
        for ip in [
            "203.0.113.20",
            "::ffff:203.0.113.20",
            "172.32.0.1",
            "2001:db8::1",
            "0.0.0.0",
            "::",
        ] {
            assert!(!trusted(ip.parse().unwrap(), &headers));
        }
        for (name, value) in [
            ("forwarded", "for=192.168.0.2,for=203.0.113.1"),
            ("forwarded", "proto=http"),
            ("forwarded", "for=unknown"),
            ("x-real-ip", "garbage"),
            ("x-forwarded-for", "10.0.0.2, "),
            ("x-forwarded-for", "2001:db8::1"),
            ("cf-connecting-ip", "203.0.113.5"),
        ] {
            let mut other = headers.clone();
            other.append(name, value.parse().unwrap());
            assert!(!trusted(peer, &other));
        }
    }
}
