//! The blur over the 18+ parts of a gaming clip (see `clips::mature`): one filter chain, built here once and put into the plan of every stretch that is drawn from
//! the source (the clip's, and the lead's, which is drawn from other source seconds), so the preview, the draft's pieces and the final export all have it.
//!
//! The blur is on the source picture, before the layout crops it, and only on the gameplay region (the part's `game` crop, or its `picture` crop when it has no
//! separate gameplay, or the whole picture). A layout that shows the streamer's camera as a piece of its own (see [`has_camera`]) is given two pictures: the sharp
//! one, which the camera is cut from, and the blurred one, which the gameplay is cut from. (A camera cut out over the game takes part of the game's picture with
//! it, so the camera cannot simply be put back over the blurred game: that would leave a strip of the game sharp.) The title and the captions are laid on later and
//! are never touched.

use super::plan::Stretch;
use crate::clips::{ClipFile, Part, Rect, Span};

/// The region is shrunk this many times before it is blurred and blown up again: nothing in it can be told after that.
const SHRINK: u32 = 16;
/// The blur radius on the shrunk picture, in its own pixels (about 50 on the real one).
const RADIUS: u32 = 3;

/// A rectangle of the source picture in pixels: x, y, width, height.
pub(super) type Pixels = (u32, u32, u32, u32);

/// Whether a layout shows the streamer's camera as a piece of its own, apart from the gameplay.
pub(super) fn has_camera(layout: &str) -> bool {
    matches!(
        layout,
        "facecam_above_gameplay"
            | "gameplay_above_facecam"
            | "game_with_inset"
            | "game_with_window"
            | "game_box_with_camera"
    )
}

/// Whether a layout shows any gameplay: the camera band is the streamer's camera alone.
pub(super) fn shows_gameplay(layout: &str) -> bool {
    layout != "camera_band"
}

/// Whether a piece of a layout is the gameplay (and so is cut from the blurred picture).
pub(super) fn is_gameplay(piece: &str) -> bool {
    matches!(piece, "game" | "picture")
}

/// Where the gameplay is in the picture of a part: its `game` crop, else its `picture` crop (as `to_pixels` turns them into pixels of the picture), else all of it.
pub(super) fn region(part: &Part, picture: Pixels, to_pixels: impl Fn(Rect) -> Pixels) -> Pixels {
    ["game", "picture"]
        .iter()
        .find_map(|name| part.crop.get(*name))
        .map_or(picture, |rect| to_pixels(*rect))
}

/// The seconds, on the clock of a stretch that starts at the source second `start` and is `seconds` long, at which the blur is on: each span of `blurred` that
/// meets the stretch, from and to. Empty when none does.
fn on_at(blurred: &[Span], start: f64, seconds: f64) -> Vec<(f64, f64)> {
    let mut on: Vec<(f64, f64)> = blurred
        .iter()
        .filter(|span| span.start < start + seconds && span.end > start)
        .map(|span| {
            (
                (span.start - start).max(0.0),
                (span.end - start).min(seconds),
            )
        })
        .collect();
    on.sort_by(|a, b| a.0.total_cmp(&b.0));
    on
}

/// The `enable` expression for the seconds in `on`.
fn enable(on: &[(f64, f64)]) -> String {
    format!(
        "enable='{}'",
        on.iter()
            .map(|(from, to)| format!("between(t,{from:.3},{to:.3})"))
            .collect::<Vec<_>>()
            .join("+")
    )
}

/// Even and at least 2.
fn even(value: u32) -> u32 {
    (value & !1).max(2)
}

/// What [`filters`] makes of a stretch.
pub(super) struct Blurred {
    pub graph: Vec<String>,
    /// The layout has a camera of its own: the graph ends in two pictures, `[t{n}]` (sharp, for the camera) and `[tg{n}]` (the gameplay blurred), instead of the one
    /// picture `[t{n}]`, blurred.
    pub split: bool,
}

/// The filters that blur the gameplay of the stretch `n` for the seconds the clip's blur is on during it, from the label `[w{n}]` to `[t{n}]` (and `[tg{n}]`, see
/// [`Blurred::split`]): none when the clip has no blur on, the layout shows no gameplay, or the stretch has none of those seconds. `start` is the source second of
/// the stretch's first frame, `seconds` its length.
pub(super) fn filters(
    clip: &ClipFile,
    n: usize,
    stretch: &Stretch,
    (start, seconds): (f64, f64),
    picture: Pixels,
    to_pixels: impl Fn(Rect) -> Pixels,
) -> Option<Blurred> {
    let part = &clip.parts[stretch.part];
    let on = on_at(&clip.blurred_spans(), start, seconds);
    if on.is_empty() || !shows_gameplay(&part.layout) {
        return None;
    }
    let (x, y, w, h) = region(part, picture, to_pixels);
    let (small_w, small_h) = (even(w / SHRINK), even(h / SHRINK));
    let blur = format!("crop={w}:{h}:{x}:{y},scale={small_w}:{small_h}:flags=area,boxblur={RADIUS}:2,scale={w}:{h}:flags=bilinear");
    let when = enable(&on);
    let split = has_camera(&part.layout);
    let (whole, blurred) = if split {
        (format!("[t{n}]"), format!("tg{n}"))
    } else {
        (String::new(), format!("t{n}"))
    };
    let graph = vec![
        format!(
            "[w{n}]split={}{whole}[mk{n}][mb{n}]",
            if split { 3 } else { 2 }
        ),
        format!("[mb{n}]{blur}[mz{n}]"),
        format!("[mk{n}][mz{n}]overlay={x}:{y}:{when}[{blurred}]"),
    ];
    Some(Blurred { graph, split })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blur_is_on_only_for_the_seconds_of_the_stretch_that_meet_a_range_and_on_the_stretchs_own_clock(
    ) {
        let spans = [
            Span {
                start: 104.0,
                end: 108.0,
            },
            Span {
                start: 150.0,
                end: 160.0,
            },
        ];
        // A stretch of 10 s from 100 s: the first range only, from 4 s to 8 s of it.
        assert_eq!(on_at(&spans, 100.0, 10.0), vec![(4.0, 8.0)]);
        // One that starts inside a range and one that ends in it are cut to it; one that none touches has none.
        assert_eq!(on_at(&spans, 106.0, 10.0), vec![(0.0, 2.0)]);
        assert_eq!(on_at(&spans, 95.0, 10.0), vec![(9.0, 10.0)]);
        assert!(on_at(&spans, 110.0, 20.0).is_empty());
        assert!(on_at(&spans, 120.0, 10.0).is_empty());
        assert_eq!(
            enable(&[(4.0, 8.0), (9.0, 10.0)]),
            "enable='between(t,4.000,8.000)+between(t,9.000,10.000)'"
        );
    }

    #[test]
    fn only_a_gaming_frame_with_a_camera_of_its_own_needs_a_sharp_picture_as_well_and_the_camera_band_has_no_gameplay(
    ) {
        for layout in [
            "facecam_above_gameplay",
            "gameplay_above_facecam",
            "game_with_inset",
            "game_with_window",
            "game_box_with_camera",
        ] {
            assert!(has_camera(layout) && shows_gameplay(layout), "{layout}");
        }
        for layout in ["game_only", "speaker_focus", "full_frame_on_blur", "two_up"] {
            assert!(!has_camera(layout), "{layout}");
        }
        assert!(!shows_gameplay("camera_band") && shows_gameplay("game_only"));
        assert!(
            is_gameplay("game")
                && is_gameplay("picture")
                && !is_gameplay("face")
                && !is_gameplay("inset")
                && !is_gameplay("window")
        );
    }
}
