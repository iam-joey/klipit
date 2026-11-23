//! The files that can be tuned without rebuilding the engine: how long a
//! silence may be before it is cut (for each kind of video), how short a
//! clip may get, which sounds are fillers, and which words are starred in
//! captions.
//!
//! Each ships with the engine as a built-in default. A file of the same name
//! in the Clipkit home folder replaces the built-in one as a whole.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::problem::{Code, Problem};
use crate::speech::plain;

const SETTINGS_FILE: &str = "clip-settings.json";
const FILLERS_FILE: &str = "clip-fillers.json";
const SWEARS_FILE: &str = "clip-swears.json";
const BUILT_IN_SETTINGS: &str = include_str!("settings.json");
const BUILT_IN_FILLERS: &str = include_str!("fillers.json");
const BUILT_IN_SWEARS: &str = include_str!("swears.json");

/// The settings file as written: what holds for every video, and what depends on its kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsFile {
    /// How much silence is left on each side of a word at a cut and at the
    /// start and end of a clip, so that no word is clipped.
    margin: f64,
    /// A clip shorter than this many seconds once cleaned up is flagged.
    shortest_clip: f64,
    /// By content type: "podcast", "gaming".
    types: BTreeMap<String, TypeSettings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeSettings {
    /// A silence between two words longer than this many seconds is cut.
    /// `null` leaves silences alone: in a game they are often the play.
    longest_pause: Option<f64>,
}

/// The settings that apply to one video: the file, read for its kind of video.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// A silence between two words longer than this many seconds is cut. `None` cuts no silence.
    pub longest_pause: Option<f64>,
    pub margin: f64,
    pub shortest_clip: f64,
}

impl SettingsFile {
    fn check(&self) -> Result<()> {
        let bad = |message: String| -> anyhow::Error { Problem::new(Code::BadInput, message).fix(format!("Fix the file {SETTINGS_FILE}, or delete it to use the built-in settings.")).into() };
        if self.margin < 0.0 {
            return Err(bad("The margin around a cut cannot be less than nothing.".into()));
        }
        if self.shortest_clip < 0.0 {
            return Err(bad("The shortest clip cannot be less than nothing.".into()));
        }
        for (name, settings) in &self.types {
            // With a longer margin than this, a cut made for a pause would leave more than it takes out.
            if settings.longest_pause.is_some_and(|pause| pause <= 2.0 * self.margin) {
                return Err(bad(format!("The longest pause for {name} must be longer than two margins.")));
            }
        }
        Ok(())
    }

    fn of(mut self, content_type: &str) -> Result<Settings> {
        let kind = self.types.remove(content_type).ok_or_else(|| {
            Problem::new(Code::BadInput, format!("The file {SETTINGS_FILE} has no settings for {content_type} videos.")).fix(format!("Add \"{content_type}\" to it, or delete the file to use the built-in settings."))
        })?;
        Ok(Settings { longest_pause: kind.longest_pause, margin: self.margin, shortest_clip: self.shortest_clip })
    }
}

/// What is cut from a clip, as the person chose it for a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cleanup {
    /// By the kind of video: a podcast has pauses and fillers cut, gaming only fillers.
    #[default]
    Auto,
    PausesAndFillers,
    FillersOnly,
    Nothing,
}

/// Everything that decides how a clip is cleaned up and captioned, for one language and kind of video.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    pub settings: Settings,
    /// Sounds to cut, as plain lower-case words. `None` when there is no list for the language.
    pub fillers: Option<Vec<String>>,
    /// The start of each word to star in captions, in lower case. `None` when there is no list for the language.
    pub swears: Option<Vec<String>>,
}

impl Rules {
    pub fn load(home: &Path, language: &str, content_type: &str) -> Result<Self> {
        let file: SettingsFile = paths::setting(home, SETTINGS_FILE, BUILT_IN_SETTINGS)?;
        file.check()?;
        let settings = file.of(content_type)?;
        let fillers = list(home, FILLERS_FILE, BUILT_IN_FILLERS, language)?.map(|words| words.iter().map(|word| plain(word)).filter(|word| !word.is_empty()).collect());
        let swears = list(home, SWEARS_FILE, BUILT_IN_SWEARS, language)?.map(|words| words.iter().map(|word| word.to_lowercase()).collect());
        Ok(Self { settings, fillers, swears })
    }

    /// The rules with the person's own choice of what to cut laid over them.
    pub fn cleaned(mut self, cleanup: Cleanup, home: &Path) -> Result<Self> {
        match cleanup {
            Cleanup::Auto => {}
            Cleanup::PausesAndFillers => {
                // A kind of video that keeps its pauses cuts them at the length a podcast does.
                if self.settings.longest_pause.is_none() {
                    let file: SettingsFile = paths::setting(home, SETTINGS_FILE, BUILT_IN_SETTINGS)?;
                    self.settings.longest_pause = file.types.get("podcast").and_then(|kind| kind.longest_pause);
                }
            }
            Cleanup::FillersOnly => self.settings.longest_pause = None,
            Cleanup::Nothing => {
                self.settings.longest_pause = None;
                self.fillers = None;
            }
        }
        Ok(self)
    }

    pub fn is_filler(&self, text: &str) -> bool {
        self.fillers.as_ref().is_some_and(|fillers| fillers.contains(&plain(text)))
    }

    /// The caption text for `text` with its swear words starred, or `None` when it has none.
    pub fn star(&self, text: &str) -> Option<String> {
        star(self.swears.as_deref()?, text)
    }
}

/// The word lists of `language` in a file that holds one list per language.
fn list(home: &Path, name: &str, built_in: &str, language: &str) -> Result<Option<Vec<String>>> {
    let mut all: BTreeMap<String, Vec<String>> = paths::setting(home, name, built_in)?;
    Ok(all.remove(language))
}

/// Keeps the first letter of each swear and stars the rest: "fucking" -> "f***ing".
/// `stems` are lower case and match anywhere in a word, so "bullshit" is starred too.
pub fn star(stems: &[String], text: &str) -> Option<String> {
    // Nearly every word is clean, so find that out before building anything.
    let lower = text.to_lowercase();
    if !stems.iter().any(|stem| !stem.is_empty() && lower.contains(stem.as_str())) {
        return None;
    }
    let mut shown: Vec<char> = text.chars().collect();
    let mut changed = false;
    for stem in stems.iter().filter(|stem| !stem.is_empty()) {
        let stem: Vec<char> = stem.chars().collect();
        // Lower-casing letter by letter keeps both lists the same length.
        while let Some(at) = shown.windows(stem.len()).position(|part| part.iter().zip(&stem).all(|(letter, wanted)| letter.to_lowercase().next() == Some(*wanted))) {
            shown[at + 1..at + stem.len()].fill('*');
            changed = true;
        }
    }
    changed.then(|| shown.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_built_in_files_are_valid() {
        let rules = Rules::load(&scratch("clip-settings-built-in"), "en", "podcast").unwrap();
        assert_eq!(rules.settings, Settings { longest_pause: Some(1.2), margin: 0.12, shortest_clip: 20.0 });
        assert!(rules.is_filler("Um,") && rules.is_filler("uh") && !rules.is_filler("umbrella"));
        assert!(rules.star("fuck").is_some());
    }

    #[test]
    fn the_person_can_choose_what_is_cut() {
        let home = scratch("clip-settings-cleanup");
        let gaming = || Rules::load(&home, "en", "gaming").unwrap();
        let podcast = || Rules::load(&home, "en", "podcast").unwrap();
        assert_eq!(gaming().cleaned(Cleanup::Auto, &home).unwrap(), gaming());
        assert_eq!(gaming().cleaned(Cleanup::PausesAndFillers, &home).unwrap().settings.longest_pause, Some(1.2));
        assert_eq!(podcast().cleaned(Cleanup::FillersOnly, &home).unwrap().settings.longest_pause, None);
        let nothing = podcast().cleaned(Cleanup::Nothing, &home).unwrap();
        assert!(nothing.settings.longest_pause.is_none() && !nothing.is_filler("um"));
    }

    #[test]
    fn gaming_keeps_its_pauses_by_default() {
        let rules = Rules::load(&scratch("clip-settings-gaming"), "en", "gaming").unwrap();
        assert_eq!(rules.settings, Settings { longest_pause: None, margin: 0.12, shortest_clip: 20.0 });
    }

    #[test]
    fn a_language_with_no_lists_cuts_and_stars_nothing() {
        let rules = Rules::load(&scratch("clip-settings-hindi"), "hi", "podcast").unwrap();
        assert_eq!((rules.fillers, rules.swears), (None, None));
    }

    #[test]
    fn swears_keep_their_first_letter_and_the_rest_is_starred() {
        let rules = Rules::load(&scratch("clip-settings-stars"), "en", "podcast").unwrap();
        assert_eq!(rules.star("fucking").as_deref(), Some("f***ing"));
        assert_eq!(rules.star("Shit,").as_deref(), Some("S***,"));
        assert_eq!(rules.star("motherfucker").as_deref(), Some("m*********er"));
        assert_eq!(rules.star("bullshit!").as_deref(), Some("bulls***!"));
        assert_eq!(rules.star("hello"), None);
    }

    #[test]
    fn a_file_in_the_home_folder_replaces_the_built_in_one() {
        let home = scratch("clip-settings-override");
        std::fs::write(home.join(SETTINGS_FILE), r#"{"margin": 0.1, "shortest_clip": 15, "types": {"gaming": {"longest_pause": 0.8}}}"#).unwrap();
        std::fs::write(home.join(FILLERS_FILE), r#"{"en": ["like"]}"#).unwrap();
        let rules = Rules::load(&home, "en", "gaming").unwrap();
        assert_eq!(rules.settings, Settings { longest_pause: Some(0.8), margin: 0.1, shortest_clip: 15.0 });
        assert!(rules.is_filler("Like") && !rules.is_filler("um"));
    }

    #[test]
    fn settings_that_make_no_sense_are_refused() {
        let home = scratch("clip-settings-bad");
        std::fs::write(home.join(SETTINGS_FILE), r#"{"margin": 0.12, "shortest_clip": 20, "types": {"podcast": {"longest_pause": 0.2}}}"#).unwrap();
        let problem = Problem::of(&Rules::load(&home, "en", "podcast").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.message.contains("podcast") && problem.fix.unwrap().contains(SETTINGS_FILE));
    }

    #[test]
    fn a_file_with_no_settings_for_the_kind_of_video_is_refused() {
        let home = scratch("clip-settings-missing-type");
        std::fs::write(home.join(SETTINGS_FILE), r#"{"margin": 0.12, "shortest_clip": 20, "types": {"podcast": {"longest_pause": 1.2}}}"#).unwrap();
        let problem = Problem::of(&Rules::load(&home, "en", "gaming").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.message.contains("gaming") && problem.fix.unwrap().contains("gaming"));
    }
}
