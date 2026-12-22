//! Events for the browsers: the core emits, every open `GET /api/events` hears.

use std::sync::Arc;

use clipkit_app::{Browser, Events, Reply};
use serde_json::{json, Value};
use tokio::sync::broadcast;

/// One event as it goes out: its name and its JSON, already written.
#[derive(Clone, Debug)]
pub struct Message {
    pub name: String,
    pub data: String,
}

pub struct Broadcast(broadcast::Sender<Message>);

impl Default for Broadcast {
    fn default() -> Self {
        // A listener that falls this far behind misses events (a progress bar skipping a step), never blocks the app.
        Self(broadcast::channel(2048).0)
    }
}

impl Broadcast {
    pub fn subscribe(&self) -> broadcast::Receiver<Message> {
        self.0.subscribe()
    }
}

impl Events for Broadcast {
    fn emit(&self, channel: &str, payload: Value) {
        // Nobody listening is fine.
        let _ = self.0.send(Message { name: channel.to_string(), data: payload.to_string() });
    }
}

/// "Open this page for the person": a browser cannot be opened by the server, so the page is asked for with a `web` event,
/// `{"type":"open_url","url":...}`, which the screen opens in a tab.
pub struct WebBrowser(pub Arc<Broadcast>);

impl Browser for WebBrowser {
    fn open(&self, url: &str) -> Reply<()> {
        self.0.emit("web", json!({"type": "open_url", "url": url}));
        Ok(())
    }
}
