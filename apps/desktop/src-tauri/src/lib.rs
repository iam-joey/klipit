//! The Mac app: a window around the engine.
//!
//! This crate is only the bridge. The front end (`../src`) asks for things with commands (`commands.rs`), and
//! everything that takes time, a download or a video, runs on its own thread and reports back with events (`events.rs`).
//! All of the work is the engine's (`clipkit_engine`), which knows nothing about the window.

mod about;
mod chat;
mod commands;
mod events;
mod guard;
mod boost;
mod instagram;
mod jobs;
mod logs;
mod menu;
mod notify;
mod probe;
mod updates;

use tauri::Manager;

pub fn run() {
    clipkit_engine::logging::init("clipkit-desktop");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(guard::keep_to_the_app())
        .manage(jobs::Jobs::default())
        .manage(chat::Chats::default())
        .manage(updates::Updates::default())
        .setup(|app| {
            clipkit_engine::logging::log_start(
                clipkit_engine::brand::name(),
                &app.package_info().version.to_string(),
            );
            // The folders the app keeps its files in: settings, speech models, each video's work folder.
            clipkit_engine::paths::ensure_folders()?;
            // The window may show a preview or a picture from any video's work folder, and nothing else of the disk.
            app.asset_protocol_scope()
                .allow_directory(clipkit_engine::paths::videos_dir(), true)?;
            // The runner takes up again whatever was running when the app was last closed.
            let handle = app.handle().clone();
            let stats =
                clipkit_engine::stats::Collector::new(&app.package_info().version.to_string());
            let runner = clipkit_engine::runner::Runner::start(move |event| {
                // First: a finished job's numbers (and the Run details of its video) are written before the window hears that it is
                // done, so that the screen finds them. It is a few lines of text.
                stats.observe(&event);
                // The phases are only for the stats: the window has the job's steps.
                if !matches!(event, clipkit_engine::runner::Event::Phase { .. }) {
                    events::send(&handle, &event);
                    notify::ready(&handle, &event);
                }
            })?;
            // Posts to Instagram wait in a saved list and are carried out one at a time; a post whose time came while the app was closed goes now.
            app.manage(instagram::start(app.handle(), runner.clone()));
            app.manage(runner);
            menu::install(app.handle())?;
            probe::start(app.handle());
            updates::start(app.handle());
            Ok(())
        })
        .on_menu_event(menu::on_event)
        .invoke_handler(tauri::generate_handler![
            about::about,
            about::licences,
            about::stats_text,
            about::usage_report,
            logs::log_from_window,
            logs::open_logs_folder,
            logs::recent_logs,
            logs::send_report,
            about::copy_text,
            about::clear_stats,
            about::update_status,
            about::check_for_update,
            about::install_update,
            commands::app_info,
            commands::get_settings,
            commands::save_settings,
            commands::music_folder_status,
            commands::speech_sources,
            commands::health_check,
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
            commands::choices,
            commands::style_catalog,
            commands::style_blocked,
            commands::studio_look,
            commands::studio_picture,
            commands::studio_preview_copy,
            commands::studio_frame,
            commands::allow_picture,
            commands::my_style,
            commands::save_my_style,
            commands::clear_my_style,
            commands::guess_type,
            commands::find_clips,
            commands::list_videos,
            commands::open_video,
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
            instagram::instagram_status,
            instagram::instagram_save_app,
            instagram::instagram_connect,
            instagram::instagram_cancel_connect,
            instagram::instagram_remove_account,
            instagram::instagram_check_accounts,
            instagram::instagram_posts,
            instagram::instagram_stats,
            instagram::instagram_refresh_stats,
            instagram::instagram_lessons,
            instagram::instagram_boost_picks,
            instagram::instagram_post,
            instagram::instagram_retry,
            instagram::instagram_remove_post,
            boost::instagram_boost_status,
            boost::instagram_boost_set_up,
            boost::instagram_boost_ad_accounts,
            boost::instagram_boost_choose_account,
            boost::instagram_boost_set_cap,
            boost::instagram_boosts,
            boost::instagram_boost_start,
            boost::instagram_boost_refresh,
            boost::instagram_boost_pause,
            boost::instagram_boost_resume,
            boost::instagram_boost_stop,
            commands::export_clips,
            commands::export_place,
            commands::transcript_text,
            commands::render_preview,
            commands::make_cover,
            commands::save_cover,
            commands::storage_usage,
            commands::delete_video,
            commands::free_up_video,
            commands::delete_old_videos,
            chat::chat_status,
            chat::chat_models,
            chat::chat_open,
            chat::chat_close,
            chat::chat_stop,
            chat::chat_set_model,
            chat::chat_send,
            chat::chat_undo,
            chat::chat_redo,
            chat::chat_apply_to_all,
            chat::chat_undo_on_all,
            probe::ui_probe_report,
        ])
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|app, event| {
            // What is waiting to be written goes to the file before the app is gone.
            if let tauri::RunEvent::Exit = event {
                tracing::info!("the app is closing");
                // A chat's Claude Code program ends with the app.
                app.state::<chat::Chats>().close_all();
                app.state::<instagram::Posting>().stop();
                clipkit_engine::logging::flush();
            }
        });
}
