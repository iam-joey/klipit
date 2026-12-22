//! The commands that only mean something in this window: opening Finder and the browser, the Mac's clipboard, a save dialog's file,
//! showing a picture the person chose, and the app's own updates. The web app answers these with "not available in the web app".

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use clipkit_app::{Core, Reply};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{logging, paths, process, settings};
use tauri::{AppHandle, Manager, State};

use crate::commands::open_with_mac;
use crate::guard;
use crate::updates::{self, Status, Updates};

fn unexpected(what: &str, error: impl std::fmt::Display) -> Problem {
    Problem::new(Code::Unexpected, what).detail(error.to_string())
}

/// Opens a web page in the person's browser. Only secure web addresses (see `clipkit_app::guard`).
#[tauri::command]
pub fn open_url(url: String) -> Reply<()> {
    clipkit_app::guard::check_web_address(&url)?;
    tracing::info!(host = clipkit_engine::logging::host_of(&url), "opening a web page");
    open_with_mac(&[url.as_ref()])
}

/// Shows a folder or file in Finder. A folder is opened; a file is only revealed, never opened (`open` runs a script and starts an
/// app), and only the app's own folders are ever made (see `guard::finder_plan`).
#[tauri::command]
pub fn show_in_finder(path: PathBuf) -> Reply<()> {
    let roots = [paths::home(), settings::load().export_folder(), clipkit_engine::export::batch::movies_folder()];
    let plan = guard::finder_plan(&path, &roots)?;
    // A folder that is not there yet is made first, so that Finder has something to show.
    if plan.create {
        let _ = std::fs::create_dir_all(&path);
    }
    if plan.reveal {
        open_with_mac(&["-R".as_ref(), path.as_os_str()])
    } else {
        open_with_mac(&[path.as_os_str()])
    }
}

/// Opens Terminal with the sign-in for a thinking model typed in and running.
#[tauri::command]
pub async fn open_sign_in(id: String) -> Reply<()> {
    tauri::async_runtime::spawn_blocking(move || clipkit_engine::setup::open_sign_in(&id).map_err(|error| Problem::of(&error)))
        .await
        .map_err(|error| unexpected("Something went wrong inside the app.", error))?
}

/// Lets the window show a picture the person chose (a logo or a background for the Style Studio preview): only a picture file, only that file.
#[tauri::command]
pub fn allow_picture(app: AppHandle, core: State<Core>, path: PathBuf) -> Reply<()> {
    core.check_picture(&path)?;
    app.asset_protocol_scope().allow_file(&path).map_err(|error| unexpected("The picture could not be opened.", error))
}

/// Saves the cover of one clip as the file `dest`, which the person chose in the save dialog.
#[tauri::command]
pub async fn save_cover(core: State<'_, Core>, key: String, clip: String, dest: PathBuf) -> Reply<()> {
    core.save_cover(key, clip, dest).await
}

/// Shows the logs folder in Finder.
#[tauri::command]
pub fn open_logs_folder() -> Reply<()> {
    let folder = logging::dir();
    // A folder that is not there yet (nothing could be logged) is made, so that Finder has something to show.
    paths::private_dir(&folder).map_err(|error| Problem::of(&error))?;
    open_with_mac(&[folder.as_os_str()])
}

/// Puts text on the Mac's clipboard (the window's own clipboard needs permissions that a button press should not).
#[tauri::command]
pub async fn copy_text(text: String) -> Reply<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let copied = process::run(&mut Command::new("/usr/bin/pbcopy"), Some(&text), Duration::from_secs(5));
        copied.map(drop).map_err(|error| unexpected("Could not copy that.", error))
    })
    .await
    .map_err(|error| unexpected("Could not copy that.", error))?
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
pub async fn install_update(app: AppHandle) -> Reply<()> {
    tauri::async_runtime::spawn_blocking(move || updates::install_and_restart(&app))
        .await
        .map_err(|error| unexpected("Could not install the update.", error))?
}
