// Keeps a Windows build from opening a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `clipkit-desktop --self-check` says where the programs inside the app were found and that they start, without a window.
    if std::env::args().any(|arg| arg == "--self-check") {
        std::process::exit(clipkit_engine::tools::self_check());
    }
    clipkit_desktop::run();
}
