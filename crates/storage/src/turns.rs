//! What a member does with a title and the undo of a folder addition take turns. Without
//! this a position, mark, saved title or request could be confirmed just as its title goes.
//! Only these use the lock, so a slow import or scan never holds up anyone.
use sqlx::PgConnection;
use uuid::Uuid;

/// First key of the advisory locks. The second is one of 64 groups of titles, which keeps
/// the number of locks small when thousands of episodes are marked at once.
const TURN: i32 = 764_812_331;

/// Several saves can go at once. Take this before any other lock, then look whether the
/// title is still there in a new statement. It ends with the transaction.
pub async fn save(conn: &mut PgConnection, titles: &[Uuid]) -> Result<(), sqlx::Error> {
    let keys: Vec<_> = titles.iter().map(Uuid::to_string).collect();
    take(conn, "pg_advisory_xact_lock_shared", &keys).await
}

/// The same for watchlists and requests. They name a title by its provider ID, or by its
/// library ID if it has none, and may be about a title outside the library.
pub async fn wish(conn: &mut PgConnection, kind: &str, external: &str) -> Result<(), sqlx::Error> {
    take(conn, "pg_advisory_xact_lock_shared", &[key(kind, external)]).await
}

/// Waits for the saves that have begun and holds back new ones until the transaction ends.
/// `kind` is "movie" or "tv", as in a watchlist.
pub async fn remove(
    conn: &mut PgConnection,
    title: Uuid,
    kind: &str,
    provider: Option<&str>,
) -> Result<(), sqlx::Error> {
    let mut keys = vec![title.to_string()];
    keys.extend(provider.map(|id| key(kind, id)));
    take(conn, "pg_advisory_xact_lock", &keys).await
}

fn key(kind: &str, external: &str) -> String {
    match Uuid::parse_str(external) {
        Ok(id) => id.to_string(),
        Err(_) => format!("{kind} {external}"),
    }
}

async fn take(conn: &mut PgConnection, lock: &str, keys: &[String]) -> Result<(), sqlx::Error> {
    // Always in the same order, so that no two wait for each other.
    sqlx::query(&format!(
        "SELECT {lock}($1,part) FROM
         (SELECT DISTINCT hashtext(id)&63 AS part FROM unnest($2::text[]) id ORDER BY 1) p"
    ))
    .bind(TURN)
    .bind(keys)
    .execute(conn)
    .await?;
    Ok(())
}
