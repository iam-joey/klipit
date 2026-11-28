//! The export's numbers, as a data file: how hard each mode's encoder works, and what the check after an export accepts.
//! `export-settings.json` in `CLIPKIT_HOME` replaces the built-in file as a whole.

use std::collections::BTreeMap;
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

/// 4K (2160 x 3840): the Mac's hardware encoder, since x264 at that size is many times slower for what a clip that is 1080p underneath gains.
/// H.264 where a phone can play it (level 5.1 holds 4K at up to 30 frames a second), and H.265 for more frames than that.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FourK {
    /// The Mac's hardware encoders: H.264 (`h264_videotoolbox`) and H.265.
    pub encoder: String,
    pub hevc_encoder: String,
    /// The bitrate of the H.264 file. Measured on a 46 second clip of a 1080p video, against the same clip at 25 Mbps (138 MB): 10 Mbps (58 MB) came out at
    /// 52 dB (SSIM 0.996) and 16 Mbps (90 MB) at 53 dB (SSIM 0.997), so more than that only makes the file bigger; the 1080 file is 39 MB. The video is only as
    /// sharp as the original, so four times the pixels does not need four times the bits.
    pub video_kbps: u32,
    /// The bitrate of the H.265 file (it holds the same picture in fewer bits).
    pub hevc_video_kbps: u32,
    /// The most frames a second that go in H.264 at 4K; more than that is H.265.
    pub h264_most_fps: f64,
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

/// Draft: the quick look while editing (`preview`). Small, cheap to encode, made in short pieces that are kept and joined.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    /// x264 when the ffmpeg in use has it (a fast preset makes pieces in a fraction of the time they play for); the Mac's
    /// hardware encoder when it has not.
    pub encoder: String,
    pub preset: String,
    pub crf: u32,
    /// The quality of the base of a piece, which is only made from again (see `plan::Stage`): high, so that the look made from it is as if
    /// it were made from the source.
    pub base_crf: u32,
    /// The bitrates of the hardware encoder when there is no x264, for a 540 x 960 frame: the look, and the base of a piece.
    pub fallback_video_kbps: u32,
    pub base_fallback_video_kbps: u32,
    pub audio_kbps: u32,
    pub resize: String,
    /// How long, at most, one kept piece of the video is. A change only makes the pieces it touches again.
    pub piece_seconds: f64,
    /// A piece shorter than this many seconds is joined to its neighbour instead of being made alone.
    pub shortest_piece_seconds: f64,
    /// How many pieces are made at once.
    pub parallel: usize,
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

/// A quick eased zoom: how much (`peak` is added to 1 at full strength), and how long it takes to come in and go out, in seconds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    pub peak: f64,
    pub ease_in: f64,
    pub ease_out: f64,
}

/// A slow push-in: how much, and how long it takes to let go after its stretch.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushIn {
    pub peak: f64,
    pub release: f64,
}

/// A shake: how far it moves the picture at full strength (pixels of a 1080 wide frame), how far it turns it (degrees),
/// and how fast it dies away.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shake {
    pub pixels: f64,
    pub degrees: f64,
    pub decay: f64,
}

/// A flash: how white it goes, `base` plus `range` times the strength.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flash {
    pub base: f64,
    pub range: f64,
}

/// A whip: how far the picture is zoomed at the middle of it (`zoom_base` plus `zoom_range` times the strength), and the
/// horizontal blur, as `[up to this share of the whip's speed, blur in pixels of a 1080 wide frame]`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Whip {
    pub zoom_base: f64,
    pub zoom_range: f64,
    pub blur: Vec<(f64, f64)>,
}

/// The progress bar: its height in pixels of a 1080 wide frame, its colour, and how see-through the track behind it is.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    pub height: f64,
    pub colour: String,
    pub track: f64,
}

/// The numbers behind the effects (see `clips::Effect`), and the colour looks as ffmpeg filters.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    pub zoom: Zoom,
    pub push_in: PushIn,
    pub shake: Shake,
    pub flash: Flash,
    pub whip: Whip,
    pub bar: Bar,
    pub looks: BTreeMap<String, String>,
}

/// The built-in settings, as one part of them is read.
fn built_in<T: serde::de::DeserializeOwned>(part: &str) -> T {
    let built_in: serde_json::Value =
        serde_json::from_str(BUILT_IN).expect("the built-in settings read");
    serde_json::from_value(built_in[part].clone()).expect("the built-in settings read")
}

/// An export settings file from before there were effects has none of their numbers: it gets the built-in ones.
fn built_in_effects() -> Effects {
    built_in("effects")
}

fn built_in_fourk() -> FourK {
    built_in("fourk")
}

fn built_in_draft() -> Draft {
    let built_in: serde_json::Value =
        serde_json::from_str(BUILT_IN).expect("the built-in settings read");
    serde_json::from_value(built_in["draft"].clone()).expect("the built-in draft reads")
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(rename = "final")]
    pub finished: Final,
    pub preview: Preview,
    /// A settings file from before 4K gets the built-in numbers.
    #[serde(default = "built_in_fourk")]
    pub fourk: FourK,
    /// A settings file from before there was a draft gets the built-in one.
    #[serde(default = "built_in_draft")]
    pub draft: Draft,
    pub blur: Blur,
    #[serde(default = "built_in_effects")]
    pub effects: Effects,
    pub checks: Checks,
}

impl Settings {
    pub fn load(home: &Path) -> Result<Self> {
        let mut settings: Self = paths::setting(home, FILE, BUILT_IN)?;
        // A file of one's own from before a look was added does not have it: the look is the built-in one.
        for (name, filters) in built_in_effects().looks {
            settings.effects.looks.entry(name).or_insert(filters);
        }
        Ok(settings)
    }

    /// The scaler's method (ffmpeg's `flags`) for a mode.
    pub fn resize(&self, mode: Mode) -> &str {
        match mode {
            Mode::Final => &self.finished.resize,
            Mode::Preview => &self.preview.resize,
            Mode::Draft => &self.draft.resize,
        }
    }

    pub fn audio_kbps(&self, mode: Mode) -> u32 {
        match mode {
            Mode::Final => self.finished.audio_kbps,
            Mode::Preview => self.preview.audio_kbps,
            Mode::Draft => self.draft.audio_kbps,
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
        // The draft is small and cheap; its pieces are a few seconds, so that an edit makes again only a few.
        assert_eq!(settings.draft.encoder, "libx264");
        assert!(settings.draft.piece_seconds >= 1.0 && settings.draft.parallel >= 1);
        // The check holds the sound to what the sound mix aims for.
        assert_eq!(settings.checks.loudness_target, crate::sounds::TARGET_LUFS);
    }

    #[test]
    fn a_settings_file_from_before_the_draft_gets_the_built_in_draft() {
        let home = crate::process::scratch("export-settings-old");
        let mut old: serde_json::Value = serde_json::from_str(BUILT_IN).unwrap();
        old.as_object_mut().unwrap().remove("draft");
        std::fs::write(home.join(FILE), old.to_string()).unwrap();
        let loaded = Settings::load(&home).unwrap();
        assert_eq!(loaded.draft, built_in_draft());
    }
}
