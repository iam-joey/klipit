//! The secrets this program keeps: the Telegram bot token and each Instagram account's token. They live in the Mac's Keychain under the
//! service `clipkit-autopilot` (the engine's own keys are under `clipkit` and are never touched from here), never in a file, and never on a
//! command line where another program could see them.

use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Result};
use clipkit_engine::process::run;

pub const SERVICE: &str = "clipkit-autopilot";
pub const TELEGRAM_ACCOUNT: &str = "telegram-bot-token";
/// What the Meta app's secret is kept under, for refreshing tokens.
pub const META_APP_SECRET_ACCOUNT: &str = "meta-app-secret";
const TOOL: &str = "/usr/bin/security";
const TIMEOUT: Duration = Duration::from_secs(10);

/// The Keychain account of an Instagram page's token.
pub fn instagram_account(name: &str) -> String {
    format!("ig-{name}")
}

/// Where secrets are kept: the Keychain, or (in tests) memory.
pub enum Secrets {
    Keychain { service: String },
    /// For tests only.
    #[cfg_attr(not(test), allow(dead_code))]
    Memory(Mutex<HashMap<String, String>>),
}

impl Secrets {
    pub fn keychain() -> Self {
        let service = std::env::var("CLIPKIT_AUTOPILOT_KEYCHAIN_SERVICE")
            .ok()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| SERVICE.to_string());
        Secrets::Keychain { service }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Secrets::Memory(Mutex::new(HashMap::new()))
    }

    pub fn get(&self, account: &str) -> Option<String> {
        let found = match self {
            Secrets::Memory(map) => map.lock().ok()?.get(account).cloned(),
            Secrets::Keychain { service } => {
                let mut lookup = Command::new(TOOL);
                lookup.args(["find-generic-password", "-s", service, "-a", account, "-w"]);
                run(&mut lookup, None, TIMEOUT)
                    .ok()
                    .filter(|out| out.success)
                    .map(|out| out.stdout.trim().to_string())
                    .filter(|key| !key.is_empty())
            }
        };
        if let Some(secret) = &found {
            crate::log::know_secret(secret);
        }
        found
    }

    pub fn set(&self, account: &str, secret: &str) -> Result<()> {
        let secret = secret.trim();
        if secret.is_empty() || secret.chars().any(|letter| letter.is_whitespace() || matches!(letter, '"' | '\'' | '\\')) {
            bail!("That does not look like a token: copy it again, with no spaces or quotes around it.");
        }
        crate::log::know_secret(secret);
        match self {
            Secrets::Memory(map) => {
                map.lock().map_err(|_| anyhow::anyhow!("secrets are locked"))?.insert(account.to_string(), secret.to_string());
                Ok(())
            }
            Secrets::Keychain { service } => {
                // Typed into the Keychain tool, not passed on its command line.
                let mut command = Command::new(TOOL);
                command.arg("-i");
                let typed = format!("add-generic-password -U -s {service} -a {account} -w {secret}\n");
                let out = run(&mut command, Some(&typed), TIMEOUT)?;
                if !out.success || self.get(account).as_deref() != Some(secret) {
                    bail!("The Mac's Keychain did not save it. {}", crate::log::redact(out.last_error_line()));
                }
                Ok(())
            }
        }
    }

    pub fn remove(&self, account: &str) -> Result<bool> {
        match self {
            Secrets::Memory(map) => Ok(map.lock().map_err(|_| anyhow::anyhow!("secrets are locked"))?.remove(account).is_some()),
            Secrets::Keychain { service } => {
                let mut command = Command::new(TOOL);
                command.args(["delete-generic-password", "-s", service, "-a", account]);
                Ok(run(&mut command, None, TIMEOUT)?.success)
            }
        }
    }

    /// The Telegram bot token: from the Keychain, or (for a trial run) from `CLIPKIT_AUTOPILOT_TELEGRAM_TOKEN`.
    pub fn telegram_token(&self) -> Option<String> {
        std::env::var("CLIPKIT_AUTOPILOT_TELEGRAM_TOKEN")
            .ok()
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty())
            .inspect(|token| crate::log::know_secret(token))
            .or_else(|| self.get(TELEGRAM_ACCOUNT))
    }
}
