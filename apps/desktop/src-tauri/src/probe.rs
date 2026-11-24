//! A way to look at and press the real window from a script, for testing the app without a person at the screen.
//!
//! Off unless `CLIPKIT_UI_PROBE` names a folder. Then, twice a second, the window's visible text is written to
//! `screen.txt` in it, and a script found in `do.js` there is run in the window (and removed). Nothing in the app's
//! normal use depends on this.

use std::path::PathBuf;
use std::time::Duration;

use tauri::{AppHandle, Manager};

/// What the window reports about itself: the text a person would read.
#[tauri::command]
pub fn ui_probe_report(text: String) {
    if let Some(folder) = folder() {
        let _ = std::fs::write(folder.join("screen.txt"), text);
    }
}

fn folder() -> Option<PathBuf> {
    std::env::var_os("CLIPKIT_UI_PROBE").map(PathBuf::from)
}

pub fn start(app: &AppHandle) {
    let Some(folder) = folder() else { return };
    let _ = std::fs::create_dir_all(&folder);
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        let Some(window) = app.get_webview_window("main") else {
            continue;
        };
        let script = folder.join("do.js");
        if let Ok(code) = std::fs::read_to_string(&script) {
            let _ = std::fs::remove_file(&script);
            let _ = window.eval(&code);
        }
        let _ = window.eval("window.__TAURI_INTERNALS__.invoke('ui_probe_report', { text: document.body.innerText })");
    });
}
