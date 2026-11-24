//! The camera-cut finder: where the picture changes to another camera, found
//! on the exact frame.
//!
//! Every frame of a clip part is looked at, shrunk to a thumbnail. A cut is a
//! change between two frames that is large, far larger than the change
//! around it (a pan or a lot of action moves the picture a lot, but not in one
//! frame), and that stays: a flash lights up one frame and goes.

use super::frames::median;
use super::settings;

/// The side of the thumbnail each frame is shrunk to, in pixels.
pub const THUMB_WIDTH: usize = 64;
pub const THUMB_HEIGHT: usize = 36;
pub const THUMB_LEN: usize = THUMB_WIDTH * THUMB_HEIGHT;

/// The times of the first frame of each new camera shot. `thumbs` holds the
/// frames' thumbnails one after the other in grey, and `times` the time of
/// each frame.
pub fn find(thumbs: &[u8], times: &[f64], rules: &settings::Scan) -> Vec<f64> {
    let count = thumbs.len() / THUMB_LEN;
    if count < 3 || times.len() < count {
        return Vec::new();
    }
    let frame = |index: usize| &thumbs[index * THUMB_LEN..(index + 1) * THUMB_LEN];
    let apart = |a: usize, b: usize| {
        frame(a)
            .iter()
            .zip(frame(b))
            .map(|(p, q)| f64::from(p.abs_diff(*q)))
            .sum::<f64>()
            / THUMB_LEN as f64
    };
    // change[i] is how much the picture changes from frame i to frame i + 1.
    let change: Vec<f64> = (0..count - 1)
        .map(|index| apart(index, index + 1))
        .collect();
    let spans = (times[count - 1] - times[0]) / (count - 1) as f64;
    // About half a second of frames either side say how much the picture moves anyway.
    let reach = (0.5 / spans.max(1e-3)).round().max(2.0) as usize;
    let mut found: Vec<(f64, f64)> = Vec::new();
    for index in 0..change.len() {
        if change[index] < rules.cut_change {
            continue;
        }
        let (from, to) = (
            index.saturating_sub(reach),
            (index + reach + 1).min(change.len()),
        );
        let mut around: Vec<f64> = (from..to)
            .filter(|&other| other != index)
            .map(|other| change[other])
            .collect();
        let usual = median(&mut around);
        if change[index] < rules.cut_spike * (usual + 1.0) {
            continue;
        }
        // A flash goes as it came: the picture two frames away on one side is much like the one on the other.
        let came_back =
            index + 2 < count && apart(index, index + 2) < rules.cut_flash * change[index];
        let came_from = index >= 1 && apart(index - 1, index + 1) < rules.cut_flash * change[index];
        if came_back || came_from {
            continue;
        }
        let at = times[index + 1];
        match found.last_mut() {
            Some(last) if at - last.0 < rules.cut_gap => {
                if change[index] > last.1 {
                    *last = (at, change[index]);
                }
            }
            _ => found.push((at, change[index])),
        }
    }
    found.into_iter().map(|(at, _)| at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::settings::Settings;

    fn rules() -> settings::Scan {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .scan
    }

    /// Frames of one flat grey level each.
    fn clip(levels: &[u8]) -> (Vec<u8>, Vec<f64>) {
        let thumbs = levels
            .iter()
            .flat_map(|&level| vec![level; THUMB_LEN])
            .collect();
        (
            thumbs,
            (0..levels.len())
                .map(|index| 10.0 + index as f64 / 25.0)
                .collect(),
        )
    }

    #[test]
    fn a_cut_is_found_on_the_first_frame_of_the_new_shot() {
        let mut levels = vec![40u8; 30];
        levels.extend(vec![200u8; 30]);
        let (thumbs, times) = clip(&levels);
        assert_eq!(find(&thumbs, &times, &rules()), [10.0 + 30.0 / 25.0]);
    }

    #[test]
    fn a_flash_and_a_slow_fade_are_not_cuts() {
        let mut levels = vec![40u8; 20];
        levels.push(250); // one bright frame
        levels.extend(vec![40u8; 20]);
        levels.extend((0..40).map(|step| 40 + step * 4)); // a gradual change, 4 levels a frame
        let (thumbs, times) = clip(&levels);
        assert_eq!(find(&thumbs, &times, &rules()), Vec::<f64>::new());
    }

    #[test]
    fn two_changes_a_blink_apart_are_one_cut_and_there_are_none_in_a_still() {
        let mut levels = vec![40u8; 20];
        levels.extend(vec![200u8; 3]);
        levels.extend(vec![60u8; 20]);
        let (thumbs, times) = clip(&levels);
        assert_eq!(find(&thumbs, &times, &rules()).len(), 1);
        let (still, still_times) = clip(&vec![90u8; 50]);
        assert!(find(&still, &still_times, &rules()).is_empty());
        assert!(find(&[], &[], &rules()).is_empty());
    }
}
