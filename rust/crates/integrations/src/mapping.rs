//! Translate service addresses only at the point of use. Keep the saved Docker
//! configuration intact so the same database works inside and outside Compose.
use reqwest::Url;

pub fn service_url(mut url: Url) -> Url {
    if let Ok(rules) = std::env::var("SERVICE_HOST_MAP") {
        map_host(&mut url, &rules);
    }
    url
}

fn map_host(url: &mut Url, rules: &str) {
    for (from, to) in rules.split(',').filter_map(|s| s.split_once(':')) {
        let to = to.trim();
        if url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case(from.trim()))
            && !to.is_empty()
            && to
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
        {
            let _ = url.set_host(Some(to));
            break;
        }
    }
}

#[test]
fn maps_exact_hosts_only() {
    let rules = "gluetun:localhost, jellyfin:127.0.0.1";
    let mut url = Url::parse("http://jellyfin:8096/test?q=jellyfin").unwrap();
    map_host(&mut url, rules);
    assert_eq!(url.as_str(), "http://127.0.0.1:8096/test?q=jellyfin");
    let mut other = Url::parse("https://gluetun.example/").unwrap();
    map_host(&mut other, rules);
    assert_eq!(other.as_str(), "https://gluetun.example/");
}
