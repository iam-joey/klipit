//! The things running right now that the person can stop: a download, a video.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use clipkit_engine::export::Cancel;

#[derive(Default, Clone)]
pub struct Jobs(Arc<Mutex<HashMap<String, Cancel>>>);

impl Jobs {
    /// Registers a job. `None` when one with this name is already running, so a button pressed twice starts it once.
    pub fn start(&self, name: &str) -> Option<Cancel> {
        let mut running = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if running.contains_key(name) {
            return None;
        }
        let cancel = Cancel::default();
        running.insert(name.to_string(), cancel.clone());
        Some(cancel)
    }

    /// Stops a job. Says whether there was one.
    pub fn cancel(&self, name: &str) -> bool {
        let running = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        running.get(name).map(Cancel::cancel).is_some()
    }

    pub fn finish(&self, name: &str) {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_starts_once_and_can_be_stopped() {
        let jobs = Jobs::default();
        let cancel = jobs.start("download:whisper").expect("first start");
        assert!(jobs.start("download:whisper").is_none());
        assert!(!cancel.is_cancelled());
        assert!(jobs.cancel("download:whisper"));
        assert!(cancel.is_cancelled());
        jobs.finish("download:whisper");
        assert!(!jobs.cancel("download:whisper"));
        assert!(jobs.start("download:whisper").is_some());
    }
}
