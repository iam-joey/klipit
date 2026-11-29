//! The cover of a gaming clip: a frame of the finished reel, at its payoff, 1080 x 1920.
//!
//! The usual cover is the source picture with the hook over the speaker's face. A gaming reel is a camera above the game with the title
//! on the seam; its cover is that, a frame from the moment of the reaction.

use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Result};

use crate::clips::ClipFile;
use crate::intake::media;
use crate::process::run;

/// The second of the reel to take the cover from: its payoff when the pick knew where it was, else a third of the way in.
pub fn cover_second(peak_at: Option<f32>, seconds: f64) -> f64 {
    let at = peak_at.map_or(0.35, f64::from).clamp(0.0, 1.0);
    (at * seconds).clamp(0.5, (seconds - 0.5).max(0.5))
}

/// Writes the cover of the reel `video` to `dest`. A cover already at `dest` is taken away first: ffmpeg run past the end of a reel exits well and
/// writes nothing, and the old one would be taken for the new.
pub fn from_reel(video: &Path, clip: &ClipFile, dest: &Path) -> Result<()> {
    let _ = std::fs::remove_file(dest);
    let second = cover_second(
        clip.scorecard.as_ref().and_then(|card| card.peak_at),
        clip.seconds(),
    );
    let mut command = std::process::Command::new(media::tool("ffmpeg")?);
    command
        .args(media::OPEN_ONLY)
        .args(["-v", "error", "-y", "-ss", &format!("{second:.2}"), "-i"])
        .arg(video)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=1080:1920:flags=lanczos",
            "-q:v",
            "2",
        ])
        .arg(dest);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    if !out.success || !dest.is_file() {
        bail!(
            "ffmpeg could not take the cover from the reel: {}",
            out.last_error_line()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cover_is_taken_at_the_payoff_and_kept_inside_the_reel() {
        assert_eq!(cover_second(Some(0.5), 14.0), 7.0);
        assert_eq!(cover_second(None, 10.0), 3.5);
        assert_eq!(cover_second(Some(0.0), 10.0), 0.5);
        assert_eq!(cover_second(Some(1.0), 10.0), 9.5);
    }
}
