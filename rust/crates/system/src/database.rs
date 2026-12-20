use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use std::env;

pub fn database_url() -> Result<String, &'static str> {
    connection(|key| env::var(key).ok())
}

fn connection(get: impl Fn(&str) -> Option<String>) -> Result<String, &'static str> {
    if let Some(url) = get("DATABASE_URL").filter(|s| !s.is_empty()) {
        return Ok(url);
    }
    let host = get("DB_HOST")
        .filter(|s| !s.is_empty())
        .ok_or("Set DATABASE_URL or DB_HOST")?;
    let host = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        format!("[{ip}]")
    } else if host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
    {
        host
    } else {
        return Err("Invalid DB_HOST");
    };
    let port = get("DB_PORT")
        .unwrap_or_else(|| "5432".into())
        .parse::<u16>()
        .ok()
        .filter(|n| *n != 0)
        .ok_or("Invalid DB_PORT")?;
    let encode = |key, default: &str| {
        utf8_percent_encode(
            &get(key).unwrap_or_else(|| default.into()),
            NON_ALPHANUMERIC,
        )
        .to_string()
    };
    Ok(format!(
        "postgres://{}:{}@{host}:{port}/{}",
        encode("DB_USER", "hamster"),
        encode("DB_PASSWORD", ""),
        encode("DB_DATABASE", "hamster")
    ))
}

#[test]
fn legacy_settings() {
    let url = connection(|key| {
        Some(
            match key {
                "DB_HOST" => "::1",
                "DB_PASSWORD" => "$@%40:/#?ä",
                "DB_USER" => "a:b",
                "DB_DATABASE" => "my db",
                _ => return None,
            }
            .into(),
        )
    })
    .unwrap();
    assert_eq!(
        url,
        "postgres://a%3Ab:%24%40%2540%3A%2F%23%3F%C3%A4@[::1]:5432/my%20db"
    );
    assert_eq!(connection(|_| Some("explicit".into())).unwrap(), "explicit");
    assert!(connection(|key| (key == "DB_HOST").then(|| "bad@host".into())).is_err());
}
