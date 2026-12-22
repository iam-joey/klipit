//! What the app tells the screen while something runs, and what it asks of the shell it runs in.
//!
//! One event name, one shape: the screen listens once for each channel (`engine`, `chat`, and `web` for the web app only).
//! The desktop emits an event to its window; the server sends it to every browser that listens (`GET /api/events`).

use std::sync::Arc;

use clipkit_engine::problem::Problem;
use clipkit_engine::runner::Event as RunnerEvent;
use serde::Serialize;
use serde_json::Value;

use crate::{json, Reply};

/// The name every progress message is sent under.
pub const CHANNEL: &str = "engine";
/// The name every chat message is sent under.
pub const CHAT_CHANNEL: &str = "chat";

/// Where events go.
pub trait Events: Send + Sync {
    /// Sends `payload` under the name `channel` to whoever listens. Never blocks, never fails: nobody listening is fine.
    fn emit(&self, channel: &str, payload: Value);

    /// Called for each event of the runner (a job changed), after it was emitted: the desktop shows its notification here.
    fn runner_event(&self, _event: &RunnerEvent) {}
}

/// Opens a web page for the person (the Facebook login).
pub trait Browser: Send + Sync {
    fn open(&self, url: &str) -> Reply<()>;
}

/// The shell the core runs in.
#[derive(Clone)]
pub struct Host {
    pub events: Arc<dyn Events>,
    pub browser: Arc<dyn Browser>,
}

impl Host {
    pub fn new(events: Arc<dyn Events>, browser: Arc<dyn Browser>) -> Self {
        Self { events, browser }
    }

    pub fn send(&self, channel: &str, event: &impl Serialize) {
        self.events.emit(channel, json(event));
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A speech model is downloading, or has stopped. `state` is `running`, `done`, `paused` or `failed`; a paused or
    /// failed download carries on from `done` bytes when started again.
    Download { id: String, state: &'static str, done: u64, total: u64, problem: Option<Problem> },
    /// A post to Instagram changed: a step further, done, or failed.
    Instagram { post: clipkit_instagram::queue::Post },
}
