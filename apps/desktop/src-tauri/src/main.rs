// Keeps a Windows build from opening a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    clipkit_desktop::run();
}
