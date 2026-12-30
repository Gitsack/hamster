//! A member's save and the undo of a folder addition take turns on a title. Without this a
//! position or mark could be confirmed just as its title goes. Only these two use the lock,
//! so a slow import or scan never holds up a player.
use sqlx::PgConnection;
use uuid::Uuid;

/// First key of the advisory locks. The second is one of 64 groups of titles, which keeps
/// the number of locks small when thousands of episodes are marked at once.
const TURN: i32 = 764_812_331;

/// Several saves can go at once. Take this before any other lock, then look whether the
/// title is still there in a new statement. It ends with the transaction.
pub async fn save(conn: &mut PgConnection, titles: &[Uuid]) -> Result<(), sqlx::Error> {
    // Always in the same order, so that no two wait for each other.
    sqlx::query(
        "SELECT pg_advisory_xact_lock_shared($1,part) FROM
         (SELECT DISTINCT hashtext(id::text)&63 AS part FROM unnest($2::uuid[]) id ORDER BY 1) p",
    )
    .bind(TURN)
    .bind(titles)
    .execute(conn)
    .await?;
    Ok(())
}

/// Waits for the saves that have begun and holds back new ones until the transaction ends.
pub async fn remove(conn: &mut PgConnection, title: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock($1,hashtext($2::uuid::text)&63)")
        .bind(TURN)
        .bind(title)
        .execute(conn)
        .await?;
    Ok(())
}
