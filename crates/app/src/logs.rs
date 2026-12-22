//! The debug log, seen from the screen: copying its recent lines, and taking in what the screen itself reports (an uncaught
//! error, a button press). The log is the engine's (`clipkit_engine::logging`); every line, including these, is redacted on its
//! way to the file.

use clipkit_engine::logging;

use crate::{blocking, problem, Core, Reply};

/// The longest message taken from the screen: a stack trace can be long, and a loop of errors must not fill the disk.
const LONGEST: usize = 2000;

/// Logs a line from the screen. `source` is what kind it is: `error`, `rejection`, `react` (the error boundary) or `action` (a
/// button the person pressed). The screen only sends fixed words for actions, never what the person typed or what a video says.
fn log_line(level: &str, source: &str, message: &str) {
    let message: String = message.chars().take(LONGEST).collect();
    let source = source.chars().take(40).collect::<String>();
    match level {
        "error" => tracing::error!(target: "window", source, "{message}"),
        "warn" => tracing::warn!(target: "window", source, "{message}"),
        "debug" => tracing::debug!(target: "window", source, "{message}"),
        _ => tracing::info!(target: "window", source, "{message}"),
    }
}

impl Core {
    /// A line from the screen (see `log_line`).
    pub async fn log_from_window(&self, level: String, source: String, message: String) -> Reply<()> {
        log_line(&level, &source, &message);
        Ok(())
    }

    /// The last lines of the log as plain text, with the secrets taken out, for "Copy recent logs".
    pub async fn recent_logs(&self) -> Reply<String> {
        let version = self.version.clone();
        blocking(move || {
            let lines = logging::recent(logging::RECENT_LINES);
            let name = clipkit_engine::brand::name();
            Ok(if lines.is_empty() {
                format!("{name} {version}: no log lines yet.")
            } else {
                format!("{name} {version}: the last lines of the log (keys, tokens and link queries are removed)\n{lines}")
            })
        })
        .await
    }

    /// "Send report": zips the logs, settings and recent jobs (secrets and private words taken out) and saves the file where the person
    /// can send it. See `clipkit_engine::report` for what is in it and for the one function that decides where it goes.
    pub async fn send_report(&self, note: String) -> Reply<clipkit_engine::report::Sent> {
        let version = self.version.clone();
        blocking(move || clipkit_engine::report::send(&version, &note).map_err(problem)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_from_the_window_is_logged_cut_short() {
        let long = "x".repeat(5000);
        let text = clipkit_engine::logging::capture(|| {
            log_line("error", "rejection", &format!("boom {long}"));
            log_line("info", "action", "Find clips pressed");
        });
        assert!(text.contains("ERROR") && text.contains("rejection") && text.contains("boom"), "{text}");
        assert!(text.contains("INFO") && text.contains("Find clips pressed"), "{text}");
        assert!(text.len() < 3000, "{}", text.len());
    }
}
