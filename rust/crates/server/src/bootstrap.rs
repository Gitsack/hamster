use sqlx::PgPool;
use std::io::{self, BufRead, IsTerminal};

/// Never initialize implicitly on startup or run DDL on an existing library.
pub async fn init(pool: &PgPool, email: &str) -> Result<(), Box<dyn std::error::Error>> {
    if email.len() > 254
        || !email
            .split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
        || email.chars().any(char::is_whitespace)
    {
        return Err("Supply an administrator email as the argument after --init".into());
    }
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(379432129)")
        .execute(&mut *tx)
        .await?;
    let occupied: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM pg_class WHERE relnamespace='public'::regnamespace)",
    )
    .fetch_one(&mut *tx)
    .await?;
    if occupied {
        return Err("Only an empty public schema can be initialized".into());
    }
    if io::stdin().is_terminal() {
        return Err(
            "Pipe the administrator password to stdin from a password manager or secret file"
                .into(),
        );
    }
    let password = io::stdin()
        .lock()
        .lines()
        .next()
        .ok_or("Missing password on stdin")??;
    let hash = hamster_auth::hash_password(password)
        .await
        .map_err(|_| "Use a password of at least 12 characters and at most 1024 bytes")?;
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO public.users (email,password,is_admin,created_at) VALUES ($1,$2,true,now())",
    )
    .bind(email)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!("Initialized schema and administrator");
    Ok(())
}
