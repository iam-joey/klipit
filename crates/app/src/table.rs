//! The list of commands, written once.
//!
//! `command_table!(callback)` calls `callback!` with every command both shells share, as
//! `name(arg: Type, ...) -> ReturnType;` lines. Each is a method of [`Core`](crate::Core) with the same name and arguments, answering
//! `Reply<ReturnType>`. The desktop makes a Tauri command of each; the server makes a branch of its `POST /api/cmd/{name}` of each.
//! A command that only means something in the desktop window is in [`DESKTOP_ONLY`].

/// The types the commands take and give, under one roof so that the table (and the docs made from it) can name them.
pub mod ty {
    pub use crate::about::About;
    pub use crate::chat::{ChatModel, ChatView};
    pub use crate::commands::AppInfo;
    pub use crate::instagram::{PostRequest, RefreshedStats};
    pub use clipkit_engine::adjust::Restyle;
    pub use clipkit_engine::chat::claude::Availability;
    pub use clipkit_engine::clips::Rect;
    pub use clipkit_engine::costs::UsageReport;
    pub use clipkit_engine::credits::Estimate;
    pub use clipkit_engine::health::Health;
    pub use clipkit_engine::library::VideoSummary;
    pub use clipkit_engine::machine::ThisMac;
    pub use clipkit_engine::music::FolderStatus;
    pub use clipkit_engine::notices::Licences;
    pub use clipkit_engine::preview::Preview;
    pub use clipkit_engine::report::Sent;
    pub use clipkit_engine::results::{Choices, ClipListing, ExportPlace, Results};
    pub use clipkit_engine::runner::{FindOptions, JobView};
    pub use clipkit_engine::settings::Settings;
    pub use clipkit_engine::setup::{ApiPreset, LocalModel, Thinking};
    pub use clipkit_engine::speech::sources::Source;
    pub use clipkit_engine::storage::{Freed, Usage};
    pub use clipkit_engine::studio::{Blocked, Frame, Look, Picture, PictureFound, Served, StyleChoice};
    pub use clipkit_instagram::ads::AdAccount;
    pub use clipkit_instagram::boost::{Boost, BoostRequest, BoostSetup, BoostStatus};
    pub use clipkit_instagram::boost_pick::BoostPicks;
    pub use clipkit_instagram::lessons::Lessons;
    pub use clipkit_instagram::queue::Post;
    pub use clipkit_instagram::service::{Account, Status as InstagramStatus};
    pub use clipkit_instagram::stats::PostStats;
    pub use std::path::PathBuf;
}

/// The commands that only make sense in the desktop window (open Finder, the Mac's clipboard and Keychain sign-in, a save dialog, the
/// app's own updates, the window probe). The desktop answers them itself; the web server answers "not available in the web app".
pub const DESKTOP_ONLY: &[&str] = &[
    "allow_picture",
    "check_for_update",
    "copy_text",
    "install_update",
    "open_logs_folder",
    "open_sign_in",
    "open_url",
    "save_cover",
    "show_in_finder",
    "ui_probe_report",
    "update_status",
];

/// Calls `$callback!` with the shared commands. See the module's docs.
#[macro_export]
macro_rules! command_table {
    ($callback:ident) => {
        $callback! {
            about() -> $crate::ty::About;
            licences() -> $crate::ty::Licences;
            stats_text() -> String;
            usage_report() -> $crate::ty::UsageReport;
            log_from_window(level: String, source: String, message: String) -> ();
            recent_logs() -> String;
            send_report(note: String) -> $crate::ty::Sent;
            clear_stats() -> ();
            app_info() -> $crate::ty::AppInfo;
            get_settings() -> $crate::ty::Settings;
            save_settings(settings: $crate::ty::Settings) -> $crate::ty::Settings;
            music_folder_status() -> $crate::ty::FolderStatus;
            speech_sources() -> Vec<$crate::ty::Source>;
            health_check() -> $crate::ty::Health;
            check_thinking(live: bool) -> $crate::ty::Thinking;
            save_speech_key(service: String, key: String) -> ();
            remove_speech_key(service: String) -> bool;
            save_ai_key(service: String, key: String) -> ();
            remove_ai_key(service: String) -> bool;
            api_presets() -> Vec<&'static $crate::ty::ApiPreset>;
            add_api_provider(preset: String, model: Option<String>, key: String) -> ();
            library() -> Vec<$crate::ty::LocalModel>;
            download_model(id: String) -> ();
            pause_download(id: String) -> bool;
            remove_model(id: String) -> bool;
            choices() -> $crate::ty::Choices;
            style_catalog(kind: Option<String>) -> $crate::ty::Served<'static>;
            style_blocked(choice: $crate::ty::StyleChoice, kind: String) -> Vec<$crate::ty::Blocked>;
            studio_look(key: String, clip: String, keys: Option<Vec<String>>) -> $crate::ty::Look;
            studio_picture(key: String, clip: String) -> $crate::ty::PictureFound;
            studio_preview_copy(key: String, clip: String) -> $crate::ty::Picture;
            studio_frame(key: String, clip: String, at: f64) -> $crate::ty::Frame;
            my_style() -> Option<$crate::ty::StyleChoice>;
            save_my_style(choice: $crate::ty::StyleChoice) -> $crate::ty::StyleChoice;
            clear_my_style() -> ();
            guess_type(input: String) -> String;
            estimate_job(options: $crate::ty::FindOptions) -> $crate::ty::Estimate;
            find_clips(options: $crate::ty::FindOptions) -> $crate::ty::JobView;
            list_videos() -> Vec<$crate::ty::VideoSummary>;
            open_video(key: String) -> $crate::ty::Results;
            list_clips() -> Vec<$crate::ty::ClipListing>;
            current_job() -> Option<$crate::ty::JobView>;
            job_line() -> Vec<$crate::ty::JobView>;
            this_mac() -> $crate::ty::ThisMac;
            run_details(key: String) -> Vec<String>;
            get_job(id: i64) -> Option<$crate::ty::JobView>;
            cancel_job(id: i64) -> bool;
            set_ticks(key: String, ids: Vec<String>) -> ();
            restyle(key: String, options: $crate::ty::Restyle) -> $crate::ty::JobView;
            show_more(key: String) -> $crate::ty::JobView;
            set_camera(key: String, rect: Option<$crate::ty::Rect>) -> $crate::ty::JobView;
            instagram_status() -> $crate::ty::InstagramStatus;
            instagram_save_app(app_id: String, app_secret: String) -> $crate::ty::InstagramStatus;
            instagram_connect() -> $crate::ty::InstagramStatus;
            instagram_cancel_connect() -> bool;
            instagram_remove_account(id: String) -> $crate::ty::InstagramStatus;
            instagram_check_accounts() -> Vec<$crate::ty::Account>;
            instagram_posts(video_key: Option<String>) -> Vec<$crate::ty::Post>;
            instagram_stats() -> Vec<$crate::ty::PostStats>;
            instagram_refresh_stats() -> $crate::ty::RefreshedStats;
            instagram_lessons() -> $crate::ty::Lessons;
            instagram_boost_picks() -> $crate::ty::BoostPicks;
            instagram_post(request: $crate::ty::PostRequest) -> Vec<$crate::ty::Post>;
            instagram_retry(id: String) -> $crate::ty::Post;
            instagram_remove_post(id: String) -> bool;
            instagram_boost_status() -> $crate::ty::BoostStatus;
            instagram_boost_set_up() -> $crate::ty::BoostSetup;
            instagram_boost_ad_accounts() -> Vec<$crate::ty::AdAccount>;
            instagram_boost_choose_account(id: String) -> $crate::ty::BoostStatus;
            instagram_boost_set_cap(max: u32) -> $crate::ty::BoostStatus;
            instagram_boosts() -> Vec<$crate::ty::Boost>;
            instagram_boost_start(request: $crate::ty::BoostRequest) -> $crate::ty::Boost;
            instagram_boost_refresh() -> Vec<$crate::ty::Boost>;
            instagram_boost_pause(id: String) -> $crate::ty::Boost;
            instagram_boost_resume(id: String) -> $crate::ty::Boost;
            instagram_boost_stop(id: String) -> $crate::ty::Boost;
            export_clips(key: String, ids: Vec<String>, size: String) -> $crate::ty::JobView;
            export_place(key: String) -> $crate::ty::ExportPlace;
            transcript_text(key: String) -> String;
            render_preview(key: String, clip: String, size: Option<u32>) -> $crate::ty::Preview;
            make_cover(key: String, clip: String) -> $crate::ty::PathBuf;
            storage_usage() -> $crate::ty::Usage;
            delete_video(key: String) -> $crate::ty::Freed;
            free_up_video(key: String) -> $crate::ty::Freed;
            delete_old_videos(days: u32) -> $crate::ty::Freed;
            chat_status() -> $crate::ty::Availability;
            chat_models() -> Vec<$crate::ty::ChatModel>;
            chat_open(key: String, clip: String) -> $crate::ty::ChatView;
            chat_close(key: String, clip: String) -> ();
            chat_stop(key: String, clip: String) -> ();
            chat_set_model(model: String) -> $crate::ty::Settings;
            chat_send(key: String, clip: String, text: String) -> ();
            chat_undo(key: String, clip: String) -> ();
            chat_redo(key: String, clip: String) -> ();
            chat_apply_to_all(key: String, clip: String, turn: u32) -> ();
            chat_undo_on_all(key: String, clip: String, turn: u32) -> ();
        }
    };
}
