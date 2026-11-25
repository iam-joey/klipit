//! The debug log, seen from the window: opening its folder, copying its recent lines, and taking in what the window itself
//! reports (an uncaught error, a button press). The log is the engine's (`clipkit_engine::logging`); every line, including
//! these, is redacted on its way to the file.

use clipkit_engine::logging;
use clipkit_engine::problem::{Code, Problem};
use tauri::AppHandle;

use crate::commands::open_with_mac;

/// The longest message taken from the window: a stack trace can be long, and a loop of errors must not fill the disk.
const LONGEST: usize = 2000;

/// A line from the window. `source` is what kind it is: `error`, `rejection`, `react` (the error boundary) or `action` (a
/// button the person pressed). The window only sends fixed words for actions, never what the person typed or what a video says.
#[tauri::command]
pub fn log_from_window(level: String, source: String, message: String) {
    let message: String = message.chars().take(LONGEST).collect();
    let source = source.chars().take(40).collect::<String>();
    match level.as_str() {
        "error" => tracing::error!(target: "window", source, "{message}"),
        "warn" => tracing::warn!(target: "window", source, "{message}"),
        "debug" => tracing::debug!(target: "window", source, "{message}"),
        _ => tracing::info!(target: "window", source, "{message}"),
    }
}

/// Shows the logs folder in Finder.
#[tauri::command]
pub fn open_logs_folder() -> Result<(), Problem> {
    let folder = logging::dir();
    // A folder that is not there yet (nothing could be logged) is made, so that Finder has something to show.
    clipkit_engine::paths::private_dir(&folder).map_err(|error| Problem::of(&error))?;
    open_with_mac(&[folder.as_os_str()])
}

/// The last lines of the log as plain text, with the secrets taken out, for "Copy recent logs".
#[tauri::command]
pub async fn recent_logs(app: AppHandle) -> Result<String, Problem> {
    let version = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let lines = logging::recent(logging::RECENT_LINES);
        let name = clipkit_engine::brand::name();
        if lines.is_empty() {
            format!("{name} {version}: no log lines yet.")
        } else {
            format!("{name} {version}: the last lines of the log (keys, tokens and link queries are removed)\n{lines}")
        }
    })
    .await
    .map_err(|error| Problem::new(Code::Unexpected, "Could not read the logs.").detail(error.to_string()))
}

/// "Send report": zips the logs, settings and recent jobs (secrets and private words taken out) and saves the file where the person
/// can send it. See `clipkit_engine::report` for what is in it and for the one function that decides where it goes.
#[tauri::command]
pub async fn send_report(app: AppHandle, note: String) -> Result<clipkit_engine::report::Sent, Problem> {
    let version = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || clipkit_engine::report::send(&version, &note).map_err(|error| Problem::of(&error)))
        .await
        .map_err(|error| Problem::new(Code::Unexpected, "Could not make the report.").detail(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_from_the_window_is_logged_cut_short() {
        let long = "x".repeat(5000);
        let text = clipkit_engine::logging::capture(|| {
            log_from_window("error".into(), "rejection".into(), format!("boom {long}"));
            log_from_window("info".into(), "action".into(), "Find clips pressed".into());
        });
        assert!(
            text.contains("ERROR") && text.contains("rejection") && text.contains("boom"),
            "{text}"
        );
        assert!(
            text.contains("INFO") && text.contains("Find clips pressed"),
            "{text}"
        );
        assert!(text.len() < 3000, "{}", text.len());
    }
}
