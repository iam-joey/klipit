//! Where Clipkit keeps its files on this computer, and how it reads and writes its records.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

use crate::problem::{Code, Problem};

/// The user's home folder (`HOME`, or `USERPROFILE` on Windows).
pub fn user_home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The systems Clipkit runs on, for where each keeps an app's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Other,
}

impl Os {
    pub const THIS: Os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Other
    };
}

/// Where `os` keeps an app's data folder named `folder`: `~/Library/Application Support/<folder>` on a Mac (so that what the Mac app has kept is found),
/// `%APPDATA%\<folder>` on Windows, and on Linux (and the like) `$XDG_DATA_HOME/<folder in lower case>` or `~/.local/share/<...>`.
pub fn default_home(os: Os, home: &Path, xdg_data_home: Option<&Path>, app_data: Option<&Path>, folder: &str) -> PathBuf {
    match os {
        Os::Mac => home.join("Library/Application Support").join(folder),
        Os::Windows => app_data.map_or_else(|| home.join("AppData/Roaming"), Path::to_path_buf).join(folder),
        Os::Other => xdg_data_home
            .filter(|dir| dir.is_absolute())
            .map_or_else(|| home.join(".local/share"), Path::to_path_buf)
            .join(folder.to_lowercase().replace(' ', "-")),
    }
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Where everything is kept: `CLIPKIT_HOME` when set (tests and trial runs), otherwise `CLIPKIT_DATA_DIR` when set (a Docker volume, a server's data
/// folder), otherwise the system's own place for an app's data ([`default_home`], with the product's folder name: see [`crate::brand`]).
pub fn home() -> PathBuf {
    chosen_home().unwrap_or_else(|| {
        default_home(Os::THIS, &user_home(), env_dir("XDG_DATA_HOME").as_deref(), env_dir("APPDATA").as_deref(), crate::brand::folder())
    })
}

/// The data folder when it was chosen (`CLIPKIT_HOME` or `CLIPKIT_DATA_DIR`), not when it is the system's own place for it.
pub fn chosen_home() -> Option<PathBuf> {
    env_dir("CLIPKIT_HOME").or_else(|| env_dir("CLIPKIT_DATA_DIR"))
}

/// The debug logs: `~/Library/Logs/<the product's folder name>` on a Mac, otherwise (and whenever `CLIPKIT_HOME` or `CLIPKIT_DATA_DIR` is set, so
/// that tests, trial runs and a Docker volume keep their logs with their other files) `logs` in [`home`].
pub fn logs_dir() -> PathBuf {
    if chosen_home().is_some() || Os::THIS != Os::Mac {
        return home().join("logs");
    }
    user_home().join("Library/Logs").join(crate::brand::folder())
}

/// Helper programs Clipkit manages itself, such as its copy of yt-dlp.
pub fn tools_dir() -> PathBuf {
    home().join("tools")
}

/// One work folder per video.
pub fn videos_dir() -> PathBuf {
    home().join("videos")
}

/// Where the models are kept: `CLIPKIT_MODELS_DIR` when set (Clipkit Cloud: one folder for every user, so each model is downloaded once), otherwise
/// `models` in [`home`].
fn models_dir() -> PathBuf {
    env_dir("CLIPKIT_MODELS_DIR").unwrap_or_else(|| home().join("models"))
}

/// The speech models downloaded to this computer.
pub fn speech_models_dir() -> PathBuf {
    models_dir().join("speech")
}

/// The networks for faces and the person cut-out that are fetched the first time they are needed (see `matte::onnx`).
pub fn vision_models_dir() -> PathBuf {
    models_dir().join("vision")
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

/// Makes `path` for its owner only. Windows keeps a user's profile private already, so there is nothing to set.
#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("could not make {} private", path.display()))
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// Makes the folder `path` (and its parents), for its owner only where the system has such a thing.
fn make_private(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(path)
}

/// A folder that only this user can enter, made if it is not there (with its parents). Returns it.
pub fn private_dir(folder: &Path) -> Result<PathBuf> {
    make_private(folder)
        .with_context(|| format!("could not make the folder {}", folder.display()))?;
    set_mode(folder, 0o700)?;
    Ok(folder.to_path_buf())
}

/// Does `work` in a new empty folder for its temporary files, and removes the
/// folder afterwards. The folder is made new (an existing name, a link someone left there, is an error, not something to use)
/// and for this user only.
pub fn in_scratch_dir<T>(label: &str, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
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
    #[cfg(unix)]
    let made = {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&dir)
    };
    #[cfg(not(unix))]
    let made = std::fs::create_dir(&dir);
    made.with_context(|| format!("could not make the temporary folder {}", dir.display()))?;
    // Removed however the work ends, a panic too.
    struct Gone<'a>(&'a Path);
    impl Drop for Gone<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0);
        }
    }
    let _gone = Gone(&dir);
    work(&dir)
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
    fn each_system_keeps_its_data_where_it_keeps_the_data_of_an_app() {
        let home = Path::new("/home/me");
        assert_eq!(default_home(Os::Mac, home, None, None, "Clipkit"), Path::new("/home/me/Library/Application Support/Clipkit"));
        assert_eq!(default_home(Os::Other, home, None, None, "Clipkit"), Path::new("/home/me/.local/share/clipkit"));
        assert_eq!(default_home(Os::Other, home, Some(Path::new("/xdg")), None, "Clipkit Pro"), Path::new("/xdg/clipkit-pro"));
        // A relative XDG_DATA_HOME is not a place (the XDG rules say to ignore it).
        assert_eq!(default_home(Os::Other, home, Some(Path::new("rel")), None, "Clipkit"), Path::new("/home/me/.local/share/clipkit"));
        assert_eq!(default_home(Os::Windows, Path::new("C:/Users/me"), None, Some(Path::new("C:/Users/me/AppData/Roaming")), "Clipkit"), Path::new("C:/Users/me/AppData/Roaming/Clipkit"));
        assert_eq!(default_home(Os::Windows, Path::new("C:/Users/me"), None, None, "Clipkit"), Path::new("C:/Users/me/AppData/Roaming/Clipkit"));
    }

    #[test]
    fn the_data_folder_can_be_chosen_and_the_home_variable_wins() {
        let _lock = crate::process::HOME_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let (home, data) = (std::env::var_os("CLIPKIT_HOME"), std::env::var_os("CLIPKIT_DATA_DIR"));
        std::env::set_var("CLIPKIT_HOME", "/tmp/ck-home");
        std::env::set_var("CLIPKIT_DATA_DIR", "/tmp/ck-data");
        assert_eq!(super::home(), Path::new("/tmp/ck-home"));
        std::env::remove_var("CLIPKIT_HOME");
        assert_eq!(super::home(), Path::new("/tmp/ck-data"));
        assert_eq!(logs_dir(), Path::new("/tmp/ck-data/logs"));
        assert_eq!(speech_models_dir(), Path::new("/tmp/ck-data/models/speech"));
        assert_eq!(vision_models_dir(), Path::new("/tmp/ck-data/models/vision"));
        std::env::set_var("CLIPKIT_MODELS_DIR", "/tmp/ck-shared");
        assert_eq!(speech_models_dir(), Path::new("/tmp/ck-shared/speech"), "one shared folder of models (Clipkit Cloud)");
        assert_eq!(vision_models_dir(), Path::new("/tmp/ck-shared/vision"));
        std::env::remove_var("CLIPKIT_MODELS_DIR");
        std::env::set_var("CLIPKIT_DATA_DIR", "");
        assert!(!super::home().starts_with("/tmp/ck-data"), "an empty value is not a folder");
        for (name, value) in [("CLIPKIT_HOME", home), ("CLIPKIT_DATA_DIR", data)] {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }

    #[cfg(unix)]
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
