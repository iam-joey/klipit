//! What the person has chosen in the app, kept in `settings.json` in Clipkit's home folder.
//!
//! A missing or unreadable file is the same as one with nothing chosen, so a damaged file never stops the app from
//! opening. Anything missing from the file takes its default.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::problem::{Code, Problem};
use crate::sounds::controls::LOUDEST;

const FILE: &str = "settings.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The first-launch setup has been finished.
    pub setup_done: bool,
    /// The speech model or service to transcribe with. `None` is "the first one that is ready" (see `speech::sources`).
    pub speech_model: Option<String>,
    /// The thinking model to pick clips with. `None` is "the first one that is ready" (see `model::providers`).
    pub thinking_model: Option<String>,
    /// Where finished videos go. `None` is `~/Movies/<the product's folder name>`.
    pub export_folder: Option<PathBuf>,
    /// Sound effects on the clips: off until the person turns them on.
    pub sounds_on: bool,
    /// One volume for all the sounds: 1 is as the library labels them.
    pub sounds_volume: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { setup_done: false, speech_model: None, thinking_model: None, export_folder: None, sounds_on: false, sounds_volume: 1.0 }
    }
}

impl Settings {
    /// The folder videos go in.
    pub fn export_folder(&self) -> PathBuf {
        self.export_folder.clone().unwrap_or_else(crate::export::batch::movies_folder)
    }

    /// Refuses what cannot work, in the app's one way of saying so.
    pub fn check(&self) -> Result<()> {
        if !(0.0..=LOUDEST).contains(&self.sounds_volume) {
            return Err(Problem::new(Code::BadInput, "The sound volume is out of range.").fix(format!("Use a volume from 0 to {LOUDEST}.")).into());
        }
        if self.export_folder.as_ref().is_some_and(|folder| !folder.is_absolute()) {
            return Err(Problem::new(Code::BadInput, "The export folder must be a full path.").fix("Pick the folder with the Choose button.").into());
        }
        Ok(())
    }
}

/// The saved settings, or the defaults.
pub fn load() -> Settings {
    paths::read_json(&paths::home().join(FILE)).unwrap_or_default()
}

/// Keeps `settings`, in place of the earlier ones.
pub fn save(settings: &Settings) -> Result<()> {
    settings.check()?;
    paths::write_atomic(&paths::home().join(FILE), &serde_json::to_string_pretty(settings)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home as in_home;

    #[test]
    fn nothing_saved_is_the_defaults() {
        in_home("settings-none", || {
            let settings = load();
            assert_eq!(settings, Settings::default());
            assert!(!settings.setup_done && !settings.sounds_on);
            assert!(settings.export_folder().ends_with(format!("Movies/{}", crate::brand::folder())));
        });
    }

    #[test]
    fn what_is_saved_comes_back_and_a_part_of_it_is_enough() {
        in_home("settings-saved", || {
            let chosen = Settings { setup_done: true, speech_model: Some("deepgram".into()), export_folder: Some("/Users/someone/Exports".into()), sounds_on: true, sounds_volume: 0.5, ..Default::default() };
            save(&chosen).unwrap();
            assert_eq!(load(), chosen);
            assert_eq!(load().export_folder(), PathBuf::from("/Users/someone/Exports"));

            std::fs::write(paths::home().join(FILE), r#"{"setup_done": true}"#).unwrap();
            assert_eq!(load(), Settings { setup_done: true, ..Default::default() });
            std::fs::write(paths::home().join(FILE), "not json at all").unwrap();
            assert_eq!(load(), Settings::default());
        });
    }

    #[test]
    fn a_setting_that_cannot_work_is_refused_and_not_saved() {
        in_home("settings-bad", || {
            let problem = Problem::of(&save(&Settings { sounds_volume: 5.0, ..Default::default() }).unwrap_err());
            assert_eq!(problem.code, Code::BadInput);
            let problem = Problem::of(&save(&Settings { export_folder: Some("relative/folder".into()), ..Default::default() }).unwrap_err());
            assert_eq!(problem.code, Code::BadInput);
            assert!(!paths::home().join(FILE).exists());
        });
    }
}
