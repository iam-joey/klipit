//! Taking secrets out of anything logged or shown: every token Meta gave this run (see [`know_secret`]) and anything that looks like one.

use std::sync::{Mutex, OnceLock};

use regex::Regex;

const GONE: &str = "[redacted]";

static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Remembers a secret (a token, the app's secret), so that it is taken out of anything logged or shown from now on.
pub fn know_secret(secret: &str) {
    let secret = secret.trim();
    if secret.len() < 8 {
        return;
    }
    let mut known = SECRETS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !known.iter().any(|have| have == secret) {
        known.push(secret.to_string());
    }
}

/// Facebook's tokens begin with "EAA" and are long.
fn token_shape() -> &'static Regex {
    static RULE: OnceLock<Regex> = OnceLock::new();
    RULE.get_or_init(|| Regex::new(r"EAA[A-Za-z0-9]{20,}").expect("token rule"))
}

/// `text` with every secret taken out.
pub fn redact(text: &str) -> String {
    let mut text = token_shape().replace_all(text, GONE).into_owned();
    for secret in SECRETS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter() {
        text = text.replace(secret.as_str(), GONE);
    }
    clipkit_engine::logging::redact(&text)
}

/// A complaint from a library (a web address with a token in it, say), safe to log or to show.
pub fn clean(error: impl std::fmt::Display) -> String {
    redact(&error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_and_token_shaped_secrets_never_survive() {
        know_secret("PAGETOKEN-secret-1234567890");
        assert!(!redact("sent PAGETOKEN-secret-1234567890 to graph").contains("PAGETOKEN"));
        assert!(!redact("a token EAAGm0PX4ZCpsBAxyzabcdefghijklmnop here").contains("EAAGm0"));
        assert_eq!(redact("plain words stay"), "plain words stay");
    }
}
