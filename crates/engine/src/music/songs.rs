//! The songs the founder voted on for the development test library: names and numbers only, no audio (see `sounds/music/songs.json`).
//! Only the liked ones are approved, and a development build reading `CLIPKIT_MUSIC_TEST` uses no other song of that private library.
//! The clips' music comes from the person's music folder (see `library`), not from this list.

use std::sync::OnceLock;

use serde::Deserialize;

use super::Mood;

const LIST: &str = include_str!("../../../../sounds/music/songs.json");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Song {
    pub id: String,
    /// The founder's vote: only an approved song is ever chosen, named on a card or played in a preview.
    pub approved: bool,
    /// As Instagram names it.
    pub title: String,
    pub artist: String,
    /// The moods of a clip it fits.
    pub moods: Vec<Mood>,
    /// `slowed` or `original`.
    pub version: String,
    /// How many of the study's reels use it.
    pub reels: u32,
    /// Where its strongest section starts, in seconds from the start of the song. `None` for a song that stays level.
    pub drop: Option<f64>,
    /// How long the song is, when under two minutes (the drop finder listens to the first two).
    pub length: Option<f64>,
    /// Whether the copy the drop was measured on is the very version the reels use (false: close, not exact).
    pub exact: bool,
}

#[derive(Deserialize)]
struct List {
    songs: Vec<Song>,
}

/// Every approved song, the most used on the study's reels first. The others stay in the list but are never offered.
pub fn all() -> &'static [Song] {
    static SONGS: OnceLock<Vec<Song>> = OnceLock::new();
    SONGS.get_or_init(|| {
        serde_json::from_str::<List>(LIST)
            .map(|list| {
                list.songs
                    .into_iter()
                    .filter(|song| song.approved)
                    .collect()
            })
            .unwrap_or_default()
    })
}

pub fn find(id: &str) -> Option<&'static Song> {
    all().iter().find(|song| song.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_songs_the_founder_liked_are_ever_approved() {
        // Disliked and unvoted songs stay in the file for the record, but are neither found nor used.
        assert!(all().len() >= 16 && all().iter().all(|song| song.approved));
        assert!(find("experience-einaudi").is_none());
        assert!(find("september-wallerstedt").is_none());
        assert!(find("nope").is_none());
        for liked in [
            "love-me-not-ravyn-lenae",
            "interstellar-main-theme-gacabe",
            "go-style-knoa",
        ] {
            assert!(find(liked).is_some(), "{liked}");
        }
    }
}
