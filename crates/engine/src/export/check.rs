//! The check after every export: is the file what was asked for?

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::settings::Checks;
use super::size::Size;
use super::source::fraction;
use crate::clips::Shape;
use crate::intake::media::{tool, OPEN_ONLY};
use crate::problem::{Code, Problem, OWN_FILE};
use crate::process::run;
use crate::sounds::loudness;

/// What a finished file is, measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames: i64,
    /// How long the picture runs.
    pub seconds: f64,
    pub has_audio: bool,
    /// Integrated loudness in LUFS and the highest peak in dBFS; zero when there is no sound.
    pub lufs: f64,
    pub peak: f64,
    pub bytes: u64,
    /// Everything that is wrong with it, in plain words. Empty when the file passes.
    pub problems: Vec<String>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.problems.is_empty()
    }
}

/// What the file should be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expected {
    pub size: Size,
    pub shape: Shape,
    pub fps: f64,
    pub frames: i64,
    /// The clip's length by the clip file.
    pub seconds: f64,
    /// Whether it is to have sound: a piece of a long clip has none.
    pub sound: bool,
}

fn number(value: &Value) -> Option<f64> {
    value.as_str().and_then(|text| text.parse().ok())
}

/// Measures the file at `file` and says what is wrong with it against `expected`.
pub fn check(file: &Path, expected: Expected, rules: &Checks) -> Result<Report> {
    let mut command = Command::new(tool("ffprobe")?);
    command
        .args(OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(file);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    let unreadable = |detail: &str| {
        // We wrote it: nothing is wrong with the person's video.
        Problem::new(Code::BadFile, "The exported file cannot be read back.").detail(detail).about(OWN_FILE)
    };
    if !out.success {
        return Err(unreadable(out.last_error_line()).into());
    }
    let json: Value =
        serde_json::from_str(&out.stdout).map_err(|error| unreadable(&error.to_string()))?;
    let stream = |kind: &str| {
        json["streams"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|stream| stream["codec_type"] == kind)
    };
    let video = stream("video").ok_or_else(|| unreadable("it has no picture"))?;
    let rate = video["avg_frame_rate"]
        .as_str()
        .and_then(fraction)
        .map_or(0.0, |(top, bottom)| f64::from(top) / f64::from(bottom));
    let mut report = Report {
        width: video["width"].as_u64().unwrap_or(0) as u32,
        height: video["height"].as_u64().unwrap_or(0) as u32,
        fps: rate,
        frames: video["nb_frames"]
            .as_str()
            .and_then(|text| text.parse().ok())
            .unwrap_or(0),
        seconds: number(&video["duration"])
            .or_else(|| number(&json["format"]["duration"]))
            .unwrap_or(0.0),
        has_audio: stream("audio").is_some(),
        lufs: 0.0,
        peak: 0.0,
        bytes: number(&json["format"]["size"]).unwrap_or(0.0) as u64,
        problems: Vec::new(),
    };
    let mut wrong = |text: String| report.problems.push(text);
    let (width, height) = (expected.size.width(), expected.size.frame_height(expected.shape));
    if (report.width, report.height) != (width, height) {
        wrong(format!(
            "The picture is {} x {}, not {width} x {height}.",
            report.width, report.height
        ));
    }
    if (report.fps - expected.fps).abs() > 0.01 {
        wrong(format!(
            "The frame rate is {:.3}, not the source's {:.3}.",
            report.fps, expected.fps
        ));
    }
    let frame = 1.0 / expected.fps;
    if (report.seconds - expected.seconds).abs() > rules.length_frames * frame + 1e-6 {
        wrong(format!(
            "The video runs {:.3} s, not the clip's {:.3} s.",
            report.seconds, expected.seconds
        ));
    }
    if report.frames != expected.frames {
        wrong(format!(
            "The video has {} frames, not {}.",
            report.frames, expected.frames
        ));
    }
    if let Some(sound) = stream("audio") {
        if let Some(seconds) = number(&sound["duration"]) {
            if (seconds - report.seconds).abs() > 0.1 {
                wrong(format!(
                    "The sound runs {seconds:.2} s and the picture {:.2} s.",
                    report.seconds
                ));
            }
        }
        match loudness(file) {
            Ok((lufs, peak)) => {
                if (lufs - rules.loudness_target).abs() > rules.loudness_within {
                    wrong(format!(
                        "The sound is at {lufs:.1} LUFS, not within {} LU of {}.",
                        rules.loudness_within, rules.loudness_target
                    ));
                }
                (report.lufs, report.peak) = (lufs, peak);
            }
            Err(error) => wrong(format!(
                "The loudness could not be measured: {}.",
                Problem::of(&error).message
            )),
        }
    } else if expected.sound {
        wrong("There is no sound.".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    fn rules() -> Checks {
        Checks {
            loudness_target: -14.0,
            loudness_within: 1.0,
            length_frames: 1.0,
        }
    }

    #[test]
    fn an_export_that_cannot_be_read_back_is_our_own_file() {
        let folder = scratch("export-check-broken");
        let file = folder.join("x.mp4");
        std::fs::write(&file, "not a video").unwrap();
        let expected = Expected { shape: Shape::Tall, size: Size::P1080, fps: 30.0, frames: 60, seconds: 2.0, sound: true };
        let problem = Problem::of(&check(&file, expected, &rules()).unwrap_err());
        assert_eq!((problem.code, problem.subject.as_deref()), (Code::BadFile, Some(OWN_FILE)));
    }

    #[test]
    fn a_file_that_is_not_what_was_asked_for_is_told_so_in_plain_words() {
        let folder = scratch("export-check");
        let file = folder.join("x.mp4");
        // Two seconds of 320 x 240 picture and a tone, which is wrong in nearly every way.
        let made = Command::new(tool("ffmpeg").unwrap())
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x240:rate=25:duration=2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
            ])
            .arg(&file)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        let report = check(
            &file,
            Expected {
                shape: Shape::Tall,
                size: Size::P1080,
                fps: 30.0,
                frames: 60,
                seconds: 2.0,
                sound: true,
            },
            &rules(),
        )
        .unwrap();
        assert!(!report.passed());
        let all = report.problems.join(" | ");
        assert!(
            all.contains("320 x 240, not 1080 x 1920")
                && all.contains("frame rate")
                && all.contains("50 frames, not 60")
                && all.contains("LUFS"),
            "{all}"
        );
        assert!(report.has_audio);
        // The size it is held to is the one that was asked for.
        let other = check(
            &file,
            Expected {
                shape: Shape::Tall,
                size: Size::P720,
                fps: 25.0,
                frames: 50,
                seconds: 2.0,
                sound: true,
            },
            &rules(),
        )
        .unwrap();
        assert!(
            other
                .problems
                .iter()
                .any(|problem| problem.contains("320 x 240, not 720 x 1280")),
            "{:?}",
            other.problems
        );
    }
}
