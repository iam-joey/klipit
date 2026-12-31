//! What the speech services billed for one video, kept with it (`speech-usage.json`), over all the runs it took.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::model::prices::SpeechUsage;
use crate::paths;

pub const USAGE_FILE: &str = "speech-usage.json";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Log {
    pub used: Vec<SpeechUsage>,
}

/// The saved log of the video in `folder`.
pub fn saved(folder: &Path) -> Log {
    paths::read_json(&folder.join(USAGE_FILE)).unwrap_or_default()
}

/// Adds `used` to the video's saved log.
pub fn add(folder: &Path, used: Vec<SpeechUsage>) -> Result<()> {
    let mut log = saved(folder);
    log.used.extend(used);
    paths::write_atomic(&folder.join(USAGE_FILE), &serde_json::to_string_pretty(&log)?)
}
