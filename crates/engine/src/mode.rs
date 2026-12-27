//! Which way the engine is run: on one person's own computer (the desktop app, a self-hosted server), or as a worker of Clipkit Cloud
//! (`CLIPKIT_MODE=cloud`), where many people share one machine and each has a home folder of their own.
//!
//! Everything that only applies in the cloud asks [`mode`] (or [`is_cloud`]); with the variable unset, nothing changes.

use std::path::{Component, Path, PathBuf};

use crate::paths;
use crate::problem::{Code, Problem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Cloud,
    Local,
}

impl Mode {
    /// The word the web UI reads (`mode` in the settings).
    pub fn name(self) -> &'static str {
        match self {
            Mode::Cloud => "cloud",
            Mode::Local => "local",
        }
    }
}

/// The mode this process runs in: `CLIPKIT_MODE=cloud` is the cloud; anything else (or nothing) is local. Read at every call, so a test can change it.
pub fn mode() -> Mode {
    match std::env::var("CLIPKIT_MODE") {
        Ok(value) if value.trim().eq_ignore_ascii_case("cloud") => Mode::Cloud,
        _ => Mode::Local,
    }
}

pub fn is_cloud() -> bool {
    mode() == Mode::Cloud
}

/// The answer for a command that cannot work in the cloud (a folder of the server's disk, a native dialog, the operator's own keys).
pub fn refused(what: &str) -> Problem {
    Problem::new(Code::BadInput, format!("{what} is not available in Clipkit Cloud."))
        .fix("Use the upload button or paste a link; your clips can be downloaded from the page.")
}

/// `Ok` in the local mode; in the cloud the problem for a command that must not run there.
pub fn not_in_cloud(what: &str) -> Result<(), Problem> {
    if is_cloud() {
        Err(refused(what))
    } else {
        Ok(())
    }
}

/// The path to use for `requested` in the cloud: it must be a full path with no `..` that, once links are followed, is inside the home folder
/// ([`paths::home`]). A file that does not exist yet is judged by the nearest folder that does, so a link in the way is still seen.
/// In the local mode every path is taken as it is.
pub fn confine(requested: &Path) -> Result<PathBuf, Problem> {
    if !is_cloud() {
        return Ok(requested.to_path_buf());
    }
    let outside = || Problem::new(Code::BadInput, "That file or folder is outside your Clipkit space.").fix("Upload the file instead of pointing at a place on the server.");
    let text = requested.to_string_lossy();
    if text.contains('\0') || !requested.is_absolute() || requested.components().any(|part| part == Component::ParentDir) {
        return Err(outside());
    }
    let home = paths::home().canonicalize().map_err(|_| outside())?;
    // Follow links as far as the path exists; what is left (not made yet) has no links and, with no `..`, cannot climb out.
    let mut existing = requested.to_path_buf();
    let mut rest = Vec::new();
    let real = loop {
        match existing.canonicalize() {
            Ok(real) => break real,
            Err(_) => {
                let Some(name) = existing.file_name().map(|name| name.to_os_string()) else { return Err(outside()) };
                rest.push(name);
                if !existing.pop() {
                    return Err(outside());
                }
            }
        }
    };
    let full = rest.iter().rev().fold(real, |path, name| path.join(name));
    if full.starts_with(&home) {
        Ok(full)
    } else {
        Err(outside())
    }
}

/// [`confine`] for a path written as text.
pub fn confine_text(requested: &str) -> Result<String, Problem> {
    confine(Path::new(requested)).map(|path| path.to_string_lossy().into_owned())
}

/// Whether `input` of "Find clips" is a web link (`http(s)://`) and not a file on disk.
pub fn is_link(input: &str) -> bool {
    let input = input.trim();
    input.starts_with("https://") || input.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;

    #[test]
    fn a_path_inside_the_home_is_kept_and_everything_else_is_refused_in_the_cloud_only() {
        with_home("mode-confine", || {
            let home = paths::home();
            std::fs::create_dir_all(home.join("uploads")).unwrap();
            std::fs::write(home.join("uploads/a.mp4"), b"x").unwrap();
            let outside = home.parent().unwrap().join("mode-confine-outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("secret.mp4"), b"x").unwrap();
            std::os::unix::fs::symlink(&outside, home.join("uploads/escape")).unwrap();

            std::env::set_var("CLIPKIT_MODE", "cloud");
            assert!(confine(&home.join("uploads/a.mp4")).is_ok());
            assert!(confine(&home.join("uploads/new-file.mp4")).is_ok(), "a file not made yet");
            assert!(confine(Path::new("/etc/passwd")).is_err());
            assert!(confine(Path::new("uploads/a.mp4")).is_err(), "not a full path");
            assert!(confine(&home.join("uploads/../../mode-confine-outside/secret.mp4")).is_err(), "a ..");
            assert!(confine(&home.join("uploads/escape/secret.mp4")).is_err(), "a link that leads out");
            assert!(confine(&home.join("uploads/escape/not-yet.mp4")).is_err(), "a new file below a link that leads out");
            assert!(confine(&outside.join("secret.mp4")).is_err());

            std::env::remove_var("CLIPKIT_MODE");
            assert_eq!(confine(Path::new("/etc/passwd")).unwrap(), PathBuf::from("/etc/passwd"), "local: as it was");
            std::fs::remove_dir_all(&outside).unwrap();
        });
    }

    #[test]
    fn only_the_word_cloud_makes_the_cloud() {
        with_home("mode-name", || {
            for (value, expected) in [(None, Mode::Local), (Some(""), Mode::Local), (Some("local"), Mode::Local), (Some("Cloud"), Mode::Cloud), (Some(" cloud "), Mode::Cloud)] {
                match value {
                    Some(value) => std::env::set_var("CLIPKIT_MODE", value),
                    None => std::env::remove_var("CLIPKIT_MODE"),
                }
                assert_eq!(mode(), expected, "{value:?}");
            }
            std::env::remove_var("CLIPKIT_MODE");
            assert_eq!(Mode::Cloud.name(), "cloud");
        });
    }
}
