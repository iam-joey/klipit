//! The picture the studio screen plays. The window is a web view: on a Mac it plays H.264 (and HEVC) in an mp4 or mov file, and nothing else (this
//! Mac's chip has no AV1, and VP9, webm and mkv are not in it either). Downloads come in whatever the site has above 1080 or without an H.264 at the
//! height asked for, and a file the person picks is whatever it is; and the window may only open files in the videos folder.
//!
//! So the screen plays the video itself only where it is H.264 in an mp4 inside the videos folder; for every other clip it plays a small H.264 copy of
//! just the clip's stretch, made the first time the clip is opened in the studio (the Mac's own encoder, a few seconds), kept in the video's work folder
//! and removed with it. The copy is for looking at only: the export is made from the video as before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use anyhow::{bail, Result};
use serde_json::Value;

use super::look::Picture;
use crate::export::{self, encode};
use crate::intake::media::{tool, OPEN_ONLY};
use crate::paths;
use crate::process::run;

/// The folder of a video's work folder that holds the copies.
pub const FOLDER: &str = "studio-preview";

/// The tallest a copy is: the studio draws a phone-sized picture, and a taller source is made smaller.
const TALLEST: u32 = 1080;
/// The room kept before and after the clip's stretch, for the moves that start before the first word.
const ROOM: f64 = 0.5;

/// The widest a still frame is (pixels): more than the small stills of the screen show.
const FRAME_WIDEST: u32 = 1280;

/// What the window can play, as ffprobe says it: H.264 with 8-bit 4:2:0 colour, in an mp4, mov or m4v.
fn plays_in_the_window(probe: &Value) -> bool {
    let containers = probe["format"]["format_name"].as_str().unwrap_or_default();
    let video = probe["streams"].as_array().and_then(|streams| {
        streams
            .iter()
            .find(|stream| stream["codec_type"] == "video")
    });
    containers
        .split(',')
        .any(|name| name == "mp4" || name == "mov")
        && video.is_some_and(|video| {
            video["codec_name"] == "h264"
                && matches!(video["pix_fmt"].as_str(), Some("yuv420p" | "yuvj420p"))
        })
}

/// What ffprobe said of a file, by the file and the time it was last changed. The window asks about the same file twice at once (for the picture and for the look),
/// and again each time it opens a clip of the same video: the first caller runs ffprobe, the others wait for its answer, and a file that is the same gives the same
/// answer. A file ffprobe could not read is "no" too (it is not waited for again); only a missing ffprobe is not kept.
type Answer = Arc<OnceLock<Option<bool>>>;
static PROBED: Mutex<BTreeMap<(PathBuf, SystemTime), Answer>> = Mutex::new(BTreeMap::new());

/// Whether ffprobe says the window can play `file`; `None` when it could not be asked.
fn probe(file: &Path) -> Option<bool> {
    let mut command = Command::new(tool("ffprobe").ok()?);
    command
        .args(OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(file);
    Some(
        run(&mut command, None, Duration::from_secs(30))
            .ok()
            .filter(|out| out.success)
            .and_then(|out| serde_json::from_str(&out.stdout).ok())
            .is_some_and(|probe: Value| plays_in_the_window(&probe)),
    )
}

fn probed_plays(file: &Path) -> Option<bool> {
    let modified = file.metadata().and_then(|found| found.modified()).ok()?;
    let id = (file.to_path_buf(), modified);
    let answer = PROBED.lock().ok()?.entry(id.clone()).or_default().clone();
    let plays = *answer.get_or_init(|| probe(file));
    if plays.is_none() {
        PROBED.lock().ok()?.remove(&id);
    }
    plays
}

/// Whether the window can play `file` as it is: it is a video of the kind above, and it is inside `folder` (the part of the disk the window may open).
pub fn plays_as_it_is(folder: &Path, file: &Path) -> bool {
    let inside = file
        .canonicalize()
        .ok()
        .zip(folder.canonicalize().ok())
        .is_some_and(|(file, folder)| file.starts_with(folder));
    inside && probed_plays(file).unwrap_or(false)
}

/// How the copy is encoded: the Mac's own encoder at the export's preview bitrate where this ffmpeg has it, else the export's draft settings (a small,
/// quick x264 picture).
fn encoder_args(home: &Path) -> Result<Vec<String>> {
    let settings = export::settings::Settings::load(home)?;
    let words = |parts: &[&str]| parts.iter().map(|part| part.to_string()).collect();
    Ok(if encode::encoders()?.videotoolbox {
        words(&[
            "-c:v",
            &settings.preview.encoder,
            "-b:v",
            &format!("{}k", settings.preview.video_kbps),
        ])
    } else {
        words(&[
            "-c:v",
            &settings.draft.encoder,
            "-preset",
            &settings.draft.preset,
            "-crf",
            &settings.draft.crf.to_string(),
        ])
    })
}

/// The copy of the stretch `from` to `to` (seconds of the whole video) of `picture`, made if it is not there yet: the same picture, smaller, as H.264
/// in an mp4, in the `clip` folder of `folder`. The copy's `source_start` is the moment of the whole video at its time zero.
pub fn preview_copy(
    folder: &Path,
    clip: &str,
    picture: &Picture,
    (from, to): (f64, f64),
) -> Result<Picture> {
    let start = (from - ROOM).max(picture.source_start);
    let length = to + ROOM - start;
    let file: PathBuf = folder.join(FOLDER).join(clip).join(format!(
        "{:.0}-{:.0}.mp4",
        start * 1000.0,
        (start + length) * 1000.0
    ));
    let made = Picture {
        file: file.clone(),
        source_start: start,
        playable: true,
    };
    if file.metadata().is_ok_and(|have| have.len() > 0) {
        return Ok(made);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Written under another name and renamed, so that a copy that was stopped half-way is never played.
    let partial = file.with_extension("part.mp4");
    let encoder = encoder_args(&paths::home())?;
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args([
            "-y",
            "-v",
            "error",
            "-nostdin",
            "-ss",
            &format!("{:.3}", start - picture.source_start),
            "-t",
            &format!("{length:.3}"),
        ])
        .args(OPEN_ONLY)
        .arg("-i")
        .arg(&picture.file)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-vf",
            &format!("scale=-2:'min({TALLEST},ih)',format=yuv420p"),
        ])
        .args(&encoder)
        .args(["-c:a", "aac", "-b:a", "96k", "-movflags", "+faststart"])
        .arg(&partial);
    let out = run(&mut command, None, Duration::from_secs(300))?;
    if !out.success {
        let _ = std::fs::remove_file(&partial);
        bail!(
            "ffmpeg could not make the copy for the preview: {}",
            out.last_error_line()
        );
    }
    std::fs::rename(&partial, &file)?;
    Ok(made)
}

/// One frame of `picture` as a JPEG, the one shown `at` seconds of the whole video, made if it is not there yet (a fraction of a second), in the `clip`
/// folder of `folder` beside the copy. The small stills of the studio screen are drawn from it: a picture file is something the window always shows,
/// whereas a frame taken from a video element comes out empty in the app's web view. Made from the video as it is, whatever the window can play.
pub fn frame(folder: &Path, clip: &str, picture: &Picture, at: f64) -> Result<PathBuf> {
    let at = at.max(picture.source_start);
    let file: PathBuf = folder
        .join(FOLDER)
        .join(clip)
        .join(format!("frame-{:.0}.jpg", at * 1000.0));
    if file.metadata().is_ok_and(|have| have.len() > 0) {
        return Ok(file);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Written under another name and renamed, so that a frame that was stopped half-way is never shown. The name is this call's own: the window may ask for
    // the same frame twice at once, and two ffmpeg runs must not write into one file.
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let partial = file.with_extension(format!(
        "{}-{}.part.jpg",
        std::process::id(),
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args([
            "-y",
            "-v",
            "error",
            "-nostdin",
            "-ss",
            &format!("{:.3}", at - picture.source_start),
        ])
        .args(OPEN_ONLY)
        .arg("-i")
        .arg(&picture.file)
        .args([
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-vf",
            &format!("scale='min({FRAME_WIDEST},iw)':-2,format=yuvj420p"),
            "-q:v",
            "4",
            "-f",
            "mjpeg",
        ])
        .arg(&partial);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    // A moment past the end of the file gives no frame and no error.
    if !out.success || !partial.metadata().is_ok_and(|have| have.len() > 0) {
        let _ = std::fs::remove_file(&partial);
        bail!(
            "ffmpeg could not take a frame for the stills: {}",
            out.last_error_line()
        );
    }
    // Another call may have put the same frame there in the meantime: that one is as good.
    if let Err(error) = std::fs::rename(&partial, &file) {
        let _ = std::fs::remove_file(&partial);
        if !file.metadata().is_ok_and(|have| have.len() > 0) {
            return Err(error.into());
        }
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_window_plays_h264_in_an_mp4_or_mov_and_nothing_else() {
        let video = |codec: &str, pix: &str| json!({"codec_type": "video", "codec_name": codec, "pix_fmt": pix});
        let probe = |container: &str, stream: Value| json!({"format": {"format_name": container}, "streams": [stream, {"codec_type": "audio"}]});
        assert!(plays_in_the_window(&probe(
            "mov,mp4,m4a,3gp,3g2,mj2",
            video("h264", "yuv420p")
        )));
        // AV1 (this Mac has no decoder), VP9, a webm or mkv, 10-bit colour and 4:2:2 are all copied.
        assert!(!plays_in_the_window(&probe(
            "mov,mp4,m4a,3gp,3g2,mj2",
            video("av1", "yuv420p")
        )));
        assert!(!plays_in_the_window(&probe(
            "matroska,webm",
            video("vp9", "yuv420p")
        )));
        assert!(!plays_in_the_window(&probe(
            "matroska,webm",
            video("h264", "yuv420p")
        )));
        assert!(!plays_in_the_window(&probe(
            "mov,mp4,m4a,3gp,3g2,mj2",
            video("h264", "yuv420p10le")
        )));
        assert!(!plays_in_the_window(&probe(
            "mov,mp4,m4a,3gp,3g2,mj2",
            video("hevc", "yuv420p")
        )));
    }

    #[test]
    fn the_copy_is_encoded_with_the_export_settings_of_the_encoder_this_ffmpeg_has() {
        let args = encoder_args(&crate::process::scratch("studio-copy-encoder")).unwrap();
        let settings =
            export::settings::Settings::load(&crate::process::scratch("studio-copy-encoder"))
                .unwrap();
        let found = encode::encoders().unwrap();
        if found.videotoolbox {
            assert_eq!(
                args,
                [
                    "-c:v",
                    "h264_videotoolbox",
                    "-b:v",
                    &format!("{}k", settings.preview.video_kbps)
                ]
            );
        } else {
            assert_eq!(args[..2], ["-c:v", "libx264"]);
            assert!(
                args.contains(&settings.draft.crf.to_string())
                    && args.contains(&settings.draft.preset)
            );
        }
    }

    #[test]
    fn a_frame_for_the_stills_is_a_small_picture_made_once_and_none_is_made_past_the_end() {
        let Ok(ffmpeg) = tool("ffmpeg") else { return };
        let folder = crate::process::scratch("studio-copy-frame");
        let video = folder.join("talk.mp4");
        let made = Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=25:duration=3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&video)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        // The file starts 10 seconds into the whole video.
        let picture = Picture {
            file: video,
            source_start: 10.0,
            playable: true,
        };
        let file = frame(&folder, "one", &picture, 11.5).unwrap();
        assert_eq!(
            file,
            folder.join(FOLDER).join("one").join("frame-11500.jpg")
        );
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(bytes[..2], [0xff, 0xd8], "a JPEG");
        let size = crate::intake::media::probe(&file).unwrap();
        assert_eq!((size.width, size.height), (1280, 720));
        // Asked for again, it is the same file, not made again.
        let first = file.metadata().unwrap().modified().unwrap();
        assert_eq!(frame(&folder, "one", &picture, 11.5).unwrap(), file);
        assert_eq!(file.metadata().unwrap().modified().unwrap(), first);
        // Asked for by several at once, every one gets the whole picture and no partial file is left.
        let asked: Vec<_> = (0..4)
            .map(|_| {
                let (folder, picture) = (folder.clone(), picture.clone());
                std::thread::spawn(move || frame(&folder, "two", &picture, 12.0))
            })
            .collect();
        for one in asked {
            let made = one.join().unwrap().unwrap();
            let bytes = std::fs::read(&made).unwrap();
            assert_eq!(
                (&bytes[..2], &bytes[bytes.len() - 2..]),
                (&[0xff, 0xd8][..], &[0xff, 0xd9][..]),
                "a whole JPEG"
            );
        }
        assert_eq!(
            std::fs::read_dir(folder.join(FOLDER).join("two"))
                .unwrap()
                .count(),
            1
        );
        // A moment the file does not hold gives an error and leaves nothing behind.
        assert!(frame(&folder, "one", &picture, 60.0).is_err());
        assert_eq!(
            std::fs::read_dir(folder.join(FOLDER).join("one"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn a_file_outside_the_videos_folder_is_never_played_as_it_is() {
        let folder = crate::process::scratch("studio-copy-inside");
        let outside = crate::process::scratch("studio-copy-outside").join("a.mp4");
        std::fs::write(&outside, b"not a video").unwrap();
        assert!(!plays_as_it_is(&folder, &outside));
    }

    #[test]
    fn what_ffprobe_says_of_a_file_it_cannot_read_is_kept_as_no_and_the_same_file_is_not_asked_twice(
    ) {
        let file = crate::process::scratch("studio-copy-probe").join("broken.mp4");
        std::fs::write(&file, b"not a video").unwrap();
        let Some(first) = probed_plays(&file) else {
            return;
        };
        assert!(!first);
        let key = (file.clone(), file.metadata().unwrap().modified().unwrap());
        assert!(
            PROBED
                .lock()
                .unwrap()
                .get(&key)
                .is_some_and(|answer| answer.get() == Some(&Some(false))),
            "kept"
        );
        // Asked at once from two places: the same answer, from one ffprobe.
        let answers: Vec<Option<bool>> = std::thread::scope(|scope| {
            (0..2)
                .map(|_| scope.spawn(|| probed_plays(&file)))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|one| one.join().unwrap())
                .collect()
        });
        assert_eq!(answers, [Some(false), Some(false)]);
    }
}
