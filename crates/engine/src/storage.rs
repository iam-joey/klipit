//! What Clipkit keeps on this Mac for each video, how much room it takes, and giving the room back.
//!
//! A video's work folder (`videos/<key>` in Clipkit's home) holds the downloaded picture and sound, the transcript, the clips and
//! their previews. Left alone, every video ever made stays there. This module measures them, and removes them in two ways:
//!
//! * [`delete_video`] takes the whole video away: its folder and its place in the library. Finished clips in the export folder are
//!   not Clipkit's to remove and are never touched.
//! * [`free_up`] takes only what is big and can be made again (the downloaded picture and the temporary pieces of the quick looks)
//!   and leaves the transcript, the clips, their previews and their pictures, so that the video can still be looked at.
//!
//! Nothing here knows whether a job is working on the video: the runner checks that (see `Runner::delete_video`), and a window
//! never calls this module directly. What it does guard is the path: only a folder that is really inside the videos folder is
//! ever removed, never one that is a link, and never when a finished clip is kept inside it.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;

use crate::intake::{self, Kind};
use crate::library::{Library, VideoState};
use crate::paths;
use crate::problem::{Code, Problem};

/// How much of the room Clipkit takes is one video's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VideoUse {
    pub key: String,
    pub title: String,
    pub state: VideoState,
    /// Unix seconds: when the video was last worked on.
    pub updated_at: i64,
    pub clips: usize,
    /// Everything the video keeps, in bytes.
    pub bytes: u64,
    /// What [`free_up`] would give back, in bytes.
    pub freeable_bytes: u64,
}

/// The room Clipkit takes on this Mac.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Usage {
    /// All of Clipkit's home folder: the videos, the speech models, the settings.
    pub total_bytes: u64,
    /// The part of it that is videos.
    pub videos_bytes: u64,
    /// The videos, the biggest first.
    pub videos: Vec<VideoUse>,
}

/// What a removal gave back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Freed {
    pub videos: usize,
    pub bytes: u64,
    /// Videos left alone because they are being worked on.
    pub skipped: usize,
}

impl Freed {
    pub fn add(&mut self, other: Freed) {
        self.videos += other.videos;
        self.bytes += other.bytes;
        self.skipped += other.skipped;
    }
}

/// The size of everything in `path`, in bytes. A link is counted as a link and never followed, so a link out of the folder does
/// not count what is behind it; what cannot be read counts as nothing.
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = path.symlink_metadata() else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries.flatten().map(|entry| size_of(&entry.path())).sum()
}

/// The room every video takes, the biggest first, and the room all of Clipkit takes.
pub fn usage() -> Result<Usage> {
    let library = Library::open()?;
    let mut videos: Vec<VideoUse> = library
        .videos()?
        .into_iter()
        .map(|video| {
            let folder = paths::videos_dir().join(&video.key);
            // A key that is not a folder name of ours has no folder: it takes nothing and frees nothing.
            let ours = intake::is_key(&video.key);
            VideoUse {
                bytes: if ours { size_of(&folder) } else { 0 },
                freeable_bytes: if ours {
                    freeable(&folder).iter().map(|path| size_of(path)).sum()
                } else {
                    0
                },
                key: video.key,
                title: video.title,
                state: video.state,
                updated_at: video.updated_at,
                clips: video.clips,
            }
        })
        .collect();
    videos.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.key.cmp(&b.key)));
    Ok(Usage {
        total_bytes: size_of(&paths::home()),
        // The whole videos folder, so that what a video left behind that the library no longer lists still counts.
        videos_bytes: size_of(&paths::videos_dir()),
        videos,
    })
}

/// The videos not worked on for `days` days, as of `now` (Unix seconds).
pub fn older_than(days: u32, now: i64) -> Result<Vec<VideoUse>> {
    let cutoff = now - i64::from(days) * 24 * 60 * 60;
    Ok(usage()?
        .videos
        .into_iter()
        .filter(|video| video.updated_at < cutoff)
        .collect())
}

/// What is said when a video's files are asked for while a job is on it.
pub fn still_working() -> Problem {
    Problem::new(Code::Busy, "This video is being worked on right now.")
        .fix("Stop it first (Cancel), then delete it.")
}

/// Whether the library says a job is on the video. For a command line, which has no runner to ask: the app's runner knows better
/// (see `Runner::delete_video`), and a video that was being made when the app was closed counts as working until it is opened again.
pub fn library_says_working(key: &str) -> Result<bool> {
    let library = Library::open()?;
    Ok(library
        .video(key)?
        .is_some_and(|video| video.state == VideoState::Working)
        || library
            .unfinished_jobs()?
            .iter()
            .any(|job| job.video_key.as_deref() == Some(key)))
}

fn unknown_video() -> Problem {
    Problem::new(Code::BadInput, "That is not a video Clipkit knows.")
}

fn unsafe_folder(key: &str, why: &str) -> Problem {
    Problem::new(
        Code::BadInput,
        "This video's folder is not where Clipkit keeps it, so it was left alone.",
    )
    .fix("Delete it yourself in Finder if you want it gone.")
    .detail(format!("{key}: {why}"))
}

/// The work folder of video `key` as it really is on the disk, or `None` when there is none. Only a folder that is a real
/// folder (not a link) directly inside the videos folder is ever returned, so that whatever is done to it stays in there.
fn folder_of(key: &str) -> Result<Option<PathBuf>> {
    if !intake::is_key(key) {
        return Err(unknown_video().into());
    }
    let Ok(root) = paths::videos_dir().canonicalize() else {
        return Ok(None); // no videos folder, so no video
    };
    let folder = root.join(key);
    let meta = match folder.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unsafe_folder(key, &error.to_string()).into()),
    };
    if meta.file_type().is_symlink() {
        return Err(unsafe_folder(key, "it is a link").into());
    }
    if !meta.is_dir() {
        return Err(unsafe_folder(key, "it is not a folder").into());
    }
    match folder.canonicalize() {
        Ok(real) if real.parent() == Some(root.as_path()) => Ok(Some(real)),
        _ => Err(unsafe_folder(key, "it is outside the videos folder").into()),
    }
}

/// Refuses to remove a folder that holds a finished clip: the export folder is meant to be somewhere else, and what was exported
/// is the person's, not Clipkit's.
fn keeps_no_exports(key: &str, folder: &Path, library: &Library) -> Result<()> {
    let ours = paths::videos_dir().join(key);
    let inside = |path: &Path| path.starts_with(folder) || path.starts_with(&ours);
    let kept_inside = inside(&crate::settings::load().export_folder())
        || library
            .clips(key)?
            .iter()
            .flat_map(|clip| clip.exported.iter())
            .any(|(_, file)| inside(file));
    if kept_inside {
        return Err(Problem::new(
            Code::BadInput,
            "Finished clips of this video are saved inside its work folder, so it was not deleted.",
        )
        .fix("Move them to another folder first, or choose another export folder in Settings.")
        .into());
    }
    Ok(())
}

/// Deletes a video: its work folder, its clips and jobs in the library and its link. The finished clips in the export folder stay.
/// Asking again for one that is gone is fine. The caller has made sure that no job is working on it. Returns what was freed.
pub fn delete_video(key: &str) -> Result<Freed> {
    let library = Library::open()?;
    let folder = folder_of(key)?;
    let existed = folder.is_some() || library.video(key)?.is_some();
    let bytes = match &folder {
        Some(folder) => {
            keeps_no_exports(key, folder, &library)?;
            // Clipkit Cloud: the video's objects in the bucket go first (if the bucket cannot be reached the video stays, and can be deleted again).
            crate::objects::forget_video(key)?;
            let bytes = size_of(folder);
            std::fs::remove_dir_all(folder).map_err(|error| {
                Problem::new(Code::Unexpected, "The video could not be deleted.")
                    .fix("Close anything that is using its files and try again.")
                    .detail(format!("{}: {error}", folder.display()))
            })?;
            bytes
        }
        None => {
            crate::objects::forget_video(key)?;
            0
        }
    };
    // The folder first: if it could not be removed the video is still listed and can be deleted again.
    library.forget_video(key)?;
    intake::forget_links_to(key)?;
    tracing::info!(video = key, bytes, "video deleted");
    Ok(Freed {
        videos: usize::from(existed),
        bytes,
        skipped: 0,
    })
}

/// What [`free_up`] removes: the downloaded picture, the pieces the quick looks are made from, and what is half-downloaded.
/// None of it holds anything that cannot be made again, and none of it is the transcript, a clip or a preview.
fn freeable(folder: &Path) -> Vec<PathBuf> {
    let mut found = vec![
        folder.join("sections"),
        folder.join(crate::preview::DRAFTS_FOLDER),
        // The small copies the studio screen plays: made again when a clip is opened in it.
        folder.join(crate::studio::copy::FOLDER),
        // What a gaming find that was stopped left behind: the pictures cut for the model, the chat replay, the joined sound of its windows.
        folder.join(crate::gaming::FRAMES_FOLDER),
        folder.join(crate::gaming::CHAT_FILE),
        folder.join(crate::gaming::regions::FOLDER).join(intake::SPEECH_FILE),
    ];
    // What the chat editor made to show its edits: a look is made again when it is asked for.
    if let Ok(chats) = std::fs::read_dir(folder.join(crate::chat::session::CHATS_FOLDER)) {
        found.extend(chats.flatten().map(|chat| chat.path().join("previews")));
    }
    found.extend(partial_files(folder));
    found.retain(|path| path.symlink_metadata().is_ok());
    found
}

/// The files being downloaded or written (`.part`) in the folder itself (those of the pictures are in `sections`, which goes whole).
fn partial_files(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "part")
        })
        .collect()
}

/// Frees the room a video takes up that can be had again: the downloaded picture and temporary pieces. The transcript, the clips
/// and their previews and pictures stay, so the video can still be looked at; anything that needs the picture downloads it again
/// from the link (a video that came from a file on this Mac reads that file again). The caller has made sure that no job is working
/// on it. Returns what was freed.
pub fn free_up(key: &str) -> Result<Freed> {
    let Some(folder) = folder_of(key)? else {
        return Ok(Freed::default());
    };
    let mut bytes = 0;
    for path in freeable(&folder) {
        // A piece is never anything but a file or a folder inside this folder; a link is only unlinked, never followed.
        let size = size_of(&path);
        let meta = path.symlink_metadata();
        let removed = match meta {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(_) => continue,
        };
        removed.map_err(|error| {
            Problem::new(
                Code::Unexpected,
                "Some of the video's files could not be removed.",
            )
            .fix("Close anything that is using them and try again.")
            .detail(format!("{}: {error}", path.display()))
        })?;
        bytes += size;
    }
    // The video's own record no longer lists the picture, so that the next job that needs it fetches it.
    intake::forget_sections(&folder)?;
    tracing::info!(video = key, bytes, "video freed up");
    Ok(Freed {
        videos: 1,
        bytes,
        skipped: 0,
    })
}

/// Whether the video's picture is a download that was freed (a link whose parts are not on this Mac): what a later edit that
/// needs the picture has to say.
pub fn needs_download(key: &str) -> bool {
    let Ok(Some(folder)) = folder_of(key) else {
        return false;
    };
    // Object storage (Clipkit Cloud) has the picture: the next job brings it back, nothing is downloaded again.
    if crate::objects::holds_sources(key) {
        return false;
    }
    intake::open(&folder).is_ok_and(|manifest| {
        manifest.info.kind == Kind::Link
            && !manifest
                .sections
                .iter()
                .any(|section| folder.join(&section.file).is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;

    /// A video as the engine leaves it: a manifest, a transcript, a downloaded picture, a clip with its preview and a library row.
    fn make_video(key: &str, kind: Kind) -> PathBuf {
        let folder = paths::videos_dir().join(key);
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        std::fs::create_dir_all(folder.join("previews")).unwrap();
        std::fs::create_dir_all(folder.join("posters")).unwrap();
        std::fs::create_dir_all(folder.join("clips")).unwrap();
        std::fs::create_dir_all(folder.join("drafts/c1")).unwrap();
        std::fs::create_dir_all(folder.join("chat/c1/previews")).unwrap();
        std::fs::write(
            folder.join("sections/00000000-00060000-1080.mp4"),
            vec![0u8; 5000],
        )
        .unwrap();
        std::fs::write(
            folder.join("sections/00060000-00120000-1080.mp4.part"),
            vec![0u8; 700],
        )
        .unwrap();
        std::fs::write(folder.join("audio.m4a.part"), vec![0u8; 100]).unwrap();
        std::fs::write(folder.join("drafts/c1/piece.mp4"), vec![0u8; 300]).unwrap();
        std::fs::write(folder.join("chat/c1/previews/rev-001.mp4"), vec![0u8; 200]).unwrap();
        std::fs::write(folder.join("chat/c1/history.json"), "{}").unwrap();
        std::fs::write(folder.join("audio.m4a"), vec![0u8; 400]).unwrap();
        std::fs::write(folder.join("speech.wav"), vec![0u8; 600]).unwrap();
        std::fs::write(folder.join("transcript.json"), "{}").unwrap();
        std::fs::write(folder.join("previews/c1.mp4"), vec![0u8; 900]).unwrap();
        std::fs::write(folder.join("posters/c1.jpg"), "x").unwrap();
        std::fs::write(folder.join("clips/c1.json"), "{}").unwrap();
        let section = intake::Section {
            start: 0.0,
            end: 60.0,
            max_height: 1080,
            min_height: 0,
            file: "sections/00000000-00060000-1080.mp4".into(),
            source_start: 0.0,
            match_score: 1.0,
        };
        let manifest = intake::Manifest {
            info: intake::VideoInfo {
                key: key.into(),
                kind,
                origin: format!("https://www.youtube.com/watch?v={key}"),
                title: format!("Video {key}"),
                channel: None,
                duration: 120.0,
                width: 1920,
                height: 1080,
                fps: 30.0,
                chapters: Vec::new(),
                has_captions: false,
                description: None,
                language: None,
            },
            audio: Some("audio.m4a".into()),
            speech: "speech.wav".into(),
            sections: vec![section],
            voice_in_parts: false,
        };
        std::fs::write(
            folder.join("video.json"),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        let library = Library::open().unwrap();
        library
            .upsert_video(
                key,
                &manifest.info.origin,
                &manifest.info.title,
                None,
                (120.0, 1920, 1080),
            )
            .unwrap();
        library
            .upsert_clip(key, "c1", "A clip", 8.0, None, true)
            .unwrap();
        library
            .set_preview(
                key,
                "c1",
                &folder.join("previews/c1.mp4"),
                Some(&folder.join("posters/c1.jpg")),
            )
            .unwrap();
        library.add_job("find", Some(key), "{}").unwrap();
        folder
    }

    #[test]
    fn deleting_a_video_removes_its_folder_and_library_rows_and_leaves_the_exports_and_other_videos(
    ) {
        with_home("storage-delete", || {
            let folder = make_video("youtube-a", Kind::Link);
            let other = make_video("youtube-b", Kind::Link);
            // A finished clip in the export folder, which is somewhere else.
            let exports = paths::home().join("exported");
            std::fs::create_dir_all(&exports).unwrap();
            let finished = exports.join("A clip 1080p.mp4");
            std::fs::write(&finished, "finished").unwrap();
            let library = Library::open().unwrap();
            library
                .set_exported("youtube-a", "c1", "1080p", &finished)
                .unwrap();
            let before = size_of(&folder);
            assert!(before > 7000);

            let freed = delete_video("youtube-a").unwrap();

            assert_eq!(
                freed,
                Freed {
                    videos: 1,
                    bytes: before,
                    skipped: 0
                }
            );
            assert!(!folder.exists());
            assert!(finished.is_file(), "what was exported is the person's");
            assert!(library.video("youtube-a").unwrap().is_none());
            assert!(library.clips("youtube-a").unwrap().is_empty());
            assert!(library.last_job_of("youtube-a").unwrap().is_none());
            // The other video is as it was.
            assert!(other.join("transcript.json").is_file());
            assert_eq!(library.clips("youtube-b").unwrap().len(), 1);
            // Asking again is fine.
            assert_eq!(delete_video("youtube-a").unwrap(), Freed::default());
        });
    }

    #[test]
    fn a_deleted_videos_link_is_forgotten_and_the_others_kept() {
        with_home("storage-links", || {
            make_video("youtube-a", Kind::Link);
            make_video("youtube-b", Kind::Link);
            let links = paths::videos_dir().join("links.json");
            std::fs::write(
                &links,
                r#"{"https://youtu.be/a":"youtube-a","https://youtu.be/b":"youtube-b"}"#,
            )
            .unwrap();
            delete_video("youtube-a").unwrap();
            let kept: std::collections::BTreeMap<String, String> =
                serde_json::from_str(&std::fs::read_to_string(&links).unwrap()).unwrap();
            assert_eq!(kept.len(), 1);
            assert_eq!(kept["https://youtu.be/b"], "youtube-b");
        });
    }

    #[test]
    fn only_a_folder_inside_the_videos_folder_is_ever_removed() {
        with_home("storage-safe", || {
            std::fs::create_dir_all(paths::videos_dir()).unwrap();
            let outside = paths::home().join("precious");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("keep.txt"), "mine").unwrap();
            // Names that are paths, not keys.
            for key in ["..", "../precious", "a/b", "", ".", "/etc"] {
                let error = delete_video(key).unwrap_err();
                assert_eq!(Problem::of(&error).code, Code::BadInput, "{key:?}");
                assert!(free_up(key).is_err(), "{key:?}");
            }
            // A key whose folder is a link out of the videos folder.
            std::os::unix::fs::symlink(&outside, paths::videos_dir().join("youtube-link")).unwrap();
            let error = delete_video("youtube-link").unwrap_err();
            assert!(Problem::of(&error)
                .message
                .contains("not where Clipkit keeps it"));
            assert!(free_up("youtube-link").is_err());
            assert!(outside.join("keep.txt").is_file());
            // A key that is a plain file.
            std::fs::write(paths::videos_dir().join("youtube-file"), "x").unwrap();
            assert!(delete_video("youtube-file").is_err());
            assert!(paths::videos_dir().join("youtube-file").is_file());
        });
    }

    #[test]
    fn a_link_inside_a_video_is_removed_as_a_link_and_what_it_points_at_stays() {
        with_home("storage-inner-link", || {
            let folder = make_video("youtube-a", Kind::Link);
            let outside = paths::home().join("elsewhere");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("keep.txt"), "mine").unwrap();
            std::os::unix::fs::symlink(&outside, folder.join("covers")).unwrap();
            // Free up goes by name, not through a link either.
            std::os::unix::fs::symlink(&outside, folder.join("chat/c2")).unwrap();
            free_up("youtube-a").unwrap();
            assert!(outside.join("keep.txt").is_file());
            delete_video("youtube-a").unwrap();
            assert!(!folder.exists());
            assert!(
                outside.join("keep.txt").is_file(),
                "the folder behind the link is not followed"
            );
        });
    }

    #[test]
    fn a_video_whose_finished_clips_are_inside_its_folder_is_not_deleted() {
        with_home("storage-exports-inside", || {
            let folder = make_video("youtube-a", Kind::Link);
            let finished = folder.join("A clip 1080p.mp4");
            std::fs::write(&finished, "finished").unwrap();
            Library::open()
                .unwrap()
                .set_exported("youtube-a", "c1", "1080p", &finished)
                .unwrap();
            let error = delete_video("youtube-a").unwrap_err();
            assert!(Problem::of(&error).message.contains("Finished clips"));
            assert!(finished.is_file());
            assert!(Library::open()
                .unwrap()
                .video("youtube-a")
                .unwrap()
                .is_some());
        });
    }

    #[test]
    fn freeing_up_removes_the_picture_and_the_temporary_pieces_and_keeps_what_the_video_needs_to_be_looked_at(
    ) {
        with_home("storage-free", || {
            let folder = make_video("youtube-a", Kind::Link);
            let before = size_of(&folder);
            assert!(!needs_download("youtube-a"));

            let freed = free_up("youtube-a").unwrap();

            assert_eq!(freed.bytes, 5000 + 700 + 300 + 200 + 100);
            // (the record of the video is a little smaller too: it no longer lists the picture)
            assert!(size_of(&folder) <= before - freed.bytes);
            for gone in ["sections", "drafts", "chat/c1/previews"] {
                assert!(!folder.join(gone).exists(), "{gone}");
            }
            for kept in [
                "audio.m4a",
                "speech.wav",
                "transcript.json",
                "previews/c1.mp4",
                "posters/c1.jpg",
                "clips/c1.json",
                "chat/c1/history.json",
                "video.json",
            ] {
                assert!(folder.join(kept).is_file(), "{kept}");
            }
            // The clips are still listed with their previews.
            let clips = Library::open().unwrap().clips("youtube-a").unwrap();
            assert_eq!(clips.len(), 1);
            assert!(clips[0].preview.as_ref().unwrap().is_file());
            // The record says the picture has to be downloaded again.
            assert!(intake::open(&folder).unwrap().sections.is_empty());
            assert!(needs_download("youtube-a"));
            // A second time frees nothing and is fine.
            assert_eq!(free_up("youtube-a").unwrap().bytes, 0);
        });
    }

    #[test]
    fn a_video_from_a_file_keeps_its_record_when_freed_and_a_video_that_is_gone_frees_nothing() {
        with_home("storage-free-file", || {
            let folder = make_video("file-a", Kind::File);
            free_up("file-a").unwrap();
            // The picture of a file is the person's own file: it is not listed as gone.
            assert_eq!(intake::open(&folder).unwrap().sections.len(), 1);
            assert!(!needs_download("file-a"));
            assert_eq!(free_up("youtube-none").unwrap(), Freed::default());
        });
    }

    #[test]
    fn usage_lists_the_biggest_video_first_with_what_freeing_up_would_give_back() {
        with_home("storage-usage", || {
            make_video("youtube-small", Kind::Link);
            let big = make_video("youtube-big", Kind::Link);
            std::fs::write(
                big.join("sections/00060000-00120000-1080.mp4"),
                vec![0u8; 50_000],
            )
            .unwrap();
            let usage = usage().unwrap();
            let keys: Vec<&str> = usage
                .videos
                .iter()
                .map(|video| video.key.as_str())
                .collect();
            assert_eq!(keys, ["youtube-big", "youtube-small"]);
            assert_eq!(
                usage.videos[0].freeable_bytes,
                5000 + 50_000 + 700 + 300 + 200 + 100
            );
            assert_eq!(usage.videos[1].freeable_bytes, 5000 + 700 + 300 + 200 + 100);
            assert!(usage.videos[0].bytes > usage.videos[0].freeable_bytes);
            assert!(usage.videos_bytes >= usage.videos[0].bytes + usage.videos[1].bytes);
            assert!(usage.total_bytes >= usage.videos_bytes);
        });
    }

    #[test]
    fn the_videos_not_worked_on_for_a_month_are_the_old_ones() {
        with_home("storage-older", || {
            make_video("youtube-old", Kind::Link);
            make_video("youtube-new", Kind::Link);
            let now = crate::library::now();
            // Both were just made: none is old yet, and all are a month on.
            assert!(older_than(30, now).unwrap().is_empty());
            let later = now + 31 * 24 * 60 * 60;
            assert_eq!(older_than(30, later).unwrap().len(), 2);
            assert!(older_than(60, later).unwrap().is_empty());
        });
    }
}
