//! Which album a music file says it belongs to. Tags decide: album artist (or
//! the first credited track artist), album title and the MusicBrainz release
//! group or release. Paths only help when the file's own folder is named
//! "Artist - Album". A top-level library folder such as "Old" or "Oldies" is
//! never an artist, and a grandparent folder is never an album.
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub album_artist: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub title: Option<String>,
    pub release_group: Option<String>,
    pub release: Option<String>,
    pub track: Option<i32>,
    pub disc: Option<i32>,
}

impl Tags {
    /// Reads `ffprobe -show_entries format_tags:stream_tags -of json`. FLAC and
    /// Ogg keep tags on the stream, MP3 and MP4 on the container.
    pub fn from_probe(probe: &Value) -> Self {
        let mut tags = Self::default();
        let streams = probe["streams"].as_array().into_iter().flatten();
        for map in std::iter::once(&probe["format"]["tags"]).chain(streams.map(|s| &s["tags"])) {
            let Some(map) = map.as_object() else { continue };
            for (key, value) in map {
                let Some(value) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) else {
                    continue;
                };
                let key = key.to_ascii_lowercase().replace([' ', '_'], "");
                let slot = match key.as_str() {
                    "albumartist" | "tpe2" | "aart" => &mut tags.album_artist,
                    "artist" | "tpe1" => &mut tags.artist,
                    "album" | "talb" => &mut tags.album,
                    "title" | "tit2" => &mut tags.title,
                    "musicbrainzreleasegroupid" => &mut tags.release_group,
                    "musicbrainzalbumid" => &mut tags.release,
                    "track" | "tracknumber" | "trck" => {
                        tags.track = tags.track.or_else(|| number(value));
                        continue;
                    }
                    "disc" | "discnumber" | "tpos" => {
                        tags.disc = tags.disc.or_else(|| number(value));
                        continue;
                    }
                    _ => continue,
                };
                if slot.is_none() {
                    *slot = Some(value.to_owned());
                }
            }
        }
        tags
    }
}

fn number(value: &str) -> Option<i32> {
    value
        .split('/')
        .next()?
        .trim()
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

/// Lowercase letters and digits of every script in composed form, one space
/// between words, with "&" and "und" read as "and". A name made only of symbols
/// ("÷") stands for itself.
pub fn normalized(text: &str) -> String {
    let text: String = text.nfc().collect::<String>().replace('&', " and ");
    let words: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .map(|w| if w == "und" { "and".to_owned() } else { w })
        .collect();
    if words.is_empty() {
        return text.split_whitespace().collect();
    }
    words.join(" ")
}

/// Drops a leading article: "the beatles" -> "beatles", but "the" stays.
fn unarticled(name: &str) -> &str {
    ["the ", "a ", "an ", "der ", "die ", "das "]
        .iter()
        .find_map(|article| name.strip_prefix(article))
        .unwrap_or(name)
}

/// Drops bracketed edition notes: "Album (Deluxe Edition) [2011]" -> "album".
fn bare(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in title.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    normalized(&out)
}

/// How many words at the end of a title only describe the disc or the
/// mastering: "cd1", "disc 2", "remastered", "2011 remaster", "deluxe edition".
fn suffix(words: &[&str]) -> usize {
    let year = |w: &str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit());
    match words {
        [.., last] if joined_disc(last).is_some() => 1,
        [.., word, n] if matches!(*word, "cd" | "disc" | "disk") && disc_count(n).is_some() => 2,
        [.., y, last] if remaster(last) && (year(y) || *y == "digital" || *y == "digitally") => 2,
        [.., last, y] if remaster(last) && year(y) => 2,
        [.., last] if remaster(last) => 1,
        [.., note, last]
            if matches!(*last, "edition" | "version")
                && (remaster(note) || matches!(*note, "deluxe" | "expanded" | "special")) =>
        {
            2
        }
        _ => 0,
    }
}
fn remaster(word: &str) -> bool {
    matches!(word, "remaster" | "remastered")
}
fn disc_count(word: &str) -> Option<i32> {
    if word.len() > 2 {
        return None;
    }
    word.parse().ok().filter(|n| *n > 0)
}
fn joined_disc(word: &str) -> Option<i32> {
    ["cd", "disc", "disk"]
        .iter()
        .find_map(|p| word.strip_prefix(p))
        .and_then(disc_count)
}

/// Every spelling a title stands for, without disc and remaster suffixes or
/// bracketed notes. Leading articles are kept.
fn spellings(title: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for text in [normalized(title), bare(title)] {
        let mut words: Vec<_> = text.split(' ').filter(|w| !w.is_empty()).collect();
        while !words.is_empty() {
            all.insert(words.join(" "));
            match suffix(&words) {
                0 => break,
                // "1984 Remastered": the year is the title, not the edition.
                2 if words.len() == 2 && remaster(words[1]) => {
                    words.pop();
                }
                n if n >= words.len() => break,
                n => {
                    // "Summer 1999 Remastered" may keep its year too.
                    if n == 2 && remaster(words[words.len() - 1]) {
                        all.insert(words[..words.len() - 1].join(" "));
                    }
                    words.truncate(words.len() - n);
                }
            }
        }
    }
    all
}

pub fn same_album(a: &str, b: &str) -> bool {
    let keys = |title: &str| -> BTreeSet<String> {
        spellings(title)
            .iter()
            .map(|t| unarticled(t).to_owned())
            .collect()
    };
    !keys(a).is_disjoint(&keys(b))
}

/// The disc a title or folder ends with: "The Wall CD2" and "Disc 2" -> 2.
pub fn disc_suffix(title: &str) -> Option<i32> {
    let text = normalized(title);
    let words: Vec<_> = text.split(' ').collect();
    match words.as_slice() {
        [.., word, n] if matches!(*word, "cd" | "disc" | "disk") => disc_count(n),
        [.., last] => joined_disc(last),
        [] => None,
    }
}

/// The album title appears as whole words somewhere in the path, or a folder
/// is another spelling of it.
pub fn names(path: &str, title: &str) -> bool {
    let padded = format!(" {} ", normalized(path));
    spellings(title)
        .iter()
        .any(|t| padded.contains(&format!(" {t} ")))
        || folder(path)
            .1
            .is_some_and(|album| same_album(&album, title))
        || Path::new(path)
            .parent()
            .into_iter()
            .flat_map(Path::components)
            .filter_map(|c| c.as_os_str().to_str())
            .any(|name| same_album(name, title))
}

/// The names one credit can stand for: the whole credit and its lead artist,
/// so "Artist feat. Guest" and "Artist & Band" both still mean "Artist".
fn credits(raw: &str) -> Vec<String> {
    let raw: String = raw.nfc().collect();
    let mut names = vec![artist_key(&raw)];
    let lower = raw.to_lowercase();
    let cut = [
        " feat",
        " ft.",
        " featuring ",
        " with ",
        " vs",
        " x ",
        "&",
        ",",
        ";",
        "/",
        " und ",
        " and ",
    ]
    .iter()
    .filter_map(|s| lower.find(s))
    .min();
    if let Some(cut) = cut
        && let Some(lead) = raw.get(..cut)
    {
        names.push(artist_key(lead))
    }
    names.retain(|n| !n.is_empty());
    names
}

/// One spelling per artist: no leading article, one name for compilations.
fn artist_key(name: &str) -> String {
    if various(name) {
        return "various artists".into();
    }
    unarticled(&normalized(name)).to_owned()
}

pub fn same_artist(credit: &str, artist: &str) -> bool {
    let artist = artist_key(artist);
    !artist.is_empty() && credits(credit).contains(&artist)
}

fn various(artist: &str) -> bool {
    matches!(
        normalized(artist).as_str(),
        "various artists"
            | "various"
            | "va"
            | "v a"
            | "diverse"
            | "diverse interpreten"
            | "diverse künstler"
            | "verschiedene"
            | "verschiedene interpreten"
            | "verschiedene künstler"
    )
}

/// What a file says about its album. Every field is optional: an untagged file
/// in a plain folder has no identity at all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Identity {
    pub artist: Option<String>,
    /// True when the artist is the album artist, not a track credit.
    pub album_artist: bool,
    pub album: Option<String>,
    pub ids: Ids,
}

/// MusicBrainz identifiers. A release (one pressing) and a release group (the
/// album) are different things and are never compared with each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ids {
    pub group: Option<String>,
    pub release: Option<String>,
}

impl Identity {
    pub fn of(tags: &Tags, relative_path: &str) -> Self {
        let id = |raw: &Option<String>| raw.as_ref().map(|s| s.trim().to_ascii_lowercase());
        let folder = folder(relative_path);
        let (artist, album_artist) = match (&tags.album_artist, &tags.artist) {
            (Some(a), _) => (Some(a.clone()), true),
            (None, Some(a)) => (Some(a.clone()), false),
            (None, None) => (folder.0.clone(), true),
        };
        Self {
            artist,
            album_artist,
            album: tags.album.clone().or(folder.1),
            ids: Ids {
                group: id(&tags.release_group),
                release: id(&tags.release),
            },
        }
    }
    pub fn is_empty(&self) -> bool {
        self.artist.is_none() && self.album.is_none() && self.ids == Ids::default()
    }
}

/// "Artist - Album" or "Artist - 1996 - Album" from the file's own folder only.
/// "1996 - Album" names the album but no artist. Anything else names nothing.
pub fn folder(relative_path: &str) -> (Option<String>, Option<String>) {
    let Some(name) = Path::new(relative_path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    else {
        return (None, None);
    };
    let parts: Vec<_> = name.split(" - ").map(str::trim).collect();
    let year = |s: &str| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit());
    match parts.as_slice() {
        [y, album] if year(y) && !album.is_empty() => (None, Some((*album).to_owned())),
        [artist, album] if !artist.is_empty() && !album.is_empty() => {
            (Some((*artist).to_owned()), Some((*album).to_owned()))
        }
        [artist, y, album] if year(y) && !artist.is_empty() && !album.is_empty() => {
            (Some((*artist).to_owned()), Some((*album).to_owned()))
        }
        _ => (None, None),
    }
}

/// A catalog album as the repair sees it.
#[derive(Clone, Debug)]
pub struct Album {
    pub artist: String,
    pub title: String,
    pub ids: Ids,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Belongs,
    Foreign,
    Unknown,
}

pub fn verdict(file: &Identity, album: &Album) -> Verdict {
    let same = |a: &Option<String>, b: &Option<String>| Some(a.as_ref()? == b.as_ref()?);
    let group = same(&file.ids.group, &album.ids.group);
    let release = same(&file.ids.release, &album.ids.release);
    if group == Some(true) || release == Some(true) {
        return Verdict::Belongs;
    }
    if group == Some(false) {
        return Verdict::Foreign;
    }
    // Another release of the same album, or ids that cannot be compared:
    // artist and title decide.
    let title = file.album.as_ref().map(|t| same_album(t, &album.title));
    let artist = file.artist.as_ref().map(|credit| {
        same_artist(credit, &album.artist) || (!file.album_artist && various(&album.artist))
    });
    match (artist, title) {
        (Some(false), _) | (_, Some(false)) => Verdict::Foreign,
        (Some(true), Some(true)) => Verdict::Belongs,
        _ => Verdict::Unknown,
    }
}

/// The folder an album lives in, ignoring "CD 1" or "Disc 2" subfolders.
pub fn home(relative_path: &str) -> String {
    let parent = Path::new(relative_path).parent().unwrap_or(Path::new(""));
    let disc = parent
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_disc_folder);
    let base = if disc {
        parent.parent().unwrap_or(Path::new(""))
    } else {
        parent
    };
    base.to_string_lossy().into_owned()
}

/// A folder named only "CD 1", "Disc2" or "disk_3".
fn is_disc_folder(name: &str) -> bool {
    let name = normalized(name);
    let words: Vec<_> = name.split(' ').collect();
    words.len() <= 2 && suffix(&words) == words.len() && disc_suffix(&name).is_some()
}
