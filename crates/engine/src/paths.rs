//! Where Clipkit keeps its files on this Mac, and how it reads and writes its records.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

use crate::problem::{Code, Problem};

/// The user's home folder.
pub fn user_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// `CLIPKIT_HOME` when set, otherwise `~/Library/Application Support/<the product's folder name>` (see [`crate::brand`]).
pub fn home() -> PathBuf {
    match std::env::var_os("CLIPKIT_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => user_home()
            .join("Library/Application Support")
            .join(crate::brand::folder()),
    }
}

/// The debug logs: `~/Library/Logs/<the product's folder name>`, or `logs` in [`home`] when `CLIPKIT_HOME` is set, so that
/// tests and trial runs keep their logs with their other files.
pub fn logs_dir() -> PathBuf {
    match std::env::var_os("CLIPKIT_HOME") {
        Some(dir) => PathBuf::from(dir).join("logs"),
        None => user_home()
            .join("Library/Logs")
            .join(crate::brand::folder()),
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

/// The speech models downloaded to this Mac.
pub fn speech_models_dir() -> PathBuf {
    home().join("models/speech")
}

/// Makes the folders the app keeps its files in (the settings, the speech models and each video's work folder), if
/// they are not there yet.
pub fn ensure_folders() -> Result<()> {
    for folder in [home(), speech_models_dir(), videos_dir()] {
        std::fs::create_dir_all(&folder)
            .with_context(|| format!("could not make the folder {}", folder.display()))?;
    }
    // What Clipkit keeps (the library of videos watched, their transcripts, settings) is for this user only, wherever the home is.
    set_mode(&home(), 0o700)?;
    Ok(())
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("could not make {} private", path.display()))
}

/// A folder that only this user can enter, made if it is not there (with its parents). Returns it.
pub fn private_dir(folder: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .with_context(|| format!("could not make the folder {}", folder.display()))?;
    set_mode(folder, 0o700)?;
    Ok(folder.to_path_buf())
}

/// Does `work` in a new empty folder for its temporary files, and removes the
/// folder afterwards. The folder is made new (an existing name, a link someone left there, is an error, not something to use)
/// and for this user only.
pub fn in_scratch_dir<T>(label: &str, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    use std::os::unix::fs::DirBuilderExt;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or_default();
    // Two calls in the same microsecond (a Mac's clock is no finer) from two threads are told apart by their number.
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "clipkit-{label}-{}-{stamp}-{number}",
        std::process::id()
    ));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .with_context(|| format!("could not make the temporary folder {}", dir.display()))?;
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
    std::fs::rename(partial(path), path)
        .with_context(|| format!("could not save {}", path.display()))
}

/// Writes a file so that a crash part-way leaves the old version in place.
pub fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(partial(path), contents)?;
    finish(path)
}

/// A data file that ships with the engine and can be replaced by the person
/// using it: the file called `name` in `home` when there is one, otherwise
/// `built_in`. A replacement is used as a whole, never merged with the built-in one.
pub fn setting_text(home: &Path, name: &str, built_in: &str) -> Result<String> {
    let file = home.join(name);
    if !file.is_file() {
        return Ok(built_in.to_string());
    }
    std::fs::read_to_string(&file)
        .map_err(|error| unreadable_setting(&file, error.to_string()).into())
}

/// Like [`setting_text`], for a file that holds JSON.
pub fn setting<T: DeserializeOwned>(home: &Path, name: &str, built_in: &str) -> Result<T> {
    let file = home.join(name);
    let text = setting_text(home, name, built_in)?;
    // The built-in files are checked by tests, so only a person's own file can fail here.
    serde_json::from_str(&text).map_err(|error| unreadable_setting(&file, error.to_string()).into())
}

fn unreadable_setting(file: &Path, reason: String) -> Problem {
    Problem::new(
        Code::BadInput,
        format!("The file {} could not be read.", file.display()),
    )
    .fix("Fix it, or delete it to use the built-in settings.")
    .detail(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;

    #[test]
    fn scratch_and_private_folders_are_for_this_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        in_scratch_dir("perm", |dir| {
            assert_eq!(mode(dir), 0o700);
            Ok(())
        })
        .unwrap();
        with_home("paths-private", || {
            ensure_folders().unwrap();
            assert_eq!(mode(&home()), 0o700);
            let made = private_dir(&home().join("tmp/model")).unwrap();
            assert_eq!(mode(&made), 0o700);
            // A second time is fine.
            private_dir(&made).unwrap();
        });
    }

    #[test]
    fn the_app_folders_are_made_where_the_home_is() {
        with_home("paths-folders", || {
            std::fs::remove_dir_all(home()).unwrap();
            ensure_folders().unwrap();
            ensure_folders().unwrap();
            for folder in [home(), speech_models_dir(), videos_dir()] {
                assert!(folder.is_dir(), "{}", folder.display());
            }
            assert!(speech_models_dir().starts_with(home()) && videos_dir().starts_with(home()));
        });
    }
}
