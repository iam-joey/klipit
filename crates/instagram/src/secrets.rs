//! Where the Meta app's keys and each account's token are kept: where the engine keeps its keys (the Mac's Keychain, or the encrypted file of the data
//! folder elsewhere; under the engine's own service, `clipkit`; see `clipkit_engine::secrets`, which also reads them from the environment, e.g.
//! `CLIPKIT_SECRET_INSTAGRAM_APP_SECRET`), never a plain file; or, for tests and the practice mode, memory.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{bail, Result};

use crate::redact::know_secret;

/// The Keychain account of the Meta app's id and secret.
pub const APP_ID: &str = "instagram-app-id";
pub const APP_SECRET: &str = "instagram-app-secret";

/// The Keychain account of the person's own login with the ads permissions (made by "Set up Boost"): the Page tokens cannot run ads.
pub const ADS_TOKEN: &str = "instagram-ads-user-token";

/// The Keychain account of one Instagram account's Page token.
pub fn page_token_account(ig_user_id: &str) -> String {
    format!("instagram-page-{ig_user_id}")
}

pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Option<String>;
    fn set(&self, account: &str, secret: &str) -> Result<()>;
    fn remove(&self, account: &str) -> Result<bool>;
}

/// The engine's keys (the Mac's Keychain, or the encrypted file elsewhere) (see `clipkit_engine::secrets`).
pub struct Keychain;

impl SecretStore for Keychain {
    fn get(&self, account: &str) -> Option<String> {
        let found = clipkit_engine::secrets::find(account, None);
        if let Some(secret) = &found {
            know_secret(secret);
        }
        found
    }

    fn set(&self, account: &str, secret: &str) -> Result<()> {
        know_secret(secret);
        clipkit_engine::secrets::save(account, secret)
    }

    fn remove(&self, account: &str) -> Result<bool> {
        clipkit_engine::secrets::remove(account)
    }
}

/// Kept in memory only: for tests and the practice mode, which must never touch the person's Keychain.
#[derive(Default)]
pub struct Memory(Mutex<HashMap<String, String>>);

impl SecretStore for Memory {
    fn get(&self, account: &str) -> Option<String> {
        self.0.lock().ok()?.get(account).cloned()
    }

    fn set(&self, account: &str, secret: &str) -> Result<()> {
        let secret = secret.trim();
        if secret.is_empty() || secret.chars().any(char::is_whitespace) {
            bail!("That does not look like a key.");
        }
        know_secret(secret);
        self.0.lock().map_err(|_| anyhow::anyhow!("secrets are locked"))?.insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn remove(&self, account: &str) -> Result<bool> {
        Ok(self.0.lock().map_err(|_| anyhow::anyhow!("secrets are locked"))?.remove(account).is_some())
    }
}
