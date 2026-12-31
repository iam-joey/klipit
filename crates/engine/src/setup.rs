//! What the app's Setup, Library and sign-in screens ask the engine.
//!
//! Setup needs two things before the first video: a way to turn speech into words and a thinking model. This answers,
//! for each, what is ready and, when it is not, which problem to show and which fix to offer. Nothing here prints or
//! asks anything; every answer is plain data the app draws.
//!
//! **Test hooks.** `CLIPKIT_SIMULATE_CLAUDE` and `CLIPKIT_SIMULATE_CODEX` make the check act as if that program were in
//! one state (`not_installed`, `not_signed_in`, `at_limit` or `ready`), without touching the real one or anyone's
//! sign-in. The value is the state itself, or the path of a file that holds it, read again at every check, so a test
//! can "sign in" by changing the file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{json, Value};

use crate::model::{self, AskOptions, ModelChoice, ModelProvider, ProviderStatus};
use crate::problem::{Code, Problem};
use crate::process::find_binary;
use crate::speech::models::{self as speech_models, ModelSpec};
use crate::speech::services;
use crate::{brand, paths, secrets};

/// How far a thinking model is from being usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    NotInstalled,
    /// Installed, but nobody is signed in (or, for an API service, there is no key).
    NotSignedIn,
    /// Signed in, but the plan has run out of what it allows for now.
    AtLimit,
    /// Signed in, but a test question did not get an answer; `problem` says why.
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThinkingOption {
    pub id: String,
    pub label: String,
    pub state: State,
    pub plan: Option<String>,
    /// The model it will use, as passed to the program (empty: the program's own). `None` for a service with no model
    /// to show.
    pub model: Option<String>,
    /// The model's name for people, such as "Sonnet".
    pub model_label: Option<String>,
    /// What can be picked. Empty for a service set up by hand, whose model is typed.
    pub models: Vec<ModelChoice>,
    pub problem: Option<Problem>,
    /// The command that signs in to it, shown to the person and typed into Terminal for them.
    pub sign_in: Option<String>,
    /// Its key can be typed in Settings (an API service on a person's own computer; in the cloud the operator sets it).
    #[serde(default)]
    pub key_here: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Thinking {
    /// Every thinking model Clipkit knows, in the order it prefers them.
    pub options: Vec<ThinkingOption>,
    /// The one that will be used: the first that is ready.
    pub using: Option<String>,
    /// The one whose fix steps to show when none is ready: the first that is installed. `None` when none is
    /// installed, which is its own case ("Pick the one you already pay for").
    pub fix: Option<String>,
}

/// Which thinking models work, asking each in turn until one does. With `live`, a model that says it is signed in is
/// also asked one tiny question, since signing in says nothing about the plan having run out; without it, only what
/// can be known without the internet is checked.
pub fn check_thinking(live: bool) -> Thinking {
    check_with(model::providers_in_order(), live, &simulated)
}

fn check_with(
    providers: Vec<Box<dyn ModelProvider>>,
    live: bool,
    simulate: &dyn Fn(&str) -> Option<State>,
) -> Thinking {
    let mut options = Vec::new();
    let mut using = None;
    for provider in &providers {
        let option = match simulate(provider.id()) {
            Some(state) => simulated_option(provider.as_ref(), state),
            None => {
                let status = provider.status();
                // Only the model that will be used is asked a question; the ones after it are not needed.
                let ask = live && using.is_none();
                option_from(provider.as_ref(), &status, ask)
            }
        };
        if using.is_none() && option.state == State::Ready {
            using = Some(option.id.clone());
        }
        options.push(option);
    }
    let fix = if using.is_some() {
        None
    } else {
        options
            .iter()
            .find(|option| option.state != State::NotInstalled)
            .map(|option| option.id.clone())
    };
    Thinking {
        options,
        using,
        fix,
    }
}

fn option_from(provider: &dyn ModelProvider, status: &ProviderStatus, ask: bool) -> ThinkingOption {
    let (state, problem) = if !status.installed {
        (State::NotInstalled, status.problem.clone())
    } else if !status.signed_in {
        (State::NotSignedIn, status.problem.clone())
    } else if ask {
        match probe(provider) {
            Ok(()) => (State::Ready, None),
            Err(problem) if problem.code == Code::Busy => (State::AtLimit, Some(problem)),
            Err(problem) => (State::Failed, Some(problem)),
        }
    } else {
        (State::Ready, None)
    };
    let mut option = ThinkingOption {
        id: status.id.clone(),
        label: status.label.clone(),
        state,
        plan: status.plan.clone(),
        model: None,
        model_label: None,
        models: Vec::new(),
        problem,
        sign_in: sign_in_command(&status.id, status.path.as_deref()),
        key_here: false,
    };
    add_model(&mut option, provider);
    option
}

/// Fills in the model that will be used, and the ones to pick from.
fn add_model(option: &mut ThinkingOption, provider: &dyn ModelProvider) {
    option.key_here = model::KEYED.contains(&option.id.as_str()) && !crate::mode::is_cloud();
    option.models = model::model_choices(&option.id).to_vec();
    option.model = provider
        .chosen_model()
        .or_else(|| option.models.first().map(|choice| choice.id.to_string()));
    option.model_label = option
        .model
        .as_deref()
        .filter(|model| !model.is_empty())
        .map(|model| model::model_label(&option.id, model));
}

/// One tiny question, to find out whether the model really answers right now.
fn probe(provider: &dyn ModelProvider) -> std::result::Result<(), Problem> {
    let schema = json!({"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"], "additionalProperties": false});
    // The cheapest model there is: only "ok" is wanted back.
    let options = AskOptions {
        model: provider.check_model(),
        timeout: Duration::from_secs(90),
        ..Default::default()
    };
    model::ask_json(
        provider,
        "This is a connection test. Reply with ok set to true.",
        &schema,
        &options,
    )
    .map(|_| ())
    .map_err(|error| Problem::of(&error))
}

fn simulated_option(provider: &dyn ModelProvider, state: State) -> ThinkingOption {
    let (id, label) = (provider.id(), provider.label());
    let problem = match state {
        State::NotInstalled => Some(Problem::not_installed(label, id)),
        State::NotSignedIn => Some(
            Problem::new(
                Code::NotSignedIn,
                format!("{label} is installed but not signed in."),
            )
            .about(id),
        ),
        State::AtLimit => Some(Problem::busy(label, id).detail("simulated: usage limit reached")),
        State::Failed => Some(Problem::bad_reply(label, id)),
        State::Ready => None,
    };
    let mut option = ThinkingOption {
        id: id.into(),
        label: label.into(),
        state,
        plan: None,
        model: None,
        model_label: None,
        models: Vec::new(),
        problem,
        sign_in: sign_in_command(id, Some(Path::new(id))),
        key_here: false,
    };
    add_model(&mut option, provider);
    option
}

/// The state `CLIPKIT_SIMULATE_<ID>` asks for, if it does (see the module's notes).
fn simulated(id: &str) -> Option<State> {
    let value = std::env::var(format!("CLIPKIT_SIMULATE_{}", id.to_ascii_uppercase())).ok()?;
    let text = std::fs::read_to_string(&value).unwrap_or(value);
    match text.trim() {
        "ready" => Some(State::Ready),
        "not_installed" => Some(State::NotInstalled),
        "not_signed_in" => Some(State::NotSignedIn),
        "at_limit" => Some(State::AtLimit),
        _ => None,
    }
}

/// The command that signs in to a model that is signed in to from a terminal.
pub fn sign_in_command(id: &str, program: Option<&Path>) -> Option<String> {
    let (name, args) = match id {
        "claude" => ("claude", "auth login"),
        "codex" => ("codex", "login"),
        _ => return None,
    };
    // The full path, since the Terminal window may not look where the program was installed.
    let program = program
        .filter(|path| path.is_absolute())
        .map(|path| path.display().to_string())
        .or_else(|| find_binary(name).map(|path| path.display().to_string()))
        .unwrap_or_else(|| name.to_string());
    Some(format!("{} {args}", shell_quote(&program)))
}

fn shell_quote(text: &str) -> String {
    if text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// Opens a Terminal window with `command` typed in and running, for the sign-in of the thinking model `id`.
/// Under a simulated state nothing real is run: the window says so instead.
pub fn open_sign_in(id: &str) -> Result<()> {
    let providers = model::providers();
    let provider = providers
        .iter()
        .find(|provider| provider.id() == id)
        .with_context(|| format!("no thinking model called {id}"))?;
    let label = provider.label();
    let command = match simulated(id) {
        Some(_) => format!(
            "echo 'Simulated sign-in (a test): would run {}'",
            sign_in_command(id, None)
                .unwrap_or_default()
                .replace('\'', "")
        ),
        None => {
            let path = find_binary(id).ok_or_else(|| {
                Problem::not_installed(label, id).fix("Install it first, then open the sign-in.")
            })?;
            sign_in_command(id, Some(&path)).ok_or_else(|| {
                Problem::new(
                    Code::BadInput,
                    format!("{label} is not signed in to from a terminal."),
                )
                .fix("Add its key instead.")
            })?
        }
    };
    open_in_terminal(&format!("{}: sign in to {label}", brand::name()), &command)
}

/// What the Terminal window runs: says what it is for, runs `command` and says what to do next.
fn terminal_script(title: &str, command: &str) -> String {
    format!("#!/bin/bash\nclear\necho {}\necho\n{command}\necho\necho 'When that is done, go back to {} and press Check again. You can close this window.'\n", shell_quote(title), brand::name())
}

/// There is no Terminal to open on a server or a PC: the person is told the command to run in their own.
#[cfg(not(target_os = "macos"))]
pub fn open_in_terminal(_title: &str, command: &str) -> Result<()> {
    Err(Problem::new(Code::Unexpected, "Clipkit cannot open a terminal window on this computer.")
        .fix(format!("Run this in a terminal on the computer Clipkit runs on, then check again: {command}"))
        .into())
}

/// Opens a Terminal window and runs `command` in it. Terminal opens a `.command` file and runs it, which unlike
/// scripting Terminal needs no permission from the person.
#[cfg(target_os = "macos")]
pub fn open_in_terminal(title: &str, command: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    // In a folder only this user can enter (a shared temp folder would let someone else swap the script before Terminal runs it).
    let dir = paths::private_dir(&paths::home().join("tmp/terminal"))?;
    let file = dir.join(format!(
        "{}.command",
        title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
    ));
    // Replaced, never written through a link that was left there.
    let _ = std::fs::remove_file(&file);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&file)?
        .write_all(terminal_script(title, command).as_bytes())?;
    let opened = crate::process::run(
        std::process::Command::new("/usr/bin/open")
            .args(["-a", "Terminal"])
            .arg(&file),
        None,
        Duration::from_secs(15),
    )?;
    if !opened.success {
        return Err(
            Problem::new(Code::Unexpected, "Terminal could not be opened.")
                .detail(opened.last_error_line())
                .into(),
        );
    }
    Ok(())
}

/// An API service the person can use as the thinking model, with the settings that are right for it.
#[derive(Debug, Serialize)]
pub struct ApiPreset {
    pub id: &'static str,
    pub label: &'static str,
    #[serde(skip)]
    pub base_url: &'static str,
    pub model: &'static str,
    /// Where the person gets a key.
    pub keys_at: &'static str,
}

pub const API_PRESETS: &[ApiPreset] = &[
    // Anthropic's OpenAI-compatible endpoint: the way a Docker or web install (which has no Claude Code to sign in to) uses Claude.
    ApiPreset {
        id: "anthropic",
        label: "Claude (Anthropic API)",
        base_url: "https://api.anthropic.com/v1",
        model: "claude-sonnet-5-5",
        keys_at: "https://console.anthropic.com/settings/keys",
    },
    ApiPreset {
        id: "openai",
        label: "OpenAI",
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o",
        keys_at: "https://platform.openai.com/api-keys",
    },
    ApiPreset {
        id: "deepseek",
        label: "DeepSeek",
        base_url: "https://api.deepseek.com/v1",
        model: "deepseek-chat",
        keys_at: "https://platform.deepseek.com/api_keys",
    },
    ApiPreset {
        id: "openrouter",
        label: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        model: "anthropic/claude-sonnet-5.5",
        keys_at: "https://openrouter.ai/keys",
    },
];

/// Adds an API service as a thinking model: its entry in `providers.json` (no key in it) and its key in the Keychain.
/// `model` is the service's own name for the model to use; the preset's when not given.
pub fn add_api_provider(preset: &str, model: Option<&str>, key: &str) -> Result<()> {
    let preset = API_PRESETS
        .iter()
        .find(|candidate| candidate.id == preset)
        .ok_or_else(|| {
            Problem::new(Code::BadInput, "That service is not one Clipkit knows.")
                .fix("Pick one from the list.")
        })?;
    let model = model
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(preset.model);
    secrets::save(preset.id, key)?;
    let file = paths::home().join("providers.json");
    let mut entries: Vec<Value> = paths::read_json(&file).unwrap_or_default();
    entries.retain(|entry| entry.get("id").and_then(Value::as_str) != Some(preset.id));
    entries.push(json!({"id": preset.id, "label": preset.label, "base_url": preset.base_url, "model": model}));
    paths::write_atomic(&file, &serde_json::to_string_pretty(&entries)?)
}

/// The service `id` is one of the built-in ones that take a key (see [`model::KEYED`]).
fn keyed_service(id: &str) -> Result<&'static str> {
    model::KEYED.iter().copied().find(|known| *known == id).ok_or_else(|| Problem::new(Code::BadInput, "That service is not one Clipkit knows.").fix("Pick one from the list.").into())
}

/// Saves the person's API key for `service` (`anthropic`, `gemini`, `openrouter`) and asks it one tiny question to see that the key
/// works. A key the service refuses is not kept.
pub fn save_ai_key(service: &str, key: &str) -> Result<()> {
    let service = keyed_service(service)?;
    secrets::save(service, key)?;
    let providers = model::providers();
    let Some(provider) = providers.iter().find(|provider| provider.id() == service) else { return Ok(()) };
    match probe(provider.as_ref()) {
        Err(problem) if problem.code == Code::KeyRefused => {
            let _ = secrets::remove(service);
            Err(problem.into())
        }
        _ => Ok(()),
    }
}

/// Removes the saved API key. Says whether there was one.
pub fn remove_ai_key(service: &str) -> Result<bool> {
    secrets::remove(keyed_service(service)?)
}

/// A speech model on the Library screen.
#[derive(Debug, Serialize)]
pub struct LocalModel {
    pub id: &'static str,
    pub label: &'static str,
    pub good_for: &'static str,
    pub approx_mb: u32,
    pub installed: bool,
    /// How much of an unfinished download is already here, which a download carries on from.
    pub partial_bytes: u64,
    /// The size on disk, when installed.
    pub bytes: Option<u64>,
    pub path: PathBuf,
}

/// The speech models that run on this Mac, and what has been downloaded of each.
pub fn library() -> Vec<LocalModel> {
    speech_models::CATALOGUE.iter().map(local_model).collect()
}

fn local_model(spec: &'static ModelSpec) -> LocalModel {
    let installed = spec.installed();
    LocalModel {
        id: spec.id,
        label: spec.label,
        good_for: spec.good_for,
        approx_mb: spec.approx_mb,
        installed,
        partial_bytes: if installed { 0 } else { spec.partial_bytes() },
        bytes: installed.then(|| spec.path().metadata().map(|meta| meta.len()).unwrap_or(0)),
        path: spec.path(),
    }
}

fn speech_service(service: &str) -> Result<&'static services::ServiceSpec> {
    services::find(service).ok_or_else(|| {
        Problem::new(
            Code::BadInput,
            "That speech service is not one Clipkit knows.",
        )
        .into()
    })
}

/// Saves the person's cloud speech key in the Keychain and asks the service whether it accepts it. A key the service
/// refuses is not kept.
pub fn save_speech_key(service: &str, key: &str) -> Result<()> {
    speech_service(service)?.save_key(key)
}

/// Removes the saved cloud speech key. Says whether there was one.
pub fn remove_speech_key(service: &str) -> Result<bool> {
    speech_service(service)?.remove_key()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;
    use std::sync::Mutex;

    struct Fake {
        id: &'static str,
        installed: bool,
        signed_in: bool,
        /// What a test question gets back.
        answer: Mutex<Vec<Result<Value, Problem>>>,
    }

    impl Fake {
        fn new(id: &'static str, installed: bool, signed_in: bool) -> Box<dyn ModelProvider> {
            Box::new(Self {
                id,
                installed,
                signed_in,
                answer: Mutex::new(vec![Ok(json!({"ok": true}))]),
            })
        }

        fn asked(id: &'static str, answer: Result<Value, Problem>) -> Box<dyn ModelProvider> {
            Box::new(Self {
                id,
                installed: true,
                signed_in: true,
                answer: Mutex::new(vec![answer]),
            })
        }
    }

    impl ModelProvider for Fake {
        fn id(&self) -> &str {
            self.id
        }
        fn label(&self) -> &str {
            self.id
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus {
                id: self.id.into(),
                label: self.id.into(),
                installed: self.installed,
                signed_in: self.signed_in,
                path: None,
                version: None,
                plan: None,
                problem: (!self.installed).then(|| Problem::not_installed(self.id, self.id)),
            }
        }
        fn ask_json(&self, _: &str, _: &Value, _: &AskOptions) -> Result<Value> {
            self.answer.lock().unwrap().remove(0).map_err(Into::into)
        }
    }

    fn states(thinking: &Thinking) -> Vec<(&str, State)> {
        thinking
            .options
            .iter()
            .map(|option| (option.id.as_str(), option.state))
            .collect()
    }

    /// Remembers the model each question asked for.
    struct Recording(Mutex<Vec<Option<String>>>);

    impl ModelProvider for Recording {
        fn id(&self) -> &str {
            "claude"
        }
        fn label(&self) -> &str {
            "Claude Code"
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus {
                installed: true,
                signed_in: true,
                ..ProviderStatus::missing(self)
            }
        }
        fn ask_json(&self, _: &str, _: &Value, options: &AskOptions) -> Result<Value> {
            self.0.lock().unwrap().push(options.model.clone());
            Ok(json!({"ok": true}))
        }
        fn check_model(&self) -> Option<String> {
            Some("claude-haiku-5-5".into())
        }
    }

    #[test]
    fn the_connection_test_asks_the_cheapest_model_and_the_line_names_the_one_chosen() {
        with_home("setup-model", || {
            let recording = Recording(Mutex::new(Vec::new()));
            let option = option_from(&recording, &recording.status(), true);
            assert_eq!(
                recording.0.lock().unwrap().as_slice(),
                [Some("claude-haiku-5-5".to_string())]
            );
            // Nothing chosen: Sonnet, whatever the test asked.
            assert_eq!(
                (option.model.as_deref(), option.model_label.as_deref()),
                (Some("claude-sonnet-5-5"), Some("Sonnet 5.5"))
            );
            assert_eq!(
                option
                    .models
                    .iter()
                    .map(|choice| choice.id)
                    .take(4)
                    .collect::<Vec<_>>(),
                [
                    "claude-sonnet-5-5",
                    "claude-haiku-5-5",
                    "claude-opus-5-5",
                    "claude-fable-5-2"
                ]
            );
            assert_eq!(option.models.len(), 13);

            crate::settings::save(&crate::settings::Settings {
                thinking_models: [("claude".to_string(), "opus".to_string())].into(),
                ..Default::default()
            })
            .unwrap();
            let option = option_from(&recording, &recording.status(), false);
            assert_eq!(option.model_label.as_deref(), Some("Opus 5.5"));
        });
    }

    #[test]
    fn the_first_working_model_is_used_and_nothing_to_fix() {
        let thinking = check_with(
            vec![
                Fake::new("claude", true, true),
                Fake::new("codex", true, true),
            ],
            true,
            &|_| None,
        );
        assert_eq!(
            (thinking.using.as_deref(), thinking.fix.as_deref()),
            (Some("claude"), None)
        );
        assert_eq!(
            states(&thinking),
            [("claude", State::Ready), ("codex", State::Ready)]
        );
    }

    #[test]
    fn a_model_that_is_not_signed_in_is_what_to_fix_and_the_next_one_is_used_when_it_works() {
        let thinking = check_with(
            vec![
                Fake::new("claude", true, false),
                Fake::new("codex", true, true),
            ],
            true,
            &|_| None,
        );
        assert_eq!(
            states(&thinking),
            [("claude", State::NotSignedIn), ("codex", State::Ready)]
        );
        assert_eq!(
            (thinking.using.as_deref(), thinking.fix.as_deref()),
            (Some("codex"), None)
        );

        let thinking = check_with(
            vec![
                Fake::new("claude", true, false),
                Fake::new("codex", false, false),
            ],
            true,
            &|_| None,
        );
        assert_eq!(
            (thinking.using, thinking.fix.as_deref()),
            (None, Some("claude"))
        );
    }

    #[test]
    fn nothing_installed_is_its_own_case() {
        let thinking = check_with(
            vec![
                Fake::new("claude", false, false),
                Fake::new("codex", false, false),
            ],
            true,
            &|_| None,
        );
        assert_eq!((thinking.using, thinking.fix), (None, None));
        assert!(thinking
            .options
            .iter()
            .all(|option| option.state == State::NotInstalled
                && option.problem.as_ref().unwrap().code == Code::NotInstalled));
    }

    #[test]
    fn a_plan_at_its_limit_is_found_by_asking_and_not_before() {
        let at_limit = || {
            Fake::asked(
                "claude",
                Err(Problem::busy("Claude Code", "claude").detail("You've hit your limit")),
            )
        };
        let thinking = check_with(vec![at_limit()], true, &|_| None);
        assert_eq!(
            (states(&thinking), thinking.fix.as_deref()),
            (vec![("claude", State::AtLimit)], Some("claude"))
        );
        assert_eq!(
            thinking.options[0]
                .problem
                .as_ref()
                .unwrap()
                .detail
                .as_deref(),
            Some("You've hit your limit")
        );
        // Without asking, signed in is all that can be known.
        assert_eq!(
            check_with(vec![at_limit()], false, &|_| None)
                .using
                .as_deref(),
            Some("claude")
        );
    }

    #[test]
    fn another_trouble_with_the_answer_is_shown_as_it_is() {
        let thinking = check_with(
            vec![Fake::asked(
                "claude",
                Err(Problem::unreachable("Claude Code", "claude")),
            )],
            true,
            &|_| None,
        );
        let option = &thinking.options[0];
        assert_eq!(
            (option.state, option.problem.as_ref().unwrap().code),
            (State::Failed, Code::NoInternet)
        );
        assert_eq!(thinking.fix.as_deref(), Some("claude"));
    }

    #[test]
    fn only_the_model_that_will_be_used_is_asked() {
        let thinking = check_with(
            vec![
                Fake::new("claude", true, true),
                Fake::asked("codex", Err(Problem::busy("Codex", "codex"))),
            ],
            true,
            &|_| None,
        );
        assert_eq!(
            states(&thinking),
            [("claude", State::Ready), ("codex", State::Ready)]
        );
    }

    #[test]
    fn a_simulated_state_replaces_the_real_one() {
        let simulate = |id: &str| (id == "claude").then_some(State::NotSignedIn);
        let thinking = check_with(
            vec![
                Fake::new("claude", true, true),
                Fake::new("codex", false, false),
            ],
            true,
            &simulate,
        );
        assert_eq!(
            (thinking.options[0].state, thinking.fix.as_deref()),
            (State::NotSignedIn, Some("claude"))
        );
        assert_eq!(
            thinking.options[0].problem.as_ref().unwrap().message,
            "claude is installed but not signed in."
        );
    }

    #[test]
    fn the_simulation_is_read_from_the_environment_or_a_file_each_time() {
        let file = crate::process::scratch("simulate").join("claude-state");
        std::env::set_var("CLIPKIT_SIMULATE_SETUPTEST", &file);
        std::fs::write(&file, "not_signed_in\n").unwrap();
        assert_eq!(simulated("setuptest"), Some(State::NotSignedIn));
        std::fs::write(&file, "ready").unwrap();
        assert_eq!(simulated("setuptest"), Some(State::Ready));
        std::env::set_var("CLIPKIT_SIMULATE_SETUPTEST", "at_limit");
        assert_eq!(simulated("setuptest"), Some(State::AtLimit));
        std::env::set_var("CLIPKIT_SIMULATE_SETUPTEST", "nonsense");
        assert_eq!(simulated("setuptest"), None);
        std::env::remove_var("CLIPKIT_SIMULATE_SETUPTEST");
        assert_eq!(simulated("setuptest"), None);
    }

    #[test]
    fn signing_in_is_one_command_with_the_full_path() {
        assert_eq!(
            sign_in_command("claude", Some(Path::new("/Users/me/.local/bin/claude"))).as_deref(),
            Some("/Users/me/.local/bin/claude auth login")
        );
        assert_eq!(
            sign_in_command("codex", Some(Path::new("/opt/home brew/codex"))).as_deref(),
            Some("'/opt/home brew/codex' login")
        );
        assert_eq!(sign_in_command("deepseek", None), None);
    }

    #[test]
    fn the_terminal_window_says_what_it_is_for_and_what_to_do_next() {
        let script = terminal_script("Clipkit: sign in to Claude Code", "/bin/echo hi");
        assert!(script.starts_with("#!/bin/bash\n") && script.contains("\n/bin/echo hi\n"));
        assert!(script.contains("press Check again"));
    }

    #[test]
    fn an_api_service_is_added_without_its_key_in_the_file() {
        with_home("setup-api", || {
            let key_in = std::env::var("CLIPKIT_KEYCHAIN_SERVICE").unwrap_or_default();
            assert!(
                key_in.contains("test"),
                "tests must use their own Keychain service, not the person's"
            );
            add_api_provider("deepseek", Some("deepseek-reasoner"), "sk-test-abc123").unwrap();
            let text = std::fs::read_to_string(paths::home().join("providers.json")).unwrap();
            assert!(text.contains("deepseek-reasoner") && !text.contains("sk-test-abc123"));
            add_api_provider("deepseek", None, "sk-test-abc123").unwrap();
            let entries: Vec<Value> = serde_json::from_str(
                &std::fs::read_to_string(paths::home().join("providers.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0]["model"], "deepseek-chat");
            assert_eq!(
                secrets::find("deepseek", None).as_deref(),
                Some("sk-test-abc123")
            );
            let _ = secrets::remove("deepseek");
            assert_eq!(
                Problem::of(&add_api_provider("nope", None, "k").unwrap_err()).code,
                Code::BadInput
            );
        });
    }

    #[test]
    fn the_library_lists_each_model_with_what_is_downloaded() {
        with_home("setup-library", || {
            let models = library();
            let model = &models[0];
            assert!(!model.installed && model.partial_bytes == 0 && model.bytes.is_none());
            std::fs::create_dir_all(model.path.parent().unwrap()).unwrap();
            std::fs::write(paths::partial(&model.path), vec![0u8; 1234]).unwrap();
            assert_eq!(library()[0].partial_bytes, 1234);
            std::fs::write(&model.path, vec![0u8; 99]).unwrap();
            let done = &library()[0];
            assert_eq!(
                (done.installed, done.bytes, done.partial_bytes),
                (true, Some(99), 0)
            );
        });
    }

    #[test]
    fn an_api_key_typed_in_settings_is_kept_when_the_service_takes_it_and_not_when_it_refuses_it() {
        use crate::model::http::fake::{serve, Reply};
        with_home("save-ai-key", || {
            std::env::set_var("CLIPKIT_SECRET_STORE", "file");
            let ok = json!({"content": [{"type": "text", "text": "{\"ok\": true}"}], "usage": {"input_tokens": 5, "output_tokens": 5}});
            let server = serve(vec![Reply::json("200 OK", ok), Reply::json("401 Unauthorized", json!({"error": {"type": "authentication_error", "message": "invalid x-api-key"}}))]);
            std::env::set_var("CLIPKIT_ANTHROPIC_BASE_URL", &server.url);
            assert!(save_ai_key("nonsense", "k").is_err());
            save_ai_key("anthropic", "sk-ant-good").unwrap();
            let kept = secrets::find("anthropic", None);
            let refused = save_ai_key("anthropic", "sk-ant-bad").unwrap_err();
            let after = secrets::find("anthropic", None);
            std::env::remove_var("CLIPKIT_ANTHROPIC_BASE_URL");
            std::env::remove_var("CLIPKIT_SECRET_STORE");
            assert_eq!(kept.as_deref(), Some("sk-ant-good"));
            assert_eq!(Problem::of(&refused).code, Code::KeyRefused);
            assert_eq!(after, None, "a key the service refused is not kept");
            // The checklist says a key can be typed here for these services and not for Claude Code.
            let thinking = check_thinking(false);
            let typed: Vec<_> = thinking.options.iter().filter(|option| option.key_here).map(|option| option.id.as_str()).collect();
            assert_eq!(typed, ["anthropic", "gemini", "openrouter"]);
        });
    }
}
