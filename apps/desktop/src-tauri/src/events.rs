//! What the engine tells the window while something runs. One event name, one shape: the front end listens once.

use clipkit_engine::problem::Problem;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// The name every progress message is sent under.
pub const CHANNEL: &str = "engine";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A speech model is downloading, or has stopped. `state` is `running`, `done`, `paused` or `failed`; a paused or
    /// failed download carries on from `done` bytes when started again.
    Download { id: String, state: &'static str, done: u64, total: u64, problem: Option<Problem> },
    /// A video is being made. `state` is `starting` or `finished` for the phase `number` (counting from 1), `working` for
    /// a line about how a long phase is going, `done`, `failed` or `cancelled`.
    Video { job: String, state: &'static str, number: Option<usize>, phase: Option<&'static str>, note: Option<String>, fraction: Option<f64>, problem: Option<Problem> },
}

pub fn send(app: &AppHandle, event: &Event) {
    // A window that is gone has nobody to tell.
    let _ = app.emit(CHANNEL, event);
}
