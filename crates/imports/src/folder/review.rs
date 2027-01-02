//! Decides what would happen to every file of a check, from what the check found, what
//! the administrator chose and what the library holds right now. Nothing is stored: the
//! same rules run for the page, for every choice and once more before anything is added.
use super::names;
use hamster_discovery::ShowGuide;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};
use uuid::Uuid;

/// A row of `folder_check_titles`.
#[derive(Deserialize)]
pub(super) struct Title {
    pub id: Uuid,
    pub section: String,
    pub name: String,
    pub year: Option<i32>,
    pub looked_up: bool,
    pub error: Option<String>,
    /// Exactly one title fits, or the name carries its TMDB number.
    pub clear: bool,
    pub options: Value,
    pub choice: Option<Value>,
    pub chosen: bool,
    pub left_out: bool,
    pub guide: Option<Value>,
    /// The movie that someone said it is, while TMDB confirmed another one. See `agree`.
    #[serde(skip)]
    pub conflict: Option<String>,
}

impl Title {
    /// Without a choice of the administrator, a clear match is the first option.
    pub(super) fn settle(&mut self) {
        if self.choice.is_none() && self.clear {
            self.choice = self.options.get(0).cloned();
        }
    }
}

/// A row of `folder_check_files`.
#[derive(Deserialize)]
pub(super) struct File {
    pub id: Uuid,
    pub title_id: Option<Uuid>,
    pub relative_path: String,
    pub size_bytes: i64,
    pub inode: String,
    pub problem: Option<String>,
    pub detail: Option<String>,
    pub season: Option<i32>,
    pub episodes: Vec<i32>,
    pub guessed: bool,
    pub fixed: bool,
    pub selected: Option<bool>,
    pub accepted: Option<String>,
    pub state: String,
    pub error: Option<String>,
}

/// A movie or show in the library that one of the titles could mean.
#[derive(Deserialize, Clone)]
pub(super) struct Entry {
    pub id: Uuid,
    pub section: String,
    pub tmdb_id: Option<String>,
    pub imdb_id: Option<String>,
    pub title: String,
    pub year: Option<i32>,
    /// Name of its library folder, if it is not the one being checked.
    pub elsewhere: Option<String>,
    pub path: Option<String>,
    pub requested: bool,
    pub downloading: bool,
    /// Followed, with automatic upgrades on and allowed by its profile.
    pub upgrades: bool,
}

#[derive(Deserialize)]
pub(super) struct Episode {
    pub id: Uuid,
    pub show: Uuid,
    pub season: i32,
    pub number: i32,
    pub title: Option<String>,
    pub path: Option<String>,
    pub requested: bool,
    pub downloading: bool,
}

#[derive(Default)]
pub(super) struct Library {
    pub entries: Vec<Entry>,
    pub episodes: Vec<Episode>,
    /// Without a TMDB key only titles in the library can be matched.
    pub no_key: bool,
}

#[derive(Serialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct TitleView {
    pub id: Uuid,
    pub section: String,
    pub name: String,
    pub year: Option<i32>,
    /// `clear`, `choice`, `chosen`, `waiting` or `out`.
    pub state: &'static str,
    pub reason: Option<&'static str>,
    pub error: Option<String>,
    pub options: Value,
    pub choice: Option<Value>,
    pub library_id: Option<Uuid>,
    /// What the library calls that entry.
    pub library_title: Option<String>,
    /// How many movies of `Review::listed` may be the same film: those from about its year.
    pub near: usize,
    #[serde(skip)]
    pub near_ids: Vec<Uuid>,
    /// TMDB did not answer when it was asked for the IMDb ID. Another lookup may settle it.
    pub look_again: bool,
    /// The movie that an administrator said this is. TMDB says otherwise.
    pub conflict: Option<String>,
    /// Season, episode and title, for shows that are matched.
    pub guide: Vec<(i32, i32, String)>,
}

#[derive(Serialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct FileView {
    pub id: Uuid,
    pub title_id: Option<Uuid>,
    pub path: String,
    pub size: i64,
    pub season: Option<i32>,
    pub episodes: Vec<i32>,
    pub episode_title: Option<String>,
    pub fixed: bool,
    /// `ready`, `choice`, `out`, `queued`, `added`, `failed` or `undone`.
    pub state: String,
    pub reason: Option<&'static str>,
    pub detail: Option<String>,
    /// Files with the same target replace each other.
    pub target: Option<String>,
    pub selectable: bool,
    pub selected: bool,
    pub downloading: bool,
    pub upgrades: bool,
    #[serde(skip)]
    pub item: Option<Uuid>,
    #[serde(skip)]
    pub requested: bool,
}

#[derive(Serialize, Default, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Totals {
    pub files: usize,
    pub selected: usize,
    pub movies: usize,
    pub episodes: usize,
    pub new_movies: usize,
    pub new_shows: usize,
    /// Movies and episodes that were in the library without a file.
    pub filled: usize,
    pub requested: usize,
    pub downloading: usize,
    pub upgrades: usize,
    /// Questions without an answer. Their files are left out.
    pub open: usize,
}

pub(super) struct Review {
    pub titles: Vec<TitleView>,
    pub files: Vec<FileView>,
    pub totals: Totals,
    /// Movies that the matches with `near` may be, and the entries of an IMDb list that share title
    /// and year with a match. Sent once, not per match.
    pub listed: Vec<Value>,
    /// Changes whenever the selection, a match or the library behind it changes.
    pub revision: String,
}

fn provider(choice: &Value) -> Option<&str> {
    choice["providerId"].as_str()
}

/// The library entry a title means. An entry without a TMDB number is found by its IMDb ID or
/// by name, unless its IMDb ID is another one.
pub(super) fn entry<'a>(title: &Title, library: &'a Library) -> Option<&'a Entry> {
    let own = |e: &&Entry| e.section == title.section;
    let imdb = title.choice.as_ref().and_then(|c| c["imdbId"].as_str());
    let other = |e: &Entry| imdb.is_some() && e.imdb_id.is_some() && e.imdb_id.as_deref() != imdb;
    let named = |name: &str, year: Option<i32>, any: bool| {
        let mut found = library.entries.iter().filter(own).filter(|e| {
            (any || (e.tmdb_id.is_none() && !other(e)))
                && e.year == year
                && names::key(&e.title) == names::key(name)
        });
        found.next().filter(|_| found.next().is_none())
    };
    match &title.choice {
        Some(choice) => {
            library
                .entries
                .iter()
                .filter(own)
                .find(|e| e.tmdb_id.is_some() && e.tmdb_id.as_deref() == provider(choice))
                .or_else(|| {
                    library.entries.iter().filter(own).find(|e| {
                        e.tmdb_id.is_none() && imdb.is_some() && e.imdb_id.as_deref() == imdb
                    })
                })
                .or_else(|| {
                    named(
                        choice["title"].as_str().unwrap_or_default(),
                        choice["year"].as_i64().map(|y| y as i32),
                        false,
                    )
                })
        }
        None if library.no_key && !title.looked_up && title.year.is_some() => {
            named(&title.name, title.year, true)
        }
        None => None,
    }
}

fn title_reason(title: &Title) -> &'static str {
    let options = title.options.as_array().map_or(&[][..], Vec::as_slice);
    let same: Vec<_> = options
        .iter()
        .filter(|o| names::key(o["title"].as_str().unwrap_or_default()) == names::key(&title.name))
        .collect();
    if title.name.is_empty() {
        "unnamed"
    } else if options.is_empty() {
        "no_match"
    } else if same.is_empty() {
        "name_differs"
    } else if title.year.is_none() {
        "no_year"
    } else if same
        .iter()
        .filter(|o| o["year"].as_i64() == title.year.map(i64::from))
        .count()
        > 1
    {
        "several"
    } else {
        "year_differs"
    }
}

/// Only title and year say that the entry of an IMDb list is this film. Another one may share
/// both, so a person has to confirm it.
fn unproven(title: &Title, entry: &Entry) -> bool {
    let imdb = title.choice.as_ref().and_then(|c| c["imdbId"].as_str());
    entry.tmdb_id.is_none() && entry.imdb_id.is_some() && entry.imdb_id.as_deref() != imdb
}

/// Movies that the library knows only by an IMDb ID, while the ID of this match is missing. Lists
/// may call a film something else, so one of them could be this film. One that has its file by now
/// counts too, or the film would be added a second time. Without a TMDB key there is no match to
/// ask about, unless the key was removed during the review.
fn near<'a>(title: &Title, library: &'a Library) -> Vec<&'a Entry> {
    let Some(choice) = title.choice.as_ref() else {
        return Vec::new();
    };
    if title.section != "movies" || choice["imdbId"].is_string() {
        return Vec::new();
    }
    let year = choice["year"].as_i64();
    library
        .entries
        .iter()
        .filter(|e| e.section == "movies" && e.tmdb_id.is_none() && e.imdb_id.is_some())
        .filter(|e| {
            let years = year.zip(e.year.map(i64::from));
            years.is_none_or(|(a, b)| a.abs_diff(b) <= 1)
        })
        .collect()
}

/// The IMDb ID of a match that TMDB confirmed. What a person said is no proof.
fn verified(choice: &Value) -> Option<&str> {
    choice["imdbVerified"].as_str().or_else(|| {
        choice["imdbId"]
            .as_str()
            .filter(|_| choice["sameAs"].is_null())
    })
}

/// One TMDB number is one film, whatever its files are called. Once TMDB confirmed the IMDb ID
/// for one of them, it counts for all. An answer by hand that says otherwise is not used, but
/// the file waits, as the match itself may be the mistake.
pub(super) fn agree(titles: &mut [Title]) {
    let mut films: HashMap<String, String> = HashMap::new();
    for title in titles.iter().filter(|t| t.section == "movies") {
        if let Some(choice) = &title.choice
            && let Some((film, id)) = provider(choice).zip(verified(choice))
        {
            films.entry(film.into()).or_insert_with(|| id.into());
        }
    }
    for title in titles.iter_mut().filter(|t| t.section == "movies") {
        let Some(choice) = &mut title.choice else {
            continue;
        };
        let own = verified(choice).map(str::to_owned);
        let Some(id) = own.or_else(|| films.get(provider(choice)?).cloned()) else {
            continue;
        };
        if choice["sameAs"].is_string() && choice["imdbId"] != id.as_str() {
            let said = choice["sameAsTitle"].as_str().unwrap_or("another movie");
            title.conflict = Some(said.into());
        }
        unlink(choice);
        choice["imdbId"] = id.into();
    }
}

/// What an administrator said a match is, unless the library no longer agrees. Then it is a
/// question again, and the ID that came with the answer means nothing.
pub(super) fn forget_gone(titles: &mut [Title], library: &Library) {
    for title in titles {
        let said = title.choice.as_ref().and_then(|c| c["sameAs"].as_str());
        let Some(said) = said.map(str::to_owned) else {
            continue;
        };
        if entry(title, library).is_none_or(|e| e.id.to_string() != said)
            && let Some(choice) = &mut title.choice
        {
            unlink(choice);
        }
    }
}

/// The match without the answer that it is a certain movie of the library.
pub(super) fn unlink(choice: &mut Value) {
    if let Some(choice) = choice.as_object_mut()
        && choice.remove("sameAs").is_some()
    {
        choice.remove("sameAsTitle");
        choice.remove("imdbId");
    }
}

struct Known<'a> {
    view: TitleView,
    entry: Option<&'a Entry>,
    unproven: bool,
    resolved: bool,
    guide: HashMap<(i32, i32), (String, Option<&'a Episode>)>,
}

fn known<'a>(
    title: &Title,
    library: &'a Library,
    episodes: &HashMap<Uuid, Vec<&'a Episode>>,
) -> Known<'a> {
    let entry = entry(title, library);
    let near = if entry.is_none() {
        near(title, library)
    } else {
        Vec::new()
    };
    let unproven = entry.is_some_and(|entry| unproven(title, entry));
    let mut guide = HashMap::new();
    if title.section == "tvshows" {
        if let Some(entry) = entry {
            for e in episodes.get(&entry.id).into_iter().flatten() {
                let name = e.title.clone().unwrap_or_default();
                guide.insert((e.season, e.number), (name, Some(*e)));
            }
        } else if let Some(stored) = title
            .guide
            .as_ref()
            .and_then(|g| serde_json::from_value::<ShowGuide>(g.clone()).ok())
        {
            for (season, number, name) in stored.episodes() {
                guide.insert((season, number), (name.to_owned(), None));
            }
        }
    }
    let matched = (title.choice.is_some() && (title.clear || title.chosen)) || entry.is_some();
    let (state, reason) = if title.left_out {
        ("out", Some("left_out"))
    } else if matched && title.section == "tvshows" && guide.is_empty() {
        ("waiting", Some("no_guide"))
    } else if matched && title.chosen {
        ("chosen", None)
    } else if matched {
        ("clear", None)
    } else if title.name.is_empty() {
        ("choice", Some("unnamed"))
    } else if !title.looked_up {
        (
            "waiting",
            Some(if library.no_key {
                "no_key"
            } else {
                "not_looked_up"
            }),
        )
    } else {
        ("choice", Some(title_reason(title)))
    };
    let mut list: Vec<_> = guide
        .iter()
        .map(|(&(season, number), (name, _))| (season, number, name.clone()))
        .collect();
    list.sort();
    Known {
        resolved: matches!(state, "clear" | "chosen"),
        view: TitleView {
            id: title.id,
            section: title.section.clone(),
            name: title.name.clone(),
            year: title.year,
            state,
            reason,
            error: title.error.clone(),
            options: title.options.clone(),
            choice: title.choice.clone().or_else(|| {
                entry.map(
                    |e| serde_json::json!({"title":e.title,"year":e.year,"providerId":e.tmdb_id}),
                )
            }),
            library_id: entry.map(|e| e.id),
            library_title: entry.map(|e| e.title.clone()),
            look_again: (unproven || !near.is_empty())
                && title
                    .choice
                    .as_ref()
                    .is_some_and(|c| !c["imdbId"].is_string() && c["imdbAsked"] != true),
            conflict: title.conflict.clone(),
            near: near.len(),
            near_ids: near.iter().map(|e| e.id).collect(),
            guide: list,
        },
        entry,
        unproven,
        guide,
    }
}

fn view(file: &File, title: Option<&Known>) -> FileView {
    let mut v = FileView {
        id: file.id,
        title_id: file.title_id,
        path: file.relative_path.clone(),
        size: file.size_bytes,
        season: file.season,
        episodes: file.episodes.clone(),
        episode_title: None,
        fixed: file.fixed,
        state: "choice".into(),
        reason: None,
        detail: None,
        target: None,
        selectable: false,
        selected: false,
        downloading: false,
        upgrades: false,
        item: None,
        requested: false,
    };
    let stop = |mut v: FileView, state: &str, reason, detail: Option<String>| {
        v.state = state.into();
        v.reason = Some(reason);
        v.detail = detail;
        v
    };
    if let Some(problem) = &file.problem {
        let reason = match problem.as_str() {
            "same_file" => "same_file",
            "settling" => "settling",
            _ => "wrong_type",
        };
        return stop(v, "out", reason, file.detail.clone());
    }
    let Some(title) = title else {
        return stop(v, "out", "wrong_type", None);
    };
    if !title.resolved {
        return stop(v, "choice", title.view.reason.unwrap_or("title"), None);
    }
    let elsewhere = title.entry.and_then(|e| e.elsewhere.clone());
    let owner = title
        .entry
        .map(|e| e.id.to_string())
        .or_else(|| {
            title
                .view
                .choice
                .as_ref()
                .and_then(provider)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| title.view.id.to_string());
    if title.view.section == "movies" {
        v.target = Some(format!("movies/{owner}"));
        if let Some(entry) = title.entry {
            if let Some(path) = &entry.path {
                return stop(v, "out", "has_file", Some(path.clone()));
            }
            v.item = Some(entry.id);
            v.requested = entry.requested;
            v.downloading = entry.downloading;
        }
    } else {
        let (Some(season), [number]) = (file.season, file.episodes.as_slice()) else {
            let reason = if file.episodes.len() > 1 {
                "several_episodes"
            } else {
                "no_number"
            };
            return stop(v, "choice", reason, None);
        };
        let Some((name, episode)) = title.guide.get(&(season, *number)) else {
            return stop(v, "choice", "not_in_guide", None);
        };
        v.episode_title = Some(name.clone());
        v.target = Some(format!("tvshows/{owner}/{season}/{number}"));
        if let Some(episode) = episode {
            if let Some(path) = &episode.path {
                return stop(v, "out", "has_file", Some(path.clone()));
            }
            v.item = Some(episode.id);
            v.requested = episode.requested;
            v.downloading = episode.downloading || title.entry.is_some_and(|e| e.downloading);
        }
    }
    if let Some(folder) = elsewhere {
        return stop(v, "out", "other_folder", Some(folder));
    }
    v.upgrades = title.entry.is_some_and(|e| e.upgrades);
    v.selectable = true;
    let reason = if title.view.conflict.is_some() {
        Some("conflict")
    } else if title.unproven {
        Some("imdb_entry")
    } else if title.view.near > 0 {
        Some("maybe_listed")
    } else if v.downloading {
        Some("downloading")
    } else if v.upgrades {
        Some("upgrades")
    } else if file.guessed && !file.fixed {
        Some("guessed_number")
    } else {
        None
    };
    v.state = if reason.is_some() { "choice" } else { "ready" }.into();
    v.reason = reason;
    v
}

/// One of several files for the same movie or episode.
fn duplicate(reason: &str) -> bool {
    matches!(
        reason,
        "duplicate" | "imdb_duplicate" | "maybe_listed_duplicate" | "conflict_duplicate"
    )
}

/// Nobody can answer these for many files at once.
pub(super) fn one_by_one(reason: &str) -> bool {
    duplicate(reason) || matches!(reason, "imdb_entry" | "maybe_listed" | "conflict")
}

pub(super) fn review(titles: &[Title], files: &[File], library: &Library) -> Review {
    let mut episodes: HashMap<Uuid, Vec<&Episode>> = HashMap::new();
    for episode in &library.episodes {
        episodes.entry(episode.show).or_default().push(episode);
    }
    let known: HashMap<Uuid, Known> = titles
        .iter()
        .map(|title| (title.id, known(title, library, &episodes)))
        .collect();
    let mut views: Vec<FileView> = files
        .iter()
        .map(|file| view(file, file.title_id.and_then(|id| known.get(&id))))
        .collect();

    // Several names of one file: keep the one that says most about itself.
    let mut names: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, file) in files.iter().enumerate() {
        if file.problem.is_none() && file.title_id.is_some() {
            names.entry(&file.inode).or_default().push(i);
        }
    }
    for group in names.into_values().filter(|group| group.len() > 1) {
        let rank = |i: &usize| (views[*i].state != "ready", views[*i].state == "out", *i);
        let best = *group.iter().min_by_key(|i| rank(i)).unwrap();
        let path = views[best].path.clone();
        for i in group.into_iter().filter(|i| *i != best) {
            let v = &mut views[i];
            (v.state, v.reason, v.detail) = ("out".into(), Some("same_file"), Some(path.clone()));
            v.selectable = false;
        }
    }
    // Several files for one movie or episode: never pick one.
    let mut targets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, v) in views.iter().enumerate().filter(|(_, v)| v.selectable) {
        targets
            .entry(v.target.clone().unwrap_or_default())
            .or_default()
            .push(i);
    }
    for group in targets.values().filter(|group| group.len() > 1) {
        for i in group {
            views[*i].state = "choice".into();
            views[*i].reason = Some(match views[*i].reason {
                Some("imdb_entry") => "imdb_duplicate",
                Some("maybe_listed") => "maybe_listed_duplicate",
                Some("conflict") => "conflict_duplicate",
                _ => "duplicate",
            });
        }
    }
    let mut taken = HashSet::new();
    for (v, file) in views.iter_mut().zip(files) {
        v.selected = v.selectable
            && match file.selected {
                Some(true) => match (v.reason, file.accepted.as_deref()) {
                    (None, _) => true,
                    // Which file it is stays answered once it is clear which film it is.
                    (Some("duplicate"), Some(accepted)) => duplicate(accepted),
                    (reason, accepted) => accepted == reason,
                },
                Some(false) => false,
                None => v.reason.is_none(),
            }
            && taken.insert(v.target.clone());
        // What happened to it counts more than what could.
        if file.state != "found" {
            v.state = file.state.clone();
            v.selectable = false;
            v.selected = false;
            v.reason = None;
            v.detail = file.error.clone();
        }
    }

    let mut totals = Totals {
        files: files.len(),
        ..Default::default()
    };
    let mut hash = DefaultHasher::new();
    let mut fresh = HashSet::new();
    for v in views.iter().filter(|v| v.selected) {
        (v.id, &v.target, v.reason, v.item).hash(&mut hash);
        // A film that turned up since the answer is a new question.
        for near in v
            .title_id
            .and_then(|id| known.get(&id))
            .iter()
            .flat_map(|t| &t.view.near_ids)
        {
            near.hash(&mut hash);
        }
        totals.selected += 1;
        totals.requested += usize::from(v.requested);
        totals.downloading += usize::from(v.downloading);
        totals.upgrades += usize::from(v.upgrades);
        let target = v.target.as_deref().unwrap_or_default();
        let movie = target.starts_with("movies/");
        if movie {
            totals.movies += 1
        } else {
            totals.episodes += 1
        }
        if v.item.is_some() {
            totals.filled += 1
        } else if movie {
            totals.new_movies += 1
        } else if fresh.insert(target.split('/').nth(1)) {
            totals.new_shows += 1
        }
    }
    // One question per title, per set of duplicates and per remaining file.
    let mut open = HashSet::new();
    let answered: HashSet<_> = views
        .iter()
        .zip(files)
        .filter(|(v, file)| {
            v.selected || (file.selected == Some(false) && v.reason.is_some_and(duplicate))
        })
        .filter_map(|(v, _)| v.target.clone())
        .collect();
    for (v, file) in views.iter().zip(files) {
        let title = v.title_id.and_then(|id| known.get(&id));
        if v.state != "choice" || v.selected || v.reason == Some("left_out") {
            continue;
        }
        if title.is_some_and(|t| !t.resolved) {
            open.insert(v.title_id.map(|id| id.to_string()));
        } else if v.reason.is_some_and(duplicate) {
            if !v.target.as_ref().is_some_and(|t| answered.contains(t)) {
                open.insert(v.target.clone());
            }
        } else if file.selected.is_none() {
            open.insert(Some(v.id.to_string()));
        }
    }
    totals.open = open.len();
    let mut near: HashSet<_> = known.values().flat_map(|t| &t.view.near_ids).collect();
    let unproven = known.values().filter(|t| t.unproven);
    near.extend(unproven.filter_map(|t| t.entry.map(|e| &e.id)));
    let mut listed: Vec<_> = library.entries.iter().collect();
    listed.retain(|e| near.contains(&e.id));
    listed.sort_by(|a, b| (&a.title, a.id).cmp(&(&b.title, b.id)));
    let listed = listed
        .into_iter()
        .map(|e| {
            serde_json::json!({"id":e.id,"title":e.title,"year":e.year,"requested":e.requested,
                "downloading":e.downloading,"elsewhere":e.elsewhere,"hasFile":e.path.is_some()})
        })
        .collect();
    let titles = titles
        .iter()
        .map(|title| known[&title.id].view.clone())
        .collect();
    Review {
        titles,
        files: views,
        totals,
        listed,
        revision: format!("{:016x}", hash.finish()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn title(section: &str, choice: Option<Value>, clear: bool) -> Title {
        Title {
            id: Uuid::new_v4(),
            section: section.into(),
            name: "Ember".into(),
            year: Some(2016),
            looked_up: true,
            error: None,
            clear,
            options: json!([]),
            choice,
            chosen: false,
            left_out: false,
            conflict: None,
            guide: (section == "tvshows").then(|| {
                json!({"details":{"original":null,"language":null,"genres":[],"titles":[]},"seasons":[
                    {"number":0,"title":"Specials","entries":[[1,"Bonus"]]},
                    {"number":1,"title":"One","entries":[[1,"Tide"],[2,"Ebb"],[3,"Flood"]]}]})
            }),
        }
    }
    fn file(title: &Title, path: &str, season: Option<i32>, episodes: &[i32]) -> File {
        File {
            id: Uuid::new_v4(),
            title_id: Some(title.id),
            relative_path: path.into(),
            size_bytes: 1,
            inode: path.into(),
            problem: None,
            detail: None,
            season,
            episodes: episodes.into(),
            guessed: false,
            fixed: false,
            selected: None,
            accepted: None,
            state: "found".into(),
            error: None,
        }
    }
    fn hit(id: &str, year: i32) -> Value {
        json!({"title":"Ember","year":year,"providerId":id})
    }
    fn states(review: &Review) -> Vec<(&str, Option<&str>, bool)> {
        let files = review.files.iter();
        files
            .map(|f| (f.state.as_str(), f.reason, f.selected))
            .collect()
    }

    #[test]
    fn only_clear_single_matches_are_selected() {
        let clear = title("movies", Some(hit("1", 2016)), true);
        let mut open = title("movies", None, false);
        open.options = json!([hit("2", 2016), hit("3", 2016)]);
        let mut waiting = title("movies", None, false);
        waiting.looked_up = false;
        let files = [
            file(&clear, "a.mkv", None, &[]),
            file(&open, "b.mkv", None, &[]),
            file(&waiting, "c.mkv", None, &[]),
        ];
        let titles = [clear, open, waiting];
        let found = review(&titles, &files, &Library::default());
        assert_eq!(
            states(&found),
            [
                ("ready", None, true),
                ("choice", Some("several"), false),
                ("choice", Some("not_looked_up"), false)
            ]
        );
        assert_eq!((found.totals.new_movies, found.totals.open), (1, 2));
    }

    #[test]
    fn episodes_need_one_number_from_the_guide() {
        let show = title("tvshows", Some(hit("7", 2016)), true);
        let mut guessed = file(&show, "2", Some(1), &[2]);
        guessed.guessed = true;
        let files = [
            file(&show, "1", Some(1), &[1]),
            guessed,
            file(&show, "3", Some(1), &[2, 3]),
            file(&show, "4", Some(9), &[1]),
            file(&show, "5", None, &[]),
            file(&show, "6", Some(0), &[1]),
        ];
        let found = review(&[show], &files, &Library::default());
        assert_eq!(
            states(&found),
            [
                ("ready", None, true),
                ("choice", Some("guessed_number"), false),
                ("choice", Some("several_episodes"), false),
                ("choice", Some("not_in_guide"), false),
                ("choice", Some("no_number"), false),
                ("ready", None, true),
            ]
        );
        assert_eq!(found.files[5].episode_title.as_deref(), Some("Bonus"));
        assert_eq!((found.totals.new_shows, found.totals.episodes), (1, 2));
    }

    #[test]
    fn duplicates_are_a_choice_and_never_both() {
        let one = title("movies", Some(hit("1", 2016)), true);
        let two = title("movies", Some(hit("1", 2016)), true);
        let mut files = [file(&one, "a", None, &[]), file(&two, "b", None, &[])];
        let titles = [one, two];
        let found = review(&titles, &files, &Library::default());
        assert!(
            states(&found)
                .iter()
                .all(|s| *s == ("choice", Some("duplicate"), false))
        );
        assert_eq!(found.totals.open, 1);
        let before = found.revision;
        files[1].selected = Some(true);
        // A stale answer to another question does not count.
        assert_eq!(
            review(&titles, &files, &Library::default()).totals.selected,
            0
        );
        files[1].accepted = Some("duplicate".into());
        files[0].selected = Some(true);
        files[0].accepted = Some("duplicate".into());
        let found = review(&titles, &files, &Library::default());
        assert_eq!((found.totals.selected, found.totals.open), (1, 0));
        assert_ne!(found.revision, before);
        // Two names of one file are linked once.
        files[1].inode = files[0].inode.clone();
        let found = review(&titles, &files, &Library::default());
        assert_eq!(states(&found)[1], ("out", Some("same_file"), false));
    }

    #[test]
    fn the_library_decides_what_is_left_out() {
        let titles = [
            title("movies", Some(hit("1", 2016)), true),
            title("tvshows", Some(hit("7", 2016)), true),
        ];
        let files = [
            file(&titles[0], "a", None, &[]),
            file(&titles[1], "b", Some(1), &[1]),
            file(&titles[1], "c", Some(1), &[2]),
        ];
        let entry = |section: &str, tmdb: &str| Entry {
            id: Uuid::new_v4(),
            section: section.into(),
            tmdb_id: Some(tmdb.into()),
            imdb_id: None,
            title: "Ember".into(),
            year: Some(2016),
            elsewhere: None,
            path: None,
            requested: true,
            downloading: false,
            upgrades: false,
        };
        let mut library = Library {
            entries: vec![
                entry("movies", "1"),
                entry("tvshows", "7"),
                entry("tvshows", "1"),
            ],
            ..Default::default()
        };
        let show = library.entries[1].id;
        for (number, path) in [(1, Some("old.mkv")), (2, None)] {
            library.episodes.push(Episode {
                id: Uuid::new_v4(),
                show,
                season: 1,
                number,
                title: None,
                path: path.map(str::to_owned),
                requested: true,
                downloading: false,
            });
        }
        let found = review(&titles, &files, &library);
        assert_eq!(
            states(&found),
            [
                ("ready", None, true),
                ("out", Some("has_file"), false),
                ("ready", None, true)
            ]
        );
        assert_eq!((found.totals.filled, found.totals.requested), (2, 2));
        // Linking must not start an upgrade unless someone ticks the file.
        library.entries[1].upgrades = true;
        library.entries[0].elsewhere = Some("Archive".into());
        let found = review(&titles, &files, &library);
        assert_eq!(states(&found)[0], ("out", Some("other_folder"), false));
        assert_eq!(states(&found)[2], ("choice", Some("upgrades"), false));
    }

    #[test]
    fn an_imdb_id_finds_an_entry_and_tells_films_apart() {
        let mut choice = hit("1", 2016);
        choice["imdbId"] = json!("tt1");
        let one = title("movies", Some(choice), true);
        let entry_with = |imdb: Option<&str>, name: &str| Entry {
            id: Uuid::new_v4(),
            section: "movies".into(),
            tmdb_id: None,
            imdb_id: imdb.map(str::to_owned),
            title: name.into(),
            year: Some(2016),
            elsewhere: None,
            path: None,
            requested: false,
            downloading: false,
            upgrades: false,
        };
        let found = |entries: Vec<Entry>| {
            let library = Library {
                entries,
                ..Default::default()
            };
            entry(&one, &library).map(|e| e.title.clone())
        };
        let (other, same) = (entry_with(Some("tt2"), "Ember"), entry_with(None, "Ember"));
        assert_eq!(found(vec![other.clone()]), None);
        assert_eq!(found(vec![other.clone(), same]).as_deref(), Some("Ember"));
        let abroad = entry_with(Some("tt1"), "Glut");
        assert_eq!(
            found(vec![other.clone(), abroad.clone()]).as_deref(),
            Some("Glut")
        );

        // Without the ID of the match, the entry may be another film with its title and year.
        let asked = |titles: &[Title], files: &[File], entry: &Entry| {
            let library = Library {
                entries: vec![entry.clone()],
                ..Default::default()
            };
            let found = review(titles, files, &library);
            let file = &found.files[0];
            (file.reason, file.selected, found.totals.filled)
        };
        let blind = title("movies", Some(hit("1", 2016)), true);
        let mut files = vec![file(&blind, "a.mkv", None, &[])];
        let mut titles = vec![blind];
        assert_eq!(
            asked(&titles, &files, &other),
            (Some("imdb_entry"), false, 0)
        );
        // An answer to another question does not count.
        files[0].selected = Some(true);
        assert_eq!(
            asked(&titles, &files, &other),
            (Some("imdb_entry"), false, 0)
        );
        files[0].accepted = Some("imdb_entry".into());
        assert_eq!(
            asked(&titles, &files, &other),
            (Some("imdb_entry"), true, 1)
        );
        // Nor does it cover the choice between two files.
        titles.push(title("movies", Some(hit("1", 2016)), true));
        files.push(file(&titles[1], "b.mkv", None, &[]));
        assert_eq!(
            asked(&titles, &files, &other),
            (Some("imdb_duplicate"), false, 0)
        );
        // Its IMDb ID or TMDB ID proves an entry, and one without any has nothing to compare.
        files.pop();
        titles.pop();
        files[0].selected = None;
        let mut numbered = other.clone();
        numbered.tmdb_id = Some("1".into());
        let own = [file(&one, "c.mkv", None, &[])];
        for entry in [entry_with(None, "Ember"), numbered] {
            assert_eq!(asked(&titles, &files, &entry), (None, true, 1));
        }
        assert_eq!(asked(&[one], &own, &abroad), (None, true, 1));
    }

    #[test]
    fn a_film_that_may_be_listed_under_another_title_is_asked_about() {
        let listed = |imdb: &str, name: &str, year: i32| Entry {
            id: Uuid::new_v4(),
            section: "movies".into(),
            tmdb_id: None,
            imdb_id: Some(imdb.into()),
            title: name.into(),
            year: Some(year),
            elsewhere: None,
            path: None,
            requested: true,
            downloading: false,
            upgrades: false,
        };
        let mut library = Library {
            entries: vec![listed("tt1", "Glut", 2017), listed("tt2", "Tide", 2019)],
            ..Default::default()
        };
        // Two files of one film under different names.
        let mut titles = [
            title("movies", Some(hit("1", 2016)), true),
            title("movies", Some(hit("1", 2016)), true),
        ];
        let mut files = [
            file(&titles[0], "a", None, &[]),
            file(&titles[1], "b", None, &[]),
        ];
        let asked = ("choice", Some("maybe_listed_duplicate"), false);
        let found = review(&titles, &files, &library);
        assert_eq!(states(&found), [asked, asked]);
        assert_eq!((found.totals.open, found.listed.len()), (1, 1));
        assert!(found.titles[0].look_again);
        assert_eq!(found.titles[0].near, 1);

        // A new film. The answer covers only the movies that were there.
        files[0].selected = Some(true);
        files[0].accepted = Some("maybe_listed_duplicate".into());
        files[1].selected = Some(false);
        let found = review(&titles, &files, &library);
        assert_eq!((found.totals.new_movies, found.totals.requested), (1, 0));
        let before = found.revision;
        library.entries.push(listed("tt3", "Late", 2016));
        assert_ne!(review(&titles, &files, &library).revision, before);
        library.entries.pop();

        // Its ID arrives: the entry is certain, and the picked file stays picked.
        for title in &mut titles {
            title.choice.as_mut().unwrap()["imdbId"] = json!("tt1");
        }
        let found = review(&titles, &files, &library);
        assert_eq!((found.totals.filled, found.totals.requested), (1, 1));
        assert_eq!((found.totals.open, found.titles[0].near), (0, 0));

        // An administrator said so, and the entry disappears. It is a question again.
        for title in &mut titles {
            title.choice.as_mut().unwrap()["sameAs"] = json!(library.entries[0].id.to_string());
        }
        forget_gone(&mut titles, &library);
        assert_eq!(review(&titles, &files, &library).totals.filled, 1);
        library.entries[0].id = Uuid::new_v4();
        forget_gone(&mut titles, &library);
        assert!(titles[0].choice.as_ref().unwrap()["imdbId"].is_null());

        // TMDB answered that it has no ID. Asking again is no use, but it stays open.
        titles[0].choice.as_mut().unwrap()["imdbAsked"] = json!(true);
        let found = review(&titles[..1], &files[..1], &library);
        assert_eq!(
            (found.titles[0].near, found.titles[0].look_again),
            (1, false)
        );

        // The key goes away during the review. What TMDB matched before is still a question.
        library.no_key = true;
        files[0].selected = None;
        let open = ("choice", Some("maybe_listed"), false);
        let found = review(&titles[..1], &files[..1], &library);
        assert_eq!(states(&found), [open]);
        assert_eq!(found.listed.len(), 1);
        // A check that never had a key has no match, and nothing of this is asked.
        let mut never = title("movies", None, false);
        never.looked_up = false;
        let own = [file(&never, "c", None, &[])];
        let found = review(&[never], &own, &library);
        assert_eq!(states(&found), [("choice", Some("no_key"), false)]);
        assert!(found.listed.is_empty());
    }

    #[test]
    fn a_film_that_may_be_listed_is_asked_about_even_if_that_one_has_a_file() {
        let mut library = Library {
            entries: vec![Entry {
                id: Uuid::new_v4(),
                section: "movies".into(),
                tmdb_id: None,
                imdb_id: Some("tt1".into()),
                title: "Glut".into(),
                year: Some(2016),
                elsewhere: None,
                path: Some("Glut.mkv".into()),
                requested: false,
                downloading: false,
                upgrades: false,
            }],
            ..Default::default()
        };
        let mut titles = [title("movies", Some(hit("1", 2016)), true)];
        let files = [file(&titles[0], "a", None, &[])];
        let found = review(&titles, &files, &library);
        assert_eq!(states(&found), [("choice", Some("maybe_listed"), false)]);
        assert_eq!(found.listed[0]["hasFile"], true);

        // Yes: the new file is left out, and the reason names the other one.
        let choice = titles[0].choice.as_mut().unwrap();
        choice["imdbId"] = json!("tt1");
        choice["sameAs"] = json!(library.entries[0].id);
        forget_gone(&mut titles, &library);
        let found = review(&titles, &files, &library);
        assert_eq!(states(&found), [("out", Some("has_file"), false)]);
        assert_eq!(found.files[0].detail.as_deref(), Some("Glut.mkv"));
        assert_eq!((found.totals.selected, found.totals.open), (0, 0));

        // With an IMDb ID of its own, or a TMDB ID on the entry, there is nothing to ask.
        let mut sure = hit("1", 2016);
        sure["imdbId"] = json!("tt9");
        titles[0].choice = Some(sure);
        assert_eq!(
            states(&review(&titles, &files, &library)),
            [("ready", None, true)]
        );
        titles[0].choice = Some(hit("1", 2016));
        library.entries[0].tmdb_id = Some("5".into());
        assert_eq!(
            states(&review(&titles, &files, &library)),
            [("ready", None, true)]
        );
    }

    #[test]
    fn what_tmdb_confirmed_counts_for_every_file_of_a_film() {
        let movie = |imdb: &str, name: &str| Entry {
            id: Uuid::new_v4(),
            section: "movies".into(),
            tmdb_id: None,
            imdb_id: Some(imdb.into()),
            title: name.into(),
            year: Some(2016),
            elsewhere: None,
            path: None,
            requested: true,
            downloading: false,
            upgrades: false,
        };
        let library = Library {
            entries: vec![movie("tt1", "Glut"), movie("tt2", "Tide")],
            ..Default::default()
        };
        for order in [[0, 1], [1, 0]] {
            let film = |id: &str, more: Value| {
                let mut choice = hit(id, 2016);
                let more = more.as_object().unwrap().clone();
                choice.as_object_mut().unwrap().extend(more);
                title("movies", Some(choice), true)
            };
            let tide = library.entries[1].id;
            let said = json!({"imdbId":"tt2","sameAs":tide,"sameAsTitle":"Tide"});
            let run = |second: Value, accepted: Option<&str>| {
                let mut both = [
                    Some(film("1", json!({"imdbId":"tt1"}))),
                    Some(film("1", second)),
                ];
                let mut titles: Vec<_> = order.iter().map(|i| both[*i].take().unwrap()).collect();
                agree(&mut titles);
                forget_gone(&mut titles, &library);
                let mut files: Vec<_> = titles
                    .iter()
                    .enumerate()
                    .map(|(i, t)| file(t, &i.to_string(), None, &[]))
                    .collect();
                let at = order.iter().position(|i| *i == 1).unwrap();
                files[at].selected = accepted.map(|_| true);
                files[at].accepted = accepted.map(str::to_owned);
                let found = review(&titles, &files, &library);
                assert!(
                    found
                        .titles
                        .iter()
                        .all(|t| t.library_id == Some(library.entries[0].id))
                );
                (found.files[at].reason, found.totals.selected)
            };
            // The ID is passed on, and nobody is asked.
            assert_eq!(run(json!({}), None), (Some("duplicate"), 0));
            // An answer that says otherwise is not used, and what it selected is not added.
            for accepted in [None, Some("duplicate"), Some("maybe_listed")] {
                let found = run(said.clone(), accepted);
                assert_eq!(found, (Some("conflict_duplicate"), 0));
            }
            let accepted = Some("conflict_duplicate");
            assert_eq!(run(said.clone(), accepted), (accepted, 1));
        }
        // Another film with an answer of its own is not affected.
        let mut other = hit("9", 2016);
        other["imdbId"] = json!("tt2");
        other["sameAs"] = json!(library.entries[1].id);
        let mut known = hit("1", 2016);
        known["imdbId"] = json!("tt1");
        let mut titles = [
            title("movies", Some(known), true),
            title("movies", Some(other), true),
        ];
        agree(&mut titles);
        assert!(titles[1].conflict.is_none());
        assert_eq!(titles[1].choice.as_ref().unwrap()["imdbId"], "tt2");
    }

    #[test]
    fn without_a_key_only_exact_library_titles_match() {
        let mut one = title("movies", None, false);
        one.looked_up = false;
        let files = [file(&one, "a", None, &[])];
        let mut library = Library {
            no_key: true,
            ..Default::default()
        };
        let titles = [one];
        let found = review(&titles, &files, &library);
        assert_eq!(states(&found), [("choice", Some("no_key"), false)]);
        library.entries.push(Entry {
            id: Uuid::new_v4(),
            section: "movies".into(),
            tmdb_id: Some("9".into()),
            imdb_id: None,
            title: "ember".into(),
            year: Some(2016),
            elsewhere: None,
            path: None,
            requested: false,
            downloading: false,
            upgrades: false,
        });
        assert_eq!(
            states(&review(&titles, &files, &library)),
            [("ready", None, true)]
        );
    }
}
