//! Codex: the user's own `codex` program, signed in with their own ChatGPT plan.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;

use super::prices::{self, Usage};
use super::{AskOptions, ModelProvider, ProviderStatus};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::{find_binary, run, run_stoppable};

const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

pub const ID: &str = "codex";

pub struct Codex;

fn not_installed() -> Problem {
    Problem::not_installed("Codex", ID).fix("Install Codex and sign in to it.")
}

impl ModelProvider for Codex {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "Codex"
    }

    fn status(&self) -> ProviderStatus {
        status(self)
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        ask_json(
            prompt,
            schema,
            options,
            self.model_for(options).filter(|model| !model.is_empty()),
        )
    }
}

fn status(provider: &Codex) -> ProviderStatus {
    let mut status = ProviderStatus::missing(provider);
    let Some(path) = find_binary("codex") else {
        status.problem = Some(not_installed());
        return status;
    };
    status.installed = true;
    status.version = run(Command::new(&path).arg("--version"), None, STATUS_TIMEOUT)
        .ok()
        .map(|out| out.stdout.trim().to_string())
        .filter(|text| !text.is_empty());
    match run(
        Command::new(&path).args(["login", "status"]),
        None,
        STATUS_TIMEOUT,
    ) {
        Ok(out) => {
            status.signed_in = out.success;
            if !out.success {
                status.problem = Some(
                    Problem::new(Code::NotSignedIn, "Codex is installed but not signed in.")
                        .fix("Run `codex login` in a terminal.")
                        .about(ID),
                );
            }
        }
        Err(err) => {
            status.problem = Some(
                Problem::new(Code::Unexpected, "Could not check the Codex sign-in.")
                    .about(ID)
                    .detail(err.to_string()),
            )
        }
    }
    status.path = Some(path);
    status
}

fn ask_json(
    prompt: &str,
    schema: &Value,
    options: &AskOptions,
    model: Option<String>,
) -> Result<Value> {
    let path = find_binary(ID).ok_or_else(not_installed)?;
    paths::in_scratch_dir("codex", |workdir| {
        let schema_path = workdir.join("schema.json");
        let answer_path = workdir.join("answer.json");
        std::fs::write(&schema_path, schema.to_string())?;

        let prompt = match &options.system {
            Some(system) => format!("{system}\n\n{prompt}"),
            None => prompt.to_string(),
        };
        // A reply that cannot be read is asked for once more before giving up: Codex now and then answers with nothing or with prose.
        let mut problem = None;
        for _ in 0..2 {
            let _ = std::fs::remove_file(&answer_path);
            let mut command = command(&path, workdir, &schema_path, &answer_path, model.as_deref());
            let out = run_stoppable(
                &mut command,
                Some(&prompt),
                options.timeout,
                options.stop.as_ref().map(crate::export::Cancel::flag),
            )
            .context("Codex did not answer")?;
            // Codex's own price is not known here, so only the tokens are kept, and only when it says them in JSON.
            if let Some(usage) = parse_usage(&format!("{}\n{}", out.stdout, out.stderr)) {
                prices::report_usage(usage);
            }
            let answer = std::fs::read_to_string(&answer_path).unwrap_or_default();
            if let Some(value) = read_answer(&answer) {
                return Ok(value);
            }
            // A used-up plan leaves an empty answer: asking again cannot help, so the person is told when it comes back.
            if let Some(problem) = plan_limit(&format!("{}\n{}", out.stdout, out.stderr)) {
                return Err(problem.into());
            }
            let said = if answer.trim().is_empty() {
                format!(
                    "empty reply ({}): {}",
                    if out.success { "finished" } else { "failed" },
                    out.last_error_line()
                )
            } else {
                preview(&answer)
            };
            tracing::warn!(said = %said, "Codex answered with something that could not be read");
            problem = Some(Problem::bad_reply("Codex", ID).detail(said));
        }
        Err(problem.expect("asked at least once").into())
    })
}

/// The problem to show when Codex says the ChatGPT plan's usage limit is reached ("You've hit your usage limit. … try again
/// at 3:01 PM."), with when it comes back when Codex said. `None` for any other output.
fn plan_limit(output: &str) -> Option<Problem> {
    let lower = output.to_lowercase();
    if !(lower.contains("usage limit") || lower.contains("rate limit")) {
        return None;
    }
    let when = lower
        .find("try again at ")
        .map(|at| {
            let rest = &output[at + "try again at ".len()..];
            rest.lines()
                .next()
                .unwrap_or_default()
                .trim()
                .trim_end_matches('.')
                .to_string()
        })
        .filter(|when| !when.is_empty() && when.len() <= 40);
    let fix = match &when {
        Some(when) => format!("It comes back at {when}. Press Try again then, or choose Claude Code as the AI in Settings to go on now."),
        None => "Wait for it to reset (usually a few hours), or choose Claude Code as the AI in Settings to go on now.".to_string(),
    };
    let detail = output
        .lines()
        .rev()
        .find(|line| line.to_lowercase().contains("limit"))
        .unwrap_or_default()
        .trim()
        .to_string();
    Some(
        Problem::plan_limit(
            "Codex",
            ID,
            when.map(|when| format!("at {when}")).as_deref(),
        )
        .fix(fix)
        .detail(detail),
    )
}

/// The JSON in Codex's last message: the message itself, or the object inside a ```json fence or around other words.
fn read_answer(answer: &str) -> Option<Value> {
    let text = answer.trim();
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Some(value);
    }
    let (start, end) = (text.find('{')?, text.rfind('}')?);
    (start < end)
        .then(|| serde_json::from_str::<Value>(&text[start..=end]).ok())
        .flatten()
        .filter(Value::is_object)
}

fn preview(text: &str) -> String {
    let text = text.trim();
    let cut: String = text.chars().take(300).collect();
    if cut.len() < text.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

/// The tokens a request used, when `codex` printed them as JSON (a line with a `usage` object, as its `--json` events have). The
/// cost is left empty: Codex's prices are not known. `None` when nothing says.
pub fn parse_usage(output: &str) -> Option<Usage> {
    output.lines().rev().find_map(|line| {
        let event: Value = serde_json::from_str(line.trim()).ok()?;
        let used = event.get("usage").or_else(|| event.pointer("/msg/usage"))?;
        let count = |name: &str| used.get(name).and_then(Value::as_u64).unwrap_or(0);
        let (input, output) = (count("input_tokens"), count("output_tokens"));
        let cached = count("cached_input_tokens");
        (input > 0 || output > 0).then(|| Usage {
            // Codex counts the cached tokens in its input; ours are the new ones, with the cached ones counted apart.
            input_tokens: input.saturating_sub(cached),
            output_tokens: output,
            cache_read_tokens: cached,
            ..Usage::default()
        })
    })
}

/// The `codex` command for one request. With no model, Codex uses its own.
fn command(
    path: &Path,
    workdir: &Path,
    schema_path: &Path,
    answer_path: &Path,
    model: Option<&str>,
) -> Command {
    let mut command = Command::new(path);
    command
        .current_dir(workdir)
        .arg("exec")
        .args(["--ephemeral", "--skip-git-repo-check"])
        // Read-only sandbox: the model can answer but cannot change anything.
        .args(["-s", "read-only"])
        .args(["--config", "features.hooks=false"])
        .arg("--output-schema")
        .arg(schema_path)
        .arg("--output-last-message")
        .arg(answer_path)
        .env_remove("OPENAI_API_KEY");
    if let Some(model) = model {
        command.args(["--model", model]);
    }
    command.arg("-"); // the prompt comes on stdin
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CODEX_MODELS;

    fn args(model: Option<&str>) -> Vec<String> {
        command(
            Path::new("codex"),
            Path::new("."),
            Path::new("s.json"),
            Path::new("a.json"),
            model,
        )
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
    }

    #[test]
    fn a_used_up_plan_says_when_it_comes_back() {
        let printed = "user\nhi\nERROR: You\u{2019}ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro), visit https://chatgpt.com/settings/usage to purchase more credits or try again at 3:01 PM.\n";
        let problem = plan_limit(printed).unwrap();
        assert!(problem.message.contains("usage limit"));
        assert!(problem.fix.as_deref().unwrap().contains("3:01 PM"));
        assert!(plan_limit("ERROR: You have hit your usage limit.")
            .unwrap()
            .fix
            .as_deref()
            .unwrap()
            .contains("Claude Code"));
        assert!(plan_limit("all fine").is_none());
    }

    #[test]
    fn an_answer_in_a_fence_or_with_words_around_it_is_still_read() {
        assert_eq!(
            read_answer("{\"clips\":[]}"),
            Some(serde_json::json!({"clips": []}))
        );
        assert_eq!(
            read_answer("```json\n{\"clips\":[]}\n```"),
            Some(serde_json::json!({"clips": []}))
        );
        assert_eq!(
            read_answer("Here you go: {\"clips\":[1]} done"),
            Some(serde_json::json!({"clips": [1]}))
        );
        assert_eq!(read_answer(""), None);
        assert_eq!(read_answer("I could not find any clips."), None);
    }

    #[test]
    fn tokens_are_taken_from_json_when_codex_prints_them_and_the_cost_is_left_unknown() {
        let printed = "starting\n{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":900,\"cached_input_tokens\":300,\"output_tokens\":120}}\n";
        let usage = parse_usage(printed).unwrap();
        assert_eq!(
            (
                usage.input_tokens,
                usage.cache_read_tokens,
                usage.output_tokens
            ),
            (600, 300, 120)
        );
        assert_eq!(usage.cost_usd, None);
        assert_eq!(parse_usage("tokens used\n1,234\nnothing in json"), None);
    }

    #[test]
    fn a_chosen_model_reaches_the_command_and_the_default_passes_none() {
        for choice in CODEX_MODELS.iter().filter(|choice| !choice.id.is_empty()) {
            let args = args(Some(choice.id));
            let at = args
                .iter()
                .position(|arg| arg == "--model")
                .expect("--model");
            assert_eq!(args[at + 1], choice.id);
            assert_eq!(args.last().map(String::as_str), Some("-"));
        }
        assert!(!args(None).iter().any(|arg| arg == "--model"));
        assert_eq!(
            CODEX_MODELS[0].id, "",
            "the first choice is Codex's own default"
        );
    }
}
