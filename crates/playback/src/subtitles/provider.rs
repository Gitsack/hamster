//! The interface to an online subtitle service, and what guards its limits.
//!
//! A service implements [`Provider`] and is listed in [`known`]. Everything
//! else is shared: who may use it, one download at a time, no calls while the
//! service asked for a break or the daily quota is used up, checking and
//! storing the file.
use super::*;
use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    pin::Pin,
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

mod opensubtitles;

pub type Credentials = BTreeMap<String, String>;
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
    Credentials,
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
    /// The file as it came, at most [`text::MAX_BYTES`], and the quota after it.
    fn download<'a>(&'a self, id: &'a str) -> Answer<'a, (Vec<u8>, Option<Quota>)>;
    /// Also used to check the credentials. Must not cost a download.
    fn quota(&self) -> Answer<'_, Option<Quota>>;
}

#[derive(serde::Serialize)]
pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub secret: bool,
}
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    /// Where to get an account.
    pub account: &'static str,
    pub fields: &'static [Field],
    pub open: fn(&Credentials) -> Box<dyn Provider>,
}

/// Services this build can use.
pub fn known() -> Vec<Service> {
    vec![opensubtitles::SERVICE]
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

/// Breaks the service asked for, and the last quota it reported.
#[derive(Default)]
struct Limits {
    busy_until: u64,
    spent_until: u64,
    quota: Option<(u64, Quota)>,
}
static LIMITS: LazyLock<Mutex<HashMap<&'static str, Limits>>> = LazyLock::new(Default::default);

fn limits<T>(service: &'static str, run: impl FnOnce(&mut Limits) -> T) -> T {
    let mut all = LIMITS.lock().unwrap_or_else(|e| e.into_inner());
    run(all.entry(service).or_default())
}
/// New credentials start afresh.
pub fn forget(service: &'static str) {
    limits(service, |l| *l = Limits::default());
}

/// Whether a call may go out at all. `spends` is true for downloads.
pub fn permitted(service: &'static str, spends: bool) -> Result<(), Refusal> {
    limits(service, |l| {
        let now = now();
        if l.busy_until > now {
            Err(Refusal::Busy(l.busy_until - now))
        } else if spends && l.spent_until > now {
            Err(Refusal::Quota(Some(l.spent_until)))
        } else {
            Ok(())
        }
    })
}

/// Remember what an answer says about the limits.
pub fn note<T>(service: &'static str, answer: &Result<T, Refusal>) {
    let now = now();
    match answer {
        // Never trust a far-off date to lock the service out for good.
        Err(Refusal::Busy(wait)) => {
            limits(service, |l| l.busy_until = now + (*wait).clamp(1, 3600))
        }
        Err(Refusal::Quota(reset)) => limits(service, |l| {
            l.spent_until = reset.unwrap_or(now + 3600).clamp(now + 60, now + 24 * 3600);
            l.quota = Some((
                now,
                Quota {
                    remaining: Some(0),
                    total: l.quota.as_ref().and_then(|(_, q)| q.total),
                    resets_at: *reset,
                },
            ));
        }),
        _ => {}
    }
}
pub fn note_quota(service: &'static str, quota: &Quota) {
    limits(service, |l| l.quota = Some((now(), quota.clone())));
}
/// The last reported quota, unless it is too old or has been reset since.
pub fn last_quota(service: &'static str) -> Option<Quota> {
    let now = now();
    limits(service, |l| {
        l.quota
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
                StatusCode::BAD_GATEWAY,
                format!(
                    "{name} rejected the sign-in. An administrator can check it in Settings → Playback."
                ),
                false,
            ),
            Self::Quota(reset) => (
                StatusCode::TOO_MANY_REQUESTS,
                match reset.map(|r| r.saturating_sub(now())).filter(|s| *s > 0) {
                    Some(left) => format!(
                        "Today's downloads from {name} are used up. More in {}.",
                        wait(left)
                    ),
                    None => format!("Today's downloads from {name} are used up."),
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

    #[test]
    fn limits_hold_back_calls_until_they_pass() {
        let service = "limits-test";
        assert_eq!(permitted(service, true), Ok(()));
        note::<()>(service, &Err(Refusal::Quota(Some(now() + 7200))));
        // Searching is still possible without downloads.
        assert_eq!(permitted(service, false), Ok(()));
        assert!(matches!(permitted(service, true), Err(Refusal::Quota(_))));
        assert_eq!(last_quota(service).unwrap().remaining, Some(0));
        note::<()>(service, &Err(Refusal::Busy(30)));
        assert!(matches!(permitted(service, false), Err(Refusal::Busy(_))));
        forget(service);
        assert_eq!(permitted(service, true), Ok(()));
        assert_eq!(last_quota(service), None);
        // A date in the past or far away cannot open or lock it for good.
        note::<()>(service, &Err(Refusal::Quota(Some(u64::MAX))));
        limits(service, |l| assert!(l.spent_until <= now() + 24 * 3600));
        note::<()>(service, &Err(Refusal::Quota(Some(1))));
        assert!(permitted(service, true).is_err());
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
        assert!(text(Refusal::Credentials).contains("Settings"));
    }
}
