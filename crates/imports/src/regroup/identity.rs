//! Which album a music file says it belongs to. Tags decide: album artist (or
//! the first credited track artist), album title and the MusicBrainz release
//! group or release. Paths only help when the file's own folder is named
//! "Artist - Album". A top-level library folder such as "Old" or "Oldies" is
//! never an artist, and a grandparent folder is never an album.
use serde_json::Value;
use std::path::Path;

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

/// Lowercase letters and digits of every script, one space between words.
pub fn normalized(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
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

pub fn same_album(a: &str, b: &str) -> bool {
    let (x, y) = (normalized(a), normalized(b));
    !x.is_empty() && (x == y || (!bare(a).is_empty() && bare(a) == bare(b)))
}

/// The names one credit can stand for: the whole credit and its lead artist,
/// so "Artist feat. Guest" and "Artist & Band" both still mean "Artist".
fn credits(raw: &str) -> Vec<String> {
    let mut names = vec![normalized(raw)];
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
        names.push(normalized(lead))
    }
    names.retain(|n| !n.is_empty());
    names
}

pub fn same_artist(credit: &str, artist: &str) -> bool {
    let artist = normalized(artist);
    !artist.is_empty() && credits(credit).contains(&artist)
}

fn various(artist: &str) -> bool {
    matches!(
        normalized(artist).as_str(),
        "various artists" | "various" | "va" | "verschiedene interpreten"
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
    pub mbids: Vec<String>,
}

impl Identity {
    pub fn of(tags: &Tags, relative_path: &str) -> Self {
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
            mbids: [&tags.release_group, &tags.release]
                .into_iter()
                .flatten()
                .map(|s| s.trim().to_ascii_lowercase())
                .collect(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.artist.is_none() && self.album.is_none() && self.mbids.is_empty()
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
    pub mbids: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Belongs,
    Foreign,
    Unknown,
}

pub fn verdict(file: &Identity, album: &Album) -> Verdict {
    if !file.mbids.is_empty() && !album.mbids.is_empty() {
        return if file.mbids.iter().any(|m| album.mbids.contains(m)) {
            Verdict::Belongs
        } else {
            Verdict::Foreign
        };
    }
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
        .map(|n| n.to_lowercase())
        .is_some_and(|n| {
            let n = n.trim();
            ["cd", "disc", "disk"].iter().any(|p| {
                n.strip_prefix(p).is_some_and(|rest| {
                    let rest = rest.trim_start_matches([' ', '_', '-', '.']);
                    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
                })
            })
        });
    let base = if disc {
        parent.parent().unwrap_or(Path::new(""))
    } else {
        parent
    };
    base.to_string_lossy().into_owned()
}
