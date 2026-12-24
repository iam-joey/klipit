//! Claude Code: the user's own `claude` program, signed in with their own plan.
//!
//! Clipkit never signs anyone in and never reads a credential. It starts the
//! installed program with tools switched off, hands it text, and reads JSON back.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use super::prices::{self, Usage};
use super::{AskOptions, ModelProvider, ProviderStatus, CLAUDE_CHECK_MODEL, CLAUDE_MODELS};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::{find_binary, run, run_stoppable};

const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

const ID: &str = "claude";

pub struct ClaudeCode;

fn not_installed() -> Problem {
    Problem::not_installed("Claude Code", ID).fix("Install Claude Code and sign in to it.")
}

impl ModelProvider for ClaudeCode {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "Claude Code"
    }

    fn status(&self) -> ProviderStatus {
        status(self)
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        ask_json(
            prompt,
            schema,
            options,
            &self
                .model_for(options)
                .unwrap_or_else(|| CLAUDE_MODELS[0].id.to_string()),
        )
    }

    fn check_model(&self) -> Option<String> {
        Some(CLAUDE_CHECK_MODEL.to_string())
    }

    fn sees_pictures(&self) -> bool {
        true
    }
}

fn status(provider: &ClaudeCode) -> ProviderStatus {
    let mut status = ProviderStatus::missing(provider);
    let Some(path) = find_binary("claude") else {
        status.problem = Some(not_installed());
        return status;
    };
    status.installed = true;
    status.version = run(Command::new(&path).arg("--version"), None, STATUS_TIMEOUT)
        .ok()
        .map(|out| out.stdout.trim().to_string())
        .filter(|text| !text.is_empty());

    match run(
        Command::new(&path).args(["auth", "status", "--json"]),
        None,
        STATUS_TIMEOUT,
    ) {
        Ok(out) => {
            let (signed_in, plan) = parse_auth_status(&out.stdout);
            status.signed_in = signed_in;
            status.plan = plan;
            if !signed_in {
                status.problem = Some(
                    Problem::new(
                        Code::NotSignedIn,
                        "Claude Code is installed but not signed in.",
                    )
                    .fix("Run `claude auth login` in a terminal.")
                    .about(ID),
                );
            }
        }
        Err(err) => {
            status.problem = Some(
                Problem::new(Code::Unexpected, "Could not check the Claude Code sign-in.")
                    .about(ID)
                    .detail(err.to_string()),
            )
        }
    }
    status.path = Some(path);
    status
}

/// Reads `claude auth status --json`: whether someone is signed in, and their plan.
pub fn parse_auth_status(json: &str) -> (bool, Option<String>) {
    let Ok(value) = serde_json::from_str::<Value>(json.trim()) else {
        return (false, None);
    };
    let signed_in = value
        .get("loggedIn")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let plan = value
        .get("subscriptionType")
        .and_then(Value::as_str)
        .map(str::to_owned);
    (signed_in, plan)
}

fn ask_json(prompt: &str, schema: &Value, options: &AskOptions, model: &str) -> Result<Value> {
    let path = find_binary(ID).ok_or_else(not_installed)?;
    // An empty folder of Clipkit's own (private to this user), not one in a shared temp folder that someone else could have put
    // a CLAUDE.md or settings in beforehand.
    let workdir = paths::private_dir(&paths::home().join("tmp/model"))?;

    let pictures = !options.images.is_empty();
    let mut command = command(
        &path,
        &workdir,
        schema,
        options.system.as_deref(),
        model,
        pictures,
    );
    // With pictures the request is one message with the pictures in it (still no tools), and the program answers in lines of JSON, the
    // last of which is the result in the shape `--output-format json` prints.
    let message;
    let input = if pictures {
        message = picture_message(prompt, &options.images)?;
        message.as_str()
    } else {
        prompt
    };
    let out = run_stoppable(
        &mut command,
        Some(input),
        options.timeout,
        options.stop.as_ref().map(crate::export::Cancel::flag),
    )
    .map_err(|error| match error.downcast_ref::<Problem>() {
        Some(stopped) if stopped.code == Code::TookTooLong => {
            Problem::took_too_long("Claude Code", ID)
                .detail(&stopped.message)
                .into()
        }
        _ => error.context("Claude Code did not answer"),
    })?;
    let stdout = if pictures {
        std::borrow::Cow::Owned(result_line(&out.stdout))
    } else {
        std::borrow::Cow::Borrowed(out.stdout.as_str())
    };
    log_limit_hints(&stdout);
    // A request costs what it used, whether or not the answer is any good.
    if let Some(usage) = parse_usage(&stdout, model, on_plan()) {
        prices::report_usage(usage);
    }
    // What the program said on its way out explains a failure better than its half-written answer.
    parse_envelope(&stdout).map_err(|error| match out.last_error_line() {
        "" => error,
        reason => Problem::of(&error).detail(reason).into(),
    })
}

/// Claude Code does not say how much of a plan is left, but its envelope may carry a hint about a limit (a key with `limit` in its
/// name, or a 429). Whatever it says is written to the log, and nothing is built on it.
fn log_limit_hints(stdout: &str) {
    let Ok(Value::Object(envelope)) = serde_json::from_str::<Value>(stdout.trim()) else {
        return;
    };
    for (name, value) in envelope
        .iter()
        .filter(|(name, _)| name.to_lowercase().contains("limit"))
    {
        tracing::info!(name, value = %value, "Claude Code sent a limit hint");
    }
    if envelope.get("api_error_status").and_then(Value::as_u64) == Some(429) {
        tracing::warn!("Claude Code reported that a limit was reached (429)");
    }
}

/// What a request used, from the envelope `claude -p --output-format json` prints: its `total_cost_usd` and the tokens in
/// `usage`. `model` is the alias it was asked for, used when the envelope does not say which model did the work (it lists
/// each in `modelUsage`; the one that cost the most is the one named). `None` when the envelope says nothing about use.
pub fn parse_usage(stdout: &str, model: &str, included_in_plan: bool) -> Option<Usage> {
    let envelope: Value = serde_json::from_str(stdout.trim()).ok()?;
    let tokens = |name: &str| {
        envelope
            .pointer(&format!("/usage/{name}"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let cost = envelope.get("total_cost_usd").and_then(Value::as_f64);
    let (input, output) = (tokens("input_tokens"), tokens("output_tokens"));
    if cost.is_none() && input == 0 && output == 0 {
        return None;
    }
    let main_model = envelope
        .get("modelUsage")
        .and_then(Value::as_object)
        .and_then(|used| {
            used.iter()
                .max_by(|a, b| {
                    let spent =
                        |entry: &Value| entry.get("costUSD").and_then(Value::as_f64).unwrap_or(0.0);
                    spent(a.1).total_cmp(&spent(b.1))
                })
                .map(|(name, _)| name.as_str())
        })
        .unwrap_or(model);
    Some(
        Usage {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: tokens("cache_read_input_tokens"),
            cache_write_tokens: tokens("cache_creation_input_tokens"),
            cost_usd: cost,
            included_in_plan,
            ..Usage::default()
        }
        .priced(main_model),
    )
}

/// Whether Claude Code is signed in with a subscription, so that its requests are covered by the plan and not charged. Asked of
/// the program at most every few minutes: it starts a process.
fn on_plan() -> bool {
    use std::sync::Mutex;
    use std::time::Instant;
    static KNOWN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((asked, answer)) = *known {
        if asked.elapsed() < Duration::from_secs(300) {
            return answer;
        }
    }
    let answer = find_binary(ID)
        .and_then(|path| {
            run(
                Command::new(path).args(["auth", "status", "--json"]),
                None,
                STATUS_TIMEOUT,
            )
            .ok()
        })
        .is_some_and(|out| parse_auth_status(&out.stdout).1.is_some());
    *known = Some((Instant::now(), answer));
    answer
}

/// The `claude` command for one request. `--model` is always there, so the program never falls back to the person's
/// own default (which may be the most expensive model they have).
fn command(
    path: &Path,
    workdir: &Path,
    schema: &Value,
    system: Option<&str>,
    model: &str,
    pictures: bool,
) -> Command {
    let mut command = Command::new(path);
    if pictures {
        command.args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ]);
    } else {
        command.args(["-p", "--output-format", "json"]);
    }
    command
        .current_dir(workdir)
        .args(["--model", model])
        .args(["--json-schema", &schema.to_string()])
        // No tools: the model can only answer. A transcript is someone else's
        // words, and nothing in it can make the model act on this computer.
        .args(["--tools", ""])
        .args(["--permission-mode", "dontAsk"])
        .arg("--no-session-persistence")
        // The user's own hooks, plugins and project instructions stay out of it, and so do their MCP servers and skills: a
        // transcript is someone else's words, and nothing the model is talked into asking for may reach a tool.
        .args(["--setting-sources", ""])
        .arg("--strict-mcp-config")
        .arg("--disable-slash-commands")
        // The request is to use the signed-in plan, never a key that happens
        // to be set in the environment.
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN");
    if let Some(system) = system {
        command.args(["--system-prompt", system]);
    }
    command
}

/// Standard base64 of `bytes`.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The one line of input that carries `prompt` with the pictures before it, as `claude -p --input-format stream-json` reads it.
fn picture_message(prompt: &str, images: &[std::path::PathBuf]) -> Result<String> {
    let mut content: Vec<Value> = Vec::new();
    for file in images {
        let bytes = std::fs::read(file).map_err(|error| {
            Problem::new(
                Code::BadFile,
                format!("The picture {} could not be read.", file.display()),
            )
            .detail(error.to_string())
        })?;
        let kind = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            "image/png"
        } else {
            "image/jpeg"
        };
        content.push(serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": kind, "data": base64(&bytes)}}));
    }
    content.push(serde_json::json!({"type": "text", "text": prompt}));
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": content}});
    Ok(format!("{line}\n"))
}

/// The line of `claude -p --output-format stream-json` that is the result (the last of type `result`), or what was printed when none is.
fn result_line(stdout: &str) -> String {
    stdout
        .lines()
        .rev()
        .find(|line| {
            serde_json::from_str::<Value>(line)
                .is_ok_and(|value| value.get("type").and_then(Value::as_str) == Some("result"))
        })
        .unwrap_or(stdout)
        .to_string()
}

/// Pulls the structured answer out of what `claude -p --output-format json` prints.
pub fn parse_envelope(stdout: &str) -> Result<Value> {
    let envelope: Value = serde_json::from_str(stdout.trim()).map_err(|_| bad_reply(stdout))?;
    let text = envelope
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if envelope
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if is_usage_limit(&envelope, text) {
            let resets = limit_reset(text, crate::library::now());
            return Err(Problem::plan_limit("Claude Code", ID, resets.as_deref())
                .detail(text)
                .into());
        }
        if is_overloaded(&envelope, text) {
            return Err(Problem::overloaded("Claude Code", ID).detail(text).into());
        }
        if is_signed_out(&envelope, text) {
            return Err(
                Problem::new(Code::NotSignedIn, "Claude Code is not signed in.")
                    .fix("Sign in to Claude Code, then try again.")
                    .about(ID)
                    .detail(text)
                    .into(),
            );
        }
        let said = if text.is_empty() {
            "no details given"
        } else {
            text
        };
        return Err(Problem::new(
            Code::Refused,
            format!("Claude Code reported an error: {said}"),
        )
        .about(ID)
        .into());
    }
    match envelope.get("structured_output") {
        Some(value) if !value.is_null() => Ok(value.clone()),
        _ => serde_json::from_str(text.trim()).map_err(|_| bad_reply(text).into()),
    }
}

/// Whether Claude Code is turning requests away because the plan's usage
/// limit (or the service's rate limit) is reached, which passes with time.
fn is_usage_limit(envelope: &Value, text: &str) -> bool {
    if envelope.get("api_error_status").and_then(Value::as_u64) == Some(429) {
        return true;
    }
    let text = text.to_lowercase();
    [
        "usage limit",
        "hit your limit",
        "limit reached",
        "rate limit",
        "rate_limit",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

/// Whether the service says it has more work than it can take (a 529, "overloaded").
fn is_overloaded(envelope: &Value, text: &str) -> bool {
    envelope.get("api_error_status").and_then(Value::as_u64) == Some(529)
        || text.to_lowercase().contains("overloaded")
}

/// Whether Claude Code says nobody is signed in (or the sign-in has run out).
fn is_signed_out(envelope: &Value, text: &str) -> bool {
    let text = text.to_lowercase();
    envelope.get("api_error_status").and_then(Value::as_u64) == Some(401)
        || [
            "not logged in",
            "please run /login",
            "invalid api key",
            "authentication_error",
            "oauth token has expired",
        ]
        .iter()
        .any(|phrase| text.contains(phrase))
}

/// When a plan's limit comes back, from what Claude Code said, as the end of "The limit resets …": "at 3pm", or "in about 2 hours"
/// when it gave a Unix time (`…limit reached|1700000000`). `None` when it did not say.
fn limit_reset(text: &str, now: i64) -> Option<String> {
    if let Some(at) = text
        .rsplit('|')
        .next()
        .and_then(|tail| tail.trim().parse::<i64>().ok())
    {
        let secs = at - now;
        return match secs {
            ..=0 => None,
            1..=3599 => Some(format!("in about {} minutes", (secs + 59) / 60)),
            _ => Some(format!("in about {} hours", (secs + 1799) / 3600)),
        };
    }
    let lower = text.to_lowercase();
    let after = &text[lower.find("resets")? + "resets".len()..];
    let when: String = after
        .trim_start()
        .chars()
        .take_while(|c| !matches!(c, '·' | '|' | '\n' | '.'))
        .collect();
    let when = when.trim();
    let when = when.strip_prefix("at ").unwrap_or(when).trim();
    (!when.is_empty() && when.len() <= 40).then(|| format!("at {when}"))
}

fn bad_reply(text: &str) -> Problem {
    Problem::bad_reply("Claude Code", ID).detail(preview(text))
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

    fn model_passed(model: &str) -> Option<String> {
        let command = command(
            Path::new("claude"),
            Path::new("."),
            &json!({}),
            Some("sys"),
            model,
            false,
        );
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let at = args.iter().position(|arg| arg == "--model")?;
        args.get(at + 1).cloned()
    }

    #[test]
    fn a_requests_cost_and_tokens_are_read_from_the_envelope() {
        let envelope = r#"{"type":"result","is_error":false,"result":"","structured_output":{"a":1},
            "total_cost_usd":0.0421,
            "usage":{"input_tokens":3800,"output_tokens":600,"cache_read_input_tokens":12000,"cache_creation_input_tokens":500},
            "modelUsage":{"claude-haiku-5-5":{"costUSD":0.001},"claude-sonnet-5-5":{"costUSD":0.0411}}}"#;
        let usage = parse_usage(envelope, "sonnet", true).unwrap();
        assert_eq!(
            (
                usage.input_tokens,
                usage.output_tokens,
                usage.cache_read_tokens,
                usage.cache_write_tokens
            ),
            (3800, 600, 12000, 500)
        );
        // What the program said it cost is kept, and the model that did most of the work is the one named.
        assert_eq!(usage.cost_usd, Some(0.0421));
        assert_eq!(usage.model.as_deref(), Some("Sonnet 5.5"));
        assert!(usage.included_in_plan);

        // No cost in the envelope: worked out from the price table for the model that was asked for.
        let plain = r#"{"result":"x","usage":{"input_tokens":1000000,"output_tokens":100000}}"#;
        let worked = parse_usage(plain, "haiku", false).unwrap();
        assert!(
            (worked.cost_usd.unwrap() - 0.15).abs() < 1e-9,
            "{:?}",
            worked.cost_usd
        );
        assert!(!worked.included_in_plan);

        // An envelope that says nothing of use, or is not JSON at all.
        assert_eq!(parse_usage(r#"{"result":"x"}"#, "sonnet", false), None);
        assert_eq!(parse_usage("not json", "sonnet", false), None);
    }

    #[test]
    fn base64_pads_and_a_request_with_pictures_has_no_tools_and_one_message_with_the_pictures_first(
    ) {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let folder = crate::process::scratch("claude-pictures");
        let file = folder.join("a.jpg");
        std::fs::write(&file, [0xff, 0xd8, 1, 2, 3]).unwrap();
        let line = picture_message("what is it", &[file]).unwrap();
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
        let value: Value = serde_json::from_str(line.trim()).unwrap();
        let content = value
            .pointer("/message/content")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(content[0]["source"]["media_type"], "image/jpeg");
        assert_eq!(content[1]["text"], "what is it");
        assert!(picture_message("x", &[folder.join("missing.jpg")]).is_err());
        let command = command(
            Path::new("claude"),
            Path::new("."),
            &json!({}),
            None,
            "sonnet",
            true,
        );
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.windows(2).any(|pair| pair == ["--tools", ""])
                && args.contains(&"stream-json".to_string())
        );
        let out = "{\"type\":\"system\"}\n{\"type\":\"result\",\"result\":\"{}\",\"structured_output\":{\"a\":1}}\n";
        assert_eq!(parse_envelope(&result_line(out)).unwrap()["a"], 1);
        // The last result wins, a stream that ends with no result is what was printed (and fails as a reply that cannot be read), and one with no
        // line at all is nothing.
        let twice = "{\"type\":\"result\",\"result\":\"{}\",\"structured_output\":{\"a\":1}}\n{\"type\":\"result\",\"result\":\"{}\",\"structured_output\":{\"a\":2}}\n{\"type\":\"system\"}\n";
        assert_eq!(parse_envelope(&result_line(twice)).unwrap()["a"], 2);
        let cut_off = "{\"type\":\"system\"}\n{\"type\":\"assistant\"}\n";
        assert_eq!(result_line(cut_off), cut_off);
        assert!(parse_envelope(&result_line(cut_off)).is_err());
        assert_eq!(result_line(""), "");
    }

    #[test]
    fn the_model_is_started_with_no_tools_no_prompts_for_permission_and_nothing_of_the_persons_setup(
    ) {
        let command = command(
            Path::new("claude"),
            Path::new("."),
            &json!({}),
            Some("sys"),
            "sonnet",
            false,
        );
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let value_of = |flag: &str| {
            args.iter()
                .position(|arg| arg == flag)
                .and_then(|at| args.get(at + 1))
                .cloned()
        };
        assert_eq!(value_of("--tools").as_deref(), Some(""), "{args:?}");
        assert_eq!(value_of("--permission-mode").as_deref(), Some("dontAsk"));
        assert_eq!(value_of("--setting-sources").as_deref(), Some(""));
        for flag in [
            "-p",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--disable-slash-commands",
        ] {
            assert!(
                args.iter().any(|arg| arg == flag),
                "{flag} is missing: {args:?}"
            );
        }
        assert!(
            !args.iter().any(|arg| arg.contains("bypass")
                || arg.contains("dangerously")
                || arg == "--allowedTools"
                || arg == "--allow-dangerously-skip-permissions"),
            "{args:?}"
        );
        // The prompt (a transcript, someone else's words) is never an argument: it is typed to the program.
        assert!(args.iter().all(|arg| !arg.contains("TRANSCRIPT")));
    }

    #[test]
    fn every_choice_reaches_the_command_as_its_full_id() {
        for choice in CLAUDE_MODELS {
            assert_eq!(model_passed(choice.id).as_deref(), Some(choice.id));
            assert!(choice.id.starts_with("claude-"), "{}", choice.id);
        }
    }

    #[test]
    fn the_connection_test_uses_the_cheapest_model_and_a_request_that_names_a_model_wins() {
        let provider = ClaudeCode;
        assert_eq!(provider.check_model().as_deref(), Some("claude-haiku-5-5"));
        let asked = AskOptions {
            model: Some("opus".into()),
            ..AskOptions::default()
        };
        assert_eq!(provider.model_for(&asked).as_deref(), Some("opus"));
    }

    #[test]
    fn reads_sign_in_and_plan() {
        assert_eq!(
            parse_auth_status(r#"{"loggedIn":true,"subscriptionType":"max"}"#),
            (true, Some("max".into()))
        );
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
        let stdout = r#"{"is_error":true,"result":"Prompt is too long"}"#;
        let err = parse_envelope(stdout).unwrap_err().to_string();
        assert!(err.contains("Prompt is too long"), "{err}");
    }

    #[test]
    fn a_usage_limit_is_busy_not_a_refusal() {
        for stdout in [
            r#"{"is_error":true,"result":"Claude AI usage limit reached|1700000000"}"#,
            r#"{"is_error":true,"result":"You've hit your limit · resets 3pm"}"#,
            r#"{"is_error":true,"api_error_status":429,"result":"Too many"}"#,
        ] {
            let problem = Problem::of(&parse_envelope(stdout).unwrap_err());
            assert_eq!(
                (problem.code, problem.subject.as_deref()),
                (Code::Busy, Some("claude")),
                "{stdout}"
            );
            assert!(problem.detail.is_some());
        }
        let said = |stdout: &str| Problem::of(&parse_envelope(stdout).unwrap_err());
        let plain = said(r#"{"is_error":true,"result":"You've hit your limit · resets 3pm"}"#);
        assert_eq!(
            plain.message,
            "Your Claude Code plan has hit its usage limit."
        );
        assert!(plain.fix.unwrap().contains("resets at 3pm"));
        assert!(
            said(r#"{"is_error":true,"api_error_status":429,"result":"Too many"}"#)
                .fix
                .unwrap()
                .contains("within hours")
        );
    }

    #[test]
    fn says_when_the_limit_comes_back_when_it_can_be_told() {
        assert_eq!(
            limit_reset("Claude AI usage limit reached|1700007200", 1_700_000_000).as_deref(),
            Some("in about 2 hours")
        );
        assert_eq!(
            limit_reset("limit reached|1700001000", 1_700_000_000).as_deref(),
            Some("in about 17 minutes")
        );
        assert_eq!(limit_reset("limit reached|1699999000", 1_700_000_000), None);
        assert_eq!(
            limit_reset("You've hit your limit · resets 3pm (Europe/London)", 0).as_deref(),
            Some("at 3pm (Europe/London)")
        );
        assert_eq!(
            limit_reset("You've hit your limit · resets at 11:30am", 0).as_deref(),
            Some("at 11:30am")
        );
        assert_eq!(limit_reset("Too many requests", 0), None);
    }

    #[test]
    fn overloaded_and_signed_out_are_told_apart_from_a_refusal() {
        let said = |stdout: &str| Problem::of(&parse_envelope(stdout).unwrap_err());
        let busy = said(r#"{"is_error":true,"api_error_status":529,"result":"Overloaded"}"#);
        assert_eq!(
            (busy.code, busy.message.as_str()),
            (Code::ServiceDown, "Claude Code is overloaded right now.")
        );
        for stdout in [
            r#"{"is_error":true,"result":"Invalid API key · Please run /login"}"#,
            r#"{"is_error":true,"api_error_status":401,"result":"x"}"#,
        ] {
            assert_eq!(said(stdout).code, Code::NotSignedIn, "{stdout}");
        }
        assert_eq!(
            Problem::of(
                &parse_envelope(r#"{"is_error":true,"result":"Something else"}"#).unwrap_err()
            )
            .code,
            Code::Refused
        );
    }

    #[test]
    fn rejects_plain_prose() {
        assert!(
            parse_envelope(r#"{"is_error":false,"result":"Sure! Here are the clips."}"#).is_err()
        );
        assert!(parse_envelope("command not found").is_err());
    }
}
