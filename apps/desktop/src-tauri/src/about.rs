//! The About part of Settings: the version, what is inside the app and under which licence, the testers' stats, and
//! the app's updates. Each command is a few lines: the work is in the engine (`notices`, `stats`) and in `updates`.

use std::process::Command;
use std::time::Duration;

use clipkit_engine::notices::{self, Licences};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::process;
use clipkit_engine::stats;
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::updates::{self, Status, Updates};

#[derive(Serialize)]
pub struct About {
    pub name: &'static str,
    pub version: String,
}

#[tauri::command]
pub fn about(app: AppHandle) -> About {
    About {
        name: clipkit_engine::brand::name(),
        version: version(&app),
    }
}

/// What is inside the app and under which licence.
#[tauri::command]
pub fn licences() -> Licences {
    notices::read()
}

fn unexpected(what: &str, error: impl std::fmt::Display) -> Problem {
    Problem::new(Code::Unexpected, what).detail(error.to_string())
}

fn version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

/// The plain text of "Copy my stats". Asks the Mac what it is (a few small programs), so not on the window's thread.
#[tauri::command]
pub async fn stats_text(app: AppHandle) -> Result<String, Problem> {
    let version = version(&app);
    tauri::async_runtime::spawn_blocking(move || stats::report(&version))
        .await
        .map_err(|error| unexpected("Could not read the stats.", error))
}

/// Puts text on the Mac's clipboard (the window's own clipboard needs permissions that a button press should not).
#[tauri::command]
pub async fn copy_text(text: String) -> Result<(), Problem> {
    tauri::async_runtime::spawn_blocking(move || {
        let copied = process::run(
            &mut Command::new("/usr/bin/pbcopy"),
            Some(&text),
            Duration::from_secs(5),
        );
        copied
            .map(drop)
            .map_err(|error| unexpected("Could not copy that.", error))
    })
    .await
    .map_err(|error| unexpected("Could not copy that.", error))?
}

/// The thinking model's use (tokens, and what they would cost at API prices) over the last day, the last week and all time, from
/// what each video saved. Reads every video's folder, so not on the window's thread.
#[tauri::command]
pub async fn usage_report() -> Result<clipkit_engine::costs::UsageReport, Problem> {
    tauri::async_runtime::spawn_blocking(clipkit_engine::costs::report)
        .await
        .map_err(|error| {
            Problem::new(Code::Unexpected, "Could not add up the usage.").detail(error.to_string())
        })
}

#[tauri::command]
pub fn clear_stats() -> Result<(), Problem> {
    stats::clear().map_err(|error| Problem::of(&error))
}

#[tauri::command]
pub fn update_status(updates: State<Updates>) -> Status {
    updates.status()
}

/// Asks for an update now. Returns at once; the answer comes as an `update` event.
#[tauri::command]
pub fn check_for_update(app: AppHandle) -> Status {
    tauri::async_runtime::spawn(updates::check(app, false));
    Status::Checking
}

/// Installs the downloaded update and starts the app again.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), Problem> {
    tauri::async_runtime::spawn_blocking(move || updates::install_and_restart(&app))
        .await
        .map_err(|error| unexpected("Could not install the update.", error))?
}
