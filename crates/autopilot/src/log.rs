//! The service's log: one plain-text file a day in `~/Library/Logs/Clipkit Autopilot`, kept for a week, every line redacted the way the
//! engine's log is (see the engine's `logging/redact.rs`), plus what that does not know: a Telegram bot token, and every secret this program
//! has read from the Keychain, wherever it turns up.
//!
//! The engine's own lines (jobs, steps) come through the same file, because this subscriber is installed first.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use tracing_appender::non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::EnvFilter;

const KEEP_FILES: usize = 7;
const GONE: &str = "[redacted]";

static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static GUARD: OnceLock<Mutex<Option<WorkerGuard>>> = OnceLock::new();

/// Remembers a secret read from the Keychain, so that it is taken out of anything logged or shown from now on.
pub fn know_secret(secret: &str) {
    let secret = secret.trim();
    if secret.len() < 8 {
        return;
    }
    // The Instagram client the autopilot shares with the Mac app redacts its own errors, so it has to know too.
    clipkit_instagram::redact::know_secret(secret);
    let mut known = SECRETS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !known.iter().any(|have| have == secret) {
        known.push(secret.to_string());
    }
}

fn telegram_token() -> &'static Regex {
    static RULE: OnceLock<Regex> = OnceLock::new();
    RULE.get_or_init(|| Regex::new(r"(?:bot)?\d{6,}:[A-Za-z0-9_-]{30,}").expect("token rule"))
}

/// `text` with every secret taken out.
pub fn redact(text: &str) -> String {
    let mut text = telegram_token().replace_all(text, GONE).into_owned();
    for secret in SECRETS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter() {
        text = text.replace(secret.as_str(), GONE);
    }
    clipkit_engine::logging::redact(&text)
}

/// A complaint from a library (a web address with a token in it, say), safe to log or to show.
pub fn clean(error: impl std::fmt::Display) -> String {
    redact(&error.to_string())
}

/// Where the logs are: `~/Library/Logs/Clipkit Autopilot`, or `logs` in the home folder when `CLIPKIT_HOME` is set explicitly for a trial.
pub fn dir() -> PathBuf {
    clipkit_engine::paths::user_home().join("Library/Logs/Clipkit Autopilot")
}

struct EventWriter {
    file: NonBlocking,
    text: Vec<u8>,
}

impl Write for EventWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for EventWriter {
    fn drop(&mut self) {
        let line = redact(&String::from_utf8_lossy(&self.text));
        let _ = self.file.write_all(line.as_bytes());
    }
}

#[derive(Clone)]
struct Redacting(NonBlocking);

impl<'a> MakeWriter<'a> for Redacting {
    type Writer = EventWriter;

    fn make_writer(&'a self) -> EventWriter {
        EventWriter {
            file: self.0.clone(),
            text: Vec::new(),
        }
    }
}

/// Starts logging into `folder`. Does nothing if it was started already, or if the folder cannot be used (logging never stops the service).
pub fn init(folder: &Path) {
    if GUARD.set(Mutex::new(None)).is_err() {
        return;
    }
    if clipkit_engine::paths::private_dir(folder).is_err() {
        return;
    }
    let Ok(files) = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("clipkit-autopilot")
        .filename_suffix("log")
        .max_log_files(KEEP_FILES)
        .build(folder)
    else {
        return;
    };
    let (writer, guard) = NonBlockingBuilder::default().lossy(true).finish(files);
    let level = std::env::var("CLIPKIT_LOG").ok().filter(|text| !text.trim().is_empty());
    let filter = match level.as_deref() {
        Some(directives) => EnvFilter::try_new(directives).unwrap_or_else(|_| EnvFilter::new("warn,clipkit_autopilot=info,clipkit_engine=info")),
        None => EnvFilter::new("warn,clipkit_autopilot=info,clipkit_engine=info"),
    };
    let subscriber = tracing_subscriber::fmt()
        .with_writer(Redacting(writer))
        .with_ansi(false)
        .with_thread_names(true)
        .with_env_filter(filter)
        .finish();
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        return;
    }
    if let Some(keep) = GUARD.get() {
        *keep.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(guard);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_token_and_known_secrets_never_survive() {
        let token = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";
        let line = format!("GET https://api.telegram.org/bot{token}/getUpdates failed");
        let cleaned = redact(&line);
        assert!(!cleaned.contains("AAHdqTcv"), "{cleaned}");
        assert!(!cleaned.contains("123456789"), "{cleaned}");
        know_secret("EAAGm0PX4ZCpsBAxyz-long-instagram-token");
        let cleaned = redact("sent EAAGm0PX4ZCpsBAxyz-long-instagram-token to graph");
        assert!(!cleaned.contains("EAAGm0PX4ZCpsBAxyz"), "{cleaned}");
        assert!(redact("plain words stay").contains("plain words stay"));
    }
}
