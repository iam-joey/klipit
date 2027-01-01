//! Pictures and videos laid over the clip (b-roll, the person's logo): `overlays` of the edit document, lowered.
//!
//! An overlay names an asset, never a file: the render is given each asset's file separately, checks it and keeps its own
//! copy (`export/overlays.rs`). The limits here are `packages/editdoc`'s (`validate.ts`), and are held to again because
//! each overlay is one more input of the export.

use serde::{Deserialize, Serialize};

use super::{is_zero, ClipFile, Rect};

/// The most stretches of overlays a clip file holds (`MOST_OVERLAY_PIECES`), and the most on the picture at once.
pub const MOST_OVERLAYS: usize = 40;
const AT_ONCE: usize = 4;
const MOST_SECONDS: f64 = 600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    /// Drawn under the captions (b-roll).
    Video,
    /// Drawn over the captions (a logo).
    Image,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
}

fn whole() -> f64 {
    1.0
}

fn is_whole(opacity: &f64) -> bool {
    *opacity >= 1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    /// The asset of the edit document this shows.
    pub asset: String,
    pub kind: OverlayKind,
    /// The stretch of the source video it lies over, as an effect's.
    pub start: f64,
    pub end: f64,
    /// Where in the asset it starts, in seconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from: f64,
    #[serde(default)]
    pub fit: Fit,
    /// Where on the frame, in the 1080-wide frame's pixels; all of the frame when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<Rect>,
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub opacity: f64,
}

/// An asset's id names a file of the render, so it is held to letters, digits, `-` and `_`.
pub fn is_asset_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What is wrong with the clip's overlays.
pub(super) fn fault(clip: &ClipFile) -> Option<String> {
    let overlays = &clip.overlays;
    if overlays.len() > MOST_OVERLAYS {
        return Some(format!("a clip has at most {MOST_OVERLAYS} pictures and videos over it"));
    }
    let height = clip.shape().height();
    let bad = |overlay: &Overlay| {
        let times = [overlay.start, overlay.end, overlay.from];
        let placed = overlay.rect.is_none_or(|rect| rect.width >= 2 && rect.height >= 2 && rect.x.saturating_add(rect.width) <= 1080 && rect.y.saturating_add(rect.height) <= height);
        !is_asset_id(&overlay.asset) || times.iter().any(|time| !time.is_finite() || *time < 0.0) || overlay.end <= overlay.start || !(0.0..=1.0).contains(&overlay.opacity) || !placed
    };
    if overlays.iter().any(bad) {
        return Some("a picture or video over the clip is not one it can show".into());
    }
    // How many are on at once changes only where one starts.
    if overlays.iter().any(|one| overlays.iter().filter(|other| other.start <= one.start && one.start < other.end).count() > AT_ONCE) {
        return Some(format!("at most {AT_ONCE} pictures and videos can be over the clip at once"));
    }
    // Only what plays counts: what lies in a cut is never drawn.
    let plays = |overlay: &Overlay| clip.kept.iter().map(|part| (overlay.end.min(part.end) - overlay.start.max(part.start)).max(0.0)).sum::<f64>();
    (overlays.iter().map(plays).sum::<f64>() > MOST_SECONDS + 1.0).then(|| "too much is laid over the clip".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlay(start: f64, end: f64) -> Overlay {
        Overlay { asset: "broll_pexels_1".into(), kind: OverlayKind::Video, start, end, from: 0.0, fit: Fit::Cover, rect: None, opacity: 1.0 }
    }

    #[test]
    fn overlays_are_held_to_the_limits_of_the_edit_document() {
        let mut clip = crate::clips::tests::made();
        let fault_of = |clip: &mut ClipFile, overlays: Vec<Overlay>| {
            clip.overlays = overlays;
            fault(clip)
        };
        assert_eq!(fault_of(&mut clip, (0..40).map(|n| overlay(n as f64, n as f64 + 0.5)).collect()), None);
        assert!(fault_of(&mut clip, (0..41).map(|n| overlay(n as f64, n as f64 + 0.5)).collect()).is_some());
        assert!(fault_of(&mut clip, vec![overlay(1.0, 3.0); 5]).unwrap().contains("at once"));
        // The limit is on what plays, so a logo that spans long cuts is not too much.
        assert_eq!(fault_of(&mut clip, vec![overlay(0.0, 602.0)]), None);
        clip.kept = vec![crate::clips::Span { start: 0.0, end: 700.0 }];
        assert!(fault_of(&mut clip, vec![overlay(0.0, 602.0)]).unwrap().contains("too much"));
        for bad in [
            Overlay { asset: "../../etc/passwd".into(), ..overlay(1.0, 2.0) },
            Overlay { asset: "https://example.com/a.mp4".into(), ..overlay(1.0, 2.0) },
            overlay(2.0, 2.0),
            Overlay { from: -1.0, ..overlay(1.0, 2.0) },
            Overlay { opacity: 2.0, ..overlay(1.0, 2.0) },
            Overlay { rect: Some(Rect { x: 1000, y: 0, width: 200, height: 100 }), ..overlay(1.0, 2.0) },
            Overlay { rect: Some(Rect { x: 0, y: 1900, width: 100, height: 100 }), ..overlay(1.0, 2.0) },
        ] {
            assert!(fault_of(&mut clip, vec![bad.clone()]).is_some(), "{bad:?}");
        }
    }
}
