//! The files that can be tuned without rebuilding the engine: how long a
//! silence may be before it is cut (for each kind of video), how short a
//! clip may get, and which sounds are fillers.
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
const BUILT_IN_SETTINGS: &str = include_str!("settings.json");
const BUILT_IN_FILLERS: &str = include_str!("fillers.json");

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
    /// The numbers of "best moment first" (`best_first::Numbers`). Only the built-in file's are used (see [`best_first`]); a person's own file may leave them out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    best_first: Option<super::best_first::Numbers>,
}

/// The numbers of "best moment first", as the engine ships them. A settings file in the home folder does not replace these: the caption drawing decides with
/// the same numbers whether a clip opens with its best moment (`packages/captions/src/played.ts`), and it reads no file.
pub(super) fn best_first() -> &'static super::best_first::Numbers {
    static NUMBERS: std::sync::OnceLock<super::best_first::Numbers> = std::sync::OnceLock::new();
    NUMBERS.get_or_init(|| {
        let file: SettingsFile = serde_json::from_str(BUILT_IN_SETTINGS)
            .expect("the built-in clip settings are valid JSON");
        file.best_first
            .expect("the built-in clip settings have the numbers of best moment first")
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeSettings {
    /// A silence between two words longer than this many seconds is cut.
    /// `null` leaves silences alone: in a game they are often the play.
    longest_pause: Option<f64>,
    /// Cut the words that only lead into a thought ("so", "well", "okay") off the start of a clip.
    #[serde(default)]
    trim_lead_in: bool,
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
        let bad = |message: String| -> anyhow::Error {
            Problem::new(Code::BadInput, message)
                .fix(format!(
                    "Fix the file {SETTINGS_FILE}, or delete it to use the built-in settings."
                ))
                .into()
        };
        if self.margin < 0.0 {
            return Err(bad(
                "The margin around a cut cannot be less than nothing.".into()
            ));
        }
        if self.shortest_clip < 0.0 {
            return Err(bad("The shortest clip cannot be less than nothing.".into()));
        }
        for (name, settings) in &self.types {
            // With a longer margin than this, a cut made for a pause would leave more than it takes out.
            if settings
                .longest_pause
                .is_some_and(|pause| pause <= 2.0 * self.margin)
            {
                return Err(bad(format!(
                    "The longest pause for {name} must be longer than two margins."
                )));
            }
        }
        Ok(())
    }

    fn of(mut self, content_type: &str) -> Result<Settings> {
        let kind = self.types.remove(content_type).ok_or_else(|| {
            Problem::new(
                Code::BadInput,
                format!("The file {SETTINGS_FILE} has no settings for {content_type} videos."),
            )
            .fix(format!(
                "Add \"{content_type}\" to it, or delete the file to use the built-in settings."
            ))
        })?;
        Ok(Settings {
            longest_pause: kind.longest_pause,
            margin: self.margin,
            shortest_clip: self.shortest_clip,
        })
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
    /// Words to cut off the very start of a clip, as the opening rules list them. Empty for a kind of video that keeps them.
    pub lead_in: Vec<String>,
}

impl Rules {
    pub fn load(home: &Path, language: &str, content_type: &str) -> Result<Self> {
        let file: SettingsFile = paths::setting(home, SETTINGS_FILE, BUILT_IN_SETTINGS)?;
        file.check()?;
        let trim_lead_in = file
            .types
            .get(content_type)
            .is_some_and(|kind| kind.trim_lead_in);
        let settings = file.of(content_type)?;
        let fillers = list(home, FILLERS_FILE, BUILT_IN_FILLERS, language)?.map(|words| {
            words
                .iter()
                .map(|word| plain(word))
                .filter(|word| !word.is_empty())
                .collect()
        });
        let lead_in = if trim_lead_in {
            crate::picks::lead_in(home, language)?
        } else {
            Vec::new()
        };
        Ok(Self {
            settings,
            fillers,
            lead_in,
        })
    }

    /// The rules with the person's own choice of what to cut laid over them.
    pub fn cleaned(mut self, cleanup: Cleanup, home: &Path) -> Result<Self> {
        match cleanup {
            Cleanup::Auto => {}
            Cleanup::PausesAndFillers => {
                // A kind of video that keeps its pauses cuts them at the length a podcast does.
                if self.settings.longest_pause.is_none() {
                    let file: SettingsFile =
                        paths::setting(home, SETTINGS_FILE, BUILT_IN_SETTINGS)?;
                    self.settings.longest_pause = file
                        .types
                        .get("podcast")
                        .and_then(|kind| kind.longest_pause);
                }
            }
            Cleanup::FillersOnly => self.settings.longest_pause = None,
            Cleanup::Nothing => {
                self.settings.longest_pause = None;
                self.fillers = None;
                self.lead_in.clear();
            }
        }
        Ok(self)
    }

    pub fn is_filler(&self, text: &str) -> bool {
        self.fillers
            .as_ref()
            .is_some_and(|fillers| fillers.contains(&plain(text)))
    }
}

/// The word lists of `language` in a file that holds one list per language.
pub(super) fn list(
    home: &Path,
    name: &str,
    built_in: &str,
    language: &str,
) -> Result<Option<Vec<String>>> {
    let mut all: BTreeMap<String, Vec<String>> = paths::setting(home, name, built_in)?;
    Ok(all.remove(language))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_built_in_files_are_valid() {
        let rules = Rules::load(&scratch("clip-settings-built-in"), "en", "podcast").unwrap();
        assert_eq!(
            rules.settings,
            Settings {
                longest_pause: Some(1.2),
                margin: 0.12,
                shortest_clip: 10.0
            }
        );
        assert!(rules.is_filler("Um,") && rules.is_filler("uh") && !rules.is_filler("umbrella"));
    }

    #[test]
    fn the_person_can_choose_what_is_cut() {
        let home = scratch("clip-settings-cleanup");
        let gaming = || Rules::load(&home, "en", "gaming").unwrap();
        let podcast = || Rules::load(&home, "en", "podcast").unwrap();
        assert_eq!(gaming().cleaned(Cleanup::Auto, &home).unwrap(), gaming());
        assert_eq!(
            gaming()
                .cleaned(Cleanup::PausesAndFillers, &home)
                .unwrap()
                .settings
                .longest_pause,
            Some(1.2)
        );
        assert_eq!(
            podcast()
                .cleaned(Cleanup::FillersOnly, &home)
                .unwrap()
                .settings
                .longest_pause,
            None
        );
        let nothing = podcast().cleaned(Cleanup::Nothing, &home).unwrap();
        assert!(nothing.settings.longest_pause.is_none() && !nothing.is_filler("um"));
    }

    #[test]
    fn gaming_keeps_its_pauses_by_default() {
        let rules = Rules::load(&scratch("clip-settings-gaming"), "en", "gaming").unwrap();
        assert_eq!(
            rules.settings,
            Settings {
                longest_pause: None,
                margin: 0.12,
                shortest_clip: 10.0
            }
        );
    }

    #[test]
    fn a_language_with_no_list_cuts_no_fillers() {
        let rules = Rules::load(&scratch("clip-settings-spanish"), "es", "podcast").unwrap();
        assert_eq!(rules.fillers, None);
    }

    #[test]
    fn hindi_cuts_the_sounds_people_make_while_thinking_and_keeps_words_that_only_look_like_fillers(
    ) {
        let rules = Rules::load(&scratch("clip-settings-hindi"), "hi", "podcast").unwrap();
        assert!(rules.is_filler("Umm,") && rules.is_filler("hmm") && rules.is_filler("aaa"));
        // Words of Hinglish that are often called fillers are real words (a clip cut of "toh" or "na" no longer reads as a sentence);
        // they are only cut off the very start of a clip, as lead-in.
        for word in [
            "matlab",
            "toh",
            "na",
            "yaar",
            "aur",
            "like",
            "basically",
            "actually",
        ] {
            assert!(!rules.is_filler(word), "{word}");
            assert!(rules.lead_in.contains(&word.to_string()), "{word}");
        }
        assert!(rules.fillers.is_some());
    }

    #[test]
    fn a_file_in_the_home_folder_replaces_the_built_in_one() {
        let home = scratch("clip-settings-override");
        std::fs::write(
            home.join(SETTINGS_FILE),
            r#"{"margin": 0.1, "shortest_clip": 15, "types": {"gaming": {"longest_pause": 0.8}}}"#,
        )
        .unwrap();
        std::fs::write(home.join(FILLERS_FILE), r#"{"en": ["like"]}"#).unwrap();
        let rules = Rules::load(&home, "en", "gaming").unwrap();
        assert_eq!(
            rules.settings,
            Settings {
                longest_pause: Some(0.8),
                margin: 0.1,
                shortest_clip: 15.0
            }
        );
        assert!(rules.is_filler("Like") && !rules.is_filler("um"));
    }

    #[test]
    fn settings_that_make_no_sense_are_refused() {
        let home = scratch("clip-settings-bad");
        std::fs::write(home.join(SETTINGS_FILE), r#"{"margin": 0.12, "shortest_clip": 20, "types": {"podcast": {"longest_pause": 0.2}}}"#).unwrap();
        let problem = Problem::of(&Rules::load(&home, "en", "podcast").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(
            problem.message.contains("podcast") && problem.fix.unwrap().contains(SETTINGS_FILE)
        );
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
