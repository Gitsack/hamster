use super::*;
use axum::routing::post;
use hamster_auth::User;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/users", get(list).post(add))
        .route("/users/{id}", get(show).put(edit))
        .route("/users/{id}/reset-password", post(reset))
}

const FIELDS: &str = "jsonb_build_object('id',id,'email',email,'fullName',full_name,'isAdmin',is_admin,'createdAt',created_at,'updatedAt',updated_at)";
async fn list(State(pool): State<PgPool>) -> Reply {
    let rows = sqlx::query_scalar::<_, Value>(&format!(
        "SELECT {FIELDS} FROM users ORDER BY created_at,id"
    ))
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    Ok(Json(Value::Array(rows)))
}
async fn show(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    sqlx::query_scalar(&format!("SELECT {FIELDS} FROM users WHERE id=$1"))
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(db)?
        .map(Json)
        .ok_or_else(missing)
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    full_name: Option<String>,
    email: Option<String>,
    is_admin: Option<bool>,
    password: Option<String>,
}
async fn add(
    State(pool): State<PgPool>,
    Extension(actor): Extension<User>,
    Json(change): Json<Change>,
) -> Result<(StatusCode, Json<Value>), Error> {
    save(pool, actor.id, None, change)
        .await
        .map(|row| (StatusCode::CREATED, row))
}
async fn edit(
    State(pool): State<PgPool>,
    Extension(actor): Extension<User>,
    Path(id): Path<Uuid>,
    Json(change): Json<Change>,
) -> Reply {
    save(pool, actor.id, Some(id), change).await
}
#[derive(Deserialize)]
struct Reset {
    #[serde(rename = "newPassword")]
    password: String,
}
async fn reset(
    State(pool): State<PgPool>,
    Extension(actor): Extension<User>,
    Path(id): Path<Uuid>,
    Json(body): Json<Reset>,
) -> Reply {
    if body.password.is_empty() {
        return Err(bad("Enter a new password"));
    }
    let _ = save(
        pool,
        actor.id,
        Some(id),
        Change {
            password: Some(body.password),
            ..Default::default()
        },
    )
    .await?;
    Ok(Json(json!({"success":true})))
}
async fn save(pool: PgPool, actor: Uuid, id: Option<Uuid>, change: Change) -> Reply {
    let email = change.email.as_deref().map(str::trim);
    if email.is_some_and(|s| {
        s.len() > 254
            || s.chars().any(char::is_whitespace)
            || !s
                .split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('@'))
    }) || (id.is_none() && email.is_none())
    {
        return Err(bad("Enter a valid email address"));
    }
    if change
        .full_name
        .as_ref()
        .is_some_and(|s| s.chars().count() > 255)
    {
        return Err(bad("Name is too long"));
    }
    if id == Some(actor) && change.is_admin == Some(false) {
        return Err(bad("You cannot demote your own account"));
    }
    let hash = match change.password.filter(|s| !s.is_empty()) {
        Some(s) if s.chars().count() >= 12 && s.len() <= 1024 => {
            Some(hamster_auth::hash_password(s).await.map_err(|status| {
                (
                    status,
                    Json(json!({"error":"Password service unavailable"})),
                )
            })?)
        }
        None if id.is_some() => None,
        _ => return Err(bad("Use at least 12 characters and at most 1024 bytes")),
    };
    let mut tx = pool.begin().await.map_err(db)?;
    // Serialize role changes and re-check the acting administrator. Together
    // with the self-demotion guard this covers simultaneous cross-demotions.
    sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND is_admin)")
        .bind(actor)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?
    {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Administrator required"})),
        ));
    }
    let sql = if id.is_some() {
        format!("UPDATE users SET full_name=coalesce($2,full_name),email=coalesce($3,email),
        is_admin=coalesce($4,is_admin),password=coalesce($5,password),updated_at=now() WHERE id=$1 RETURNING {FIELDS}")
    } else {
        format!(
            "INSERT INTO users(id,full_name,email,is_admin,password,created_at)
        VALUES($1,$2,$3,coalesce($4,false),$5,now()) RETURNING {FIELDS}"
        )
    };
    let row = sqlx::query_scalar(&sql)
        .bind(id.unwrap_or_else(Uuid::new_v4))
        .bind(change.full_name.as_deref().map(str::trim))
        .bind(email)
        .bind(change.is_admin)
        .bind(hash)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(row))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn account_roles_and_resets() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql("SET search_path=pg_temp,pg_catalog;
            CREATE TEMP TABLE users (LIKE public.users INCLUDING DEFAULTS INCLUDING INDEXES);
            INSERT INTO users(email,is_admin,password,created_at) VALUES('admin@localhost',true,'placeholder',now())").execute(&pool).await?;
        let actor: Uuid = sqlx::query_scalar("SELECT id FROM users")
            .fetch_one(&pool)
            .await?;
        let role = |flag| Change {
            is_admin: Some(flag),
            ..Default::default()
        };
        assert!(
            save(pool.clone(), actor, Some(actor), role(false))
                .await
                .is_err()
        );
        let row = save(
            pool.clone(),
            actor,
            None,
            Change {
                email: Some("reader@localhost".into()),
                password: Some("sample user password".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .0;
        assert!(row.get("password").is_none());
        let user: Uuid = serde_json::from_value(row["id"].clone()).unwrap();
        assert_eq!(
            save(pool.clone(), actor, Some(user), role(true))
                .await
                .unwrap()
                .0["isAdmin"],
            true
        );
        assert_eq!(
            save(
                pool.clone(),
                user,
                Some(actor),
                Change {
                    password: Some("new sample password".into()),
                    ..role(false)
                }
            )
            .await
            .unwrap()
            .0["isAdmin"],
            false
        );
        assert_eq!(
            save(pool.clone(), actor, Some(user), role(false))
                .await
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT password LIKE '$scrypt$%' FROM users WHERE id=$1"
            )
            .bind(actor)
            .fetch_one(&pool)
            .await?
        );
        Ok(())
    }
}
