//! Any service with an OpenAI-style chat API, added by the user as settings.
//!
//! One entry in `providers.json` is one provider. DeepSeek, OpenRouter, Groq,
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

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use super::process::run;
use super::{AskOptions, ModelProvider, ProviderStatus};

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

/// Where the user's settings live: `CLIPKIT_CONFIG_DIR` when set, otherwise
/// `~/Library/Application Support/Clipkit`.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CLIPKIT_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/Clipkit")
}

/// The API providers the user has set up. A missing or unreadable file means none.
pub fn configured() -> Vec<ApiProvider> {
    std::fs::read_to_string(config_dir().join("providers.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl ApiProvider {
    /// A model server on this computer, which needs no key.
    fn is_local(&self) -> bool {
        ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|prefix| self.base_url.starts_with(prefix))
    }

    fn key(&self) -> Option<String> {
        if let Some(key) = self.key_env.as_deref().and_then(|name| std::env::var(name).ok()).filter(|key| !key.is_empty()) {
            return Some(key);
        }
        let mut lookup = Command::new("/usr/bin/security");
        lookup.args(["find-generic-password", "-s", "clipkit", "-a", &self.id, "-w"]);
        run(&mut lookup, None, Duration::from_secs(10))
            .ok()
            .filter(|out| out.success)
            .map(|out| out.stdout.trim().to_string())
            .filter(|key| !key.is_empty())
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
        status.signed_in = self.is_local() || self.key().is_some();
        status.version = Some(self.model.clone());
        if !status.signed_in {
            let variable = self.key_env.as_deref().map(|name| format!("Set {name}, or add")).unwrap_or_else(|| "Add".into());
            status.problem = Some(format!(
                "No API key found for {}. {variable} it to the macOS Keychain under service \"clipkit\", account \"{}\".",
                self.label, self.id
            ));
        }
        status
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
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
        let body = json!({
            "model": options.model.as_deref().unwrap_or(&self.model),
            "messages": messages,
            "response_format": {"type": "json_object"},
        });

        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let mut request = ureq::AgentBuilder::new().timeout(options.timeout).build().post(&url);
        if let Some(key) = self.key() {
            request = request.set("Authorization", &format!("Bearer {key}"));
        } else if !self.is_local() {
            bail!("No API key found for {}.", self.label);
        }
        let response: Value = match request.send_json(body) {
            Ok(response) => response.into_json()?,
            Err(ureq::Error::Status(code, response)) => {
                let detail = response.into_string().unwrap_or_default();
                let reason = match code {
                    401 | 403 => "the API key was rejected".to_string(),
                    429 => "the usage limit was reached".to_string(),
                    _ => format!("HTTP {code}: {}", detail.chars().take(200).collect::<String>()),
                };
                bail!("{} refused the request: {reason}.", self.label);
            }
            Err(err) => bail!("Could not reach {}: {err}", self.label),
        };
        let text = response
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("{} sent a reply with no text in it.", self.label))?;
        extract_json(text).ok_or_else(|| anyhow!("{} answered without the JSON that was asked for.", self.label))
    }
}

/// The JSON value in a model's reply, with or without a Markdown code fence around it.
pub fn extract_json(text: &str) -> Option<Value> {
    let text = text.trim();
    let unfenced = text
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .map(|inner| inner.trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim())
        .unwrap_or(text);
    serde_json::from_str(unfenced).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    /// A one-request HTTP server that answers with `status` and `body`, and
    /// hands back the request it received.
    fn serve_once(status: &'static str, body: String) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                request.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut sent = vec![0; length];
            reader.read_exact(&mut sent).unwrap();
            request.push_str(&String::from_utf8_lossy(&sent));
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader.get_mut().write_all(reply.as_bytes()).unwrap();
            request
        });
        (base_url, handle)
    }

    fn provider(base_url: String) -> ApiProvider {
        ApiProvider { id: "test-api".into(), label: "Test API".into(), base_url, model: "test-model".into(), key_env: None }
    }

    #[test]
    fn sends_the_schema_and_reads_the_reply() {
        let body = json!({"choices": [{"message": {"content": "```json\n{\"line\": 2}\n```"}}]}).to_string();
        let (base_url, server) = serve_once("200 OK", body);
        let schema = json!({"type": "object", "properties": {"line": {"type": "integer"}}});
        let options = AskOptions { system: Some("Pick lines.".into()), ..AskOptions::default() };

        let reply = provider(base_url).ask_json("Which line?", &schema, &options).unwrap();
        assert_eq!(reply, json!({"line": 2}));

        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/chat/completions"), "{request}");
        assert!(request.contains("test-model") && request.contains("Pick lines.") && request.contains("json_object"), "{request}");
        assert!(request.contains("Which line?") && request.contains("integer"), "{request}");
    }

    #[test]
    fn explains_a_rejected_key_and_a_usage_limit() {
        for (status, expected) in [("401 Unauthorized", "API key was rejected"), ("429 Too Many Requests", "usage limit")] {
            let (base_url, server) = serve_once(status, "{}".into());
            let err = provider(base_url).ask_json("hi", &json!({}), &AskOptions::default()).unwrap_err().to_string();
            assert!(err.contains("Test API") && err.contains(expected), "{err}");
            server.join().unwrap();
        }
    }

    #[test]
    fn a_local_server_needs_no_key_and_a_remote_one_does() {
        let local = provider("http://localhost:11434/v1".into());
        assert!(local.status().ready());

        let remote = ApiProvider { key_env: Some("CLIPKIT_TEST_KEY_THAT_IS_NOT_SET".into()), ..provider("https://api.example.com/v1".into()) };
        let status = remote.status();
        assert!(!status.ready());
        assert!(status.problem.unwrap().contains("CLIPKIT_TEST_KEY_THAT_IS_NOT_SET"));
    }

    #[test]
    fn reads_json_with_or_without_a_code_fence() {
        assert_eq!(extract_json("{\"a\": 1}"), Some(json!({"a": 1})));
        assert_eq!(extract_json("```json\n{\"a\": 1}\n```"), Some(json!({"a": 1})));
        assert_eq!(extract_json("Here you go: {\"a\": 1}"), None);
    }
}
