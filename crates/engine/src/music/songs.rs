//! The songs a clip's music card can suggest: commercial songs people use on Instagram reels, named as Instagram names them, with
//! the time of each one's drop. Names and numbers only; no audio is here or in the app (see `sounds/music/songs.json`).
//!
//! A person adds the song in Instagram's own music picker, so the licence is Instagram's. Where this Mac has a copy of the song (a
//! development build with the private test library: a library track with the song's id) the preview plays it.

use std::sync::OnceLock;

use serde::Deserialize;

use super::Mood;

const LIST: &str = include_str!("../../../../sounds/music/songs.json");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Song {
    pub id: String,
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

/// Every song, the most used on the study's reels first.
pub fn all() -> &'static [Song] {
    static SONGS: OnceLock<Vec<Song>> = OnceLock::new();
    SONGS.get_or_init(|| {
        serde_json::from_str::<List>(LIST)
            .map(|list| list.songs)
            .unwrap_or_default()
    })
}

pub fn find(id: &str) -> Option<&'static Song> {
    all().iter().find(|song| song.id == id)
}

/// The songs that fit `mood`, the most used first.
pub fn for_mood(mood: Mood) -> Vec<&'static Song> {
    all()
        .iter()
        .filter(|song| song.moods.contains(&mood))
        .collect()
}

/// A song that fits `mood`, other than those in `avoid` (the songs and tracks the run has used already) while there are others; `seed` (the
/// clip's id) makes the choice stable for a clip and different between clips.
pub fn choose(mood: Mood, seed: &str, avoid: &[String]) -> Option<&'static Song> {
    let fitting = for_mood(mood);
    let fresh: Vec<&Song> = fitting
        .iter()
        .copied()
        .filter(|song| !avoid.contains(&song.id))
        .collect();
    let group = if fresh.is_empty() { fitting } else { fresh };
    let hash = seed.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    group.get(hash as usize % group.len().max(1)).copied()
}

/// Another song for the same mood, for a person whose Instagram does not have `song` (a business account has a smaller library): the next
/// one of the mood's list, so that the same song always has the same backup.
pub fn backup(song: &Song, mood: Mood) -> Option<&'static Song> {
    let fitting = for_mood(mood);
    let at = fitting.iter().position(|other| other.id == song.id);
    let next = at.map_or(0, |at| at + 1);
    (0..fitting.len())
        .map(|step| fitting[(next + step) % fitting.len()])
        .find(|other| other.id != song.id && other.artist != song.artist)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_covers_every_mood_with_at_least_a_song_and_its_backup_and_names_no_audio() {
        assert!(all().len() >= 20);
        for mood in Mood::ALL {
            let songs = for_mood(mood);
            assert!(songs.len() >= 3, "{} has few songs", mood.name());
            let first = songs[0];
            let backup = backup(first, mood).unwrap();
            assert!(backup.id != first.id && backup.artist != first.artist);
            // The same song always has the same backup.
            assert_eq!(super::backup(first, mood), Some(backup));
        }
        for song in all() {
            assert!(!song.title.is_empty() && !song.artist.is_empty());
            assert!(song.drop.is_none_or(|drop| drop > 0.0));
            assert_eq!(
                song.version == "slowed",
                song.title.to_lowercase().contains("slow")
            );
        }
        assert!(find(&all()[0].id).is_some() && find("nope").is_none());
    }

    #[test]
    fn a_song_is_chosen_by_mood_and_a_run_uses_each_before_repeating() {
        let mood = Mood::Emotional;
        let all_of = for_mood(mood);
        let mut used: Vec<String> = Vec::new();
        for clip in 0..all_of.len() {
            let song = choose(mood, &format!("clip-{clip}"), &used).unwrap();
            assert!(song.moods.contains(&mood) && !used.contains(&song.id));
            used.push(song.id.clone());
        }
        // Once every song is used they come round again.
        assert!(choose(mood, "one-more", &used).is_some());
        assert_eq!(choose(mood, "x", &[]), choose(mood, "x", &[]));
    }
}
