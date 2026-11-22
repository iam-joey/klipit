//! Where Clipkit keeps its files on this Mac, and how it reads and writes its records.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

/// The user's home folder.
pub fn user_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// `CLIPKIT_HOME` when set, otherwise `~/Library/Application Support/Clipkit`.
pub fn home() -> PathBuf {
    match std::env::var_os("CLIPKIT_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => user_home().join("Library/Application Support/Clipkit"),
    }
}

/// Helper programs Clipkit manages itself, such as its copy of yt-dlp.
pub fn tools_dir() -> PathBuf {
    home().join("tools")
}

/// One work folder per video.
pub fn videos_dir() -> PathBuf {
    home().join("videos")
}

/// A saved record, or `None` when the file is missing or cannot be read as `T`.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Writes a file so that a crash part-way leaves the old version in place.
pub fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("part");
    std::fs::write(&partial, contents)?;
    std::fs::rename(&partial, path).with_context(|| format!("could not save {}", path.display()))
}
