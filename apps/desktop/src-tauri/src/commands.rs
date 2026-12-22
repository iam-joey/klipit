//! What the window can ask. Most commands are the core's (`clipkit_app::Core`): the list of them is written once, in
//! `clipkit_app::command_table!`, and each is made here into a Tauri command of the same name that only hands the question over.
//! The few that only mean something in this window (Finder, the Mac's clipboard, the save dialog, updates) are in `desktop.rs`.
//!
//! A command that fails answers with the engine's `Problem` as it is (code, message, fix, subject, detail), which the front end
//! shows in its one way of showing errors.

use std::ffi::OsStr;

use clipkit_app::{Core, Reply};
use clipkit_engine::problem::{Code, Problem};

macro_rules! tauri_commands {
    ($($name:ident($($arg:ident : $ty:ty),*) -> $ret:ty;)*) => {
        $(
            #[tauri::command]
            pub async fn $name(app_core: tauri::State<'_, Core>, $($arg: $ty),*) -> Reply<$ret> {
                app_core.$name($($arg),*).await
            }
        )*
    };
}

clipkit_app::command_table!(tauri_commands);

/// Hands `args` to the Mac's `open` program.
pub(crate) fn open_with_mac(args: &[&OsStr]) -> Reply<()> {
    let output = std::process::Command::new("/usr/bin/open")
        .args(args)
        .output()
        .map_err(|error| Problem::new(Code::Unexpected, "Could not open that.").detail(error.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Problem::new(Code::Unexpected, "Could not open that.").detail(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}
