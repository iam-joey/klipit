//! The pictures that ship with the app for a background of the list (`catalog::Background::Head`): our own drawings, built into the program.
//!
//! A clip's style names its background picture by the full path of a file (`clips::Background::Image`), so a picture of the app's own is put in the
//! Clipkit home folder (`art`) the first time it is chosen, and that file is what the clip names. It is put back when it has gone ([`restore`]): a clip made
//! on one Mac and opened on another, or a home folder that was tidied.

use std::path::{Path, PathBuf};

use anyhow::Result;

/// The folder of the Clipkit home folder the pictures are put in.
const FOLDER: &str = "art";
/// A head in profile drawn in thin pale lines on black, with a dark box for the picture (`packages/captions/scripts/make-head-art.mjs` draws it).
pub const HEAD: &str = "head-1.png";
const PICTURES: [(&str, &[u8]); 1] = [(HEAD, include_bytes!("art/head.png"))];

/// The file of the picture `name` in the home folder `home`, written there if it is not.
pub fn file(home: &Path, name: &str) -> Result<PathBuf> {
    let path = home.join(FOLDER).join(name);
    let bytes = PICTURES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, bytes)| *bytes)
        .ok_or_else(|| anyhow::anyhow!("\"{name}\" is not a picture of the app's"))?;
    if !path
        .metadata()
        .is_ok_and(|found| found.len() == bytes.len() as u64)
    {
        std::fs::create_dir_all(home.join(FOLDER))?;
        // (Under a name of this call's own: two may want the picture at once.)
        static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let partial = path.with_extension(format!(
            "{}-{}.part",
            std::process::id(),
            CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&partial, bytes)?;
        std::fs::rename(&partial, &path)?;
    }
    Ok(path)
}

/// Puts back the picture at `path` when it is one of the app's own (a file of that name in an `art` folder) and is not there. Any other path is left alone.
pub fn restore(path: &Path) {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let in_art = path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|folder| folder == FOLDER);
    if in_art && !path.is_file() {
        if let Some(home) = path.parent().and_then(Path::parent) {
            let _ = file(home, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_the_apps_is_put_in_the_home_folder_once_and_put_back_when_it_has_gone() {
        let home = crate::process::scratch("studio-art");
        let path = file(&home, HEAD).unwrap();
        assert_eq!(path, home.join("art").join(HEAD));
        assert_eq!(std::fs::read(&path).unwrap()[..4], [0x89, b'P', b'N', b'G']);
        std::fs::remove_file(&path).unwrap();
        restore(&path);
        assert!(path.is_file());
        // A picture of the person's own is never made up, and a name that is not the app's is refused.
        let own = home.join("pictures").join("mine.png");
        restore(&own);
        assert!(!own.exists());
        assert!(file(&home, "other.png").is_err());
    }
}
