//! Which answers to a request are true right now. No database, so every season rule
//! can be tested on its own.
use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Announced answers, each with the number of files it covered.
pub type Marks = BTreeMap<String, i64>;

/// A batch is over when no file arrived for this long. A pack is imported file by file,
/// and its download can stay "importing" for good, so the files are the only signal.
const QUIET: TimeDelta = TimeDelta::minutes(10);
/// A slow batch, or a guide that cannot be read, holds a notice back no longer than this.
const LONGEST: TimeDelta = TimeDelta::minutes(60);

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub request: Uuid,
    pub user: Uuid,
    pub media_type: String,
    pub external_id: String,
    pub asked_at: DateTime<Utc>,
    pub title: String,
    pub art: Option<String>,
    pub section: Option<String>,
    pub item: Option<Uuid>,
    pub declined: bool,
    pub reason: Option<String>,
    /// Files per season at the time of asking. None for a request nobody recorded.
    pub had: Option<Marks>,
    pub read: Marks,
    pub sent: Marks,
    /// All regular seasons were asked for.
    pub whole: bool,
    pub scopes: Vec<Scope>,
    /// When the files that came after the request arrived, oldest first.
    pub added: Vec<DateTime<Utc>>,
}

/// A season, or a whole movie, album or book.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scope {
    pub season: Option<i32>,
    /// None when Hamster cannot know, as for the parts of an audiobook.
    pub total: Option<i64>,
    pub present: i64,
    pub last: Option<i32>,
    /// The last episode according to a guide that proves the season is over.
    #[serde(rename = "final")]
    pub final_episode: Option<i32>,
    pub checked: Option<DateTime<Utc>>,
    /// The guide of this show can be read from the provider.
    pub provider: Option<bool>,
    pub play: Option<Value>,
}

impl Scope {
    pub fn key(&self) -> String {
        self.season.map_or("all".into(), |n| n.to_string())
    }
    fn full(&self) -> bool {
        self.total.is_some_and(|n| n > 0 && self.present >= n)
    }
    /// Every listed episode is here, and the guide proves that no other will follow.
    /// Specials have no ending.
    fn complete(&self) -> bool {
        self.full()
            && self.season.is_some_and(|n| n > 0)
            && self.last.is_some()
            && self.final_episode == self.last
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Declined,
    Ready,
    First,
    Complete,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Declined => "declined",
            Self::Ready => "ready",
            Self::First => "first",
            Self::Complete => "complete",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub kind: Kind,
    pub season: Option<i32>,
    pub present: i64,
    pub total: Option<i64>,
}

fn season_key(kind: Kind, season: Option<i32>) -> String {
    match season {
        Some(n) => format!("{}:{n}", kind.name()),
        None => kind.name().into(),
    }
}

impl Answer {
    pub fn key(&self) -> String {
        season_key(self.kind, self.season)
    }
    /// Announced before, or covered by something announced before. Files that leave and
    /// come back change none of this.
    pub fn known(&self, marks: &Marks) -> bool {
        let mark = |kind| marks.get(&season_key(kind, self.season)).copied();
        match self.kind {
            Kind::First => mark(Kind::First).or(mark(Kind::Complete)).is_some(),
            // "All 10 are here" was already said. The proof alone is no news.
            Kind::Complete => {
                mark(Kind::Complete).is_some()
                    || mark(Kind::First).is_some_and(|n| n >= self.present)
            }
            _ => mark(self.kind).is_some(),
        }
    }
}

/// Once a gap or the longest wait has passed, later files do not hide the notice again.
fn settled(added: &[DateTime<Utc>], now: DateTime<Utc>) -> bool {
    let Some(first) = added.first() else {
        return true;
    };
    now - *first >= LONGEST
        || added
            .iter()
            .zip(added.iter().skip(1).chain([&now]))
            .any(|(a, b)| *b - *a >= QUIET)
}

impl Facts {
    /// Seasons and titles that have more files than when the person asked.
    fn changed(&self) -> impl Iterator<Item = &Scope> {
        self.scopes.iter().filter(|s| {
            self.had
                .as_ref()
                .is_some_and(|had| s.present > had.get(&s.key()).copied().unwrap_or(0))
        })
    }

    /// Everything that is true now, announced or not.
    pub fn answers(&self, now: DateTime<Utc>) -> Vec<Answer> {
        let settled = settled(&self.added, now);
        // More seasons of the same request may still be on their way.
        let whole = !self.scopes.is_empty()
            && self.scopes.iter().all(Scope::complete)
            && (!self.whole || settled || self.scopes.len() == 1);
        let mut answers: Vec<_> = self
            .changed()
            .filter_map(|s| {
                let kind = if s.season.is_none() {
                    if !s.full() && !settled {
                        return None;
                    }
                    Kind::Ready
                } else if s.complete() {
                    if !whole && !settled {
                        return None;
                    }
                    Kind::Complete
                } else {
                    if !settled || self.unchecked(s, now) {
                        return None;
                    }
                    Kind::First
                };
                Some(Answer {
                    kind,
                    season: s.season,
                    present: s.present,
                    total: s.total,
                })
            })
            .collect();
        if self.declined && self.changed().next().is_none() {
            answers.push(Answer {
                kind: Kind::Declined,
                season: None,
                present: 0,
                total: None,
            });
        }
        answers
    }

    /// Every listed episode is here, but the guide was not read since. Saying "first
    /// episodes" now and "complete" a minute later would announce one import twice.
    fn unchecked(&self, s: &Scope, now: DateTime<Utc>) -> bool {
        s.full()
            && s.provider == Some(true)
            && s.season.is_some_and(|n| n > 0)
            && self
                .added
                .last()
                .is_some_and(|last| s.checked.is_none_or(|at| at < *last) && now - *last < LONGEST)
    }

    pub fn fresh(&self, now: DateTime<Utc>, marks: &Marks) -> Vec<Answer> {
        let mut answers = self.answers(now);
        answers.retain(|a| !a.known(marks));
        answers
    }

    /// What one tap starts: something in the announced seasons, or anywhere.
    pub fn play(&self, answers: &[Answer]) -> Option<&Value> {
        self.scopes
            .iter()
            .filter(|s| answers.is_empty() || answers.iter().any(|a| a.season == s.season))
            .filter_map(|s| s.play.as_ref())
            .min_by_key(|p| p["rank"].as_i64())
    }

    pub fn had(&self) -> Marks {
        self.scopes.iter().map(|s| (s.key(), s.present)).collect()
    }
}

#[cfg(test)]
mod tests;
