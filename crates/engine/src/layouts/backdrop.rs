//! The colour behind the captions: how light the picture is where they sit, through a part, so that captions in a colour
//! that is hard to read on that picture can be drawn with more outline.
//!
//! The scan keeps a coarse grid of the colours of each look at the picture ([`tone_of`]). Once the layout has put the picture on
//! the frame, [`backdrop`] turns the grids of a part into bands across the frame, slice by slice of time, in the colours the
//! frame has there. The captions package reads the bands under the line it draws.

use super::frames::Rgb;
use super::scan::Scan;
use super::slot::{Area, CANVAS_HEIGHT, CANVAS_WIDTH};
use crate::clips::{Backdrop, BAND};

/// The grid each look of the scan is kept as: this many cells across and down the whole picture.
pub const COLUMNS: usize = 12;
pub const ROWS: usize = 12;
/// How long each slice of a backdrop lasts, in seconds.
const STEP: f64 = 0.5;
/// The captions sit in the middle of the frame's width: a band is measured over this much of it.
const FROM_X: f64 = CANVAS_WIDTH * 0.2;
const TO_X: f64 = CANVAS_WIDTH * 0.8;

/// The mean colour of each cell of a `COLUMNS` x `ROWS` grid laid over `picture`, as `rrggbb` for each, row after row.
pub fn tone_of(picture: &Rgb) -> String {
    let mut out = String::with_capacity(COLUMNS * ROWS * 6);
    for row in 0..ROWS {
        let (y0, y1) = cell(row, ROWS, picture.height);
        for column in 0..COLUMNS {
            let (x0, x1) = cell(column, COLUMNS, picture.width);
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(picture.data[(y * picture.width + x) * 3 + channel]);
                    }
                }
            }
            let count = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            for total in sum {
                out.push_str(&format!("{:02x}", (total / count).min(255)));
            }
        }
    }
    out
}

/// The pixels, from and up to, that cell `index` of `cells` covers across `size`: at least one.
fn cell(index: usize, cells: usize, size: usize) -> (usize, usize) {
    let from = (index * size / cells).min(size.saturating_sub(1));
    (
        from,
        ((index + 1) * size / cells).clamp(from + 1, size.max(1)),
    )
}

fn colours(tone: &str) -> Option<Vec<[f64; 3]>> {
    if tone.len() != COLUMNS * ROWS * 6 || !tone.is_ascii() {
        return None;
    }
    (0..COLUMNS * ROWS)
        .map(|at| {
            let part = |channel: usize| {
                u8::from_str_radix(&tone[at * 6 + channel * 2..at * 6 + channel * 2 + 2], 16)
                    .ok()
                    .map(f64::from)
            };
            Some([part(0)?, part(1)?, part(2)?])
        })
        .collect()
}

/// The colour grids of a scan's looks, read from their hex text once (a plan makes a backdrop for each part, and the studio plans a clip dozens of ways).
pub struct Tones(Vec<(f64, Vec<[f64; 3]>)>);

impl Tones {
    pub fn of(scan: &Scan) -> Self {
        Self(
            scan.samples
                .iter()
                .filter_map(|sample| Some((sample.t, colours(&sample.tone)?)))
                .collect(),
        )
    }
}

/// The backdrop of `from` to `to` (seconds of the source video) for a picture that the part shows as `crop` (pixels of the scanned
/// video) at `shown` on the frame. `None` when the scan holds no colours (a scan from before they were kept) or the picture
/// covers none of the middle of the frame.
pub fn backdrop(
    scan: &Scan,
    tones: &Tones,
    from: f64,
    to: f64,
    crop: &Area,
    shown: &Area,
) -> Option<Backdrop> {
    let looks = &tones.0;
    if looks.is_empty() || to <= from {
        return None;
    }
    let bands = (CANVAS_HEIGHT / f64::from(BAND)).ceil() as usize;
    let mut slices = Vec::new();
    let mut covered = false;
    let mut at = from;
    while at < to - 1e-6 {
        let mut inside: Vec<&Vec<[f64; 3]>> = looks
            .iter()
            .filter(|(t, _)| *t >= at && *t < at + STEP)
            .map(|(_, grid)| grid)
            .collect();
        if inside.is_empty() {
            let middle = at + STEP / 2.0;
            inside.extend(
                looks
                    .iter()
                    .min_by(|a, b| (a.0 - middle).abs().total_cmp(&(b.0 - middle).abs()))
                    .map(|(_, grid)| grid),
            );
        }
        let mut slice = String::with_capacity(bands * 6);
        for band in 0..bands {
            match band_colour(&inside, band, scan, crop, shown) {
                Some([red, green, blue]) => {
                    covered = true;
                    slice.push_str(&format!("{red:02x}{green:02x}{blue:02x}"));
                }
                None => slice.push_str("------"),
            }
        }
        slices.push(slice);
        at += STEP;
    }
    covered.then_some(Backdrop {
        from,
        step: STEP,
        slices,
    })
}

/// The mean colour of `grids` over the part of the picture that lies in `band` of the frame, in the middle of its width.
fn band_colour(
    grids: &[&Vec<[f64; 3]>],
    band: usize,
    scan: &Scan,
    crop: &Area,
    shown: &Area,
) -> Option<[u8; 3]> {
    let (top, bottom) = (
        (band as f64 * f64::from(BAND)).max(shown.y),
        ((band + 1) as f64 * f64::from(BAND)).min(shown.bottom()),
    );
    let (left, right) = (FROM_X.max(shown.x), TO_X.min(shown.right()));
    // Under half a band of picture is not a picture behind the captions.
    if bottom - top < f64::from(BAND) / 2.0 || right - left <= 1.0 {
        return None;
    }
    let (sx, sy) = (crop.width / shown.width, crop.height / shown.height);
    let across = |from: f64, to: f64, offset: f64, scale: f64, size: f64, cells: usize| {
        let (a, b) = (
            (offset + (from - 0.0) * scale).clamp(0.0, size),
            (offset + (to - 0.0) * scale).clamp(0.0, size),
        );
        let first = ((a / size * cells as f64).floor() as usize).min(cells - 1);
        let last = (((b / size * cells as f64).ceil() as usize).max(first + 1) - 1).min(cells - 1);
        (first, last)
    };
    let (columns, rows) = (
        across(
            left - shown.x,
            right - shown.x,
            crop.x,
            sx,
            f64::from(scan.width),
            COLUMNS,
        ),
        across(
            top - shown.y,
            bottom - shown.y,
            crop.y,
            sy,
            f64::from(scan.height),
            ROWS,
        ),
    );
    let mut sum = [0.0; 3];
    let mut count = 0.0;
    for grid in grids {
        for row in rows.0..=rows.1 {
            for column in columns.0..=columns.1 {
                for (channel, total) in sum.iter_mut().enumerate() {
                    *total += grid[row * COLUMNS + column][channel];
                }
                count += 1.0;
            }
        }
    }
    (count > 0.0).then(|| sum.map(|total| (total / count).round().clamp(0.0, 255.0) as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::scan::{Key, Sample};

    fn scan_of(tone: String) -> Scan {
        Scan {
            key: Key {
                version: 1,
                file: String::new(),
                from: 0.0,
                to: 0.0,
                settings: 0,
            },
            from: 0.0,
            to: 2.0,
            width: 1920,
            height: 1080,
            cuts: Vec::new(),
            samples: (0..10)
                .map(|look| Sample {
                    t: f64::from(look) * 0.2,
                    faces: Vec::new(),
                    tone: tone.clone(),
                    texts: None,
                })
                .collect(),
            overlays: Vec::new(),
        }
    }

    #[test]
    fn a_grid_is_the_mean_colour_of_each_cell() {
        // 24 x 24 pixels, the left half red and the right half blue.
        let data: Vec<u8> = (0..24 * 24)
            .flat_map(|at| {
                if at % 24 < 12 {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                }
            })
            .collect();
        let tone = tone_of(&Rgb {
            width: 24,
            height: 24,
            data: &data,
        });
        assert_eq!(tone.len(), COLUMNS * ROWS * 6);
        assert_eq!(&tone[..6], "ff0000");
        assert_eq!(&tone[(COLUMNS - 1) * 6..COLUMNS * 6], "0000ff");
    }

    #[test]
    fn the_bands_hold_the_colour_the_picture_has_on_the_frame_and_nothing_where_it_is_not() {
        // A picture that is all one yellow-green, shown as a 1080 x 608 band in the middle of the frame.
        let tone = "c8e63c".repeat(COLUMNS * ROWS);
        let scan = scan_of(tone);
        let crop = Area::new(0.0, 0.0, 1920.0, 1080.0);
        let shown = Area::new(0.0, 656.0, 1080.0, 608.0);
        let made = backdrop(&scan, &Tones::of(&scan), 0.0, 2.0, &crop, &shown).unwrap();
        assert_eq!((made.from, made.step, made.slices.len()), (0.0, 0.5, 4));
        let bands: Vec<&str> = (0..16)
            .map(|at| &made.slices[0][at * 6..at * 6 + 6])
            .collect();
        // The band at 720 to 840 is inside the picture, the one at the top of the frame is not.
        assert_eq!(bands[6], "c8e63c");
        assert_eq!(bands[0], "------");
        assert_eq!(bands[15], "------");
        // A scan with no colours has no backdrop.
        let blank = scan_of(String::new());
        assert!(backdrop(&blank, &Tones::of(&blank), 0.0, 2.0, &crop, &shown).is_none());
    }
}
