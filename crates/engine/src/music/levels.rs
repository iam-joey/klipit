//! How loud the bed sits under a clip, by the language of its video. The levels of [`Mood::level`] are the English ones; the file
//! `music-levels.json` (built in, replaceable by one of the same name in the Clipkit home folder) holds the levels of the languages whose
//! reels sit differently: for a language it lists a level (dB against the voice) for each mood it changes, and a mood or a language it does
//! not list keeps the usual level. The study of 310 Hindi/Hinglish reels found their music a median 13.3 dB under the voice, 4 to 8 dB under
//! what the English levels give for hype, inspiring and funny, so those clips (language `hi`) get the lower levels.

use std::collections::HashMap;
use std::path::Path;

use super::Mood;
use crate::clips::LEVELS;
use crate::paths;

const FILE: &str = "music-levels.json";
const BUILT_IN: &str = include_str!("levels.json");

/// Language code to the moods it has its own level for.
type ByLanguage = HashMap<String, HashMap<Mood, f64>>;

/// The bed level for `mood` under a clip of a video in `language`. A file that cannot be read, or a level outside the range a bed may take,
/// leaves the usual level.
pub fn level_for(home: &Path, language: &str, mood: Mood) -> f64 {
    match paths::setting::<ByLanguage>(home, FILE, BUILT_IN) {
        Ok(levels) => levels
            .get(language)
            .and_then(|moods| moods.get(&mood))
            .copied()
            .filter(|level| LEVELS.contains(level))
            .unwrap_or_else(|| mood.level()),
        Err(error) => {
            tracing::warn!(%error, "music levels unreadable: the usual levels are used");
            mood.level()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn hindi_clips_sit_where_the_hindi_reels_do_and_every_other_language_keeps_the_usual_levels() {
        let home = scratch("levels-home");
        let hindi = [
            (Mood::Hype, -11.0),
            (Mood::Inspiring, -13.0),
            (Mood::Emotional, -16.0),
            (Mood::Serious, -13.0),
            (Mood::Chill, -15.0),
            (Mood::Funny, -14.0),
        ];
        for (mood, level) in hindi {
            assert_eq!(level_for(&home, "hi", mood), level, "{mood:?}");
            // Never louder than the usual level, and the usual level for English and for a language nobody listed.
            assert!(level < mood.level());
            for language in ["en", "es", ""] {
                assert_eq!(level_for(&home, language, mood), mood.level());
            }
        }
        assert_eq!(
            Mood::ALL.map(Mood::level),
            [-6.0, -7.0, -10.0, -11.0, -9.0, -6.0]
        );
    }

    #[test]
    fn a_levels_file_in_the_home_folder_replaces_the_built_in_one_and_a_bad_one_changes_nothing() {
        let home = scratch("levels-own");
        std::fs::write(
            home.join(FILE),
            r#"{"hi": {"funny": -20.0, "hype": 30.0}, "de": {"chill": -12.0}}"#,
        )
        .unwrap();
        assert_eq!(level_for(&home, "hi", Mood::Funny), -20.0);
        // A level outside the range a bed may take, and a mood the file does not list: the usual level.
        assert_eq!(level_for(&home, "hi", Mood::Hype), Mood::Hype.level());
        assert_eq!(level_for(&home, "hi", Mood::Serious), Mood::Serious.level());
        assert_eq!(level_for(&home, "de", Mood::Chill), -12.0);
        std::fs::write(home.join(FILE), "not json").unwrap();
        assert_eq!(level_for(&home, "hi", Mood::Funny), Mood::Funny.level());
    }
}
