//! The cover of a gaming clip: a frame of the finished reel, at its striking moment, 1080 x 1920.
//!
//! The usual cover is the source picture with the hook over the speaker's face. A gaming reel is a camera above the game with the title
//! on the seam; its cover is that, a frame of the reel itself. When the reel opens with its best moment (the hook) the cover is the lead's striking
//! second (what the model that looked at the frames named, else the middle of the lead), so that it shows the crash, the fall or the shout; a reel with no
//! lead takes its striking second inside the clip, else its payoff.
//!
//! The same frame, small (640 high), is the poster the cards show before a preview is played; the cover itself is always full size.

use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Result};

use crate::clips::{ClipFile, Span};
use crate::intake::media;
use crate::process::run;

/// The cover and the poster stay this far inside the lead or the clip: not on the very first or last frame.
const EDGE: f64 = 0.3;
/// The small poster's height.
const POSTER_HEIGHT: u32 = 640;

/// How many seconds of the clip (what its kept parts play, from the start) come before the source second `at`; `None` when the clip does not hold it.
fn seconds_into(kept: &[Span], at: f64) -> Option<f64> {
    let mut before = 0.0;
    for part in kept {
        if at >= part.start && at <= part.end {
            return Some(before + at - part.start);
        }
        before += part.seconds();
    }
    None
}

/// The second of the reel to take the cover from. With a lead: the clip's striking second when it is in the lead (the lead plays the source from its
/// start), else the middle of the lead. With none: the striking second inside the clip, after the lead (the clip begins `lead` seconds into the reel; 0 with no
/// lead), else the clip's payoff when the pick knew where it was, else a third of the way in.
pub fn cover_second(clip: &ClipFile) -> f64 {
    outside_mature(clip, striking_second(clip))
}

/// The source second that the second `reel` of the reel shows: the lead's seconds first (the lead plays the source from its start), then the clip's kept parts.
/// `None` past the end of the clip (its end card).
fn source_second(clip: &ClipFile, reel: f64) -> Option<f64> {
    let lead = clip.lead();
    let lead_seconds = lead.map_or(0.0, |lead| lead.seconds());
    match lead {
        Some(lead) if reel < lead_seconds => Some(lead.start + reel),
        _ => {
            let mut left = reel - lead_seconds;
            for part in &clip.kept {
                if left <= part.seconds() {
                    return Some(part.start + left);
                }
                left -= part.seconds();
            }
            None
        }
    }
}

/// How far the cover is looked for outside the 18+ parts, and the steps it is looked in.
const AVOID_STEP: f64 = 0.5;

/// `at` (a second of the reel) moved to the nearest second that shows no 18+ part the clip blurs, when `at` shows one: the cover must not be a frame of what the
/// blur hides (the poster is the cover's frame too). A reel that is 18+ throughout keeps `at`, which the blur has hidden.
fn outside_mature(clip: &ClipFile, at: f64) -> f64 {
    let shows_mature =
        |second: f64| source_second(clip, second).is_some_and(|source| clip.is_blurred_at(source));
    if !clip.blurs_mature() || !shows_mature(at) {
        return at;
    }
    let last = (clip.video_seconds() - EDGE).max(EDGE);
    let mut step = 1.0;
    while at - step * AVOID_STEP >= EDGE || at + step * AVOID_STEP <= last {
        for candidate in [at + step * AVOID_STEP, at - step * AVOID_STEP] {
            if (EDGE..=last).contains(&candidate) && !shows_mature(candidate) {
                return candidate;
            }
        }
        step += 1.0;
    }
    at
}

fn striking_second(clip: &ClipFile) -> f64 {
    let card = clip.scorecard.as_ref();
    let striking = card.and_then(|card| card.striking_at);
    if let Some(lead) = clip.lead() {
        let at = striking
            .filter(|at| *at >= lead.start && *at <= lead.end)
            .map_or(lead.seconds() / 2.0, |at| at - lead.start);
        return at.clamp(EDGE, (lead.seconds() - EDGE).max(EDGE));
    }
    let seconds = clip.seconds();
    let inside = |at: f64| at.clamp(0.5, (seconds - 0.5).max(0.5));
    if let Some(at) = striking.and_then(|at| seconds_into(&clip.kept, at)) {
        return inside(at);
    }
    let peak = card
        .and_then(|card| card.peak_at)
        .map_or(0.35, f64::from)
        .clamp(0.0, 1.0);
    inside(peak * seconds)
}

/// Takes one frame of the reel `video` at `second` into `dest`, with the ffmpeg filter `scale`. A picture already at `dest` is taken away first: ffmpeg run
/// past the end of a reel exits well and writes nothing, and the old one would be taken for the new.
fn take(video: &Path, second: f64, scale: &str, quality: &str, dest: &Path) -> Result<()> {
    let _ = std::fs::remove_file(dest);
    let mut command = std::process::Command::new(media::tool("ffmpeg")?);
    command
        .args(media::OPEN_ONLY)
        .args(["-v", "error", "-y", "-ss", &format!("{second:.2}"), "-i"])
        .arg(video)
        .args(["-frames:v", "1", "-vf", scale, "-q:v", quality])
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

/// Writes the cover of the reel `video` to `dest`: 1080 x 1920, whatever size the reel is.
pub fn from_reel(video: &Path, clip: &ClipFile, dest: &Path) -> Result<()> {
    take(
        video,
        cover_second(clip),
        "scale=1080:1920:flags=lanczos",
        "2",
        dest,
    )
}

/// Writes the small poster of the reel `video` (the same frame as the cover) to `dest`, [`POSTER_HEIGHT`] high.
pub fn poster_from_reel(video: &Path, clip: &ClipFile, dest: &Path) -> Result<()> {
    take(
        video,
        cover_second(clip),
        &format!("scale=-2:{POSTER_HEIGHT}"),
        "4",
        dest,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clips::{BestMoment, MomentBy};

    /// A 30 second gaming clip (100 to 130 s of the stream) that opens with its best moment, 112 to 118.5 s, and its card.
    pub(crate) fn clip(hook: bool, striking: Option<f64>, peak: Option<f32>) -> ClipFile {
        let mut clip = crate::clips::tests::made();
        clip.video.duration = 10_000.0;
        clip.kept = vec![Span {
            start: 100.0,
            end: 130.0,
        }];
        clip.cuts.clear();
        clip.recipe = Some(
            serde_json::from_value(serde_json::json!({"name": "gaming_seam", "best_first": hook}))
                .unwrap(),
        );
        clip.best_moment = Some(BestMoment {
            start: 112.0,
            end: 118.5,
            by: MomentBy::Rules,
        });
        let card = clip.scorecard.as_mut().unwrap();
        (card.striking_at, card.peak_at) = (striking, peak);
        clip
    }

    #[test]
    fn a_reel_that_opens_with_its_best_moment_has_its_cover_at_the_striking_second_inside_the_lead_and_in_its_middle_when_that_is_elsewhere(
    ) {
        // The crash is 114.0 s of the stream: the lead plays from 112.0 s, so the cover is 2.0 s into the reel, whatever the payoff of the clip.
        assert!((cover_second(&clip(true, Some(114.0), Some(0.9))) - 2.0).abs() < 1e-9);
        // A striking second outside the lead (the lead is another moment), or none: the middle of the lead.
        assert!((cover_second(&clip(true, Some(125.0), Some(0.9))) - 3.25).abs() < 1e-9);
        assert!((cover_second(&clip(true, None, None)) - 3.25).abs() < 1e-9);
        // Never on the first or last frame of the lead.
        assert_eq!(cover_second(&clip(true, Some(112.0), None)), EDGE);
        assert!((cover_second(&clip(true, Some(118.4), None)) - 6.2).abs() < 1e-9);
    }

    #[test]
    fn a_reel_with_no_lead_has_its_cover_at_the_striking_second_in_the_clip_else_at_its_payoff_kept_inside_the_reel(
    ) {
        // The hook switched off: the striking second, 20 s into the clip.
        assert!((cover_second(&clip(false, Some(120.0), Some(0.9))) - 20.0).abs() < 1e-9);
        // One a cut took out of the clip is not used: the payoff, at 0.5 of 30 s, or a third of the way in when the pick did not know it.
        assert_eq!(cover_second(&clip(false, Some(500.0), Some(0.5))), 15.0);
        assert_eq!(cover_second(&clip(false, None, None)), 10.5);
        assert_eq!(cover_second(&clip(false, None, Some(0.0))), 0.5);
        assert_eq!(cover_second(&clip(false, None, Some(1.0))), 29.5);
        // A clip kept in two parts counts the seconds of the parts before the moment, not the stream's.
        let mut cut = clip(false, Some(210.0), None);
        cut.kept = vec![
            Span {
                start: 100.0,
                end: 110.0,
            },
            Span {
                start: 200.0,
                end: 220.0,
            },
        ];
        assert_eq!(cover_second(&cut), 20.0);
    }

    #[test]
    fn the_cover_is_never_a_frame_of_an_18_plus_part_that_is_blurred_and_is_where_it_was_when_the_blur_is_off(
    ) {
        let mut with = clip(true, Some(114.0), Some(0.9));
        // The crash (114 s of the stream, 2.0 s into the reel) is in an 18+ part, 113 to 115 s: the nearest second outside it is 115.5 s, 3.5 s into the reel.
        with.mature = vec![crate::clips::Mature {
            start: 113.0,
            end: 115.0,
            kind: "nudity".into(),
            reason: "bare".into(),
        }];
        assert!(
            (cover_second(&with) - 3.5).abs() < 1e-9,
            "{}",
            cover_second(&with)
        );
        let moved = source_second(&with, cover_second(&with)).unwrap();
        assert!(!with.is_blurred_at(moved));
        // Blur off, or a cover that is outside the part already: unchanged.
        let mut off = with.clone();
        off.blur_mature = Some(false);
        assert!((cover_second(&off) - 2.0).abs() < 1e-9);
        with.mature[0] = crate::clips::Mature {
            start: 120.0,
            end: 122.0,
            kind: "nudity".into(),
            reason: String::new(),
        };
        assert!((cover_second(&with) - 2.0).abs() < 1e-9);
        // A clip with no lead whose striking second (120 s: 20 s into the clip) is in the part takes the nearest second outside it, in the clip's own seconds.
        let mut plain = clip(false, Some(120.0), None);
        plain.mature = vec![crate::clips::Mature {
            start: 119.0,
            end: 121.0,
            kind: "sexual".into(),
            reason: "x".into(),
        }];
        assert!(
            (cover_second(&plain) - 21.5).abs() < 1e-9
                || (cover_second(&plain) - 18.5).abs() < 1e-9,
            "{}",
            cover_second(&plain)
        );
        assert!(!plain.is_blurred_at(source_second(&plain, cover_second(&plain)).unwrap()));
        // A reel that is 18+ throughout has nothing outside: the cover stays where it was (the blur has hidden it).
        plain.mature = vec![crate::clips::Mature {
            start: 100.0,
            end: 130.0,
            kind: "sexual".into(),
            reason: "x".into(),
        }];
        assert!((cover_second(&plain) - 20.0).abs() < 1e-9);
        // Seconds of the reel are told back to the source: the lead first, then the clip.
        let hooked = clip(true, None, None);
        assert_eq!(source_second(&hooked, 1.0), Some(113.0));
        assert_eq!(source_second(&hooked, 6.5 + 2.0), Some(102.0));
        assert_eq!(source_second(&hooked, 6.5 + 31.0), None);
    }

    #[test]
    fn the_cover_is_full_size_and_the_poster_is_the_small_picture_of_the_same_frame() {
        let Ok(ffmpeg) = media::tool("ffmpeg") else {
            return;
        };
        let folder = std::env::temp_dir().join(format!("clipkit-cover-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let reel = folder.join("reel.mp4");
        // A 12 second reel of 540 x 960, with a lead of 6.5 s and the striking second at 2 s of it.
        let made = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=540x960:rate=10:duration=12",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&reel)
            .status()
            .unwrap();
        assert!(made.success());
        let (cover, poster) = (folder.join("cover.jpg"), folder.join("poster.jpg"));
        let clip = clip(true, Some(114.0), None);
        from_reel(&reel, &clip, &cover).unwrap();
        poster_from_reel(&reel, &clip, &poster).unwrap();
        assert_eq!(image_size(&cover), (1080, 1920));
        assert_eq!(image_size(&poster), (360, 640));
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// The width and height of a JPEG, read from its start-of-frame marker (for the tests of the covers).
#[cfg(test)]
pub(crate) fn image_size(file: &Path) -> (u32, u32) {
    let bytes = std::fs::read(file).unwrap();
    let mut at = 2;
    while at + 9 < bytes.len() {
        let marker = bytes[at + 1];
        let length = usize::from(bytes[at + 2]) << 8 | usize::from(bytes[at + 3]);
        if matches!(marker, 0xC0..=0xC2) {
            let height = u32::from(bytes[at + 5]) << 8 | u32::from(bytes[at + 6]);
            let width = u32::from(bytes[at + 7]) << 8 | u32::from(bytes[at + 8]);
            return (width, height);
        }
        at += 2 + length;
    }
    panic!("no size in the picture");
}
