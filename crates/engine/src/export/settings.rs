//! The export's numbers, as a data file: how hard each mode's encoder works, and what the check after an export accepts.
//! `export-settings.json` in `CLIPKIT_HOME` replaces the built-in file as a whole.

use std::path::Path;

use anyhow::Result;
use serde::Deserialize;

use super::Mode;
use crate::paths;

const FILE: &str = "export-settings.json";
const BUILT_IN: &str = include_str!("settings.json");

/// Final: x264, a constant quality, the slower the better.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Final {
    pub encoder: String,
    pub preset: String,
    /// x264's quality: lower is better and bigger; 15 is visually clean.
    pub crf: u32,
    /// How often a picture that can be jumped to is made.
    pub keyframe_seconds: f64,
    /// The bitrate used when the ffmpeg in use has no x264 (an LGPL build): VideoToolbox at a high rate.
    pub fallback_video_kbps: u32,
    pub audio_kbps: u32,
    /// The scaler's method (ffmpeg's `flags`): a sharp one.
    pub resize: String,
}

/// Preview: the Mac's hardware encoder, for a quick look.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub encoder: String,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub resize: String,
}

/// The blurred picture behind a picture that does not fill the frame.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blur {
    /// The background is made this many times smaller, blurred and made big again.
    pub shrink: u32,
    pub radius: u32,
}

/// What the check after an export accepts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checks {
    /// LUFS the sound should be at (the sound mix holds -14).
    pub loudness_target: f64,
    /// How far from the target is still fine, in LU.
    pub loudness_within: f64,
    /// How far the length may be from the clip's, in frames.
    pub length_frames: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(rename = "final")]
    pub finished: Final,
    pub preview: Preview,
    pub blur: Blur,
    pub checks: Checks,
}

impl Settings {
    pub fn load(home: &Path) -> Result<Self> {
        paths::setting(home, FILE, BUILT_IN)
    }

    /// The scaler's method (ffmpeg's `flags`) for a mode.
    pub fn resize(&self, mode: Mode) -> &str {
        match mode {
            Mode::Final => &self.finished.resize,
            Mode::Preview => &self.preview.resize,
        }
    }

    pub fn audio_kbps(&self, mode: Mode) -> u32 {
        match mode {
            Mode::Final => self.finished.audio_kbps,
            Mode::Preview => self.preview.audio_kbps,
        }
    }

    /// The text that stands for these settings in a fingerprint.
    pub fn text(home: &Path) -> Result<String> {
        paths::setting_text(home, FILE, BUILT_IN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_file_reads() {
        let settings: Settings = serde_json::from_str(BUILT_IN).unwrap();
        assert_eq!(
            (
                settings.finished.encoder.as_str(),
                settings.preview.encoder.as_str()
            ),
            ("libx264", "h264_videotoolbox")
        );
        // The check holds the sound to what the sound mix aims for.
        assert_eq!(settings.checks.loudness_target, crate::sounds::TARGET_LUFS);
    }
}
