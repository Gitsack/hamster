//! Release identities that do not follow the "Title S01E02" or "Title 2024"
//! pattern: absolute anime numbering, comic and manga issues, magazine dates,
//! audiobooks and music videos. Prefer no match over a guess.
mod anime;
mod episodes;
mod issue;
mod load;
pub use anime::Episode;
pub use episodes::has_more_episodes;
pub use issue::{Issue, Series};
pub use load::{absolute_sql, identities, identity};

pub fn normalize(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Drop a media extension so "Title 05.mkv" and "Title 05" compare equally.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext))
            if (2..=4).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic()) =>
        {
            stem
        }
        _ => name,
    }
}

fn year(token: &str) -> Option<i32> {
    token
        .parse()
        .ok()
        .filter(|n| token.len() == 4 && (1900..=2100).contains(n))
}

/// Strip a leading article, so "Economist" and "The Economist" agree.
fn after_title<'a>(name: &'a str, title: &str) -> Option<&'a str> {
    let bare = |s: &str| s.strip_prefix("the ").map(str::len);
    let title = &title[bare(title).map_or(0, |_| 4)..];
    let name = &name[bare(name).map_or(0, |_| 4)..];
    if title.is_empty() {
        return None;
    }
    let rest = name.strip_prefix(title)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim_start())
}

const AUDIO: [&str; 10] = [
    "audiobook",
    "audiobooks",
    "hoerbuch",
    "hörbuch",
    "unabridged",
    "ungekuerzt",
    "ungekürzt",
    "m4b",
    "mp3",
    "flac",
];
const TEXT: [&str; 7] = ["epub", "mobi", "azw3", "pdf", "cbz", "cbr", "ebook"];
const VIDEO: [&str; 18] = [
    "2160p", "1080p", "1080i", "720p", "480p", "x264", "x265", "h264", "h265", "web", "webrip",
    "hdtv", "bluray", "dvd", "dvdrip", "mv", "official", "uhd",
];

pub fn is_audiobook(title: &str) -> bool {
    normalize(title)
        .split(' ')
        .any(|w| AUDIO[..8].contains(&w) || w == "abridged")
}
/// A plain MP3 or FLAC tag also marks audio when the search is for a book.
pub fn is_audio(title: &str) -> bool {
    normalize(title).split(' ').any(|w| AUDIO.contains(&w))
}
pub fn is_text(title: &str) -> bool {
    normalize(title).split(' ').any(|w| TEXT.contains(&w))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Identity {
    Anime(Episode),
    Issue { series: Issue, title: String },
    Audiobook { author: String, title: String },
    MusicVideo { title: String },
}

impl Identity {
    /// The name states this item and nothing else, such as a batch or sequel.
    pub fn matches(&self, name: &str) -> bool {
        let name_with_extension = name;
        let raw = stem(name.trim());
        match self {
            Self::Anime(episode) => episode.matches(raw),
            Self::Issue { series, title } => series.matches(title, raw),
            Self::Audiobook { author, title } => {
                let name = normalize(raw);
                let (author, title) = (normalize(author), normalize(title));
                if title.is_empty() || author.is_empty() || is_text(name_with_extension) {
                    return false;
                }
                [format!("{author} {title}"), format!("{title} {author}")]
                    .iter()
                    .filter_map(|full| after_title(&name, full))
                    .any(|rest| {
                        rest.split(' ')
                            .next()
                            .is_none_or(|w| w.is_empty() || AUDIO.contains(&w) || year(w).is_some())
                    })
            }
            Self::MusicVideo { title } => {
                let name = normalize(raw);
                let title = normalize(title);
                !title.is_empty()
                    && after_title(&name, &title).is_some_and(|rest| {
                        rest.split(' ')
                            .next()
                            .is_none_or(|w| w.is_empty() || VIDEO.contains(&w) || year(w).is_some())
                    })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiobooks_need_author_and_title() {
        let book = Identity::Audiobook {
            author: "Andy Weir".into(),
            title: "Project Hail Mary".into(),
        };
        for name in [
            "Andy.Weir-Project.Hail.Mary.2021.M4B",
            "Andy Weir - Project Hail Mary (Unabridged)",
            "Project Hail Mary - Andy Weir.m4b",
        ] {
            assert!(book.matches(name), "{name}");
        }
        for name in [
            "Project Hail Mary.m4b",
            "Andy Weir - Project Hail Mary.epub",
            "Andy Weir - Project Hail Mary EPUB",
            "Andy Weir - Project Hail Mary Companion Unabridged",
        ] {
            assert!(!book.matches(name), "{name}");
        }
    }

    #[test]
    fn music_videos_start_with_artist_and_song() {
        let video = Identity::MusicVideo {
            title: "Daft Punk - Around the World".into(),
        };
        assert!(video.matches("Daft_Punk-Around_The_World-1080p-x264-2017-GRP"));
        assert!(video.matches("Daft Punk - Around the World.mkv"));
        assert!(!video.matches("Daft Punk - Around the World Tour 1080p"));
        assert!(!video.matches("Around the World 1080p"));
    }

    #[test]
    fn audio_and_text_markers() {
        assert!(is_audiobook("Title.Unabridged"));
        assert!(!is_audiobook("Artist - Album FLAC"));
        assert!(is_audio("Author - Title MP3"));
        assert!(is_text("Author - Title.epub"));
        assert!(!is_text("Author - Epubs"));
    }
}
