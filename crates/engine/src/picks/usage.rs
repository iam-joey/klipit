//! A record of every request made to the language model for a video, so the
//! person can see how much of their plan a video took.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{AskOptions, ModelProvider, ProviderStatus};
use crate::paths;

const USAGE_FILE: &str = "pick-usage.json";

/// One request to the model, whether or not it was answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// What it was for: "window 3 of 11", "ranking", "kind of video".
    pub step: String,
    /// When it was sent, in seconds since 1970.
    pub at: u64,
    pub seconds: f64,
    pub answered: bool,
}

/// Everything asked of the model for one video, over all the runs it took.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Log {
    pub calls: Vec<Call>,
}

impl Log {
    pub fn seconds(&self) -> f64 {
        seconds(&self.calls)
    }
}

/// How long the model took over `calls`, added up.
fn seconds(calls: &[Call]) -> f64 {
    calls.iter().fold(0.0, |total, call| total + call.seconds)
}

/// The saved log of the video in `folder`.
pub fn saved(folder: &Path) -> Log {
    paths::read_json(&folder.join(USAGE_FILE)).unwrap_or_default()
}

/// Collects the requests of one run, from every thread, and adds them to the saved log.
#[derive(Default)]
pub struct Meter {
    calls: Mutex<Vec<Call>>,
}

impl Meter {
    /// A provider that does what `inner` does and notes each request under `step`.
    pub fn step<'a>(&'a self, inner: &'a dyn ModelProvider, step: impl Into<String>) -> Metered<'a> {
        Metered { inner, meter: self, step: step.into() }
    }

    /// The requests of this run, and how long the model took over them.
    pub fn this_run(&self) -> (usize, f64) {
        let calls = self.calls.lock().unwrap();
        (calls.len(), seconds(&calls))
    }

    /// Adds this run's requests to the video's saved log.
    pub fn save(&self, folder: &Path) -> Result<()> {
        let calls = self.calls.lock().unwrap();
        if calls.is_empty() {
            return Ok(());
        }
        let mut log = saved(folder);
        log.calls.extend(calls.iter().cloned());
        paths::write_atomic(&folder.join(USAGE_FILE), &serde_json::to_string_pretty(&log)?)
    }
}

pub struct Metered<'a> {
    inner: &'a dyn ModelProvider,
    meter: &'a Meter,
    step: String,
}

impl ModelProvider for Metered<'_> {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn label(&self) -> &str {
        self.inner.label()
    }

    fn status(&self) -> ProviderStatus {
        self.inner.status()
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let started = Instant::now();
        let reply = self.inner.ask_json(prompt, schema, options);
        let call = Call { step: self.step.clone(), at, seconds: (started.elapsed().as_secs_f64() * 10.0).round() / 10.0, answered: reply.is_ok() };
        self.meter.calls.lock().unwrap().push(call);
        reply
    }
}
