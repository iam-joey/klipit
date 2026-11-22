//! Where Clipkit keeps its files on this Mac, and how it reads and writes its records.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Does `work` in a new empty folder for its temporary files, and removes the
/// folder afterwards.
pub fn in_scratch_dir<T>(label: &str, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_nanos()).unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("clipkit-{label}-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let result = work(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// A saved record, or `None` when the file is missing or cannot be read as `T`.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Where a file is kept while it is being written or downloaded.
pub fn partial(path: &Path) -> PathBuf {
    path.with_extension("part")
}

/// Gives a finished partial file its real name.
pub fn finish(path: &Path) -> Result<()> {
    std::fs::rename(partial(path), path).with_context(|| format!("could not save {}", path.display()))
}

/// Writes a file so that a crash part-way leaves the old version in place.
pub fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(partial(path), contents)?;
    finish(path)
}
