//! Only a signed-in member can enroll a browser. Policy changes revoke enrollment.
use super::*;
use serde_json::Value;
const AGE: Duration = Duration::from_secs(30 * 24 * 3600);
pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/settings/local-access", get(settings).put(save))
        .route("/user/household", get(available).post(enroll))
}
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Policy {
    enabled: bool,
    user_id: Option<Uuid>,
    revision: Option<Uuid>,
}
async fn config(pool: &PgPool) -> Result<Policy, StatusCode> {
    let row =
        sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key='rustHousehold'")
            .fetch_optional(pool)
            .await
            .map_err(unavailable)?;
    Ok(row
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
    Json(mut p): Json<Policy>,
) -> Result<Json<Value>, StatusCode> {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    if p.enabled
        && !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND NOT is_admin)",
        )
        .bind(p.user_id)
        .fetch_one(&pool)
        .await
        .map_err(unavailable)?
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    if !p.enabled {
        p.user_id = None
    }
    p.revision = Some(Uuid::new_v4());
    sqlx::query("INSERT INTO app_settings(key,value,created_at) VALUES('rustHousehold',$1,now()) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=now()").bind(json!(p)).execute(&pool).await.map_err(unavailable)?;
    Ok(Json(json!({"options":p})))
}
pub(super) async fn revision(pool: &PgPool, id: Uuid) -> Result<Option<Uuid>, StatusCode> {
    let p = config(pool).await?;
    Ok(p.revision.filter(|_| p.enabled && p.user_id == Some(id)))
}
async fn available(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
) -> Result<Json<Value>, StatusCode> {
    Ok(Json(
        json!({"available":!user.is_admin&&revision(&pool,user.id).await?.is_some()}),
    ))
}
async fn enroll(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    if user.is_admin
        || headers.contains_key(header::AUTHORIZATION)
        || !headers.get("x-hamster").is_some_and(|s| s == "1")
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let rev = revision(&pool, user.id)
        .await?
        .ok_or(StatusCode::FORBIDDEN)?;
    let old = key(&headers)?;
    let token = random_token()?;
    // Rotate atomically so concurrent logout or a second enrollment cannot revive a token.
    let changed = sqlx::query(
        "UPDATE hamster_sessions SET token_hash=$1,household_revision=$2,
        expires_at=now()+make_interval(secs => $3)
        WHERE token_hash=$4 AND user_id=$5 AND household_revision IS NULL AND expires_at>now()",
    )
    .bind(Sha256::digest(&token).as_slice())
    .bind(rev)
    .bind(AGE.as_secs_f64())
    .bind(old.as_slice())
    .bind(user.id)
    .execute(&pool)
    .await
    .map_err(unavailable)?;
    if changed.rows_affected() != 1 {
        return Err(StatusCode::CONFLICT);
    }
    Ok((
        [(header::SET_COOKIE, cookie(&token, AGE.as_secs()))],
        Json(json!({"days":30})),
    )
        .into_response())
}
