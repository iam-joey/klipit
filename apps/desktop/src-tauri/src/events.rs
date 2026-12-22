//! What the shell tells the window while something runs. The core's events (`clipkit_app::events`) go out through [`WindowEvents`]; the
//! app's own update has one more, here.

use clipkit_app::{Browser, Events};
use clipkit_engine::problem::Problem;
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};

use crate::commands::open_with_mac;
use crate::updates::Status;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// The app's own update: looked for, downloading, ready to install.
    Update { status: Status },
}

pub fn send(app: &AppHandle, event: &impl Serialize) {
    // A window that is gone has nobody to tell.
    let _ = app.emit(clipkit_app::ENGINE_CHANNEL, event);
}

/// The core's events, emitted to the window; a finished job also shows the Mac's notification.
pub struct WindowEvents(pub AppHandle);

impl Events for WindowEvents {
    fn emit(&self, channel: &str, payload: Value) {
        let _ = self.0.emit(channel, payload);
    }

    fn runner_event(&self, event: &clipkit_engine::runner::Event) {
        crate::notify::ready(&self.0, event);
    }
}

/// The person's own browser, through the Mac's `open`.
pub struct MacBrowser;

impl Browser for MacBrowser {
    fn open(&self, url: &str) -> Result<(), Problem> {
        open_with_mac(&[url.as_ref()])
    }
}
