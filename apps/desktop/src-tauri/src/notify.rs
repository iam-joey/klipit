//! The Mac notification when a video's clips are ready.

use clipkit_engine::library::{JobState, Library};
use clipkit_engine::runner::{Event, JobKind};
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// Tells the person when a job that finds clips has finished, so that they need not watch it.
pub fn ready(app: &AppHandle, event: &Event) {
    let Event::Job { job } = event else { return };
    if job.kind != JobKind::Find || job.state != JobState::Done {
        return;
    }
    let clips = job
        .video_key
        .as_deref()
        .and_then(|key| Library::open().ok()?.video(key).ok().flatten())
        .map_or(0, |video| video.clips);
    let title = job.title.clone().unwrap_or_default();
    let body = format!(
        "{clips} {} ready to look at{}",
        if clips == 1 { "clip is" } else { "clips are" },
        if title.is_empty() {
            String::new()
        } else {
            format!(" from {title}")
        }
    );
    let _ = app
        .notification()
        .builder()
        .title(clipkit_engine::brand::name())
        .body(body)
        .show();
}
