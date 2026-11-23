//! The "thinking" step: text in, JSON out, on the model the user already pays for.
//!
//! Every model is a [`ModelProvider`]. The rest of the engine only sees that
//! trait, so a new provider is one new file here (for a terminal program such
//! as Codex) or one entry in the user's `providers.json` (for any service with
//! an OpenAI-style API, such as DeepSeek, OpenRouter or a local Ollama).

pub mod api;
pub mod claude;
pub mod codex;
pub mod schema;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use crate::problem::{Code, Problem};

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
    /// Provider-specific model name; the provider's default when not set.
    pub model: Option<String>,
    pub timeout: Duration,
}

impl Default for AskOptions {
    fn default() -> Self {
        Self { system: None, model: None, timeout: Duration::from_secs(600) }
    }
}

/// Every provider Clipkit knows, in the order it prefers them: the user's
/// subscriptions first, then the API services they have configured.
pub fn providers() -> Vec<Box<dyn ModelProvider>> {
    let mut list: Vec<Box<dyn ModelProvider>> = vec![Box::new(claude::ClaudeCode), Box::new(codex::Codex)];
    list.extend(api::configured().into_iter().map(|provider| Box::new(provider) as Box<dyn ModelProvider>));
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

/// The provider to use: the one chosen in the settings when it is ready, otherwise the first that is ready, or a plain
/// problem when none is.
pub fn default_provider() -> Result<Box<dyn ModelProvider>> {
    let mut first_problem = None;
    for provider in providers_in_order() {
        let status = provider.status();
        if status.ready() {
            return Ok(provider);
        }
        first_problem = first_problem.or(status.problem);
    }
    // The first model's own reason (not installed, not signed in) says what to do better than a general one.
    Err(first_problem.unwrap_or_else(|| Problem::new(Code::NotInstalled, "No language model is ready to use.").fix("Install Claude Code and sign in to it, or set up another model.")).into())
}

/// The id of the first provider that is ready to use.
pub fn first_ready(statuses: &[ProviderStatus]) -> Option<&str> {
    statuses.iter().find(|status| status.ready()).map(|status| status.id.as_str())
}

/// Sends `prompt` and returns a reply that is guaranteed to match `schema`.
///
/// A reply that does not match is sent back once with the reason. A second
/// mismatch is an error, so nothing downstream ever sees malformed data.
pub fn ask_json(provider: &dyn ModelProvider, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
    let mut problem = String::new();
    for attempt in 0..2 {
        let reply = if attempt == 0 {
            provider.ask_json(prompt, schema, options)?
        } else {
            let retry = format!(
                "{prompt}\n\nYour previous reply was rejected: {problem}. \
                 Reply again with JSON that matches the schema exactly."
            );
            provider.ask_json(&retry, schema, options)?
        };
        match schema::check(schema, &reply) {
            Ok(()) => return Ok(reply),
            Err(reason) => problem = reason,
        }
    }
    Err(Problem::bad_reply(provider.label(), provider.id()).detail(format!("two replies did not match what was asked for: {problem}")).into())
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
            Self { replies: Mutex::new(replies), prompts: Mutex::new(Vec::new()) }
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
            ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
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
        assert!(prompts[1].contains("rejected") && prompts[1].contains("line"), "{}", prompts[1]);
    }

    #[test]
    fn two_wrong_replies_are_an_error() {
        let provider = Scripted::new(vec![json!({}), json!({"line": 1.5})]);
        let problem = Problem::of(&ask_json(&provider, "pick", &schema(), &AskOptions::default()).unwrap_err());
        assert_eq!((problem.code, problem.message.as_str()), (crate::problem::Code::BadReply, "Scripted answered with something that could not be read."));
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
        let all = [status("claude", true, false), status("codex", false, false), status("deepseek", true, true)];
        assert_eq!(first_ready(&all), Some("deepseek"));
        assert_eq!(first_ready(&all[..2]), None);
    }
}
