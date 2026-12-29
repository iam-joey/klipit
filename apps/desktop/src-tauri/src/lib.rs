//! The Mac app: a window around the engine.
//!
//! This crate is only the bridge. The front end (`../src`) asks for things with commands (`commands.rs`, made from the app core's
//! list, and `desktop.rs`), and everything that takes time, a download or a video, runs on its own thread and reports back with
//! events (`events.rs`). All of the work is the app core's (`clipkit_app`) and the engine's (`clipkit_engine`), which know
//! nothing about the window.

mod commands;
mod desktop;
mod events;
mod guard;
mod menu;
mod notify;
mod probe;
mod updates;

use std::sync::Arc;

use clipkit_app::{Config, Core, Host};
use tauri::Manager;

pub fn run() {
    clipkit_engine::logging::init("clipkit-desktop");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(guard::keep_to_the_app())
        .manage(updates::Updates::default())
        .setup(|app| {
            let version = app.package_info().version.to_string();
            clipkit_engine::logging::log_start(clipkit_engine::brand::name(), &version);
            // The folders the app keeps its files in, the runner and the Instagram worker are the core's.
            let host = Host::new(Arc::new(events::WindowEvents(app.handle().clone())), Arc::new(events::MacBrowser));
            app.manage(Core::start(Config { version, web: None }, host)?);
            // The window may show a preview or a picture from any video's work folder, and nothing else of the disk.
            app.asset_protocol_scope().allow_directory(clipkit_engine::paths::videos_dir(), true)?;
            menu::install(app.handle())?;
            probe::start(app.handle());
            updates::start(app.handle());
            Ok(())
        })
        .on_menu_event(menu::on_event)
        .invoke_handler(tauri::generate_handler![
            commands::about,
            commands::licences,
            commands::stats_text,
            commands::usage_report,
            commands::log_from_window,
            desktop::open_logs_folder,
            commands::recent_logs,
            commands::send_report,
            desktop::copy_text,
            commands::clear_stats,
            desktop::update_status,
            desktop::check_for_update,
            desktop::install_update,
            commands::app_info,
            commands::get_settings,
            commands::save_settings,
            commands::music_folder_status,
            commands::speech_sources,
            commands::health_check,
            commands::check_thinking,
            commands::save_speech_key,
            commands::save_ai_key,
            commands::remove_ai_key,
            commands::remove_speech_key,
            commands::api_presets,
            commands::add_api_provider,
            commands::library,
            commands::download_model,
            commands::pause_download,
            commands::remove_model,
            desktop::open_sign_in,
            desktop::open_url,
            desktop::show_in_finder,
            commands::choices,
            commands::style_catalog,
            commands::style_blocked,
            commands::studio_look,
            commands::studio_picture,
            commands::studio_preview_copy,
            commands::studio_frame,
            desktop::allow_picture,
            commands::my_style,
            commands::save_my_style,
            commands::clear_my_style,
            commands::guess_type,
            commands::estimate_job,
            commands::find_clips,
            commands::list_videos,
            commands::open_video,
            commands::list_clips,
            commands::current_job,
            commands::get_job,
            commands::job_line,
            commands::this_mac,
            commands::run_details,
            commands::cancel_job,
            commands::set_ticks,
            commands::restyle,
            commands::show_more,
            commands::set_camera,
            commands::instagram_status,
            commands::instagram_save_app,
            commands::instagram_connect,
            commands::instagram_cancel_connect,
            commands::instagram_remove_account,
            commands::instagram_check_accounts,
            commands::instagram_posts,
            commands::instagram_stats,
            commands::instagram_refresh_stats,
            commands::instagram_lessons,
            commands::instagram_boost_picks,
            commands::instagram_post,
            commands::instagram_retry,
            commands::instagram_remove_post,
            commands::instagram_boost_status,
            commands::instagram_boost_set_up,
            commands::instagram_boost_ad_accounts,
            commands::instagram_boost_choose_account,
            commands::instagram_boost_set_cap,
            commands::instagram_boosts,
            commands::instagram_boost_start,
            commands::instagram_boost_refresh,
            commands::instagram_boost_pause,
            commands::instagram_boost_resume,
            commands::instagram_boost_stop,
            commands::export_clips,
            commands::export_place,
            commands::transcript_text,
            commands::render_preview,
            commands::make_cover,
            desktop::save_cover,
            commands::storage_usage,
            commands::delete_video,
            commands::free_up_video,
            commands::delete_old_videos,
            commands::chat_status,
            commands::chat_models,
            commands::chat_open,
            commands::chat_close,
            commands::chat_stop,
            commands::chat_set_model,
            commands::chat_send,
            commands::chat_undo,
            commands::chat_redo,
            commands::chat_apply_to_all,
            commands::chat_undo_on_all,
            probe::ui_probe_report,
        ])
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|app, event| {
            // What is waiting to be written goes to the file before the app is gone.
            if let tauri::RunEvent::Exit = event {
                tracing::info!("the app is closing");
                // A chat's Claude Code program ends with the app.
                app.state::<Core>().shut_down();
            }
        });
}
