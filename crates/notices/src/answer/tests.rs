use super::*;

/// A server in miniature: one requested season and a clock.
struct World {
    facts: Facts,
    now: DateTime<Utc>,
}

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_790_000_000, 0).unwrap() + TimeDelta::minutes(minutes)
}

impl World {
    fn new(total: i64, had: i64) -> Self {
        let scope = Scope {
            season: Some(2),
            total: Some(total),
            present: had,
            last: Some(total as i32),
            provider: Some(true),
            ..Scope::default()
        };
        World {
            facts: Facts {
                request: Uuid::nil(),
                user: Uuid::nil(),
                media_type: "tv".into(),
                external_id: "1".into(),
                asked_at: at(0),
                title: "Harbor Watch".into(),
                art: None,
                section: None,
                item: None,
                declined: false,
                reason: None,
                had: Some(Marks::from([("2".into(), had)])),
                read: Marks::new(),
                sent: Marks::new(),
                whole: false,
                scopes: vec![scope],
            },
            now: at(0),
        }
    }
    fn season(&mut self) -> &mut Scope {
        &mut self.facts.scopes[0]
    }
    fn wait(&mut self, minutes: i64) {
        self.now += TimeDelta::minutes(minutes);
    }
    fn import(&mut self, files: i64) {
        for _ in 0..files {
            self.season().present += 1;
            let now = self.now;
            self.season().added.push(now);
        }
    }
    /// The provider was asked. `over` says whether it proves the end of the season.
    fn check(&mut self, over: bool) {
        let now = self.now;
        let season = self.season();
        season.checked = Some(now);
        season.final_episode = if over { season.last } else { None };
    }
    fn list(&mut self, total: i64) {
        self.season().total = Some(total);
        self.season().last = Some(total as i32);
    }
    fn unread(&self) -> Vec<(&'static str, i64)> {
        self.facts
            .fresh(self.now, &self.facts.read)
            .iter()
            .map(|a| (a.kind.name(), a.present))
            .collect()
    }
    fn read(&mut self) {
        for a in self.facts.fresh(self.now, &self.facts.read) {
            self.facts.read.insert(a.key(), a.present);
        }
    }
}

#[test]
fn running_show_is_never_complete() {
    let mut w = World::new(10, 0);
    w.import(6);
    w.check(false);
    w.wait(11);
    assert_eq!(w.unread(), [("first", 6)]);
    w.read();
    w.wait(60 * 24 * 7);
    w.import(1);
    w.wait(11);
    assert!(w.unread().is_empty(), "weekly episodes are not announced");
}

#[test]
fn full_list_without_proof_is_not_complete() {
    // Only the aired episodes are listed, dated or not.
    let mut w = World::new(6, 0);
    w.import(6);
    w.check(false);
    w.wait(11);
    assert_eq!(w.unread(), [("first", 6)]);
    w.list(7);
    assert_eq!(w.unread(), [("first", 6)]);
    // A proof for an episode that is not the last one listed counts for nothing.
    w.import(1);
    w.season().final_episode = Some(6);
    w.wait(120);
    assert_eq!(w.unread(), [("first", 7)]);
}

#[test]
fn first_and_completion_once_each() {
    let mut w = World::new(10, 3);
    assert!(w.unread().is_empty());
    w.import(1);
    w.wait(11);
    assert_eq!(w.unread(), [("first", 4)]);
    w.read();
    w.import(5);
    w.wait(11);
    assert!(w.unread().is_empty());
    w.import(1);
    w.check(true);
    assert_eq!(w.unread(), [("complete", 10)]);
    w.read();
    w.wait(600);
    assert!(w.unread().is_empty());
}

#[test]
fn full_season_import_gives_one_notice() {
    let mut w = World::new(10, 0);
    for _ in 0..10 {
        assert!(w.unread().is_empty(), "in the middle of a pack");
        w.import(1);
        w.wait(1);
    }
    // The last file is here before the guide was checked.
    assert!(w.unread().is_empty());
    w.wait(11);
    assert!(w.unread().is_empty(), "waits for the guide");
    w.check(true);
    assert_eq!(w.unread(), [("complete", 10)]);
    w.read();
    assert!(w.unread().is_empty(), "no first notice behind it");
}

#[test]
fn late_proof_does_not_repeat_a_full_season() {
    let mut w = World::new(10, 0);
    w.import(10);
    w.wait(61);
    assert_eq!(w.unread(), [("first", 10)], "the guide could not be read");
    let sent = w.facts.fresh(w.now, &Marks::new());
    w.check(true);
    assert_eq!(
        w.unread(),
        [("complete", 10)],
        "unread, it only changes its text"
    );
    w.facts.read = sent.iter().map(|a| (a.key(), a.present)).collect();
    assert!(w.unread().is_empty(), "read, the proof alone is no news");
}

#[test]
fn part_of_a_pack_and_a_slow_batch() {
    let mut w = World::new(10, 0);
    w.import(7);
    w.wait(9);
    assert!(w.unread().is_empty());
    w.wait(1);
    assert_eq!(w.unread(), [("first", 7)]);

    let mut w = World::new(20, 0);
    for minute in (0..120).step_by(8) {
        w.import(1);
        w.wait(8);
        assert_eq!(w.unread().is_empty(), minute + 8 < 60, "{minute}");
    }
}

#[test]
fn reimports_repeat_nothing() {
    let mut w = World::new(10, 0);
    w.import(10);
    w.check(true);
    // Unread: the claim is withdrawn and returns as the same notice.
    w.season().present = 9;
    w.wait(20);
    assert_eq!(w.unread(), [("first", 9)]);
    w.import(1);
    assert_eq!(w.unread(), [("complete", 10)]);
    w.read();
    // Read: nothing at any step.
    w.season().present = 0;
    w.season().added.clear();
    assert!(w.unread().is_empty());
    for _ in 0..10 {
        w.import(1);
        w.wait(15);
        assert!(w.unread().is_empty());
    }
    w.check(true);
    assert!(w.unread().is_empty());
    // An episode added to the guide later stays quiet too.
    w.list(11);
    w.import(1);
    w.check(true);
    assert!(w.unread().is_empty());
}

#[test]
fn asking_for_what_is_already_here() {
    let mut w = World::new(10, 10);
    w.check(true);
    assert!(w.unread().is_empty());
    w.season().present = 0;
    assert!(w.unread().is_empty());
    w.import(10);
    w.wait(20);
    assert!(w.unread().is_empty());
}

#[test]
fn whole_show_waits_for_every_season_of_a_batch() {
    let mut w = World::new(10, 0);
    w.facts.whole = true;
    let mut third = w.facts.scopes[0].clone();
    third.season = Some(3);
    w.facts.scopes.push(third);
    w.import(10);
    w.check(true);
    assert!(w.unread().is_empty(), "season 3 may be next");
    w.wait(5);
    let now = w.now;
    let third = &mut w.facts.scopes[1];
    third.added = vec![now; 10];
    (third.present, third.checked, third.final_episode) = (10, Some(now), Some(10));
    w.wait(10);
    assert_eq!(w.unread(), [("complete", 10), ("complete", 10)]);
    w.read();
    assert!(w.unread().is_empty());
}

#[test]
fn an_earlier_season_does_not_hurry_a_later_pack() {
    let mut w = World::new(10, 0);
    w.facts.whole = true;
    let mut third = w.facts.scopes[0].clone();
    third.season = Some(3);
    w.facts.scopes.push(third);
    w.import(10);
    w.check(true);
    w.wait(11);
    assert_eq!(w.unread(), [("complete", 10)]);
    w.read();
    // Weeks later the next season arrives, file by file.
    w.wait(60 * 24 * 21);
    for _ in 0..10 {
        let now = w.now;
        let third = &mut w.facts.scopes[1];
        third.present += 1;
        third.added.push(now);
        assert!(w.unread().is_empty(), "in the middle of a pack");
        w.wait(1);
    }
    let now = w.now;
    let third = &mut w.facts.scopes[1];
    (third.checked, third.final_episode) = (Some(now), Some(10));
    w.wait(10);
    assert_eq!(w.unread(), [("complete", 10)]);
}

#[test]
fn a_replaced_file_does_not_hurry_a_pack() {
    let mut w = World::new(10, 3);
    let now = w.now;
    w.season().added.push(now);
    w.wait(60 * 24 * 3);
    for _ in 0..7 {
        w.import(1);
        assert!(w.unread().is_empty(), "in the middle of a pack");
        w.wait(1);
    }
    w.check(true);
    assert_eq!(w.unread(), [("complete", 10)]);
}

#[test]
fn a_later_file_does_not_hide_an_unread_notice() {
    let mut w = World::new(10, 0);
    w.import(1);
    w.wait(11);
    assert_eq!(w.unread(), [("first", 1)]);
    w.wait(60 * 24 * 7);
    w.import(1);
    assert_eq!(w.unread(), [("first", 2)]);
}

#[test]
fn play_goes_on_with_the_episode_left_last() {
    let mut w = World::new(10, 0);
    let entry = |at: &str| serde_json::json!({"rank":0,"files":[{"at":at}]});
    let mut third = w.facts.scopes[0].clone();
    third.play = Some(entry("2026-12-28T20:00:00Z"));
    w.season().play = Some(entry("2026-12-01T20:00:00+00:00"));
    w.facts.scopes.push(third);
    assert_eq!(w.facts.play(&[]), w.facts.scopes[1].play.as_ref());
}

#[test]
fn specials_have_no_ending() {
    let mut w = World::new(3, 0);
    w.season().season = Some(0);
    w.season().final_episode = Some(3);
    w.import(3);
    w.wait(11);
    assert_eq!(w.unread(), [("first", 3)]);
}

#[test]
fn declines_and_titles_without_seasons() {
    let mut w = World::new(10, 0);
    w.facts.declined = true;
    assert_eq!(w.unread(), [("declined", 0)]);
    w.read();
    assert!(w.unread().is_empty());

    // An album in the middle of its import, then one with a missing track.
    let mut w = World::new(12, 0);
    w.season().season = None;
    w.import(1);
    assert!(w.unread().is_empty());
    w.import(11);
    assert_eq!(w.unread(), [("ready", 12)]);
    w.season().present = 11;
    w.wait(10);
    assert_eq!(w.unread(), [("ready", 11)]);
    w.read();
    w.import(1);
    w.wait(60);
    assert!(w.unread().is_empty());

    // Nobody recorded what was there: say nothing about files.
    w.facts.had = None;
    w.facts.read.clear();
    assert!(w.unread().is_empty());
}
