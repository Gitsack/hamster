//! The interface to an online subtitle service, and what guards its limits.
//!
//! Hamster identifies itself with one application key. Members sign in with
//! their own account there, so quotas, sessions and downloads belong to one
//! person. Breaks the service asks for apply to the whole server.
use super::*;
use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{LazyLock, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

mod opensubtitles;

pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, Refusal>> + Send + 'a>>;

/// What is known about the file that needs subtitles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub title: String,
    pub year: Option<i32>,
    /// IDs of the movie, or of the show for an episode.
    pub tmdb_id: Option<String>,
    pub imdb_id: Option<String>,
    /// Season and episode number.
    pub episode: Option<(i32, i32)>,
    pub file_name: String,
    /// [`fingerprint`] of the file.
    pub hash: Option<String>,
    /// Preferred first, in the spelling of [`language`].
    pub languages: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub id: String,
    pub language: String,
    /// Release the subtitles were made for.
    pub release: String,
    pub hearing_impaired: bool,
    pub forced: bool,
    /// By a machine, not a person.
    pub translated: bool,
    /// The service recognized this very file, not only its title.
    pub same_file: bool,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub remaining: Option<u32>,
    pub total: Option<u32>,
    /// Seconds since 1970.
    pub resets_at: Option<u64>,
}

/// Why the service did not deliver.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The member's sign-in.
    Credentials,
    /// Hamster itself: its key is missing, unknown or blocked.
    Application,
    /// The daily downloads are used up.
    Quota(Option<u64>),
    /// Too many requests. Wait this many seconds.
    Busy(u64),
    Offline,
    /// Reached, but failing on its side.
    Down,
    /// The subtitles no longer exist there.
    Gone,
    Invalid,
}

pub trait Provider: Send + Sync {
    fn search<'a>(&'a self, wanted: &'a Wanted) -> Answer<'a, Vec<Found>>;
    /// The password is only for this request.
    fn sign_in<'a>(&'a self, username: &'a str, password: &'a str) -> Answer<'a, Session>;
    fn sign_out<'a>(&'a self, account: &'a Account) -> Answer<'a, ()>;
    /// The file as it came, at most [`text::MAX_BYTES`], and the quota after it.
    fn download<'a>(
        &'a self,
        account: &'a Account,
        id: &'a str,
    ) -> Answer<'a, (Vec<u8>, Option<Quota>)>;
    /// Must not cost a download.
    fn quota<'a>(&'a self, account: &'a Account) -> Answer<'a, Option<Quota>>;
}

#[derive(Clone, Copy)]
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    /// Its website, for the credit and for new accounts.
    pub url: &'static str,
    pub source: &'static dyn Provider,
}

/// The service of this build. None without an application key.
pub fn service() -> Option<Service> {
    opensubtitles::available().then_some(opensubtitles::SERVICE)
}

/// What a sign-in returned. Deliberately without `Debug`, it holds a token.
#[derive(Clone)]
pub struct Session {
    pub username: String,
    pub token: String,
    /// Where requests of this account go.
    pub base: String,
}
/// A member and their own account at the service.
#[derive(Clone)]
pub struct Account {
    pub user: Uuid,
    pub session: Session,
}

/// Tokens are valid for a day.
const SESSION_LIFE: Duration = Duration::from_secs(23 * 3600);
/// Only in memory: no password or token reaches the database or a backup.
type Sessions = HashMap<(&'static str, Uuid), (Instant, Session)>;
static SESSIONS: LazyLock<Mutex<Sessions>> = LazyLock::new(Default::default);
fn sessions<T>(run: impl FnOnce(&mut Sessions) -> T) -> T {
    run(&mut SESSIONS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn account(service: &'static str, user: Uuid) -> Option<Account> {
    sessions(|all| {
        all.retain(|_, (since, _)| since.elapsed() < SESSION_LIFE);
        let (_, session) = all.get(&(service, user))?;
        Some(Account {
            user,
            session: session.clone(),
        })
    })
}
/// Another account has another quota.
pub fn signed_in(service: &'static str, user: Uuid, session: Session) {
    sessions(|all| all.insert((service, user), (Instant::now(), session)));
    forget(service, user);
}
/// Does nothing when the member has signed in again since.
pub fn signed_out(service: &'static str, account: &Account) {
    let key = (service, account.user);
    let ended = sessions(|all| {
        let same = all
            .get(&key)
            .is_some_and(|(_, s)| s.token == account.session.token);
        same.then(|| all.remove(&key)).is_some()
    });
    if ended {
        forget(service, account.user);
    }
}

const CHUNK: usize = 64 * 1024;
/// The hash OpenSubtitles recognizes files by: the size plus the first and last
/// 64 KiB, added up as little-endian 64-bit numbers.
pub async fn fingerprint(media: file::Media) -> std::io::Result<Option<String>> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    if media.len < 2 * CHUNK as u64 {
        return Ok(None);
    }
    let mut hash = media.len;
    let mut file = media.file;
    let mut part = vec![0; CHUNK];
    for start in [0, media.len - CHUNK as u64] {
        file.seek(std::io::SeekFrom::Start(start)).await?;
        file.read_exact(&mut part).await?;
        for word in part.as_chunks::<8>().0 {
            hash = hash.wrapping_add(u64::from_le_bytes(*word));
        }
    }
    Ok(Some(format!("{hash:016x}")))
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The daily downloads of one member.
#[derive(Default)]
struct Spending {
    spent_until: u64,
    quota: Option<(u64, Quota)>,
}
/// Breaks a service asked for. They apply to the server's address and the key.
static BUSY: LazyLock<Mutex<HashMap<&'static str, u64>>> = LazyLock::new(Default::default);
type Spendings = HashMap<(&'static str, Uuid), Spending>;
static SPENDING: LazyLock<Mutex<Spendings>> = LazyLock::new(Default::default);

fn spending<T>(service: &'static str, user: Uuid, run: impl FnOnce(&mut Spending) -> T) -> T {
    let mut all = SPENDING.lock().unwrap_or_else(|e| e.into_inner());
    run(all.entry((service, user)).or_default())
}
fn forget(service: &'static str, user: Uuid) {
    spending(service, user, |s| *s = Spending::default());
}

/// Whether a call may go out at all.
pub fn permitted(service: &'static str) -> Result<(), Refusal> {
    let until = BUSY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(service)
        .copied()
        .unwrap_or(0);
    match until.checked_sub(now()).filter(|left| *left > 0) {
        Some(left) => Err(Refusal::Busy(left)),
        None => Ok(()),
    }
}
/// Whether this member may download.
pub fn affordable(service: &'static str, user: Uuid) -> Result<(), Refusal> {
    permitted(service)?;
    spending(service, user, |s| {
        if s.spent_until > now() {
            Err(Refusal::Quota(Some(s.spent_until)))
        } else {
            Ok(())
        }
    })
}

/// Remember the break an answer asks for.
pub fn note<T>(service: &'static str, answer: &Result<T, Refusal>) {
    if let Err(Refusal::Busy(wait)) = answer {
        // Never trust a far-off date to lock the service out for good.
        let until = now() + (*wait).clamp(1, 3600);
        BUSY.lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(service, until);
    }
}
/// Remember what an answer means for the member who asked.
pub fn note_for<T>(service: &'static str, account: &Account, answer: &Result<T, Refusal>) {
    note(service, answer);
    match answer {
        Err(Refusal::Credentials) => signed_out(service, account),
        Err(Refusal::Quota(reset)) => spending(service, account.user, |s| {
            let now = now();
            s.spent_until = reset.unwrap_or(now + 3600).clamp(now + 60, now + 24 * 3600);
            s.quota = Some((
                now,
                Quota {
                    remaining: Some(0),
                    total: s.quota.as_ref().and_then(|(_, q)| q.total),
                    resets_at: *reset,
                },
            ));
        }),
        _ => {}
    }
}
pub fn note_quota(service: &'static str, user: Uuid, quota: &Quota) {
    spending(service, user, |s| s.quota = Some((now(), quota.clone())));
}
/// The last reported quota, unless it is too old or has been reset since.
pub fn last_quota(service: &'static str, user: Uuid) -> Option<Quota> {
    let now = now();
    spending(service, user, |s| {
        s.quota
            .as_ref()
            .filter(|(at, q)| now < at + 300 && q.resets_at.is_none_or(|reset| reset > now))
            .map(|(_, q)| q.clone())
    })
}

fn wait(seconds: u64) -> String {
    match seconds {
        0..=90 => "about a minute".to_owned(),
        91..=5400 => format!("about {} minutes", seconds.div_ceil(60)),
        _ => format!("about {} hours", seconds.div_ceil(3600)),
    }
}

impl Refusal {
    pub fn error(&self, name: &str) -> Problem {
        let (status, message, retryable) = match self {
            Self::Credentials => (
                StatusCode::CONFLICT,
                format!("Your {name} sign-in has ended. Sign in again."),
                false,
            ),
            Self::Application => (
                StatusCode::BAD_GATEWAY,
                format!("{name} does not accept this version of Hamster. Look for an update."),
                false,
            ),
            Self::Quota(reset) => (
                StatusCode::TOO_MANY_REQUESTS,
                match reset.map(|r| r.saturating_sub(now())).filter(|s| *s > 0) {
                    Some(left) => format!(
                        "Your downloads from {name} are used up for today. More in {}.",
                        wait(left)
                    ),
                    None => format!("Your downloads from {name} are used up for today."),
                },
                false,
            ),
            Self::Busy(left) => (
                StatusCode::SERVICE_UNAVAILABLE,
                format!("{name} asked for a break. Try again in {}.", wait(*left)),
                true,
            ),
            Self::Offline => (
                StatusCode::BAD_GATEWAY,
                format!("Could not reach {name}. Check the server's internet connection."),
                true,
            ),
            Self::Down => (
                StatusCode::BAD_GATEWAY,
                format!("{name} has problems right now. Try again later."),
                true,
            ),
            Self::Gone => (
                StatusCode::NOT_FOUND,
                format!("{name} no longer has these subtitles. Choose others."),
                false,
            ),
            Self::Invalid => (
                StatusCode::BAD_GATEWAY,
                format!("{name} sent an unexpected response."),
                false,
            ),
        };
        (
            status,
            Json(json!({"error":message,"provider":name,"retryable":retryable})),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(token: &str) -> Session {
        Session {
            username: "river".into(),
            token: token.into(),
            base: String::new(),
        }
    }

    #[test]
    fn a_used_up_quota_holds_back_only_its_owner() {
        let service = "quota-test";
        let (mia, tom) = (Uuid::new_v4(), Uuid::new_v4());
        for user in [mia, tom] {
            signed_in(service, user, session("first"));
        }
        let hers = account(service, mia).unwrap();
        note_for::<()>(service, &hers, &Err(Refusal::Quota(Some(now() + 7200))));
        assert!(matches!(affordable(service, mia), Err(Refusal::Quota(_))));
        assert_eq!(last_quota(service, mia).unwrap().remaining, Some(0));
        // Searching is still possible, and so is everything for others.
        assert_eq!(permitted(service), Ok(()));
        assert_eq!(affordable(service, tom), Ok(()));
        assert_eq!(last_quota(service, tom), None);
        // A date in the past or far away cannot open or lock it for good.
        note_for::<()>(service, &hers, &Err(Refusal::Quota(Some(u64::MAX))));
        spending(service, mia, |s| {
            assert!(s.spent_until <= now() + 24 * 3600)
        });
        note_for::<()>(service, &hers, &Err(Refusal::Quota(Some(1))));
        assert!(affordable(service, mia).is_err());
        // Another account starts afresh.
        signed_in(service, mia, session("second"));
        assert_eq!(affordable(service, mia), Ok(()));
        // A break is for the whole server.
        note::<()>(service, &Err(Refusal::Busy(30)));
        assert!(matches!(permitted(service), Err(Refusal::Busy(_))));
        assert!(matches!(affordable(service, tom), Err(Refusal::Busy(_))));
    }

    #[test]
    fn a_rejected_token_ends_only_its_own_session() {
        let service = "session-test";
        let (mia, tom) = (Uuid::new_v4(), Uuid::new_v4());
        signed_in(service, mia, session("old"));
        signed_in(service, tom, session("his"));
        let old = account(service, mia).unwrap();
        signed_in(service, mia, session("new"));
        note_for::<()>(service, &old, &Err(Refusal::Credentials));
        assert_eq!(account(service, mia).unwrap().session.token, "new");
        let new = account(service, mia).unwrap();
        note_for::<()>(service, &new, &Err(Refusal::Credentials));
        assert!(account(service, mia).is_none());
        assert_eq!(account(service, tom).unwrap().session.token, "his");
    }

    #[tokio::test]
    async fn fingerprints_the_ends_of_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap().to_owned();
        let hash = async |bytes: &[u8]| {
            std::fs::write(folder.path().join("a.mkv"), bytes).unwrap();
            let media = file::open(root.clone(), "a.mkv".into()).await.unwrap();
            fingerprint(media).await.unwrap()
        };
        assert_eq!(hash(&[0; 2 * CHUNK - 1]).await, None);
        let mut bytes = vec![0; 3 * CHUNK];
        assert_eq!(hash(&bytes).await.unwrap(), "0000000000030000");
        bytes[0] = 2;
        bytes[CHUNK + 1] = 99;
        bytes[3 * CHUNK - 8..].fill(0xff);
        assert_eq!(hash(&bytes).await.unwrap(), "0000000000030001");
    }

    #[test]
    fn refusals_say_why() {
        let text = |r: Refusal| r.error("Example").1.0["error"].as_str().unwrap().to_owned();
        assert!(text(Refusal::Quota(Some(now() + 7190))).ends_with("More in about 2 hours."));
        assert!(text(Refusal::Busy(5)).contains("about a minute"));
        assert!(text(Refusal::Credentials).contains("Sign in again"));
    }
}
