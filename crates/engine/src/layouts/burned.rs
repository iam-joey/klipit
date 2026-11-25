//! Text that is part of the picture: the show's own captions, a countdown, a pop-up asking to subscribe. Where it lands on the
//! frame is kept for each part, so that our captions are not drawn on top of it (a second line of captions over the first is
//! unreadable) and are left out when there is no room beside it.

use super::scan::Scan;
use super::slot::{Area, CANVAS_HEIGHT, CANVAS_WIDTH};
use crate::clips::Rect;

/// A line of text shorter than this share of the picture's height is a logo, a watermark or fine print, not something to keep clear of.
const SMALLEST: f32 = 0.045;

/// The lines of text seen from `from` to `to` (seconds of the source video) that land on the frame: those that sit in the part of
/// the picture `crop` (pixels of the scanned video) shows at `shown`, mapped onto the frame. Lines on the same rows are one box.
pub fn burned_in(scan: &Scan, from: f64, to: f64, crop: &Area, shown: &Area) -> Vec<Rect> {
    let smallest = SMALLEST * scan.height as f32;
    let mut boxes: Vec<Area> = Vec::new();
    for line in scan
        .samples_between(from, to)
        .filter_map(|sample| sample.texts.as_ref())
        .flatten()
        .filter(|line| line.height >= smallest)
    {
        let seen = Area::new(
            f64::from(line.x),
            f64::from(line.y),
            f64::from(line.width),
            f64::from(line.height),
        );
        // Only what is inside the crop is on the frame, and only most of it counts.
        if crop.holds(&seen) < 0.5 {
            continue;
        }
        let on_frame = seen.mapped(crop, shown);
        match boxes.iter_mut().find(|other| same_row(other, &on_frame)) {
            Some(other) => {
                let (x, y) = (other.x.min(on_frame.x), other.y.min(on_frame.y));
                let (right, bottom) = (
                    other.right().max(on_frame.right()),
                    other.bottom().max(on_frame.bottom()),
                );
                *other = Area::new(x, y, right - x, bottom - y);
            }
            None => boxes.push(on_frame),
        }
    }
    boxes.sort_by(|a, b| a.y.total_cmp(&b.y));
    boxes
        .iter()
        .map(|area| area.to_rect(CANVAS_WIDTH, CANVAS_HEIGHT))
        .collect()
}

/// Whether two boxes are one row of text: they share most of the shorter one's height, and together are not much taller than either.
fn same_row(one: &Area, other: &Area) -> bool {
    let shared = one.bottom().min(other.bottom()) - one.y.max(other.y);
    let together = one.bottom().max(other.bottom()) - one.y.min(other.y);
    shared > 0.7 * one.height.min(other.height) && together < 1.4 * one.height.max(other.height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::scan::{Key, Sample, TextBox};

    fn line(x: f32, y: f32, width: f32) -> TextBox {
        TextBox {
            x,
            y,
            width,
            height: 80.0,
            words: 3,
        }
    }

    fn scan_with(looks: Vec<Option<Vec<TextBox>>>) -> Scan {
        Scan {
            key: Key {
                version: 1,
                file: String::new(),
                from: 0.0,
                to: 0.0,
                settings: 0,
            },
            from: 0.0,
            to: 5.0,
            width: 1920,
            height: 1080,
            cuts: Vec::new(),
            samples: looks
                .into_iter()
                .enumerate()
                .map(|(at, texts)| Sample {
                    t: at as f64,
                    faces: Vec::new(),
                    tone: String::new(),
                    texts,
                })
                .collect(),
            overlays: Vec::new(),
        }
    }

    #[test]
    fn text_in_the_picture_lands_on_the_frame_and_lines_on_the_same_rows_are_one_box() {
        // A wide picture in a band: 1920 x 1080 shown at 1080 wide, so every size shrinks to 0.5625, with its top at 656.
        let scan = scan_with(vec![
            Some(vec![line(400.0, 800.0, 500.0)]),
            None,
            Some(vec![line(500.0, 805.0, 900.0), line(100.0, 20.0, 40.0)]),
            // A logo: too small to count.
            Some(vec![TextBox {
                x: 1700.0,
                y: 40.0,
                width: 90.0,
                height: 20.0,
                words: 1,
            }]),
        ]);
        let crop = Area::new(0.0, 0.0, 1920.0, 1080.0);
        let shown = Area::new(0.0, 656.0, 1080.0, 607.5);
        let found = burned_in(&scan, 0.0, 5.0, &crop, &shown);
        assert_eq!(found.len(), 2, "{found:?}");
        // The two lines at 800 are one box, from the left of the first to the right of the second.
        let captions = found.iter().find(|one| one.y > 1000).unwrap();
        assert_eq!(captions.x, (400.0 * 0.5625) as u32);
        assert!(captions.x + captions.width >= (1400.0 * 0.5625) as u32 - 1);
        assert!((656 + (800.0 * 0.5625) as u32).abs_diff(captions.y) <= 1);
        // Seen in a part of the video that is not this one: nothing.
        assert!(burned_in(&scan, 10.0, 12.0, &crop, &shown).is_empty());
        // A crop that does not hold the text leaves it out.
        let narrow = Area::new(1000.0, 0.0, 600.0, 1080.0);
        assert!(burned_in(
            &scan,
            0.0,
            5.0,
            &narrow,
            &Area::new(0.0, 0.0, 1080.0, 1920.0)
        )
        .iter()
        .all(|one| one.y < 100));
    }
}
