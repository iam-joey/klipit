//! The Mac app: a window around the engine.
//!
//! This crate is only the bridge. The front end (`../src`) asks for things with commands (`commands.rs`), and
//! everything that takes time, a download or a video, runs on its own thread and reports back with events (`events.rs`).
//! All of the work is the engine's (`clipkit_engine`), which knows nothing about the window.

mod commands;
mod events;
mod jobs;
mod menu;
mod probe;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(jobs::Jobs::default())
        .setup(|app| {
            // The folders the app keeps its files in: settings, speech models, each video's work folder.
            clipkit_engine::paths::ensure_folders()?;
            menu::install(app.handle())?;
            probe::start(app.handle());
            Ok(())
        })
        .on_menu_event(menu::on_event)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::get_settings,
            commands::save_settings,
            commands::speech_sources,
            commands::check_thinking,
            commands::save_speech_key,
            commands::remove_speech_key,
            commands::api_presets,
            commands::add_api_provider,
            commands::library,
            commands::download_model,
            commands::pause_download,
            commands::remove_model,
            commands::open_sign_in,
            commands::open_url,
            commands::show_in_finder,
            commands::start_video,
            commands::cancel_job,
            probe::ui_probe_report,
        ])
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
