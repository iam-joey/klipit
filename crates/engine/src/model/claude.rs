//! Claude Code: the user's own `claude` program, signed in with their own plan.
//!
//! Clipkit never signs anyone in and never reads a credential. It starts the
//! installed program with tools switched off, hands it text, and reads JSON back.

use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use super::process::{find_binary, run};
use super::{AskOptions, ModelProvider, ProviderStatus};

const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

pub struct ClaudeCode;

impl ModelProvider for ClaudeCode {
    fn id(&self) -> &str {
        "claude"
    }

    fn label(&self) -> &str {
        "Claude Code"
    }

    fn status(&self) -> ProviderStatus {
        status(self)
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        ask_json(prompt, schema, options)
    }
}

fn status(provider: &ClaudeCode) -> ProviderStatus {
    let mut status = ProviderStatus::missing(provider);
    let Some(path) = find_binary("claude") else {
        status.problem = Some("Claude Code is not installed.".into());
        return status;
    };
    status.installed = true;
    status.version = run(Command::new(&path).arg("--version"), None, STATUS_TIMEOUT)
        .ok()
        .map(|out| out.stdout.trim().to_string())
        .filter(|text| !text.is_empty());

    match run(Command::new(&path).args(["auth", "status", "--json"]), None, STATUS_TIMEOUT) {
        Ok(out) => {
            let (signed_in, plan) = parse_auth_status(&out.stdout);
            status.signed_in = signed_in;
            status.plan = plan;
            if !signed_in {
                status.problem = Some("Claude Code is installed but not signed in. Run `claude auth login` in a terminal.".into());
            }
        }
        Err(err) => status.problem = Some(format!("Could not check the Claude Code sign-in: {err}")),
    }
    status.path = Some(path);
    status
}

/// Reads `claude auth status --json`: whether someone is signed in, and their plan.
pub fn parse_auth_status(json: &str) -> (bool, Option<String>) {
    let Ok(value) = serde_json::from_str::<Value>(json.trim()) else {
        return (false, None);
    };
    let signed_in = value.get("loggedIn").and_then(Value::as_bool).unwrap_or(false);
    let plan = value.get("subscriptionType").and_then(Value::as_str).map(str::to_owned);
    (signed_in, plan)
}

fn ask_json(prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
    let path = find_binary("claude").ok_or_else(|| anyhow!("Claude Code is not installed."))?;
    let workdir = std::env::temp_dir().join("clipkit-model");
    std::fs::create_dir_all(&workdir)?;

    let mut command = Command::new(path);
    command
        .current_dir(&workdir)
        .args(["-p", "--output-format", "json"])
        .args(["--json-schema", &schema.to_string()])
        // No tools: the model can only answer. A transcript is someone else's
        // words, and nothing in it can make the model act on this computer.
        .args(["--tools", ""])
        .args(["--permission-mode", "dontAsk"])
        .arg("--no-session-persistence")
        // The user's own hooks, plugins and project instructions stay out of it.
        .args(["--setting-sources", ""])
        // The request is to use the signed-in plan, never a key that happens
        // to be set in the environment.
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN");
    if let Some(system) = &options.system {
        command.args(["--system-prompt", system]);
    }
    if let Some(model) = &options.model {
        command.args(["--model", model]);
    }

    let out = run(&mut command, Some(prompt), options.timeout).context("Claude Code did not answer")?;
    parse_envelope(&out.stdout).map_err(|err| {
        let stderr = out.stderr.trim();
        if stderr.is_empty() {
            err
        } else {
            err.context(stderr.lines().last().unwrap_or_default().to_string())
        }
    })
}

/// Pulls the structured answer out of what `claude -p --output-format json` prints.
pub fn parse_envelope(stdout: &str) -> Result<Value> {
    let envelope: Value = serde_json::from_str(stdout.trim())
        .map_err(|_| anyhow!("Claude Code printed something that is not JSON: {}", preview(stdout)))?;
    let text = envelope.get("result").and_then(Value::as_str).unwrap_or_default();
    if envelope.get("is_error").and_then(Value::as_bool).unwrap_or(false) {
        bail!("Claude Code reported an error: {}", if text.is_empty() { "no details given" } else { text });
    }
    match envelope.get("structured_output") {
        Some(value) if !value.is_null() => Ok(value.clone()),
        _ => serde_json::from_str(text.trim())
            .map_err(|_| anyhow!("Claude Code answered without the JSON that was asked for: {}", preview(text))),
    }
}

fn preview(text: &str) -> String {
    let text = text.trim();
    let cut: String = text.chars().take(200).collect();
    if cut.len() < text.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_sign_in_and_plan() {
        assert_eq!(parse_auth_status(r#"{"loggedIn":true,"subscriptionType":"max"}"#), (true, Some("max".into())));
        assert_eq!(parse_auth_status(r#"{"loggedIn":false}"#), (false, None));
        assert_eq!(parse_auth_status("not json"), (false, None));
    }

    #[test]
    fn returns_the_structured_answer() {
        let stdout = r#"{"is_error":false,"result":"done","structured_output":{"line":2}}"#;
        assert_eq!(parse_envelope(stdout).unwrap(), json!({"line": 2}));
    }

    #[test]
    fn falls_back_to_json_in_the_result_text() {
        let stdout = r#"{"is_error":false,"result":"{\"line\":3}"}"#;
        assert_eq!(parse_envelope(stdout).unwrap(), json!({"line": 3}));
    }

    #[test]
    fn reports_the_models_error_message() {
        let stdout = r#"{"is_error":true,"result":"You've hit your usage limit"}"#;
        let err = parse_envelope(stdout).unwrap_err().to_string();
        assert!(err.contains("usage limit"), "{err}");
    }

    #[test]
    fn rejects_plain_prose() {
        assert!(parse_envelope(r#"{"is_error":false,"result":"Sure! Here are the clips."}"#).is_err());
        assert!(parse_envelope("command not found").is_err());
    }
}
