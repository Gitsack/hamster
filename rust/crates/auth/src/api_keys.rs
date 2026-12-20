//! Legacy Adonis keys live in api_keys.key as raw credentials. Keeping new digests
//! separate ensures a digest can never authorize a request to the legacy server.
use super::*;
use axum::{extract::Path, http::Method, routing::delete};
use serde_json::Value;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/apikeys", get(list).post(issue))
        .route("/apikeys/{id}", delete(revoke))
}

fn allowed(method: &Method, path: &str) -> bool {
    if !matches!(*method, Method::GET | Method::HEAD) {
        return false;
    }
    let path = path
        .strip_prefix("/api/v1/")
        .unwrap_or_else(|| path.trim_start_matches('/'));
    let fields = path.split('/').collect::<Vec<_>>();
    match fields.as_slice() {
        ["movies" | "tvshows" | "albums" | "artists" | "books" | "authors"] => true,
        [
            "movies" | "tvshows" | "albums" | "artists" | "books" | "authors",
            id,
        ]
        | ["playback", "artwork", id] => Uuid::parse_str(id).is_ok(),
        ["tvshows", id, "season", number] => {
            Uuid::parse_str(id).is_ok() && number.parse::<u32>().is_ok()
        }
        _ => false,
    }
}

fn digest(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(token))
}

pub(super) async fn authenticate(
    pool: &PgPool,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
) -> Result<User, StatusCode> {
    if !allowed(method, path) {
        return Err(StatusCode::FORBIDDEN);
    }
    let unauthorized = StatusCode::UNAUTHORIZED;
    if headers.get_all("x-api-key").iter().count() != 1 {
        return Err(unauthorized);
    }
    let token = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .ok_or(unauthorized)?;
    let id = if token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit()) {
        sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM api_keys WHERE key=$1")
            .bind(token)
            .fetch_optional(pool)
            .await
            .map_err(unavailable)?
            .ok_or(unauthorized)?
    } else {
        let mut parts = token.split('.');
        if parts.next() != Some("hm1") {
            return Err(unauthorized);
        }
        let owner = parts
            .next()
            .and_then(|p| Uuid::parse_str(p).ok())
            .ok_or(unauthorized)?;
        let key_id = parts
            .next()
            .and_then(|p| Uuid::parse_str(p).ok())
            .ok_or(unauthorized)?;
        if parts.next().is_none_or(|p| p.len() != 43) || parts.next().is_some() {
            return Err(unauthorized);
        }
        let expected = sqlx::query_scalar::<_, Option<String>>(
            "SELECT preferences->'rustApiKeys'->$2::text->>'digest' FROM users WHERE id=$1",
        )
        .bind(owner)
        .bind(key_id.to_string())
        .fetch_optional(pool)
        .await
        .map_err(unavailable)?
        .flatten()
        .ok_or(unauthorized)?;
        if !bool::from(digest(token).as_bytes().ct_eq(expected.as_bytes())) {
            return Err(unauthorized);
        }
        owner
    };
    // Never propagate owner privileges or contact details to a key request.
    Ok(User {
        id,
        email: String::new(),
        full_name: None,
        is_admin: false,
    })
}

async fn owner(pool: &PgPool, headers: &HeaderMap) -> Result<Uuid, StatusCode> {
    if headers.contains_key("x-api-key") {
        return Err(StatusCode::FORBIDDEN);
    }
    authenticated(pool, headers).await.map(|u| u.id)
}

async fn list(
    State(pool): State<PgPool>,
    headers: HeaderMap,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let id = owner(&pool, &headers).await?;
    let rows=sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'name',name,'keyPrefix',left(key,8)||'…','createdAt',created_at,'lastUsedAt',last_used_at,'legacy',true)
         FROM api_keys WHERE user_id=$1
         UNION ALL
         SELECT jsonb_build_object('id',e.key,'name',e.value->>'name','keyPrefix',e.value->>'hint','createdAt',e.value->>'createdAt','legacy',false)
         FROM users u CROSS JOIN LATERAL jsonb_each(u.preferences->'rustApiKeys') e WHERE u.id=$1")
        .bind(id).fetch_all(&pool).await.map_err(unavailable)?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}
async fn issue(
    State(pool): State<PgPool>,
    headers: HeaderMap,
    Json(input): Json<Name>,
) -> Result<(StatusCode, Json<Value>), StatusCode> {
    let user = owner(&pool, &headers).await?;
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 255 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let id = Uuid::new_v4();
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = format!("hm1.{user}.{id}.{}", URL_SAFE_NO_PAD.encode(random));
    let hint = format!("…{}", &token[token.len() - 6..]);
    let row=sqlx::query_scalar::<_,Value>(
        "UPDATE users SET preferences=jsonb_set(coalesce(preferences,'{}'),'{rustApiKeys}',
          coalesce(preferences->'rustApiKeys','{}') || jsonb_build_object($2::text,
            jsonb_build_object('name',$3::text,'hint',$4::text,'digest',$5::text,'createdAt',now()))),updated_at=now()
         WHERE id=$1 AND (SELECT count(*) FROM jsonb_object_keys(preferences->'rustApiKeys')) < 32
         RETURNING jsonb_build_object('id',$2::text,'name',$3::text,'createdAt',now())")
        .bind(user).bind(id.to_string()).bind(name).bind(hint).bind(digest(&token))
        .fetch_optional(&pool).await.map_err(unavailable)?.ok_or(StatusCode::CONFLICT)?;
    let mut result = row;
    result["key"] = Value::String(token);
    Ok((StatusCode::CREATED, Json(result)))
}

async fn revoke(
    State(pool): State<PgPool>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    let owner = owner(&pool, &headers).await?;
    let count=sqlx::query("UPDATE users SET preferences=preferences #- ARRAY['rustApiKeys',$2::text],updated_at=now() WHERE id=$1 AND preferences->'rustApiKeys' ? $2::text")
        .bind(owner).bind(id.to_string()).execute(&pool).await.map_err(unavailable)?.rows_affected();
    if count == 0
        && sqlx::query("DELETE FROM api_keys WHERE user_id=$1 AND id=$2")
            .bind(owner)
            .bind(id)
            .execute(&pool)
            .await
            .map_err(unavailable)?
            .rows_affected()
            == 0
    {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_scope() {
        assert!(allowed(&Method::GET, "/api/v1/books"));
        assert!(allowed(
            &Method::HEAD,
            &format!("/tvshows/{}/season/1", Uuid::new_v4())
        ));
        for path in [
            "/movies/bulk",
            "/settings",
            "/users",
            "/playback/movie/1",
            "/user/profile",
            "/apikeys",
            "/movies/search",
        ] {
            assert!(!allowed(&Method::GET, path));
        }
        assert!(!allowed(&Method::PUT, "/movies"));
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn scoped_keys() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql(
            "SET search_path=pg_temp,pg_catalog;
            CREATE TEMP TABLE users (LIKE public.users INCLUDING DEFAULTS);
            CREATE TEMP TABLE api_keys (LIKE public.api_keys INCLUDING DEFAULTS)",
        )
        .execute(&pool)
        .await?;
        let mut people = vec![];
        for name in ["one", "two"] {
            let user:Uuid=sqlx::query_scalar("INSERT INTO users(email,password,is_admin,created_at) VALUES($1,'temporary',true,now()) RETURNING id").bind(name).fetch_one(&pool).await?;
            let mut session = HeaderMap::new();
            session.insert(
                header::AUTHORIZATION,
                format!("Bearer {}", new_session(user, "temporary").unwrap())
                    .parse()
                    .unwrap(),
            );
            people.push((user, session))
        }
        let (user, session) = people[0].clone();
        let other = people[1].1.clone();
        let legacy = "b".repeat(64);
        sqlx::query(
            "INSERT INTO api_keys(user_id,name,key,created_at) VALUES($1,'legacy',$2,now())",
        )
        .bind(user)
        .bind(&legacy)
        .execute(&pool)
        .await?;
        let (_, Json(result)) = issue(
            State(pool.clone()),
            session.clone(),
            Json(Name {
                name: "Reader".into(),
            }),
        )
        .await
        .unwrap();
        let token = result["key"].as_str().unwrap();
        let rows = list(State(pool.clone()), session.clone()).await.unwrap().0;
        assert_eq!(rows.len(), 2);
        let stored: String = sqlx::query_scalar("SELECT preferences::text FROM users WHERE id=$1")
            .bind(user)
            .fetch_one(&pool)
            .await?;
        assert!(!stored.contains(token) && stored.contains(&digest(token)));
        assert!(
            list(State(pool.clone()), other.clone())
                .await
                .unwrap()
                .0
                .is_empty()
        );
        for row in rows {
            let raw = if row["legacy"] == true {
                legacy.as_str()
            } else {
                token
            };
            assert!(!row.to_string().contains(raw));
            let mut headers = HeaderMap::new();
            headers.insert("x-api-key", raw.parse().unwrap());
            let identity = authenticate(&pool, &Method::GET, "/movies", &headers)
                .await
                .unwrap();
            assert!(!identity.is_admin && identity.id == user);
            let id = serde_json::from_value(row["id"].clone()).unwrap();
            assert_eq!(
                revoke(State(pool.clone()), other.clone(), Path(id))
                    .await
                    .unwrap_err(),
                StatusCode::NOT_FOUND
            );
            revoke(State(pool.clone()), session.clone(), Path(id))
                .await
                .unwrap();
            assert!(
                authenticate(&pool, &Method::GET, "/movies", &headers)
                    .await
                    .is_err()
            );
        }
        Ok(())
    }
}
