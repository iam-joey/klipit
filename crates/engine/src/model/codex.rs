//! Codex: the user's own `codex` program, signed in with their own ChatGPT plan.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use super::process::{find_binary, run};
use super::{AskOptions, ModelProvider, ProviderStatus};

const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

pub struct Codex;

impl ModelProvider for Codex {
    fn id(&self) -> &str {
        "codex"
    }

    fn label(&self) -> &str {
        "Codex"
    }

    fn status(&self) -> ProviderStatus {
        status(self)
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        ask_json(prompt, schema, options)
    }
}

fn status(provider: &Codex) -> ProviderStatus {
    let mut status = ProviderStatus::missing(provider);
    let Some(path) = find_binary("codex") else {
        status.problem = Some("Codex is not installed.".into());
        return status;
    };
    status.installed = true;
    status.version = run(Command::new(&path).arg("--version"), None, STATUS_TIMEOUT)
        .ok()
        .map(|out| out.stdout.trim().to_string())
        .filter(|text| !text.is_empty());
    match run(Command::new(&path).args(["login", "status"]), None, STATUS_TIMEOUT) {
        Ok(out) => {
            status.signed_in = out.success;
            if !out.success {
                status.problem = Some("Codex is installed but not signed in. Run `codex login` in a terminal.".into());
            }
        }
        Err(err) => status.problem = Some(format!("Could not check the Codex sign-in: {err}")),
    }
    status.path = Some(path);
    status
}

fn ask_json(prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
    let path = find_binary("codex").ok_or_else(|| anyhow!("Codex is not installed."))?;
    let workdir = scratch_dir()?;
    let schema_path = workdir.join("schema.json");
    let answer_path = workdir.join("answer.json");
    std::fs::write(&schema_path, schema.to_string())?;

    let prompt = match &options.system {
        Some(system) => format!("{system}\n\n{prompt}"),
        None => prompt.to_string(),
    };
    let mut command = Command::new(path);
    command
        .current_dir(&workdir)
        .arg("exec")
        .args(["--ephemeral", "--skip-git-repo-check"])
        // Read-only sandbox: the model can answer but cannot change anything.
        .args(["-s", "read-only"])
        .args(["--config", "features.hooks=false"])
        .arg("--output-schema")
        .arg(&schema_path)
        .arg("--output-last-message")
        .arg(&answer_path)
        .env_remove("OPENAI_API_KEY");
    if let Some(model) = &options.model {
        command.args(["--model", model]);
    }
    command.arg("-"); // the prompt comes on stdin

    let result = run(&mut command, Some(&prompt), options.timeout).context("Codex did not answer");
    let answer = std::fs::read_to_string(&answer_path);
    let _ = std::fs::remove_dir_all(&workdir);
    let out = result?;
    let Ok(answer) = answer else {
        bail!(
            "Codex finished without an answer: {}",
            out.stderr.trim().lines().last().unwrap_or("no details given")
        );
    };
    serde_json::from_str(answer.trim()).map_err(|_| anyhow!("Codex answered without the JSON that was asked for."))
}

fn scratch_dir() -> Result<PathBuf> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("clipkit-codex-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
