//! Self-service changes are scoped to the current session, never a caller-provided ID.
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, put},
};
use hamster_auth::User;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::BTreeMap;
use tokio::sync::Semaphore;

static PASSWORD_CHECK: Semaphore = Semaphore::const_new(1);
type Error = (StatusCode, Json<Value>);
fn problem(status: StatusCode, text: &str) -> Error {
    (status, Json(json!({"error":text})))
}
fn invalid(text: &str) -> Error {
    problem(StatusCode::BAD_REQUEST, text)
}
fn unavailable(_: sqlx::Error) -> Error {
    problem(StatusCode::SERVICE_UNAVAILABLE, "Account unavailable")
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/user/profile", get(read).put(update))
        .route("/user/library-sort", put(update_sort))
        .route("/user/password", put(password))
}

async fn read(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
) -> Result<Json<Value>, Error> {
    let sorts = sqlx::query_scalar::<_, Value>(
        "SELECT coalesce(preferences->'librarySorts','{}'::jsonb) FROM users WHERE id=$1",
    )
    .bind(user.id)
    .fetch_one(&pool)
    .await
    .map_err(unavailable)?;
    Ok(Json(
        json!({"fullName":user.full_name,"email":user.email,"id":user.id,"isAdmin":user.is_admin,"librarySorts":sorts}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Profile {
    full_name: Option<String>,
    #[serde(default)]
    library_sorts: BTreeMap<String, String>,
}

fn valid(view: &str, sort: &str) -> bool {
    matches!(
        view,
        "movies"
            | "tv"
            | "music"
            | "music-files"
            | "books"
            | "books-files"
            | "missing"
            | "albums"
            | "authors"
    ) && !sort.trim().is_empty()
        && sort.chars().count() <= 64
}

async fn persist(
    pool: &PgPool,
    user: &User,
    name: Option<&str>,
    sorts: BTreeMap<String, String>,
) -> Result<(), Error> {
    if name.is_some_and(|s| s.chars().count() > 255) || !sorts.iter().all(|(k, v)| valid(k, v)) {
        return Err(invalid("Invalid name or library sort"));
    }
    sqlx::query("UPDATE users SET full_name=CASE WHEN $2::text IS NULL THEN full_name ELSE nullif($2,'') END,
        preferences=jsonb_set(coalesce(preferences,'{}'),'{librarySorts}',coalesce(preferences->'librarySorts','{}') || $3::jsonb),
        updated_at=now() WHERE id=$1")
        .bind(user.id).bind(name.map(str::trim)).bind(json!(sorts)).execute(pool).await.map_err(unavailable)?;
    Ok(())
}

async fn update(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(data): Json<Profile>,
) -> Result<Json<Value>, Error> {
    persist(&pool, &user, data.full_name.as_deref(), data.library_sorts).await?;
    Ok(Json(json!({"success":true})))
}
#[derive(Deserialize)]
struct Sort {
    view: String,
    sort: String,
}
async fn update_sort(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(data): Json<Sort>,
) -> Result<StatusCode, Error> {
    persist(&pool, &user, None, BTreeMap::from([(data.view, data.sort)])).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Password {
    current_password: String,
    new_password: String,
}

async fn password(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(data): Json<Password>,
) -> Result<Json<Value>, Error> {
    if data.current_password.is_empty()
        || data.new_password.chars().count() < 12
        || data.new_password.len() > 1024
    {
        return Err(invalid(
            "Enter the current password and a new password of at least 12 characters and at most 1024 bytes",
        ));
    }
    let busy = || {
        problem(
            StatusCode::TOO_MANY_REQUESTS,
            "Password service busy. Try again shortly.",
        )
    };
    let permit = PASSWORD_CHECK.try_acquire().map_err(|_| busy())?;
    let old = sqlx::query_scalar::<_, String>("SELECT password FROM users WHERE id=$1")
        .bind(user.id)
        .fetch_one(&pool)
        .await
        .map_err(unavailable)?;
    let old = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hamster_auth::verify(Some(&old), &data.current_password).then_some(old)
    })
    .await
    .map_err(|_| busy())?
    .ok_or_else(|| invalid("Current password is incorrect"))?;
    let hash = hamster_auth::hash_password(data.new_password)
        .await
        .map_err(|status| problem(status, "Unable to change password. Try again shortly."))?;
    // A concurrent reset must win over a stale verification.
    let result =
        sqlx::query("UPDATE users SET password=$1, updated_at=now() WHERE id=$2 AND password=$3")
            .bind(hash)
            .bind(user.id)
            .bind(old)
            .execute(&pool)
            .await
            .map_err(unavailable)?;
    if result.rows_affected() != 1 {
        return Err(problem(
            StatusCode::CONFLICT,
            "Password changed. Sign in again.",
        ));
    }
    Ok(Json(json!({"success":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verify_sort_input() {
        assert!(!valid("other", "Name (A–Z)"));
        assert!(!valid("albums", "   "));
        assert!(valid("tv", "Newest Year"));
        assert!(serde_json::from_value::<Profile>(json!({"isAdmin":true})).is_err());
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn scoped_profile_and_password() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql(
            "SET search_path=pg_temp,pg_catalog;
            CREATE TEMP TABLE users (LIKE public.users INCLUDING DEFAULTS);
            INSERT INTO users(email,password,created_at) VALUES('other@local','untouched',now())",
        )
        .execute(&pool)
        .await?;
        let old = hamster_auth::hash_password("current sample password".into())
            .await
            .unwrap();
        let id=sqlx::query_scalar("INSERT INTO users(email,password,created_at,preferences) VALUES('user@local',$1,now(),$2) RETURNING id")
            .bind(old).bind(json!({"theme":"dark","librarySorts":{"tv":"Newest Year"}})).fetch_one(&pool).await?;
        let user = User {
            id,
            full_name: None,
            email: "user@local".into(),
            is_admin: false,
        };
        persist(
            &pool,
            &user,
            Some("Reader"),
            BTreeMap::from([("music".into(), "Recently Added".into())]),
        )
        .await
        .unwrap();
        let prefs: Value = sqlx::query_scalar("SELECT preferences FROM users WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await?;
        assert_eq!(
            prefs,
            json!({"theme":"dark","librarySorts":{"music":"Recently Added","tv":"Newest Year"}})
        );
        let change = |current: &str| {
            password(
                State(pool.clone()),
                Extension(user.clone()),
                Json(Password {
                    current_password: current.into(),
                    new_password: "new sample password".into(),
                }),
            )
        };
        assert!(change("incorrect").await.is_err());
        let _ = change("current sample password").await.unwrap();
        let updated: String = sqlx::query_scalar("SELECT password FROM users WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await?;
        assert!(hamster_auth::verify(Some(&updated), "new sample password"));
        let other: String = sqlx::query_scalar("SELECT password FROM users WHERE id<>$1")
            .bind(id)
            .fetch_one(&pool)
            .await?;
        assert_eq!(other, "untouched");
        Ok(())
    }
}
