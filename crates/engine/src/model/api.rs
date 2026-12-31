//! Any service with an OpenAI-style chat API, added by the user as settings.
//!
//! One entry in `providers.json`, in Clipkit's home folder, is one provider. DeepSeek, OpenRouter, Groq,
//! OpenAI and a local Ollama or LM Studio all work this way, with no new code:
//!
//! ```json
//! [{"id": "deepseek", "label": "DeepSeek", "base_url": "https://api.deepseek.com/v1",
//!   "model": "deepseek-chat", "key_env": "DEEPSEEK_API_KEY"}]
//! ```
//!
//! The key is never written to that file. It is read from the environment
//! variable named by `key_env`, or from the macOS Keychain (service `clipkit`,
//! account = the provider's id).

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::prices::{self, Usage};
use super::{privacy, AskOptions, ModelProvider, ProviderStatus};
use crate::problem::Problem;
use crate::{paths, secrets};

#[derive(Debug, Clone, Deserialize)]
pub struct ApiProvider {
    pub id: String,
    pub label: String,
    /// Up to and including the version part, for example `https://api.deepseek.com/v1`.
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub key_env: Option<String>,
}

/// The API providers the user has set up. A missing or unreadable file means none.
pub fn configured() -> Vec<ApiProvider> {
    let mut list: Vec<ApiProvider> = paths::read_json(&paths::home().join("providers.json")).unwrap_or_default();
    for provider in list.iter_mut().filter(|provider| privacy::is_openrouter(&provider.id, &provider.base_url)) {
        privacy::replace_earlier_default(&mut provider.model);
    }
    list
}

impl ApiProvider {
    /// A model server on this computer, which needs no key.
    fn is_local(&self) -> bool {
        crate::download::is_this_computer(&self.base_url)
    }

    fn key(&self) -> Option<String> {
        secrets::find(&self.id, self.key_env.as_deref())
    }

    /// The key is only ever sent over https, or to a server on this computer: a hand-written `http://` address on the internet
    /// would put it on the wire for anyone to read.
    fn is_secure(&self) -> bool {
        self.base_url.starts_with("https://") || self.is_local()
    }

    fn not_secure(&self) -> Problem {
        Problem::new(
            crate::problem::Code::BadInput,
            format!(
                "{} is set up with an address that is not secure (https).",
                self.label
            ),
        )
        .fix("Change its base_url in providers.json to an https:// address.")
        .about(&self.id)
    }

    /// These services are set up by hand, so the fix says where a key goes.
    fn no_key(&self) -> Problem {
        let variable = self
            .key_env
            .as_deref()
            .map(|name| format!("Set {name}, or add"))
            .unwrap_or_else(|| "Add".into());
        Problem::no_key(&self.label, &self.id).fix(format!(
            "{variable} the key to the Mac's Keychain under service \"{}\", account \"{}\".",
            secrets::service(),
            self.id
        ))
    }

    fn bad_reply(&self) -> Problem {
        Problem::bad_reply(&self.label, &self.id)
    }
}

impl ModelProvider for ApiProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn status(&self) -> ProviderStatus {
        let mut status = ProviderStatus::missing(self);
        status.installed = true;
        status.signed_in = self.is_secure() && (self.is_local() || self.key().is_some());
        status.version = Some(self.chosen_model().unwrap_or_else(|| self.model.clone()));
        if !self.is_secure() {
            status.problem = Some(self.not_secure());
        } else if !status.signed_in {
            status.problem = Some(self.no_key());
        }
        status
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        if !self.is_secure() {
            return Err(self.not_secure().into());
        }
        // "JSON mode" is the structured-output feature nearly every OpenAI-style
        // service has; the schema itself goes in the prompt and the caller checks it.
        let user = format!(
            "{prompt}\n\nReply with one JSON object and nothing else. It must match this JSON schema:\n{schema}"
        );
        let mut messages = Vec::new();
        if let Some(system) = &options.system {
            messages.push(json!({"role": "system", "content": system}));
        }
        messages.push(json!({"role": "user", "content": user}));
        let model = self
            .model_for(options)
            .unwrap_or_else(|| self.model.clone());
        let mut body = json!({
            "model": &model,
            "messages": messages,
            "response_format": {"type": "json_object"},
        });
        // An OpenRouter set up by hand is held to the same rules as the built-in one.
        if privacy::is_openrouter(&self.id, &self.base_url) {
            privacy::openrouter(&mut body);
        }

        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let mut request = ureq::AgentBuilder::new()
            .timeout(options.timeout)
            .build()
            .post(&url);
        if let Some(key) = self.key() {
            request = request.set("Authorization", &format!("Bearer {key}"));
        } else if !self.is_local() {
            return Err(self.no_key().into());
        }
        // Services with an OpenAI-style API put their reason under "error.message".
        let response: Value = request
            .send_json(body)
            .map_err(|error| {
                Problem::from_request(&self.label, &self.id, error, |body| {
                    body.pointer("/error/message").and_then(Value::as_str)
                })
            })?
            .into_json()
            .map_err(|_| self.bad_reply())?;
        if let Some(usage) = parse_usage(&response, &model) {
            prices::report_usage(usage);
        }
        let text = response
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| self.bad_reply())?;
        extract_json(text).ok_or_else(|| self.bad_reply().into())
    }
}

/// What a request used, from the `usage` of an OpenAI-style reply. Priced from the price table when the model is in it (a
/// Claude model through OpenRouter, say); otherwise the cost is not known.
fn parse_usage(response: &Value, model: &str) -> Option<Usage> {
    let used = response.get("usage")?;
    let count = |pointer: &str| used.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
    let cached = count("/prompt_tokens_details/cached_tokens");
    Some(
        Usage {
            input_tokens: count("/prompt_tokens").saturating_sub(cached),
            output_tokens: count("/completion_tokens"),
            cache_read_tokens: cached,
            ..Usage::default()
        }
        .priced(model),
    )
}

/// A picture file for a request: its media type and its bytes in base64.
pub fn read_picture(file: &std::path::Path) -> Result<(&'static str, String)> {
    let bytes = std::fs::read(file).map_err(|error| {
        Problem::new(crate::problem::Code::BadFile, format!("The picture {} could not be read.", file.display())).detail(error.to_string())
    })?;
    let kind = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" } else { "image/jpeg" };
    Ok((kind, super::claude::base64(&bytes)))
}

/// The JSON value in a model's reply, with or without a Markdown code fence around it.
pub fn extract_json(text: &str) -> Option<Value> {
    let text = text.trim();
    let unfenced = text
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .map(|inner| {
            inner
                .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                .trim()
        })
        .unwrap_or(text);
    serde_json::from_str(unfenced).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::problem::Code;
    use std::thread;

    /// A one-request API server that answers with `status` and `body`, and
    /// hands back the request it received.
    fn serve_once(status: &'static str, body: String) -> (String, thread::JoinHandle<String>) {
        let (address, server) =
            crate::process::serve_once(move |_| crate::process::json_reply(status, &body));
        (format!("{address}/v1"), server)
    }

    fn provider(base_url: String) -> ApiProvider {
        ApiProvider {
            id: "test-api".into(),
            label: "Test API".into(),
            base_url,
            model: "test-model".into(),
            key_env: None,
        }
    }

    #[test]
    fn what_a_reply_says_it_used_is_priced_when_the_model_has_a_price() {
        let reply = json!({"usage": {"prompt_tokens": 1_000_000, "completion_tokens": 100_000,
            "prompt_tokens_details": {"cached_tokens": 200_000}}});
        let known = parse_usage(&reply, "anthropic/claude-sonnet-5-5").unwrap();
        assert_eq!(
            (
                known.input_tokens,
                known.output_tokens,
                known.cache_read_tokens
            ),
            (800_000, 100_000, 200_000)
        );
        // 0.8M in at $2, 0.1M out at $10, 0.2M cached at $0.10.
        assert!((known.cost_usd.unwrap() - (1.6 + 1.0 + 0.02)).abs() < 1e-9);
        let unknown = parse_usage(&reply, "deepseek-chat").unwrap();
        assert_eq!(
            (unknown.cost_usd, unknown.model.as_deref()),
            (None, Some("deepseek-chat"))
        );
        assert_eq!(parse_usage(&json!({"choices": []}), "x"), None);
    }

    #[test]
    fn sends_the_schema_and_reads_the_reply() {
        let body = json!({"choices": [{"message": {"content": "```json\n{\"line\": 2}\n```"}}]})
            .to_string();
        let (base_url, server) = serve_once("200 OK", body);
        let schema = json!({"type": "object", "properties": {"line": {"type": "integer"}}});
        let options = AskOptions {
            system: Some("Pick lines.".into()),
            ..AskOptions::default()
        };

        let reply = provider(base_url)
            .ask_json("Which line?", &schema, &options)
            .unwrap();
        assert_eq!(reply, json!({"line": 2}));

        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /v1/chat/completions"),
            "{request}"
        );
        assert!(
            request.contains("test-model")
                && request.contains("Pick lines.")
                && request.contains("json_object"),
            "{request}"
        );
        assert!(
            request.contains("Which line?") && request.contains("integer"),
            "{request}"
        );
    }

    #[test]
    fn an_openrouter_set_up_by_hand_is_asked_to_keep_nothing_either() {
        // A home, a Keychain service and a key of the test's own: the developer's real key is never read.
        crate::process::with_home("api-openrouter", || {
            std::env::set_var("CLIPKIT_OPENROUTER_API_KEY", "sk-or-fake");
            let body = json!({"choices": [{"message": {"content": "{}"}}]}).to_string();
            for (id, asked) in [("openrouter", true), ("test-api", false)] {
                let (base_url, server) = serve_once("200 OK", body.clone());
                ApiProvider { id: id.into(), ..provider(base_url) }.ask_json("x", &json!({}), &AskOptions::default()).unwrap();
                let request = server.join().unwrap();
                assert_eq!(request.contains("\"provider\":{\"data_collection\":\"deny\""), asked, "{request}");
                assert_eq!(request.contains("Bearer sk-or-fake"), asked, "{request}");
            }
            std::env::remove_var("CLIPKIT_OPENROUTER_API_KEY");
        });
    }

    #[test]
    fn an_openrouter_saved_with_the_earlier_default_is_read_with_the_one_of_now() {
        crate::process::with_home("api-earlier-default", || {
            let entry = |id: &str, url: &str| json!({"id": id, "label": id, "base_url": url, "model": "openai/gpt-4o"});
            let saved = json!([entry("openrouter", "https://openrouter.ai/api/v1"), entry("other", "https://example.com/v1")]);
            crate::paths::write_atomic(&crate::paths::home().join("providers.json"), &saved.to_string()).unwrap();
            let typed = json!({"thinking_models": {"openrouter": "openai/gpt-4o", "other": "openai/gpt-4o"}});
            crate::paths::write_atomic(&crate::paths::home().join("settings.json"), &typed.to_string()).unwrap();
            let models: Vec<String> = configured().into_iter().map(|provider| provider.model).collect();
            assert_eq!(models, ["anthropic/claude-sonnet-5.5", "openai/gpt-4o"]);
            let typed = crate::settings::load().thinking_models;
            assert_eq!((typed["openrouter"].as_str(), typed["other"].as_str()), ("anthropic/claude-sonnet-5.5", "openai/gpt-4o"));
        });
    }

    #[test]
    fn the_model_typed_in_settings_replaces_the_one_in_providers_json() {
        crate::process::with_home("api-model", || {
            let body = json!({"choices": [{"message": {"content": "{}"}}]}).to_string();
            for (typed, expected) in [(None, "test-model"), (Some("my-own-model"), "my-own-model")]
            {
                let saved = typed
                    .map(|model| [("test-api".to_string(), model.to_string())].into())
                    .unwrap_or_default();
                crate::settings::save(&crate::settings::Settings {
                    thinking_models: saved,
                    ..Default::default()
                })
                .unwrap();
                let (base_url, server) = serve_once("200 OK", body.clone());
                provider(base_url)
                    .ask_json("hi", &json!({}), &AskOptions::default())
                    .unwrap();
                assert!(server
                    .join()
                    .unwrap()
                    .contains(&format!("\"model\":\"{expected}\"")));
            }
        });
    }

    #[test]
    fn explains_a_rejected_key_and_a_usage_limit() {
        for (status, code, expected) in [
            (
                "401 Unauthorized",
                Code::KeyRefused,
                "Test API did not accept the key.",
            ),
            (
                "429 Too Many Requests",
                Code::Busy,
                "Test API is not taking more requests right now.",
            ),
        ] {
            let (base_url, server) = serve_once(status, "{}".into());
            let problem = Problem::of(
                &provider(base_url)
                    .ask_json("hi", &json!({}), &AskOptions::default())
                    .unwrap_err(),
            );
            assert_eq!((problem.code, problem.message.as_str()), (code, expected));
            server.join().unwrap();
        }
    }

    #[test]
    fn a_key_is_never_sent_to_an_address_that_is_not_https_unless_it_is_on_this_computer() {
        for base in [
            "http://api.example.com/v1",
            "ftp://x/v1",
            "api.example.com/v1",
            "http://localhost.evil.com/v1",
            "http://127.0.0.1.evil.com/v1",
        ] {
            let provider = ApiProvider {
                key_env: Some("PATH".into()),
                ..provider(base.into())
            };
            let problem = Problem::of(
                &provider
                    .ask_json("hi", &json!({}), &AskOptions::default())
                    .unwrap_err(),
            );
            assert_eq!(problem.code, crate::problem::Code::BadInput, "{base}");
            assert!(!provider.status().ready(), "{base}");
        }
        assert!(provider("https://api.example.com/v1".into()).is_secure());
        assert!(provider("http://localhost:11434/v1".into()).is_secure());
    }

    #[test]
    fn a_local_server_needs_no_key_and_a_remote_one_does() {
        let local = provider("http://localhost:11434/v1".into());
        assert!(local.status().ready());

        let remote = ApiProvider {
            key_env: Some("CLIPKIT_TEST_KEY_THAT_IS_NOT_SET".into()),
            ..provider("https://api.example.com/v1".into())
        };
        let status = remote.status();
        assert!(!status.ready());
        let problem = status.problem.unwrap();
        assert_eq!(problem.code, Code::NoKey);
        assert!(problem
            .to_string()
            .contains("CLIPKIT_TEST_KEY_THAT_IS_NOT_SET"));
    }

    #[test]
    fn reads_json_with_or_without_a_code_fence() {
        assert_eq!(extract_json("{\"a\": 1}"), Some(json!({"a": 1})));
        assert_eq!(
            extract_json("```json\n{\"a\": 1}\n```"),
            Some(json!({"a": 1}))
        );
        assert_eq!(extract_json("Here you go: {\"a\": 1}"), None);
    }
}
