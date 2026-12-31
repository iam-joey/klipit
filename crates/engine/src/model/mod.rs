//! The "thinking" step: text in, JSON out, on the model the user already pays for.
//!
//! Every model is a [`ModelProvider`]. The rest of the engine only sees that
//! trait, so a new provider is one new file here (for a terminal program such
//! as Codex) or one entry in the user's `providers.json` (for any service with
//! an OpenAI-style API, such as DeepSeek, OpenRouter or a local Ollama).

pub mod anthropic;
pub mod api;
pub mod cache;
pub mod claude;
pub mod codex;
pub mod compat;
pub mod fake;
pub mod gemini;
pub mod heuristic;
pub mod http;
pub mod openrouter;
pub mod prices;
pub mod privacy;
pub mod schema;
pub mod tiers;
pub mod turn;
pub mod untrusted;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use crate::problem::{Code, Problem};

/// The jobs a model can be picked for (see [`ModelChoice::jobs`]).
pub const PICK: &str = "pick";
pub const CHAT: &str = "chat";
pub const VISION: &str = "vision";

/// The providers that are used with an API key (the key is typed in Settings, or in Clipkit Cloud set by the operator).
pub const KEYED: [&str; 3] = [anthropic::ID, gemini::ID, openrouter::ID];

/// One model a person can pick for a provider. `id` is exactly what is passed to the program's `--model`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ModelChoice {
    pub id: &'static str,
    pub label: &'static str,
    /// One line on what it is good for and what it costs.
    pub note: &'static str,
    /// What it costs through the API (see [`prices`]); `None` when that is not known.
    pub price: Option<&'static prices::Price>,
    /// An earlier model, kept for anyone who wants it: Settings lists it only after "Show older models".
    pub older: bool,
    /// What it costs relative to the others: `$`, `$$` or `$$$`; empty for a model that is paid for by a plan.
    pub cost: &'static str,
    /// What it is a good choice for: [`PICK`] (finding clips), [`CHAT`] (the chat editor), [`VISION`] (looking at pictures).
    pub jobs: &'static [&'static str],
}

/// A Claude model, by its price entry (which has its full id and name).
const fn claude(price: &'static prices::Price, note: &'static str, older: bool) -> ModelChoice {
    ModelChoice {
        id: price.id,
        label: price.label,
        note,
        price: Some(price),
        older,
        cost: "",
        jobs: &[PICK, CHAT, VISION],
    }
}

const OLDER: &str =
    "An older model. The current ones are better or cheaper, unless you need this one.";

/// Claude Code's models, by the full ids `claude --model` takes (the short names `sonnet`, `haiku`, `opus` and `fable` that an
/// older version saved still work: see [`prices::full_id`]). The current models come first and the first is the default.
pub const CLAUDE_MODELS: [ModelChoice; 13] = [
    claude(
        &prices::SONNET_5_5,
        "Good at picking clips and light on your plan. Recommended.",
        false,
    ),
    claude(
        &prices::HAIKU_5_5,
        "Fastest and lightest on your plan; picks can be a little rougher.",
        false,
    ),
    claude(
        &prices::OPUS_5_5,
        "The strongest, but it uses your plan fastest.",
        false,
    ),
    claude(
        &prices::FABLE_5_2,
        "The most capable and the most expensive: it uses your plan fastest of all.",
        false,
    ),
    claude(&prices::FABLE_5_1, OLDER, true),
    claude(&prices::FABLE_5, OLDER, true),
    claude(&prices::OPUS_5, OLDER, true),
    claude(&prices::OPUS_4_8, OLDER, true),
    claude(&prices::OPUS_4_7, OLDER, true),
    claude(&prices::OPUS_4_6, OLDER, true),
    claude(&prices::SONNET_5, OLDER, true),
    claude(&prices::SONNET_4_6, OLDER, true),
    claude(&prices::HAIKU_4_5, OLDER, true),
];

/// What the connection test in Setup asks: the cheapest, since the answer is only "ok".
pub const CLAUDE_CHECK_MODEL: &str = prices::HAIKU_5_5.id;

/// Codex's models, from OpenAI's Codex models page. The empty id is "whatever Codex itself would use", for which no
/// `--model` is passed. The first is the default.
pub const CODEX_MODELS: [ModelChoice; 3] = [
    ModelChoice {
        id: "",
        label: "Codex default",
        note: "Whatever your Codex is set to use.",
        price: None,
        older: false,
        cost: "",
        jobs: &[PICK],
    },
    ModelChoice {
        id: "gpt-6-luna",
        label: "GPT-6 Luna",
        note: "OpenAI's most efficient model: the lightest on your plan.",
        price: None,
        older: false,
        cost: "",
        jobs: &[PICK],
    },
    ModelChoice {
        id: "gpt-6.2-sol",
        label: "GPT-6.2 Sol",
        note: "Everyday work; costs more of your plan than Luna.",
        price: None,
        older: false,
        cost: "",
        jobs: &[PICK],
    },
];

/// A model name as it is kept: Claude Code's short names (`sonnet`) become the full id of the current model of the family;
/// anything else is as it was.
pub fn normalize<'a>(provider_id: &str, model: &'a str) -> &'a str {
    if provider_id == "claude" {
        prices::full_id(model)
    } else {
        model
    }
}

/// The models a person can pick between for a provider. Empty for a service set up by hand, whose model is typed.
pub fn model_choices(provider_id: &str) -> &'static [ModelChoice] {
    match provider_id {
        "claude" => &CLAUDE_MODELS,
        "codex" => &CODEX_MODELS,
        // A service of the same name set up by hand in `providers.json` keeps its own, typed, model.
        id if KEYED.contains(&id) && api::configured().iter().any(|provider| provider.id == id) => &[],
        anthropic::ID => &anthropic::MODELS,
        gemini::ID => &gemini::MODELS,
        openrouter::ID => openrouter::offered(),
        _ => &[],
    }
}

/// The model to use on `provider_id` given what is saved in the settings, or `None` for the provider's own choice.
/// Claude Code is never left to its own: a missing or unknown choice is Sonnet, so the app never quietly runs the
/// most expensive model the person happens to have set as their default.
pub fn chosen(provider_id: &str, saved: &BTreeMap<String, String>) -> Option<String> {
    let saved = saved
        .get(provider_id)
        .map(|id| normalize(provider_id, id))
        .filter(|id| !id.is_empty());
    let allowed = model_choices(provider_id);
    let known =
        saved.filter(|id| allowed.is_empty() || allowed.iter().any(|choice| choice.id == *id));
    match (provider_id, known) {
        (_, Some(id)) => Some(id.to_string()),
        ("claude", None) => Some(CLAUDE_MODELS[0].id.to_string()),
        // A service that is paid for by the token always has a model of its own picked from a short list: the first.
        (id, None) if KEYED.contains(&id) && !allowed.is_empty() => Some(allowed[0].id.to_string()),
        _ => None,
    }
}

/// The name to show for `model` on `provider_id`.
pub fn model_label(provider_id: &str, model: &str) -> String {
    let model = normalize(provider_id, model);
    model_choices(provider_id)
        .iter()
        .find(|choice| choice.id == model)
        .map_or(model, |choice| choice.label)
        .to_string()
}

/// `Sync` so that several requests can be in flight on one provider at once.
pub trait ModelProvider: Sync {
    /// Short stable name used in settings and on the command line.
    fn id(&self) -> &str;
    /// Name shown to the user.
    fn label(&self) -> &str;
    /// Whether it can be used right now, and if not, what to tell the user.
    fn status(&self) -> ProviderStatus;
    /// One request, one reply. The reply should be JSON matching `schema`;
    /// [`ask_json`] checks that and asks again when it is not.
    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value>;

    /// Whether a request can carry pictures (`AskOptions::images`). Only Claude Code does.
    fn sees_pictures(&self) -> bool {
        false
    }

    /// The model the person chose for this provider in the settings (see [`chosen`]).
    fn chosen_model(&self) -> Option<String> {
        chosen(self.id(), &crate::settings::load().thinking_models)
    }

    /// The model to use for one request: the one asked for, else the person's choice.
    fn model_for(&self, options: &AskOptions) -> Option<String> {
        options.model.clone().or_else(|| self.chosen_model())
    }

    /// The model for Setup's tiny connection test: the cheapest this provider has.
    fn check_model(&self) -> Option<String> {
        self.chosen_model()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderStatus {
    pub id: String,
    pub label: String,
    pub installed: bool,
    pub signed_in: bool,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub plan: Option<String>,
    /// Why it cannot be used, when it cannot.
    pub problem: Option<Problem>,
}

impl ProviderStatus {
    pub(crate) fn missing(provider: &dyn ModelProvider) -> Self {
        Self {
            id: provider.id().to_string(),
            label: provider.label().to_string(),
            installed: false,
            signed_in: false,
            path: None,
            version: None,
            plan: None,
            problem: None,
        }
    }

    pub fn ready(&self) -> bool {
        self.installed && self.signed_in
    }
}

#[derive(Debug, Clone)]
pub struct AskOptions {
    /// Replaces the provider's default system prompt.
    pub system: Option<String>,
    /// Provider-specific model name; when not set, the one chosen in the settings.
    pub model: Option<String>,
    /// How hard the model is to think ("low", "medium", "high"). Only OpenRouter is told; its own default when not set.
    pub effort: Option<String>,
    pub timeout: Duration,
    /// JPEG or PNG files the model is shown with the request (only for a provider that [`ModelProvider::sees_pictures`]; the others
    /// are never given any). Nothing else about the request changes: no tools, no files read by the model.
    pub images: Vec<PathBuf>,
    /// The switch of the job the request is made for: a request to a program on this Mac (Claude Code, Codex) is stopped when it is set,
    /// and none is started once it is.
    pub stop: Option<crate::export::Cancel>,
    /// The longest answer asked for, thinking included; [`compat::MOST_TOKENS`] when not set. Only a service that charges by the
    /// token is told, and the job's spending ceiling counts by it.
    pub most_tokens: Option<u32>,
}

impl Default for AskOptions {
    fn default() -> Self {
        Self {
            system: None,
            model: None,
            effort: None,
            timeout: Duration::from_secs(600),
            images: Vec::new(),
            stop: None,
            most_tokens: None,
        }
    }
}

/// The built-in services that are used with a key (Anthropic, Gemini, OpenRouter), by id.
pub fn keyed(id: &str) -> Option<Box<dyn ModelProvider>> {
    match id {
        anthropic::ID => Some(Box::new(anthropic::Anthropic)),
        gemini::ID => Some(Box::new(gemini::provider())),
        openrouter::ID => Some(Box::new(openrouter::provider())),
        _ => None,
    }
}

/// A provider that can hold a conversation with tools (the chat editor's loop), when `id` is one.
pub fn chatter(id: &str) -> Option<Box<dyn turn::Chatter>> {
    match id {
        anthropic::ID => Some(Box::new(anthropic::Anthropic)),
        gemini::ID => Some(Box::new(gemini::provider())),
        openrouter::ID => Some(Box::new(openrouter::provider())),
        _ => None,
    }
}

/// Every provider Clipkit knows, in the order it prefers them: the user's
/// subscriptions first, then the API services they have configured, then the
/// built-in ones that take a key.
///
/// In Clipkit Cloud there is no Claude Code, Codex or `providers.json`: only the built-in keyed services, and only the ones whose key the
/// operator has set.
pub fn providers() -> Vec<Box<dyn ModelProvider>> {
    let mut list: Vec<Box<dyn ModelProvider>> = Vec::new();
    // Only for the browser tests: never on unless CLIPKIT_FAKE_PICKER is set.
    if fake::enabled() {
        list.push(Box::new(fake::FakePicker));
    }
    if crate::mode::is_cloud() {
        list.extend(KEYED.iter().filter_map(|id| keyed(id)).filter(|provider| provider.status().ready()));
    } else {
        list.push(Box::new(claude::ClaudeCode));
        list.push(Box::new(codex::Codex));
        let configured = api::configured();
        let by_hand: Vec<String> = configured.iter().map(|provider| provider.id.clone()).collect();
        list.extend(configured.into_iter().map(|provider| Box::new(provider) as Box<dyn ModelProvider>));
        // A service set up by hand under the same name is the person's own and wins.
        list.extend(KEYED.iter().filter(|id| !by_hand.iter().any(|name| name == *id)).filter_map(|id| keyed(id)));
    }
    // Last, so that any real model that is ready wins, and only when it was asked for (see `heuristic`).
    if heuristic::enabled() {
        list.push(Box::new(heuristic::Offline));
    }
    list
}

/// Every provider, the one chosen in the settings first.
pub fn providers_in_order() -> Vec<Box<dyn ModelProvider>> {
    let mut all = providers();
    let chosen = crate::settings::load().thinking_model;
    if let Some(at) = chosen.and_then(|id| all.iter().position(|provider| provider.id() == id)) {
        let first = all.remove(at);
        all.insert(0, first);
    }
    all
}

thread_local! {
    /// Whether this thread is working offline: only on what is saved, never asking a model (see [`offline`]).
    static OFFLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many times this thread asked for a model while it was offline, for a test that says a path never does.
    #[cfg(test)]
    pub(crate) static ASKED_OFFLINE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a thread is allowed: the offline state it was in, to be handed to the threads it starts (`Offline::enter`), which are not offline unless they are told so.
#[derive(Clone, Copy)]
pub struct Offline(bool);

/// Puts the thread back as it was when it is dropped.
pub struct OfflineGuard(bool);

impl Drop for OfflineGuard {
    fn drop(&mut self) {
        OFFLINE.with(|offline| offline.set(self.0));
    }
}

impl Offline {
    /// How this thread is now, to be taken before a thread is started and entered inside it.
    pub fn current() -> Self {
        Self(OFFLINE.with(std::cell::Cell::get))
    }

    pub fn enter(self) -> OfflineGuard {
        OFFLINE.with(|offline| OfflineGuard(offline.replace(self.0)))
    }
}

/// From now until the guard is dropped, this thread (and any thread started from it that is handed [`Offline::current`]) is offline: [`default_provider`] says no.
/// A look changed on clips already made uses only what is saved, and never a model.
pub fn offline() -> OfflineGuard {
    Offline(true).enter()
}

/// The provider to use: the one chosen in the settings when it is ready, otherwise the first that is ready, or a plain
/// problem when none is.
pub fn default_provider() -> Result<Box<dyn ModelProvider>> {
    if OFFLINE.with(std::cell::Cell::get) {
        #[cfg(test)]
        ASKED_OFFLINE.with(|asked| asked.set(asked.get() + 1));
        return Err(Problem::new(Code::Unexpected, "A model was asked for while only what is saved should be used.").fix("Send a report from Settings.").into());
    }
    let mut first_problem = None;
    for provider in providers_in_order() {
        let status = provider.status();
        if status.ready() {
            return Ok(provider);
        }
        first_problem = first_problem.or(status.problem);
    }
    // The first model's own reason (not installed, not signed in) says what to do better than a general one.
    Err(first_problem
        .unwrap_or_else(|| {
            Problem::new(Code::NotInstalled, "No language model is ready to use.")
                .fix("Install Claude Code and sign in to it, or set up another model.")
        })
        .into())
}

/// The id of the first provider that is ready to use.
pub fn first_ready(statuses: &[ProviderStatus]) -> Option<&str> {
    statuses
        .iter()
        .find(|status| status.ready())
        .map(|status| status.id.as_str())
}

/// Sends `prompt` and returns a reply that is guaranteed to match `schema`.
///
/// A reply that does not match is sent back once with the reason. A second
/// mismatch is an error, so nothing downstream ever sees malformed data.
pub fn ask_json(
    provider: &dyn ModelProvider,
    prompt: &str,
    schema: &Value,
    options: &AskOptions,
) -> Result<Value> {
    let mut problem = String::new();
    for attempt in 0..2 {
        if let Some(stop) = &options.stop {
            stop.check()?;
        }
        let reply = if attempt == 0 {
            ask_logged(provider, prompt, schema, options, attempt)?
        } else {
            let retry = format!(
                "{prompt}\n\nYour previous reply was rejected: {problem}. \
                 Reply again with JSON that matches the schema exactly."
            );
            ask_logged(provider, &retry, schema, options, attempt)?
        };
        match schema::check(schema, &reply) {
            Ok(()) => return Ok(reply),
            Err(reason) => problem = reason,
        }
    }
    Err(Problem::bad_reply(provider.label(), provider.id())
        .detail(format!(
            "two replies did not match what was asked for: {problem}"
        ))
        .into())
}

/// One request to a provider, with a line in the log: which provider and model, how long it took and how big the question
/// was. Never the question or the answer (a transcript is in them), and no token counts: none of the providers report them.
fn ask_logged(
    provider: &dyn ModelProvider,
    prompt: &str,
    schema: &Value,
    options: &AskOptions,
    attempt: usize,
) -> Result<Value> {
    let began = std::time::Instant::now();
    let model = provider
        .model_for(options)
        .filter(|model| !model.is_empty());
    prices::reset_usage();
    let reply = provider.ask_json(prompt, schema, options);
    // What it used, if the provider said: tokens, and what they cost at API prices.
    let used = prices::last_usage().unwrap_or_default();
    let (cost, priced_as, in_plan) = (used.cost_usd, used.model.as_deref(), used.included_in_plan);
    let (id, secs) = (provider.id(), crate::logging::secs(began.elapsed()));
    let prompt_chars = prompt.chars().count();
    match &reply {
        Ok(_) => tracing::info!(
            provider = id,
            model,
            attempt,
            secs,
            prompt_chars,
            input_tokens = used.input_tokens,
            output_tokens = used.output_tokens,
            cache_read_tokens = used.cache_read_tokens,
            cache_write_tokens = used.cache_write_tokens,
            cost_usd = cost,
            priced_as,
            in_plan,
            "model call answered"
        ),
        Err(error) => tracing::warn!(
            provider = id,
            model,
            attempt,
            secs,
            prompt_chars,
            input_tokens = used.input_tokens,
            output_tokens = used.output_tokens,
            cost_usd = cost,
            "model call failed: {error:#}"
        ),
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// Replies with canned values, in order, and records the prompts it was sent.
    struct Scripted {
        replies: Mutex<Vec<Value>>,
        prompts: Mutex<Vec<String>>,
    }

    impl Scripted {
        fn new(replies: Vec<Value>) -> Self {
            Self {
                replies: Mutex::new(replies),
                prompts: Mutex::new(Vec::new()),
            }
        }
    }

    impl ModelProvider for Scripted {
        fn id(&self) -> &str {
            "scripted"
        }
        fn label(&self) -> &str {
            "Scripted"
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus {
                installed: true,
                signed_in: true,
                ..ProviderStatus::missing(self)
            }
        }
        fn ask_json(&self, prompt: &str, _schema: &Value, _options: &AskOptions) -> Result<Value> {
            self.prompts.lock().unwrap().push(prompt.to_string());
            Ok(self.replies.lock().unwrap().remove(0))
        }
    }

    fn schema() -> Value {
        json!({"type": "object", "properties": {"line": {"type": "integer"}}, "required": ["line"]})
    }

    #[test]
    fn a_request_for_a_job_that_was_stopped_is_not_made() {
        let provider = Scripted::new(vec![json!({"line": 1}), json!({"line": 2})]);
        let stop = crate::export::Cancel::default();
        let options = AskOptions { stop: Some(stop.clone()), ..AskOptions::default() };
        assert_eq!(ask_json(&provider, "first", &schema(), &options).unwrap(), json!({"line": 1}));
        stop.cancel();
        let error = ask_json(&provider, "second", &schema(), &options).unwrap_err();
        assert!(Problem::is_cancelled(&error), "{error:#}");
        assert_eq!(*provider.prompts.lock().unwrap(), ["first"], "nothing was sent after the stop");
    }

    #[test]
    fn claude_code_is_never_left_to_its_own_model_and_the_default_is_sonnet() {
        let saved = |provider: &str, model: &str| {
            BTreeMap::from([(provider.to_string(), model.to_string())])
        };
        assert_eq!(
            chosen("claude", &BTreeMap::new()).as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(
            chosen("claude", &saved("claude", "")).as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(
            chosen("claude", &saved("claude", "gpt-6")).as_deref(),
            Some("claude-sonnet-5-5"),
            "an unknown choice is not passed on"
        );
        for choice in CLAUDE_MODELS {
            assert_eq!(
                chosen("claude", &saved("claude", choice.id)).as_deref(),
                Some(choice.id)
            );
        }
        // Codex and a service set up by hand keep their own unless one is chosen.
        assert_eq!(chosen("codex", &BTreeMap::new()), None);
        assert_eq!(
            chosen("codex", &saved("codex", "gpt-6-luna")).as_deref(),
            Some("gpt-6-luna")
        );
        assert_eq!(chosen("deepseek", &BTreeMap::new()), None);
        assert_eq!(
            chosen("deepseek", &saved("deepseek", "any-name")).as_deref(),
            Some("any-name")
        );
        assert_eq!(model_label("claude", "opus"), "Opus 5.5");
        assert_eq!(model_label("claude", "claude-opus-4-6"), "Opus 4.6");
        assert_eq!(model_label("deepseek", "any-name"), "any-name");
    }

    #[test]
    fn the_claude_models_are_the_current_four_first_then_the_older_nine_each_with_its_price() {
        let ids: Vec<_> = CLAUDE_MODELS.iter().map(|choice| choice.id).collect();
        assert_eq!(
            ids,
            [
                "claude-sonnet-5-5",
                "claude-haiku-5-5",
                "claude-opus-5-5",
                "claude-fable-5-2",
                "claude-fable-5-1",
                "claude-fable-5",
                "claude-opus-5",
                "claude-opus-4-8",
                "claude-opus-4-7",
                "claude-opus-4-6",
                "claude-sonnet-5",
                "claude-sonnet-4-6",
                "claude-haiku-4-5",
            ]
        );
        let older: Vec<_> = CLAUDE_MODELS.iter().map(|choice| choice.older).collect();
        assert_eq!(
            older,
            [[false; 4].as_slice(), [true; 9].as_slice()].concat()
        );
        assert!(CLAUDE_MODELS
            .iter()
            .all(|choice| choice.price.is_some_and(|price| price.id == choice.id)));
        // The default is the first; the connection test is on the cheapest.
        assert_eq!(CLAUDE_MODELS[0].id, "claude-sonnet-5-5");
        assert_eq!(CLAUDE_CHECK_MODEL, "claude-haiku-5-5");
        let cheapest = CLAUDE_MODELS
            .iter()
            .filter_map(|choice| choice.price)
            .min_by(|a, b| (a.input + a.output).total_cmp(&(b.input + b.output)))
            .unwrap();
        assert_eq!(cheapest.id, CLAUDE_CHECK_MODEL);
        // Codex's prices are not known.
        assert!(CODEX_MODELS
            .iter()
            .all(|choice| choice.price.is_none() && !choice.older));
    }

    #[test]
    fn a_short_name_in_the_saved_settings_still_chooses_the_current_model_of_its_family() {
        let saved = |model: &str| BTreeMap::from([("claude".to_string(), model.to_string())]);
        assert_eq!(
            chosen("claude", &saved("opus")).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            chosen("claude", &saved("haiku")).as_deref(),
            Some("claude-haiku-5-5")
        );
        assert_eq!(
            chosen("claude", &saved("sonnet")).as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(normalize("codex", "sonnet"), "sonnet");
    }

    #[test]
    fn a_matching_reply_is_returned_without_a_second_request() {
        let provider = Scripted::new(vec![json!({"line": 2})]);
        let reply = ask_json(&provider, "pick", &schema(), &AskOptions::default()).unwrap();
        assert_eq!(reply, json!({"line": 2}));
        assert_eq!(provider.prompts.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_wrong_reply_is_sent_back_once_with_the_reason() {
        let provider = Scripted::new(vec![json!({"line": "two"}), json!({"line": 2})]);
        let reply = ask_json(&provider, "pick", &schema(), &AskOptions::default()).unwrap();
        assert_eq!(reply, json!({"line": 2}));
        let prompts = provider.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 2);
        assert!(
            prompts[1].contains("rejected") && prompts[1].contains("line"),
            "{}",
            prompts[1]
        );
    }

    #[test]
    fn two_wrong_replies_are_an_error() {
        let provider = Scripted::new(vec![json!({}), json!({"line": 1.5})]);
        let problem = Problem::of(
            &ask_json(&provider, "pick", &schema(), &AskOptions::default()).unwrap_err(),
        );
        assert_eq!(
            (problem.code, problem.message.as_str()),
            (
                crate::problem::Code::BadReply,
                "Scripted answered with something that could not be read."
            )
        );
        assert!(problem.detail.unwrap().contains("line"));
    }

    #[test]
    fn the_first_ready_provider_is_preferred() {
        let status = |id: &str, installed: bool, signed_in: bool| ProviderStatus {
            id: id.into(),
            label: id.into(),
            installed,
            signed_in,
            path: None,
            version: None,
            plan: None,
            problem: None,
        };
        let all = [
            status("claude", true, false),
            status("codex", false, false),
            status("deepseek", true, true),
        ];
        assert_eq!(first_ready(&all), Some("deepseek"));
        assert_eq!(first_ready(&all[..2]), None);
    }

    #[test]
    fn in_the_cloud_only_the_api_providers_whose_key_is_set_are_listed_and_a_clip_search_runs_on_them() {
        crate::process::with_home("cloud-providers", || {
            let reply = |line: i64| {
                http::fake::Reply::json("200 OK", json!({"content": [{"type": "text", "text": format!("{{\"line\": {line}}}")}], "usage": {"input_tokens": 100, "output_tokens": 20}}))
            };
            let server = http::fake::serve(vec![reply(7)]);
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_ANTHROPIC_BASE_URL", &server.url);
            // Nothing set: nothing to ask, and no Claude Code or Codex to fall back on.
            let none: Vec<String> = providers().iter().map(|provider| provider.id().to_string()).collect();
            let problem = default_provider().err().map(|error| Problem::of(&error));
            std::env::set_var("CLIPKIT_ANTHROPIC_API_KEY", "sk-ant-fake");
            let some: Vec<String> = providers().iter().map(|provider| provider.id().to_string()).collect();
            prices::reset_usage();
            let answer = default_provider().and_then(|provider| ask_json(provider.as_ref(), "pick", &schema(), &AskOptions::default()));
            let used = prices::last_usage();
            for name in ["CLIPKIT_MODE", "CLIPKIT_ANTHROPIC_BASE_URL", "CLIPKIT_ANTHROPIC_API_KEY"] {
                std::env::remove_var(name);
            }
            assert_eq!(none, Vec::<String>::new());
            assert!(problem.is_some());
            assert_eq!(some, ["anthropic"]);
            assert_eq!(answer.unwrap(), json!({"line": 7}));
            assert!(used.unwrap().cost_usd.unwrap() > 0.0, "the request reported what it cost");
        });
    }

    #[test]
    fn on_a_persons_own_computer_the_api_providers_come_after_claude_code_and_codex_and_a_hand_made_entry_wins() {
        crate::process::with_home("local-providers", || {
            let ids = |all: Vec<Box<dyn ModelProvider>>| all.iter().map(|provider| provider.id().to_string()).collect::<Vec<_>>();
            assert_eq!(ids(providers()), ["claude", "codex", "anthropic", "gemini", "openrouter"]);
            crate::paths::write_atomic(&crate::paths::home().join("providers.json"), r#"[{"id": "openrouter", "label": "My OpenRouter", "base_url": "https://openrouter.ai/api/v1", "model": "x"}]"#).unwrap();
            assert_eq!(ids(providers()), ["claude", "codex", "openrouter", "anthropic", "gemini"]);
            // Its model is still the one typed in, not the built-in list's.
            assert!(model_choices("openrouter").is_empty());
            assert_eq!(chosen("openrouter", &BTreeMap::new()), None);
            assert_eq!(model_choices("anthropic").len(), 3);
        });
    }

    #[test]
    fn every_api_model_has_a_cost_mark_a_job_and_a_price_the_default_is_the_first_and_checks_use_a_cheap_one() {
        for provider in KEYED {
            let choices = model_choices(provider);
            assert!(!choices.is_empty(), "{provider}");
            assert_eq!(chosen(provider, &BTreeMap::new()).as_deref(), Some(choices[0].id), "{provider}");
            for choice in choices {
                assert!(["$", "$$", "$$$"].contains(&choice.cost) && !choice.jobs.is_empty() && !choice.note.is_empty(), "{choice:?}");
                assert!(choice.jobs.iter().all(|job| [PICK, CHAT, VISION].contains(job)));
            }
            assert!(choices[0].jobs.contains(&PICK) && choices[0].jobs.contains(&CHAT), "{provider}'s default does the main jobs");
        }
        assert_eq!(anthropic::MODELS[0].id, "claude-sonnet-5-5");
        assert_eq!(anthropic::Anthropic.check_model().as_deref(), Some("claude-haiku-5-5"));
        assert!(anthropic::MODELS.iter().all(|choice| choice.price.is_some_and(|price| price.id == choice.id)));
        assert!(gemini::MODELS.iter().all(|choice| choice.price.is_some_and(|price| price.id == choice.id)));
    }
}
