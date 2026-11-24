//! The picture a clip is cut from, and where its frames fall.
//!
//! The video is cut on whole frames, and so must the sound be, or the two drift apart by up to half a frame at every
//! cut. [`frame_spans`] says which frames each kept part is: where it starts is the frame nearest its start, and how long
//! it is comes from the clip's own clock, rounded so that the clip never runs more than half a frame from where the clip
//! file says it should be. [`aligned`] is the clip file with its kept parts moved onto those frames, which is the one the
//! sound track is to be made for.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use crate::clips::{ClipFile, Span};
use crate::intake::media::{tool, OPEN_ONLY};
use crate::problem::{Code, Problem};
use crate::process::run;

/// How the picture's colours are tagged, kept as they are in the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Colour {
    pub space: String,
    pub primaries: String,
    pub transfer: String,
    pub range: String,
}

impl Colour {
    /// What an untagged high-definition picture is taken to be.
    pub(crate) fn standard() -> Self {
        Self {
            space: "bt709".into(),
            primaries: "bt709".into(),
            transfer: "bt709".into(),
            range: "tv".into(),
        }
    }
}

/// A downloaded stretch of the video, and how to read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub file: PathBuf,
    /// The moment of the source video that plays at this file's time zero.
    pub source_start: f64,
    pub width: u32,
    pub height: u32,
    /// Frames per second as a fraction, such as 30000/1001.
    pub fps: (u32, u32),
    /// When the first frame plays on the file's own clock.
    pub first_frame_at: f64,
    pub colour: Colour,
}

impl Picture {
    pub fn fps_value(&self) -> f64 {
        f64::from(self.fps.0) / f64::from(self.fps.1)
    }

    /// The `fps` the filters and the encoder are told: "30000/1001".
    pub fn fps_text(&self) -> String {
        format!("{}/{}", self.fps.0, self.fps.1)
    }
}

fn unreadable(file: &Path, detail: &str) -> Problem {
    let name = file
        .file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy();
    Problem::new(
        Code::BadFile,
        format!("\"{name}\" is not a video Clipkit can read."),
    )
    .detail(detail)
}

/// "30000/1001" -> (30000, 1001)
pub(super) fn fraction(text: &str) -> Option<(u32, u32)> {
    let (top, bottom) = text.split_once('/')?;
    let (top, bottom): (u32, u32) = (top.parse().ok()?, bottom.parse().ok()?);
    (top > 0 && bottom > 0).then_some((top, bottom))
}

/// Reads the details of the picture in `file`.
pub fn probe(file: &Path, source_start: f64) -> Result<Picture> {
    let mut command = Command::new(tool("ffprobe")?);
    command
        .args(OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-print_format",
            "json",
            "-show_streams",
        ])
        .arg(file);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    if !out.success {
        return Err(unreadable(file, out.last_error_line()).into());
    }
    let json: Value =
        serde_json::from_str(&out.stdout).map_err(|error| unreadable(file, &error.to_string()))?;
    let stream = json["streams"]
        .get(0)
        .ok_or_else(|| unreadable(file, "it has no picture"))?;
    let text = |name: &str| {
        stream[name]
            .as_str()
            .filter(|text| *text != "unknown")
            .map(str::to_string)
    };
    let number = |name: &str| text(name).and_then(|text| text.parse::<f64>().ok());
    let fps = text("avg_frame_rate")
        .as_deref()
        .and_then(fraction)
        .or_else(|| text("r_frame_rate").as_deref().and_then(fraction))
        .ok_or_else(|| unreadable(file, "its frame rate is not known"))?;
    let standard = Colour::standard();
    Ok(Picture {
        file: file.to_path_buf(),
        source_start,
        width: stream["width"].as_u64().unwrap_or(0) as u32,
        height: stream["height"].as_u64().unwrap_or(0) as u32,
        fps,
        first_frame_at: number("start_time").unwrap_or(0.0),
        colour: Colour {
            space: text("color_space").unwrap_or(standard.space),
            primaries: text("color_primaries").unwrap_or(standard.primaries),
            transfer: text("color_transfer").unwrap_or(standard.transfer),
            range: text("color_range").unwrap_or(standard.range),
        },
    })
}

/// A kept part of the clip, as frames of the picture file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSpan {
    /// The number of its first frame, counting the file's frames from 0.
    pub first: i64,
    pub count: i64,
    /// Where the clip file says the part starts, in seconds of the source video: parts and zooms are looked up against it.
    pub from: f64,
}

/// The frames of each kept part of `clip`. A part too short to hold a frame is left out.
pub fn frame_spans(clip: &ClipFile, picture: &Picture) -> Vec<FrameSpan> {
    let fps = picture.fps_value();
    let mut spans = Vec::new();
    let (mut clock, mut frames_so_far) = (0.0, 0);
    for span in &clip.kept {
        clock += span.seconds();
        let up_to = (clock * fps).round() as i64;
        let count = up_to - frames_so_far;
        frames_so_far = up_to;
        if count > 0 {
            spans.push(FrameSpan {
                first: ((span.start - picture.source_start - picture.first_frame_at) * fps).round()
                    as i64,
                count,
                from: span.start,
            });
        }
    }
    spans
}

/// The clip file with its kept parts moved onto the frames of the picture, so that sound cut from them is as long as the picture.
pub fn aligned(clip: &ClipFile, picture: &Picture) -> ClipFile {
    let fps = picture.fps_value();
    let mut moved = clip.clone();
    moved.kept = frame_spans(clip, picture)
        .iter()
        .map(|span| {
            let start = picture.source_start + picture.first_frame_at + span.first as f64 / fps;
            Span {
                start,
                end: start + span.count as f64 / fps,
            }
        })
        .collect();
    moved
}

/// How many frames the finished clip has.
pub fn total_frames(spans: &[FrameSpan]) -> i64 {
    spans.iter().map(|span| span.count).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;

    fn picture(fps: (u32, u32), source_start: f64) -> Picture {
        Picture {
            file: "x.mp4".into(),
            source_start,
            width: 1920,
            height: 1080,
            fps,
            first_frame_at: 0.0,
            colour: Colour::standard(),
        }
    }

    #[test]
    fn frame_rates_are_read_as_fractions() {
        assert_eq!(fraction("30000/1001"), Some((30000, 1001)));
        assert_eq!(fraction("0/0"), None);
        assert_eq!(fraction("25"), None);
    }

    #[test]
    fn kept_parts_land_on_frames_and_the_clip_never_drifts_more_than_half_a_frame() {
        let clip = made();
        let picture = picture((25, 1), 9.0);
        let spans = frame_spans(&clip, &picture);
        // Kept: 9.88-10.42, 10.88-12.62, 14.88-16.12 = 0.54, 1.74, 1.24 seconds; 40 ms a frame.
        assert_eq!(
            spans.iter().map(|span| span.first).collect::<Vec<_>>(),
            [22, 47, 147]
        );
        let total = total_frames(&spans);
        assert!(
            (total as f64 / 25.0 - clip.seconds()).abs() <= 0.02 + 1e-9,
            "{total}"
        );
        let moved = aligned(&clip, &picture);
        assert_eq!(moved.kept.len(), 3);
        for (before, after) in clip.kept.iter().zip(&moved.kept) {
            assert!((before.start - after.start).abs() <= 0.02 + 1e-9);
        }
        assert!((moved.seconds() - total as f64 / 25.0).abs() < 1e-9);
    }

    #[test]
    fn a_playlist_posing_as_the_picture_cannot_make_the_probe_reach_the_network() {
        if tool("ffprobe").is_err() {
            return;
        }
        let (listener, playlist) = crate::intake::media::hostile_playlist("source-playlist");
        assert!(probe(&playlist, 0.0).is_err());
        assert!(
            listener.accept().is_err(),
            "ffprobe followed the playlist to the network"
        );
    }
}
