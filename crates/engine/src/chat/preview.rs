//! How the chat makes the picture after an edit. Behind one small interface so that the way it is made can change without the
//! chat noticing: today the whole clip is rendered at 720p with the Mac's encoder (8 to 27 s); a fast preview will replace
//! [`Standard`] by implementing [`Previewer`] and calling [`ClipChat::set_previewer`](super::session::ClipChat::set_previewer).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::captions;
use crate::clips::ClipFile;
use crate::effects;
use crate::export::{self, batch, Cancel, Size};
use crate::intake::Manifest;
use crate::preview;
use crate::problem::{Code, Problem};

/// Everything a previewer needs to know about the clip it is to show.
pub struct Request<'a> {
    pub home: &'a Path,
    /// The video's work folder.
    pub folder: &'a Path,
    pub manifest: &'a Manifest,
    /// The clip file on disk (already saved with the latest edit).
    pub file: &'a Path,
    pub clip: &'a ClipFile,
    /// The chat's revision of the clip: the file name of the picture, so that a newer one never overwrites an older.
    pub rev: u64,
    /// Where to put the picture. Only the newest few are kept (see [`keep_newest`]).
    pub out: &'a Path,
}

pub struct Preview {
    /// A video file the window can play.
    pub file: PathBuf,
    /// How long the parts took, for the log and the numbers: (captions, video).
    pub timing: Option<(Duration, Duration)>,
}

pub trait Previewer: Send {
    fn render(&self, request: &Request) -> Result<Preview>;
}

/// The previewer a chat starts with: the quick look (see [`crate::preview`]), a second or two after an edit.
pub fn default_previewer() -> Box<dyn Previewer> {
    Box::new(Quick)
}

/// The quick look of the clip: small, made in pieces of which only those the edit touched are made again.
pub struct Quick;

impl Previewer for Quick {
    fn render(&self, request: &Request) -> Result<Preview> {
        let look = preview::render_file(
            request.home,
            request.folder,
            request.manifest,
            request.file,
            &preview::Options::default(),
            &Cancel::default(),
        )?;
        std::fs::create_dir_all(request.out)?;
        // The look is one file that is made again at each edit; a chat keeps a file for each revision, so that the window that still shows an
        // older one (and an undo) is not changed under it. A link costs nothing, and the next look replaces the name, not the file.
        let file = request.out.join(format!("rev-{:03}.mp4", request.rev));
        let _ = std::fs::remove_file(&file);
        if std::fs::hard_link(&look.file, &file).is_err() {
            std::fs::copy(&look.file, &file)?;
        }
        let timings = look.timings;
        Ok(Preview {
            file,
            timing: Some((
                Duration::from_secs_f64(timings.captions),
                Duration::from_secs_f64((timings.total - timings.captions).max(0.0)),
            )),
        })
    }
}

/// The whole clip at 720p, as an export would make it.
pub struct Standard;

impl Previewer for Standard {
    fn render(&self, request: &Request) -> Result<Preview> {
        let fps = captions::fps_of(&request.manifest.info);
        let began = Instant::now();
        if !captions::current(request.folder, request.clip, None, Some(fps)) {
            effects::redraw(
                request.home,
                request.folder,
                request.manifest,
                std::slice::from_ref(&request.file.to_path_buf()),
            )?;
        }
        let drawn = began.elapsed();
        std::fs::create_dir_all(request.out)?;
        let made = batch::run(
            request.home,
            request.folder,
            request.manifest,
            &batch::Options {
                mode: export::Mode::Preview,
                songs: export::Songs::With,
                size: Some(Size::P720),
                out: Some(request.out),
                clip: Some(&request.clip.id),
                only: &[],
                force: false,
                picture_only: false,
            },
            &Cancel::default(),
            &mut |_| {},
        )?;
        let exported = made
            .first()
            .ok_or_else(|| Problem::new(Code::Unexpected, "The preview was not made."))?;
        if !exported.report.passed() {
            return Err(
                Problem::new(Code::Unexpected, "The preview did not pass its checks.").into(),
            );
        }
        let file = request.out.join(format!("rev-{:03}.mp4", request.rev));
        // Moved, not copied: a preview is about 20 MB, and the export's own name for it is not needed.
        if std::fs::rename(&exported.file, &file).is_err() {
            std::fs::copy(&exported.file, &file)?;
            let _ = std::fs::remove_file(&exported.file);
        }
        Ok(Preview {
            file,
            timing: Some((drawn, began.elapsed() - drawn)),
        })
    }
}

/// A preview is about 20 MB: only the newest `keep` of a folder are kept.
pub fn keep_newest(folder: &Path, keep: usize) {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("rev-"))
        })
        .collect();
    found.sort();
    for old in found.iter().take(found.len().saturating_sub(keep)) {
        let _ = std::fs::remove_file(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_previews_are_kept() {
        let folder = crate::testdir::removed(std::env::temp_dir().join(format!("clipkit-keep-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for rev in 1..=5 {
            std::fs::write(folder.join(format!("rev-{rev:03}.mp4")), b"x").unwrap();
        }
        std::fs::write(folder.join("notes.txt"), b"x").unwrap();
        keep_newest(&folder, 2);
        let mut left: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["notes.txt", "rev-004.mp4", "rev-005.mp4"]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
