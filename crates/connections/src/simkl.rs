use super::*;
#[derive(Default, Clone)]
pub(super) struct Api {
    #[cfg(test)]
    pub mocks: Arc<Mutex<std::collections::VecDeque<(&'static str, Value)>>>,
}
impl Api {
    pub async fn call(
        &self,
        client: &str,
        path: &str,
        fields: &[(&str, &str)],
        bearer: Option<&str>,
    ) -> Result<Value, Error> {
        #[cfg(test)]
        {
            let _ = (client, fields, bearer);
            let (expected, value) = self.mocks.lock().await.pop_front().expect("unmocked call");
            assert_eq!(expected, path);
            Ok(value)
        }
        #[cfg(not(test))]
        {
            let version = env!("CARGO_PKG_VERSION");
            let http = reqwest::Client::builder()
                .user_agent(format!("hamster/{version}"))
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| remote())?;
            let url = format!("https://api.simkl.com{path}");
            let request = if let Some(token) = bearer {
                http.get(url)
                    .bearer_auth(token)
                    .header("content-type", "application/json")
            } else {
                let mut form = fields.to_vec();
                form.push(("client_id", client));
                http.post(url).form(&form)
            };
            let mut response = request
                .query(&[
                    ("client_id", client),
                    ("app-name", "hamster"),
                    ("app-version", version),
                ])
                .header("accept", "application/json")
                .send()
                .await
                .map_err(|_| remote())?;
            let status = response.status();
            if path == "/oauth2/revoke" && status.is_success() {
                return Ok(Value::Null);
            }
            let mut bytes = Vec::new();
            let limit = if path == "/sync/all-items" {
                8 * 1024 * 1024
            } else {
                64 * 1024
            };
            while let Some(chunk) = response.chunk().await.map_err(|_| remote())? {
                if bytes.len() + chunk.len() > limit {
                    return Err(remote());
                }
                bytes.extend(chunk);
            }
            let data: Value = serde_json::from_slice(&bytes).map_err(|_| remote())?;
            if !status.is_success() && (bearer.is_some() || !data["error"].is_string()) {
                return Err(remote());
            }
            Ok(data)
        }
    }
}

pub(super) fn verify_link(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    let url = reqwest::Url::parse(s).ok()?;
    (url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("simkl.com" | "www.simkl.com" | "simkl.in")
        ))
    .then_some(s)
}
pub(super) fn session(data: &Value, username: &str) -> Result<Value, Error> {
    let seconds = data["expires_in"]
        .as_u64()
        .filter(|n| (1..=31_536_000).contains(n))
        .ok_or_else(remote)?;
    Ok(
        json!({"accessToken":text(data,"access_token")?,"refreshToken":text(data,"refresh_token")?,
        "expiresAt":now()+seconds*1000,"username":username}),
    )
}

pub(super) fn snapshot(raw: Value) -> Result<Value, Error> {
    if !raw["movies"].is_array() && !raw["shows"].is_array() {
        return Err(remote());
    }
    let mut items = serde_json::Map::new();
    for (group, key, kind) in [("movies", "movie", "movie"), ("shows", "show", "tv")] {
        for entry in raw[group].as_array().into_iter().flatten() {
            let v = &entry[key];
            let Some(id) = v["ids"]["simkl"].as_u64() else {
                continue;
            };
            let Some(title) = v["title"].as_str() else {
                continue;
            };
            let tmdb = &v["ids"]["tmdb"];
            let tmdb_id = tmdb
                .as_u64()
                .or_else(|| tmdb.as_str()?.parse().ok())
                .filter(|n| *n > 0);
            items.insert(format!("{kind}:{id}"),json!({"simklId":id,"kind":kind,"tmdbId":tmdb_id,
                "title":title,"year":v["year"],"status":entry["status"],"rating":entry["user_rating"]}));
        }
    }
    Ok(json!({"checkedAt":now(),"activities":null,"items":items}))
}
