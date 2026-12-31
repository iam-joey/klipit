//! What the person has chosen in the app, kept in `settings.json` in Clipkit's home folder.
//!
//! A missing or unreadable file is the same as one with nothing chosen, so a damaged file never stops the app from
//! opening. Anything missing from the file takes its default.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::clips::SwearMode;
use crate::export::Songs;
use crate::machine::VideosAtOnce;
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
    /// The model chosen on each thinking provider, by provider id (see `model::chosen`). Nothing chosen for Claude Code
    /// is Sonnet; nothing chosen for Codex is Codex's own; a service set up by hand can name its model here too.
    pub thinking_models: BTreeMap<String, String>,
    /// The model the chat editor uses, by full id (see `chat::driver::CHAT_MODELS`). `None` is Sonnet.
    pub chat_model: Option<String>,
    /// What the chat editor runs on: `claude` (the person's Claude Code) or an API provider's id (`anthropic`, `gemini`, `openrouter`).
    /// `None` is Claude Code, or in the cloud the first provider with a key.
    pub chat_provider: Option<String>,
    /// Where finished videos go. `None` is `~/Movies/<the product's folder name>`.
    pub export_folder: Option<PathBuf>,
    /// The folder of the person's own songs (audio files, and a `tracks.json` that says what each is). The clips' music is chosen
    /// from it and only from it; `None` is no music at all.
    pub music_folder: Option<PathBuf>,
    /// What an export is made with: the clip's song under the voice, or the voice alone with the song's card.
    pub export_songs: Songs,
    /// Sound effects on the clips: off until the person turns them on.
    pub sounds_on: bool,
    /// One volume for all the sounds: 1 is as the library labels them.
    pub sounds_volume: f64,
    /// What to do about swear words in new clips: as said until the person chooses otherwise.
    pub swears: SwearMode,
    /// How many videos are rendered at the same time: Auto, 1 or 2 (see `machine`).
    pub videos_at_once: VideosAtOnce,
    /// `"cloud"` when the engine runs as a worker of Clipkit Cloud (`CLIPKIT_MODE=cloud`), else `"local"`. Told to the screen, which hides what does not apply
    /// in the cloud; never read from a request and never kept in the file.
    #[serde(skip_deserializing, default = "mode_name")]
    pub mode: String,
}

fn mode_name() -> String {
    crate::mode::mode().name().to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            setup_done: false,
            speech_model: None,
            thinking_model: None,
            thinking_models: BTreeMap::new(),
            chat_model: None,
            chat_provider: None,
            export_folder: None,
            music_folder: None,
            export_songs: Songs::default(),
            sounds_on: false,
            sounds_volume: 1.0,
            swears: SwearMode::Show,
            videos_at_once: VideosAtOnce::Auto,
            mode: mode_name(),
        }
    }
}

impl Settings {
    /// The same settings with each model written as its full id: Claude Code's short names (`sonnet`), which an older version
    /// saved, are the current model of their family.
    fn normalized(mut self) -> Self {
        for (provider, model) in &mut self.thinking_models {
            *model = crate::model::normalize(provider, model).to_string();
            if provider == crate::model::openrouter::ID {
                crate::model::privacy::replace_earlier_default(model);
            }
        }
        self.chat_model = self
            .chat_model
            .map(|model| crate::model::normalize("claude", &model).to_string());
        self
    }

    /// The model the chat editor runs on: the one chosen, when it is one the chat offers on the provider it runs on, else that
    /// provider's first (Sonnet).
    pub fn chat_model(&self) -> String {
        crate::chat::driver::chat_choice(self).1
    }

    /// The provider the chat editor runs on (see [`Settings::chat_provider`]).
    pub fn chat_provider(&self) -> String {
        crate::chat::driver::chat_choice(self).0
    }

    /// The folder videos go in.
    pub fn export_folder(&self) -> PathBuf {
        self.export_folder
            .clone()
            .unwrap_or_else(crate::export::batch::movies_folder)
    }

    /// Refuses what cannot work, in the app's one way of saying so.
    pub fn check(&self) -> Result<()> {
        if !(0.0..=LOUDEST).contains(&self.sounds_volume) {
            return Err(
                Problem::new(Code::BadInput, "The sound volume is out of range.")
                    .fix(format!("Use a volume from 0 to {LOUDEST}."))
                    .into(),
            );
        }
        for (provider, model) in &self.thinking_models {
            let model = crate::model::normalize(provider, model);
            let choices = crate::model::model_choices(provider);
            if !choices.is_empty() && !choices.iter().any(|choice| choice.id == model) {
                return Err(Problem::new(
                    Code::BadInput,
                    format!("\"{model}\" is not a model {provider} offers."),
                )
                .fix("Pick one from the list in Settings.")
                .into());
            }
        }
        if let Some(provider) = &self.chat_provider {
            if provider != "claude" && !crate::model::KEYED.contains(&provider.as_str()) {
                return Err(Problem::new(Code::BadInput, format!("\"{provider}\" cannot run the chat editor.")).fix("Pick one from the list in Settings.").into());
            }
        }
        if let Some(model) = &self.chat_model {
            let model = crate::model::normalize("claude", model);
            // The model has to be one of the provider it is chosen with (Claude Code's when no provider is).
            let provider = self.chat_provider.as_deref().unwrap_or("claude");
            if !crate::chat::driver::chat_models_of(provider).iter().any(|option| option.model == model) {
                return Err(Problem::new(Code::BadInput, format!("\"{model}\" is not a model the chat editor offers.")).fix("Pick one from the list in Settings.").into());
            }
        }
        if self
            .export_folder
            .as_ref()
            .is_some_and(|folder| !folder.is_absolute())
        {
            return Err(
                Problem::new(Code::BadInput, "The export folder must be a full path.")
                    .fix("Pick the folder with the Choose button.")
                    .into(),
            );
        }
        if self
            .music_folder
            .as_ref()
            .is_some_and(|folder| !folder.is_absolute())
        {
            return Err(
                Problem::new(Code::BadInput, "The music folder must be a full path.")
                    .fix("Pick the folder with the Choose button.")
                    .into(),
            );
        }
        Ok(())
    }
}

/// The music folder chosen in the settings kept in `home`, if any.
pub fn music_folder(home: &std::path::Path) -> Option<PathBuf> {
    if !cfg!(feature = "private-music") {
        return None;
    }
    paths::read_json::<Settings>(&home.join(FILE))?.music_folder
}

/// The saved settings, or the defaults.
pub fn load() -> Settings {
    paths::read_json::<Settings>(&paths::home().join(FILE))
        .unwrap_or_default()
        .normalized()
}

/// Keeps `settings`, in place of the earlier ones.
pub fn save(settings: &Settings) -> Result<()> {
    settings.check()?;
    let before = load();
    let settings = &settings.clone().normalized();
    // The mode comes from the environment: it is not a choice, so it is not written down.
    let mut written = serde_json::to_value(settings)?;
    if let Some(fields) = written.as_object_mut() {
        fields.remove("mode");
    }
    paths::write_atomic(
        &paths::home().join(FILE),
        &serde_json::to_string_pretty(&written)?,
    )?;
    // The settings hold choices and no secrets (keys are in the Keychain), so what changed is logged with its new value.
    let changed = changes(&before, settings);
    if !changed.is_empty() {
        tracing::info!(changed = %changed, "settings saved");
    }
    Ok(())
}

/// What differs between two settings, as `name=new value` pairs.
fn changes(before: &Settings, after: &Settings) -> String {
    let (before, after) = (serde_json::to_value(before), serde_json::to_value(after));
    let (Ok(serde_json::Value::Object(before)), Ok(serde_json::Value::Object(after))) =
        (before, after)
    else {
        return String::new();
    };
    after
        .iter()
        .filter(|(name, value)| before.get(*name) != Some(*value))
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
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
            assert_eq!(
                settings.swears,
                SwearMode::Show,
                "nothing is censored unless the person chooses it"
            );
            assert_eq!(settings.export_songs, Songs::With, "exports have the song unless the person asks for clean");
            #[cfg(target_os = "macos")]
            assert!(settings
                .export_folder()
                .ends_with(format!("Movies/{}", crate::brand::folder())));
            #[cfg(not(target_os = "macos"))]
            assert!(settings.export_folder().ends_with("exports"), "{}", settings.export_folder().display());
        });
    }

    #[test]
    fn what_is_saved_comes_back_and_a_part_of_it_is_enough() {
        in_home("settings-saved", || {
            let chosen = Settings {
                setup_done: true,
                speech_model: Some("deepgram".into()),
                export_folder: Some("/Users/someone/Exports".into()),
                sounds_on: true,
                sounds_volume: 0.5,
                swears: SwearMode::StarBleep,
                export_songs: Songs::Clean,
                ..Default::default()
            };
            save(&chosen).unwrap();
            assert_eq!(load(), chosen);
            assert_eq!(
                load().export_folder(),
                PathBuf::from("/Users/someone/Exports")
            );

            std::fs::write(paths::home().join(FILE), r#"{"setup_done": true}"#).unwrap();
            assert_eq!(
                load(),
                Settings {
                    setup_done: true,
                    ..Default::default()
                }
            );
            std::fs::write(paths::home().join(FILE), "not json at all").unwrap();
            assert_eq!(load(), Settings::default());
        });
    }

    #[test]
    fn a_save_logs_what_changed_and_nothing_else() {
        in_home("settings-logged", || {
            let text = crate::logging::capture(|| {
                save(&Settings::default()).unwrap();
                save(&Settings {
                    sounds_on: true,
                    speech_model: Some("deepgram".into()),
                    ..Default::default()
                })
                .unwrap();
            });
            assert!(
                text.contains("settings saved")
                    && text.contains("sounds_on=true, speech_model=\"deepgram\""),
                "{text}"
            );
            assert!(
                !text.contains("swears") && !text.contains("setup_done"),
                "{text}"
            );
        });
    }

    #[test]
    fn a_model_that_the_provider_does_not_offer_is_refused() {
        in_home("settings-model", || {
            let with = |provider: &str, model: &str| Settings {
                thinking_models: [(provider.to_string(), model.to_string())].into(),
                ..Default::default()
            };
            assert_eq!(
                Problem::of(&save(&with("claude", "gpt-4")).unwrap_err()).code,
                Code::BadInput
            );
            for ok in [
                with("claude", "claude-opus-5-5"),
                with("claude", "claude-opus-4-6"),
                with("codex", ""),
                with("deepseek", "any-model-the-service-has"),
            ] {
                save(&ok).unwrap();
                assert_eq!(load(), ok);
            }
        });
    }

    #[test]
    fn the_chat_editor_runs_on_sonnet_unless_the_person_picks_haiku() {
        in_home("settings-chat-model", || {
            assert_eq!(load().chat_model(), "claude-sonnet-5-5");
            let haiku = Settings {
                chat_model: Some("haiku".into()),
                ..Default::default()
            };
            save(&haiku).unwrap();
            assert_eq!(load().chat_model, Some("claude-haiku-5-5".into()));
            assert_eq!(load().chat_model(), "claude-haiku-5-5");
            // Not one of the two the chat offers (the strongest ones would use the plan fastest).
            let opus = Settings {
                chat_model: Some("claude-opus-5-5".into()),
                ..Default::default()
            };
            assert_eq!(Problem::of(&save(&opus).unwrap_err()).code, Code::BadInput);
            assert_eq!(opus.chat_model(), "claude-sonnet-5-5");
        });
    }

    #[test]
    fn a_short_model_name_saved_by_an_older_version_is_read_and_written_as_the_full_id() {
        in_home("settings-alias", || {
            std::fs::write(
                paths::home().join(FILE),
                r#"{"thinking_models": {"claude": "sonnet", "codex": "gpt-6-luna"}}"#,
            )
            .unwrap();
            let loaded = load();
            assert_eq!(loaded.thinking_models["claude"], "claude-sonnet-5-5");
            assert_eq!(loaded.thinking_models["codex"], "gpt-6-luna");
            let mut chosen = loaded;
            chosen
                .thinking_models
                .insert("claude".into(), "haiku".into());
            save(&chosen).unwrap();
            let kept = std::fs::read_to_string(paths::home().join(FILE)).unwrap();
            assert!(
                kept.contains("claude-haiku-5-5") && !kept.contains("\"haiku\""),
                "{kept}"
            );
        });
    }

    #[test]
    fn a_setting_that_cannot_work_is_refused_and_not_saved() {
        in_home("settings-bad", || {
            let problem = Problem::of(
                &save(&Settings {
                    sounds_volume: 5.0,
                    ..Default::default()
                })
                .unwrap_err(),
            );
            assert_eq!(problem.code, Code::BadInput);
            let problem = Problem::of(
                &save(&Settings {
                    export_folder: Some("relative/folder".into()),
                    ..Default::default()
                })
                .unwrap_err(),
            );
            assert_eq!(problem.code, Code::BadInput);
            assert!(!paths::home().join(FILE).exists());
        });
    }
}
