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
            .map(|list| list.songs.into_iter().filter(|song| song.approved).collect())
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
    super::select::pick_unused(for_mood(mood), |song| avoid.contains(&song.id), seed)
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
        assert!(all().len() >= 16);
        for mood in Mood::ALL {
            let songs = for_mood(mood);
            assert!(songs.len() >= 2, "{} has few songs", mood.name());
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
    fn only_the_songs_the_founder_liked_are_ever_offered() {
        // Disliked and unvoted songs stay in the file for the record, but are neither found nor chosen.
        assert!(all().iter().all(|song| song.approved));
        assert!(find("experience-einaudi").is_none());
        assert!(find("september-wallerstedt").is_none());
        for liked in ["love-me-not-ravyn-lenae", "interstellar-main-theme-gacabe", "go-style-knoa"] {
            assert!(find(liked).is_some(), "{liked}");
        }
        for mood in Mood::ALL {
            for clip in 0..20 {
                let song = choose(mood, &format!("clip-{clip}"), &[]).unwrap();
                assert!(song.approved && song.moods.contains(&mood));
            }
        }
        // The moods the votes left thin fall back to the closest liked songs.
        assert!(for_mood(Mood::Emotional).iter().any(|song| song.id == "love-me-not-ravyn-lenae"));
        assert!(for_mood(Mood::Serious).iter().any(|song| song.id == "interstellar-main-theme-gacabe"));
        assert!(for_mood(Mood::Funny).iter().all(|song| song.moods.contains(&Mood::Hype)));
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
