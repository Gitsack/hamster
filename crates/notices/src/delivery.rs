//! Sends new answers to the devices that asked for them. Every answer is claimed in the
//! database before it is sent, so it goes out at most once. If a push service stays
//! unreachable the message is dropped: the notice itself waits in Hamster.
use crate::{
    Scope,
    answer::{Answer, Facts, Kind},
    devices::{CURRENT, Config},
    facts, fresh, grouped, mark, marks,
    push::{self, Device, Identity, Outcome},
    stamp,
};
use chrono::Utc;
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, PgPool};
use std::time::Duration;
use uuid::Uuid;

const RETRIES: [u64; 2] = [3, 20];

pub async fn run(pool: PgPool) {
    let client = match push::client() {
        Ok(client) => client,
        Err(error) => return tracing::error!(%error, "Web Push unavailable"),
    };
    loop {
        if let Err(error) = deliver(&pool, &client).await {
            tracing::warn!(%error, "Could not send request notices");
        }
        tokio::time::sleep(pause()).await;
    }
}

fn pause() -> Duration {
    #[cfg(debug_assertions)]
    if std::env::var_os("HAMSTER_PUSH_URL").is_some() {
        return Duration::from_millis(500);
    }
    Duration::from_secs(30)
}

/// Unsent answers per title, for one person or for everyone with a device.
async fn unsent(
    conn: &mut PgConnection,
    user: Option<Uuid>,
) -> Result<Vec<(Vec<Facts>, Vec<Answer>)>, sqlx::Error> {
    let scope = Scope {
        user,
        devices: true,
        ..Scope::default()
    };
    let now = Utc::now();
    Ok(grouped(facts(conn, scope).await?)
        .into_iter()
        .map(|group| {
            let answers = fresh(&group, now, true);
            (group, answers)
        })
        .filter(|(_, answers)| !answers.is_empty())
        .collect())
}

/// True for the one caller that may send these answers.
async fn claim(
    conn: &mut PgConnection,
    group: &[Facts],
    answers: &[Answer],
) -> Result<bool, sqlx::Error> {
    let marks = marks(answers);
    let requests: Vec<Uuid> = group.iter().map(|f| f.request).collect();
    let keys: Vec<&str> = marks.keys().map(String::as_str).collect();
    let mut tx = conn.begin().await?;
    // All rows of the title at once, or two workers could each win one of them.
    let taken: Vec<bool> = sqlx::query_scalar(
        "SELECT a.sent ?& $2 FROM request_answers a JOIN recommendation_feedback f ON f.id=a.request_id
             AND f.created_at=a.asked_at WHERE a.request_id=ANY($1) ORDER BY a.request_id FOR UPDATE OF a",
    )
    .bind(&requests)
    .bind(&keys)
    .fetch_all(&mut *tx)
    .await?;
    if taken.contains(&true) {
        return Ok(false);
    }
    let mut mine = false;
    for f in group {
        mine |= mark(&mut tx, "sent", f.user, f.request, &stamp(f), &marks).await?;
    }
    tx.commit().await?;
    Ok(mine)
}

/// Treat what is unread now as sent.
pub async fn skip(conn: &mut PgConnection, user: Option<Uuid>) -> Result<(), sqlx::Error> {
    for (group, answers) in unsent(conn, user).await? {
        claim(conn, &group, &answers).await?;
    }
    Ok(())
}

/// How many titles this call won for one person.
#[cfg(test)]
pub async fn due(conn: &mut PgConnection, user: Uuid) -> Result<usize, sqlx::Error> {
    let mut won = 0;
    for (group, answers) in unsent(conn, Some(user)).await? {
        won += usize::from(claim(conn, &group, &answers).await?);
    }
    Ok(won)
}

async fn deliver(pool: &PgPool, client: &Client) -> Result<(), sqlx::Error> {
    let mut conn = pool.acquire().await?;
    let Some(identity) = Config::load(&mut conn).await?.identity() else {
        return Ok(());
    };
    sqlx::query(&format!(
        "DELETE FROM push_devices d USING users u WHERE u.id=d.user_id AND NOT {CURRENT}"
    ))
    .execute(&mut *conn)
    .await?;
    let mut sending = Vec::new();
    for (group, answers) in unsent(&mut conn, None).await? {
        if !claim(&mut conn, &group, &answers).await? {
            continue;
        }
        for (device, _) in devices(&mut conn, group[0].user, None).await? {
            let versions = [false, true].map(|titles| message(&group[0], &answers, titles));
            sending.push((group[0].user, device.endpoint, versions));
        }
    }
    drop(conn);
    let work = sending.iter().map(|(user, endpoint, versions)| {
        attempt(pool, client, &identity, *user, endpoint, versions)
    });
    for part in in_groups(work.collect(), 8) {
        join(part).await;
    }
    Ok(())
}

fn in_groups<T>(mut items: Vec<T>, size: usize) -> Vec<Vec<T>> {
    let mut groups = Vec::new();
    while !items.is_empty() {
        let rest = items.split_off(items.len().min(size));
        groups.push(std::mem::replace(&mut items, rest));
    }
    groups
}
async fn join<F: Future>(work: Vec<F>) {
    let mut work: Vec<_> = work.into_iter().map(Box::pin).collect();
    std::future::poll_fn(|cx| {
        work.retain_mut(|f| f.as_mut().poll(cx).is_pending());
        if work.is_empty() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

async fn devices(
    conn: &mut PgConnection,
    user: Uuid,
    endpoint: Option<&str>,
) -> Result<Vec<(Device, bool)>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (String, String, String, bool)>(&format!(
        "SELECT d.endpoint,d.p256dh,d.auth,d.show_titles FROM push_devices d JOIN users u ON u.id=d.user_id
         WHERE d.user_id=$1 AND ($2::text IS NULL OR d.endpoint=$2) AND {CURRENT}"
    ))
    .bind(user)
    .bind(endpoint)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(endpoint, p256dh, auth, titles)| {
            let device = Device {
                endpoint,
                p256dh,
                auth,
            };
            (device, titles)
        })
        .collect())
}

/// The lock screen is not private, so a title appears only where its owner allowed it,
/// and the reason of a decline never does.
fn message(fact: &Facts, answers: &[Answer], titles: bool) -> (String, Value) {
    let top = answers.iter().map(|a| a.kind).max().unwrap_or(Kind::Ready);
    let title = &fact.title;
    let body = match (top, titles) {
        (Kind::Declined, false) => "One of your requests was answered.".into(),
        (_, false) => "One of your requests is ready.".into(),
        (Kind::Declined, true) => format!("{title} was declined."),
        (Kind::Ready, true) => format!(
            "{title} is ready to {}.",
            match fact.media_type.as_str() {
                "movie" => "watch",
                "album" => "play",
                _ => "open",
            }
        ),
        (kind, true) => {
            let done: Vec<_> = answers.iter().filter(|a| a.kind == kind).collect();
            let season = match done.as_slice() {
                [a] => match a.season {
                    Some(0) => "Specials".into(),
                    Some(n) => format!("Season {n}"),
                    None => "The season".into(),
                },
                many => format!("{} seasons", many.len()),
            };
            let verb = match (kind, done.len(), season.as_str()) {
                (Kind::Complete, 1, _) => "is complete",
                (Kind::Complete, ..) => "are complete",
                (_, 1, "Specials") => "are ready to watch",
                (_, 1, _) => "is ready to watch",
                _ => "are ready to watch",
            };
            format!("{title}: {season} {verb}.")
        }
    };
    let url = match (top, &fact.section, fact.item) {
        (Kind::Declined, ..) | (_, None, _) | (_, _, None) => "/#/requests".into(),
        (_, Some(section), Some(item)) => format!("/#/{section}/{item}"),
    };
    let topic = fact.request.simple().to_string();
    // Fits the fixed size of a message in any script. The browser shows it only to `user`.
    let body: String = body.chars().take(200).collect();
    let message = json!({"body":body,"tag":topic,"url":url,"user":fact.user});
    (topic, message)
}

async fn forget(pool: &PgPool, device: &Device) {
    let done = sqlx::query("DELETE FROM push_devices WHERE endpoint=$1")
        .bind(&device.endpoint)
        .execute(pool)
        .await;
    if let Err(error) = done {
        tracing::warn!(%error, "Could not remove a device");
    }
}

/// Asks for the device before every try: until then its owner may have signed out, handed it
/// to another account or turned titles off. `versions` are without and with the title.
// Addresses identify a browser, so none is ever logged.
async fn attempt(
    pool: &PgPool,
    client: &Client,
    identity: &Identity,
    user: Uuid,
    endpoint: &str,
    versions: &[(String, Value); 2],
) -> bool {
    for wait in RETRIES.into_iter().map(Some).chain([None]) {
        let found = match pool.acquire().await {
            Ok(mut conn) => devices(&mut conn, user, Some(endpoint)).await,
            Err(error) => Err(error),
        };
        let (device, titles) = match found.map(|mut devices| devices.pop()) {
            Ok(Some(found)) => found,
            Ok(None) => return false,
            Err(error) => {
                tracing::warn!(%error, "Could not send a request notice");
                return false;
            }
        };
        let (topic, body) = &versions[usize::from(titles)];
        match push::send(client, identity, &device, topic, body).await {
            Outcome::Sent => return true,
            Outcome::Gone => {
                forget(pool, &device).await;
                return false;
            }
            Outcome::Refused(status) => {
                tracing::warn!(status, "The push service refused a message");
                return false;
            }
            Outcome::Busy => {}
        }
        if let Some(seconds) = wait {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
        }
    }
    tracing::warn!("A push service stayed unreachable. The notice waits in Hamster.");
    false
}

pub async fn test(pool: &PgPool, user: Uuid, endpoint: &str) -> Result<bool, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    let identity = Config::load(&mut conn).await?.identity();
    let device = devices(&mut conn, user, Some(endpoint)).await?.pop();
    drop(conn);
    let (Some(identity), Some((device, _)), Ok(client)) = (identity, device, push::client()) else {
        return Ok(false);
    };
    let body = json!({"body":"Notifications work on this device.","tag":"test","url":"/#/tools/account","user":user});
    match push::send(&client, &identity, &device, "test", &body).await {
        Outcome::Sent => Ok(true),
        Outcome::Gone => {
            forget(pool, &device).await;
            Ok(false)
        }
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::Marks;

    #[test]
    fn titles_only_where_allowed_and_never_a_reason() {
        let fact = Facts {
            request: Uuid::nil(),
            user: Uuid::nil(),
            media_type: "tv".into(),
            external_id: "1".into(),
            asked_at: Utc::now(),
            title: "Harbor Watch".into(),
            art: None,
            section: Some("tvshows".into()),
            item: Some(Uuid::nil()),
            declined: false,
            reason: Some("Too violent".into()),
            had: None,
            read: Marks::new(),
            sent: Marks::new(),
            whole: false,
            scopes: vec![],
        };
        let answer = |kind, season| Answer {
            kind,
            season,
            present: 10,
            total: Some(10),
        };
        let text = |answers: &[Answer], titles| {
            let (_, m) = message(&fact, answers, titles);
            m["body"].as_str().unwrap().to_owned()
        };
        let complete = [answer(Kind::Complete, Some(2))];
        assert_eq!(text(&complete, false), "One of your requests is ready.");
        assert_eq!(text(&complete, true), "Harbor Watch: Season 2 is complete.");
        let two = [answer(Kind::First, Some(1)), answer(Kind::First, Some(2))];
        assert_eq!(
            text(&two, true),
            "Harbor Watch: 2 seasons are ready to watch."
        );
        let declined = [answer(Kind::Declined, None)];
        assert_eq!(text(&declined, false), "One of your requests was answered.");
        assert_eq!(text(&declined, true), "Harbor Watch was declined.");
        assert!(
            !message(&fact, &declined, true)
                .1
                .to_string()
                .contains("violent")
        );
    }
}
