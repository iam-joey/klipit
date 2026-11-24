//! The Mac notification when a video's clips are ready.

use clipkit_engine::library::{JobState, Library};
use clipkit_engine::runner::{Event, JobKind};
use tauri::AppHandle;
use tauri_plugin_notification::{NotificationExt, PermissionState};

/// What the notification says under its title: how many clips, from which video, and how long it took.
fn body(clips: usize, title: &str, took_secs: Option<u64>) -> String {
    let mut body = format!("{clips} {}", if clips == 1 { "clip" } else { "clips" });
    if !title.is_empty() {
        body.push_str(&format!(" from {title}"));
    }
    if let Some(secs) = took_secs {
        body.push_str(&format!(
            " · took {} min",
            (secs as f64 / 60.0).round().max(1.0)
        ));
    }
    body
}

/// Tells the person "Your clips are ready" when a job that finds clips has finished, so that they need not watch it.
///
/// A Mac asks the person the first time an app shows a notification, and remembers the answer; there is nothing to ask before.
/// When they said no, or it cannot be shown, that is only logged: the clips are in the window either way. Clicking the
/// notification brings the app to the front, as the Mac does for any app's notification.
pub fn ready(app: &AppHandle, event: &Event) {
    let Event::Job { job } = event else { return };
    if job.kind != JobKind::Find || job.state != JobState::Done {
        return;
    }
    let notification = app.notification();
    match notification.permission_state() {
        Ok(PermissionState::Granted) => {}
        Ok(PermissionState::Denied) => {
            tracing::info!("no notification: they are turned off for the app");
            return;
        }
        _ => {
            if !matches!(
                notification.request_permission(),
                Ok(PermissionState::Granted)
            ) {
                tracing::info!("no notification: the Mac has not allowed them");
                return;
            }
        }
    }
    let video = job
        .video_key
        .as_deref()
        .and_then(|key| Library::open().ok()?.video(key).ok().flatten());
    let body = body(
        video.as_ref().map_or(0, |video| video.clips),
        job.title.as_deref().unwrap_or_default(),
        video.and_then(|video| video.took_secs),
    );
    match notification
        .builder()
        .title("Your clips are ready")
        .body(body)
        .show()
    {
        Ok(()) => tracing::info!("notification shown: the clips are ready"),
        Err(error) => tracing::warn!("the notification could not be shown: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notification_says_how_many_clips_from_which_video_and_how_long_it_took() {
        assert_eq!(
            body(24, "A long talk", Some(754)),
            "24 clips from A long talk · took 13 min"
        );
        assert_eq!(body(1, "", None), "1 clip");
        assert_eq!(body(3, "", Some(20)), "3 clips · took 1 min");
    }
}
