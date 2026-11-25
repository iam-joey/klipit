//! The song a style suggests: for each style recipe the study found, the songs most used on its reels (names only, no audio),
//! so the editor can say "pages like this use ..." and a person can find the track themselves.

use serde::Deserialize;

const LIST: &str = include_str!("../../../../sounds/music/suggested_songs.json");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Song {
    pub song: String,
    pub artist: String,
    /// One of [`super::FAMILIES`] (the family of the track, a rough label).
    pub family: String,
    /// How many of the recipe's reels in the study use it.
    pub reels: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Suggested {
    pub recipe: String,
    /// How loud the music sat against the voice on this recipe's reels, median, in dB (below zero is under the voice).
    pub typical_bed_vs_voice_db: f64,
    /// Most used first.
    pub suggested: Vec<Song>,
}

#[derive(Deserialize)]
struct List {
    recipes: Vec<Suggested>,
}

/// Every recipe's suggestions.
pub fn all() -> Vec<Suggested> {
    serde_json::from_str::<List>(LIST)
        .map(|list| list.recipes)
        .unwrap_or_default()
}

/// The suggestions for the recipe called `name` (`podcast_punch`, `title_bar_podcast`...).
pub fn for_recipe(name: &str) -> Option<Suggested> {
    all().into_iter().find(|found| found.recipe == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_recipe_names_its_most_used_song_and_how_loud_the_music_sits() {
        let punch = for_recipe("podcast_punch").unwrap();
        assert_eq!(
            (punch.suggested[0].artist.as_str(), punch.suggested[0].reels),
            ("Akuran", 29)
        );
        assert!((-7.0..-4.0).contains(&punch.typical_bed_vs_voice_db));
        // Music-led recipes sit at or above the voice.
        assert!(for_recipe("head_window").unwrap().typical_bed_vs_voice_db > -1.0);
        assert!(
            all().len() >= 8
                && all().iter().all(|recipe| recipe
                    .suggested
                    .iter()
                    .all(|song| super::super::FAMILIES.contains(&song.family.as_str())))
        );
        assert!(for_recipe("nope").is_none());
    }
}
