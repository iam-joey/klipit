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
    std::env::var("CLIPKIT_KEYCHAIN_SERVICE").ok().filter(|name| !name.is_empty()).unwrap_or_else(|| KEYCHAIN_SERVICE.to_string())
}

/// The key for `account`: from the environment variable `env` when that is
/// set, otherwise from the Keychain.
pub fn find(account: &str, env: Option<&str>) -> Option<String> {
    if let Some(key) = env.and_then(|name| std::env::var(name).ok()).filter(|key| !key.is_empty()) {
        return Some(key);
    }
    let mut lookup = Command::new(KEYCHAIN_TOOL);
    lookup.args(["find-generic-password", "-s", &service(), "-a", account, "-w"]);
    run(&mut lookup, None, TIMEOUT).ok().filter(|out| out.success).map(|out| out.stdout.trim().to_string()).filter(|key| !key.is_empty())
}

/// Saves `key` for `account` in the Keychain, in place of any earlier one.
pub fn save(account: &str, key: &str) -> Result<()> {
    let key = key.trim();
    if key.is_empty() || key.chars().any(|letter| letter.is_whitespace() || letter == '"' || letter == '\'' || letter == '\\') {
        return Err(Problem::new(Code::BadInput, "That does not look like an API key.").fix("Copy the key again, with no spaces or quotes around it.").into());
    }
    // The key is typed into the Keychain tool, not passed on its command
    // line, where other programs on the Mac could see it.
    let mut command = Command::new(KEYCHAIN_TOOL);
    command.arg("-i");
    let typed = format!("add-generic-password -U -s {} -a {account} -w {key}\n", service());
    let out = run(&mut command, Some(&typed), TIMEOUT)?;
    if !out.success || find(account, None).as_deref() != Some(key) {
        return Err(Problem::new(Code::Unexpected, "The Mac's Keychain did not save the key.").detail(out.last_error_line()).into());
    }
    Ok(())
}

/// Removes the key for `account` from the Keychain. Says whether there was one.
pub fn remove(account: &str) -> Result<bool> {
    let mut command = Command::new(KEYCHAIN_TOOL);
    command.args(["delete-generic-password", "-s", &service(), "-a", account]);
    Ok(run(&mut command, None, TIMEOUT)?.success)
}
