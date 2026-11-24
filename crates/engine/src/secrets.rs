//! The user's API keys.
//!
//! Clipkit never writes a key to its own files. A key lives in the Mac's
//! Keychain (service `clipkit`, account = the service's id), or in an
//! environment variable the user has set.

use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use crate::problem::{Code, Problem};
use crate::process::run;

const KEYCHAIN_SERVICE: &str = "clipkit";
const KEYCHAIN_TOOL: &str = "/usr/bin/security";
const TIMEOUT: Duration = Duration::from_secs(10);

/// The Keychain service every key is kept under: `clipkit`, or what `CLIPKIT_KEYCHAIN_SERVICE` says, so that tests never
/// touch the keys a person has really saved.
pub fn service() -> String {
    std::env::var("CLIPKIT_KEYCHAIN_SERVICE")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| KEYCHAIN_SERVICE.to_string())
}

/// The key for `account`: from the environment variable `env` when that is
/// set, otherwise from the Keychain.
pub fn find(account: &str, env: Option<&str>) -> Option<String> {
    if let Some(key) = env
        .and_then(|name| std::env::var(name).ok())
        .filter(|key| !key.is_empty())
    {
        return Some(key);
    }
    let mut lookup = Command::new(KEYCHAIN_TOOL);
    lookup.args([
        "find-generic-password",
        "-s",
        &service(),
        "-a",
        account,
        "-w",
    ]);
    run(&mut lookup, None, TIMEOUT)
        .ok()
        .filter(|out| out.success)
        .map(|out| out.stdout.trim().to_string())
        .filter(|key| !key.is_empty())
}

/// The names a person's keys are commonly kept under in the environment, besides the ones Clipkit's own services name.
const COMMON_KEY_VARIABLES: [&str; 5] = [
    "OPENAI_API_KEY",
    "DEEPSEEK_API_KEY",
    "OPENROUTER_API_KEY",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
];

/// Takes every environment variable that can hold one of the person's keys out of what a program Clipkit starts inherits.
/// yt-dlp, ffmpeg, Node and the thinking models' own programs never need a key from Clipkit's side, and a transcript or a
/// page that talks one of them into printing its environment must find nothing.
pub fn scrub(command: &mut Command) {
    let names = COMMON_KEY_VARIABLES
        .iter()
        .map(|name| name.to_string())
        .chain(
            crate::speech::services::CATALOGUE
                .iter()
                .map(|spec| spec.key_env.to_string()),
        )
        .chain(
            crate::model::api::configured()
                .into_iter()
                .filter_map(|provider| provider.key_env),
        );
    for name in names {
        command.env_remove(name);
    }
}

/// `text` (a program's complaint) with `key` taken out of it, so that a key never gets into a message shown or logged.
pub fn redact(text: &str, key: &str) -> String {
    if key.is_empty() {
        text.to_string()
    } else {
        text.replace(key, "***")
    }
}

/// Saves `key` for `account` in the Keychain, in place of any earlier one.
pub fn save(account: &str, key: &str) -> Result<()> {
    let key = key.trim();
    if key.is_empty()
        || key.chars().any(|letter| {
            letter.is_whitespace() || letter == '"' || letter == '\'' || letter == '\\'
        })
    {
        return Err(
            Problem::new(Code::BadInput, "That does not look like an API key.")
                .fix("Copy the key again, with no spaces or quotes around it.")
                .into(),
        );
    }
    // The key is typed into the Keychain tool, not passed on its command
    // line, where other programs on the Mac could see it.
    let mut command = Command::new(KEYCHAIN_TOOL);
    command.arg("-i");
    let typed = format!(
        "add-generic-password -U -s {} -a {account} -w {key}\n",
        service()
    );
    let out = run(&mut command, Some(&typed), TIMEOUT)?;
    if !out.success || find(account, None).as_deref() != Some(key) {
        return Err(
            Problem::new(Code::Unexpected, "The Mac's Keychain did not save the key.")
                .detail(redact(out.last_error_line(), key))
                .into(),
        );
    }
    Ok(())
}

/// Removes the key for `account` from the Keychain. Says whether there was one.
pub fn remove(account: &str) -> Result<bool> {
    let mut command = Command::new(KEYCHAIN_TOOL);
    command.args(["delete-generic-password", "-s", &service(), "-a", account]);
    Ok(run(&mut command, None, TIMEOUT)?.success)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_taken_out_of_a_message() {
        assert_eq!(
            redact(
                "security: bad option -w sk-secret-123 here",
                "sk-secret-123"
            ),
            "security: bad option -w *** here"
        );
        assert_eq!(redact("nothing here", "sk-secret-123"), "nothing here");
        assert_eq!(redact("keep", ""), "keep");
    }

    #[test]
    fn programs_that_are_started_do_not_inherit_the_keys_in_the_environment() {
        crate::process::with_home("secrets-scrub", || {
            std::fs::write(crate::paths::home().join("providers.json"), r#"[{"id":"mine","label":"Mine","base_url":"https://x.example/v1","model":"m","key_env":"MY_OWN_SERVICE_KEY"}]"#).unwrap();
            for name in ["DEEPGRAM_API_KEY", "OPENAI_API_KEY", "MY_OWN_SERVICE_KEY"] {
                std::env::set_var(name, "super-secret-value");
            }
            std::env::set_var("NOT_A_KEY_AT_ALL", "plain-value");
            let mut command = Command::new("/usr/bin/env");
            scrub(&mut command);
            let seen = crate::process::run(&mut command, None, Duration::from_secs(10))
                .unwrap()
                .stdout;
            for name in ["DEEPGRAM_API_KEY", "OPENAI_API_KEY", "MY_OWN_SERVICE_KEY"] {
                assert!(
                    !seen.contains(name) && !seen.contains("super-secret-value"),
                    "{name} reached the program: {seen}"
                );
                std::env::remove_var(name);
            }
            assert!(
                seen.contains("NOT_A_KEY_AT_ALL"),
                "other variables are left alone"
            );
            std::env::remove_var("NOT_A_KEY_AT_ALL");
        });
    }
}
