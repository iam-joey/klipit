//! What the engine tells the window while something runs. One event name, one shape: the front end listens once.

use clipkit_engine::problem::Problem;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::updates::Status;

/// The name every progress message is sent under.
pub const CHANNEL: &str = "engine";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A speech model is downloading, or has stopped. `state` is `running`, `done`, `paused` or `failed`; a paused or
    /// failed download carries on from `done` bytes when started again.
    Download {
        id: String,
        state: &'static str,
        done: u64,
        total: u64,
        problem: Option<Problem>,
    },
    /// The app's own update: looked for, downloading, ready to install.
    Update { status: Status },
    /// A post to Instagram changed: a step further, done, or failed.
    Instagram { post: clipkit_instagram::queue::Post },
}

pub fn send(app: &AppHandle, event: &impl Serialize) {
    // A window that is gone has nobody to tell.
    let _ = app.emit(CHANNEL, event);
}
