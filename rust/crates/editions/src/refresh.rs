//! Look for new issues of followed series once a day.
use super::*;
use std::time::Duration;

pub(super) async fn series(pool: &PgPool, id: Uuid) -> Result<i64, Error> {
    let provider = sqlx::query_scalar::<_, Option<String>>(
        "SELECT external_id FROM authors WHERE id=$1 AND kind<>'author'",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(missing)?
    .ok_or_else(|| {
        bad("This series has no online source. Add issues by hand or search your indexers.")
    })?;
    let list = providers::issues(pool, &provider).await?;
    let mut tx = pool.begin().await.map_err(db)?;
    let known = store::find(&mut tx, id).await?;
    if known.provider.as_ref() != Some(&provider) {
        return Err(missing());
    }
    // Following a series requests its new issues.
    let added = store::issues(
        &mut tx,
        id,
        known.kind,
        &known.title,
        &list,
        known.monitored,
        false,
    )
    .await?;
    sqlx::query("UPDATE authors SET updated_at=now() WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(added)
}

pub async fn run(pool: PgPool) {
    loop {
        tokio::time::sleep(Duration::from_secs(1800)).await;
        let due = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM authors WHERE monitored AND kind<>'author' AND external_id IS NOT NULL
             AND coalesce(updated_at,created_at)<now()-interval '1 day'
             ORDER BY coalesce(updated_at,created_at) LIMIT 20",
        )
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
        for id in due {
            match series(&pool, id).await {
                Ok(0) => {}
                Ok(added) => tracing::info!(%id, added, "added new issues"),
                Err((status, _)) => {
                    tracing::warn!(%id, %status, "could not refresh series");
                    // Wait a day before trying an unavailable series again.
                    let _ = sqlx::query("UPDATE authors SET updated_at=now() WHERE id=$1")
                        .bind(id)
                        .execute(&pool)
                        .await;
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }
}
