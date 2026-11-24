//! The facecam finder: where the streamer's camera sits in a gaming clip.
//!
//! The camera is an overlay: a rectangle that stays where it is while the game
//! behind it moves. So the picture is looked at about once a second through the
//! clip, and an edge that is there in nearly every look is part of something
//! that does not move. The camera is the rectangle with such edges on all four
//! sides (or on the picture's own edge) that holds a face seen again and again.
//! It runs on each clip, because some streamers move their camera mid-stream.
//! When nothing fits, there is no clean facecam, and the person is asked.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::frames::{even_grid, median};
use super::scan::{bad_picture, ffmpeg, part_for, Sample, Scan, SCAN_TIME};
use super::settings::{self, fingerprint, Settings};
use crate::clips::Rect;
use crate::intake::Manifest;
use crate::paths;
use crate::process::stream_chunks;

const VERSION: u32 = 4;
/// Two lines closer than this many pixels are one.
const SAME_LINE: usize = 2;

/// A camera that was found: the rectangle of its border, in pixels of the source, and how sure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub rect: Rect,
    /// The weakest side's share of looks with an edge there, 0 to 1.
    pub support: f64,
    /// The share of the looks the face was seen in.
    pub face_share: f64,
}

/// Stills of a clip, grey, one after another.
pub struct Looks {
    pub width: usize,
    pub height: usize,
    pub grey: Vec<u8>,
}

impl Looks {
    fn count(&self) -> usize {
        self.grey.len() / (self.width * self.height)
    }
}

/// Where edges stay put: for each pixel, the share of the looks that have a sharp step in brightness there,
/// sideways (a vertical edge) and downwards (a horizontal one), each spread over the pixel's neighbours so
/// that an edge that moves by a pixel counts as still.
struct Stills {
    width: usize,
    /// Running sums down each column (for vertical edges) and along each row (for horizontal ones), with a
    /// leading zero: `down[(y * width) + x]` is the sum over the rows above `y`.
    down: Vec<f32>,
    along: Vec<f32>,
    /// The same, as plain shares, to look for lines in.
    vertical: Vec<f32>,
    horizontal: Vec<f32>,
}

impl Stills {
    fn of(looks: &Looks, edge: i32) -> Self {
        let (w, h, n) = (looks.width, looks.height, looks.count().max(1));
        let (mut vertical, mut horizontal) = (vec![0f32; w * h], vec![0f32; w * h]);
        for look in looks.grey.chunks_exact(w * h) {
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    if (i32::from(look[y * w + x + 1]) - i32::from(look[y * w + x - 1])).abs()
                        > edge
                    {
                        vertical[y * w + x] += 1.0;
                    }
                    if (i32::from(look[(y + 1) * w + x]) - i32::from(look[(y - 1) * w + x])).abs()
                        > edge
                    {
                        horizontal[y * w + x] += 1.0;
                    }
                }
            }
        }
        for value in vertical.iter_mut().chain(horizontal.iter_mut()) {
            *value /= n as f32;
        }
        let vertical = spread(&vertical, w, h, true);
        let horizontal = spread(&horizontal, w, h, false);
        let mut down = vec![0f32; w * (h + 1)];
        let mut along = vec![0f32; (w + 1) * h];
        for y in 0..h {
            for x in 0..w {
                down[(y + 1) * w + x] = down[y * w + x] + vertical[y * w + x];
                along[y * (w + 1) + x + 1] = along[y * (w + 1) + x] + horizontal[y * w + x];
            }
        }
        Self {
            width: w,
            down,
            along,
            vertical,
            horizontal,
        }
    }

    /// The average share of a vertical edge on column `x` from row `y0` to `y1`.
    fn column(&self, x: usize, y0: usize, y1: usize) -> f64 {
        f64::from(self.down[y1 * self.width + x] - self.down[y0 * self.width + x])
            / (y1 - y0) as f64
    }

    fn row(&self, y: usize, x0: usize, x1: usize) -> f64 {
        f64::from(self.along[y * (self.width + 1) + x1] - self.along[y * (self.width + 1) + x0])
            / (x1 - x0) as f64
    }
}

/// Each value replaced by the largest of it and its two neighbours across (`sideways`) or down.
fn spread(values: &[f32], width: usize, height: usize, sideways: bool) -> Vec<f32> {
    let mut out = values.to_vec();
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let (before, after) = if sideways {
                (x > 0, x + 1 < width)
            } else {
                (y > 0, y + 1 < height)
            };
            let step = if sideways { 1 } else { width };
            if before {
                out[at] = out[at].max(values[at - step]);
            }
            if after {
                out[at] = out[at].max(values[at + step]);
            }
        }
    }
    out
}

/// A face seen in the same place again and again, in pixels of the grid the looks are on.
struct Person {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    share: f64,
}

fn people(
    samples: &[&Sample],
    scale: f64,
    source_height: f64,
    rules: &settings::Facecam,
) -> Vec<Person> {
    let mut groups: Vec<Vec<(usize, [f64; 4])>> = Vec::new();
    for (index, sample) in samples.iter().enumerate() {
        for face in &sample.faces {
            if f64::from(face.height) < rules.face_smallest * source_height {
                continue;
            }
            let (cx, cy) = face.centre();
            let seen = (
                index,
                [
                    cx * scale,
                    cy * scale,
                    f64::from(face.width) * scale,
                    f64::from(face.height) * scale,
                ],
            );
            match groups.iter_mut().find(|group| {
                let m = middle(group);
                (m[0] - seen.1[0]).abs() < 0.8 * m[3] && (m[1] - seen.1[1]).abs() < 0.8 * m[3]
            }) {
                Some(group) => group.push(seen),
                None => groups.push(vec![seen]),
            }
        }
    }
    let mut found: Vec<Person> = groups
        .iter()
        .map(|group| {
            let m = middle(group);
            let mut looks: Vec<usize> = group.iter().map(|(index, _)| *index).collect();
            looks.dedup();
            Person {
                x: m[0],
                y: m[1],
                width: m[2],
                height: m[3],
                share: looks.len() as f64 / samples.len().max(1) as f64,
            }
        })
        .filter(|person| person.share >= rules.least_face_share)
        .collect();
    found.sort_by(|a, b| b.share.total_cmp(&a.share));
    found
}

/// The middle (median) of each of centre x, centre y, width, height over a group of faces.
fn middle(group: &[(usize, [f64; 4])]) -> [f64; 4] {
    std::array::from_fn(|slot| {
        median(
            &mut group
                .iter()
                .map(|(_, face)| face[slot])
                .collect::<Vec<f64>>(),
        )
    })
}

/// The best of the averages of `at` over a few stretches around `centre`: each is `shift` face sizes off it and
/// `half` face sizes to each side.
fn shifted(
    at: impl Fn(usize) -> f64,
    centre: f64,
    size: f64,
    limit: usize,
    shifts: &[(f64, f64)],
) -> f64 {
    shifts
        .iter()
        .filter_map(|&(shift, half)| {
            let middle = centre + shift * size;
            let (from, to) = (
                (middle - size * half).max(0.0) as usize,
                ((middle + size * half) as usize).min(limit),
            );
            (to > from).then(|| (from..to).map(&at).sum::<f64>() / (to - from) as f64)
        })
        .fold(0.0, f64::max)
}

/// The positions along `line` (a share per position) where it peaks at `least` or more, between `from` and `to`.
fn peaks(line: &[f64], from: usize, to: usize, least: f64) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for at in from.max(1)..to.min(line.len().saturating_sub(1)) {
        if line[at] >= least && line[at] >= line[at - 1] && line[at] >= line[at + 1] {
            match found.last().copied() {
                Some(last) if at - last <= SAME_LINE => {
                    if line[at] > line[last] {
                        *found.last_mut().unwrap() = at;
                    }
                }
                _ => found.push(at),
            }
        }
    }
    found
}

/// The camera in `looks`, or `None` when there is no rectangle that fits. `samples` are the faces seen
/// through the clip, in pixels of a source `source_width` x `source_height`.
pub fn find(
    looks: &Looks,
    samples: &[&Sample],
    source_width: u32,
    source_height: u32,
    rules: &settings::Facecam,
) -> Option<Found> {
    if looks.count() < 3 || looks.width < 16 || looks.height < 16 {
        return None;
    }
    let stills = Stills::of(looks, rules.edge);
    let (w, h) = (looks.width, looks.height);
    let scale = w as f64 / f64::from(source_width);
    let mut best: Option<(f64, Found)> = None;
    for person in people(samples, scale, f64::from(source_height), rules) {
        let (half_w, half_h) = (person.width / 2.0, person.height / 2.0);
        // Lines are looked for where they run past the face, and also past where the face is not: a camera is
        // wider than a face, and what is under it at one spot may not make an edge.
        let near = |shifts: &[(f64, f64)]| -> (Vec<f64>, Vec<f64>) {
            let across = (0..w)
                .map(|x| {
                    shifted(
                        |y| f64::from(stills.vertical[y * w + x]),
                        person.y,
                        person.height,
                        h,
                        shifts,
                    )
                })
                .collect();
            let down = (0..h)
                .map(|y| {
                    shifted(
                        |x| f64::from(stills.horizontal[y * w + x]),
                        person.x,
                        person.width,
                        w,
                        shifts,
                    )
                })
                .collect();
            (across, down)
        };
        let (narrow, wide, broad) = (
            near(&[(0.0, 0.35)]),
            near(&[(-1.2, 0.35), (-0.6, 0.35), (0.6, 0.35), (1.2, 0.35)]),
            near(&[(0.0, 3.0)]),
        );
        let lines = |profiles: [&[f64]; 3], from: usize, to: usize| -> Vec<usize> {
            let mut both: Vec<usize> = profiles
                .iter()
                .flat_map(|profile| peaks(profile, from, to, rules.line))
                .collect();
            both.sort_unstable();
            both.dedup();
            both
        };
        let with_edge = |mut lines: Vec<usize>, edge: usize| {
            lines.push(edge);
            lines
        };
        let lefts = with_edge(
            lines(
                [&narrow.0, &wide.0, &broad.0],
                0,
                (person.x - half_w).max(0.0) as usize,
            ),
            0,
        );
        let rights = with_edge(
            lines(
                [&narrow.0, &wide.0, &broad.0],
                (person.x + half_w) as usize + 1,
                w,
            ),
            w - 1,
        );
        let tops = with_edge(
            lines(
                [&narrow.1, &wide.1, &broad.1],
                0,
                (person.y - half_h).max(0.0) as usize,
            ),
            0,
        );
        let bottoms = with_edge(
            lines(
                [&narrow.1, &wide.1, &broad.1],
                (person.y + half_h) as usize + 1,
                h,
            ),
            h - 1,
        );
        for &x0 in &lefts {
            for &x1 in &rights {
                for &y0 in &tops {
                    for &y1 in &bottoms {
                        if x1 <= x0 + 8 || y1 <= y0 + 8 {
                            continue;
                        }
                        let (box_w, box_h) = ((x1 - x0) as f64, (y1 - y0) as f64);
                        let area = box_w * box_h / (w * h) as f64;
                        let shape = box_w / box_h;
                        if area < rules.smallest
                            || area > rules.largest
                            || shape < rules.narrowest
                            || shape > rules.widest
                        {
                            continue;
                        }
                        let side =
                            |on_edge: bool, support: f64| if on_edge { 1.0 } else { support };
                        let weakest = side(x0 <= 1, stills.column(x0, y0, y1))
                            .min(side(x1 >= w - 2, stills.column(x1, y0, y1)))
                            .min(side(y0 <= 1, stills.row(y0, x0, x1)))
                            .min(side(y1 >= h - 2, stills.row(y1, x0, x1)));
                        if weakest < rules.side_support {
                            continue;
                        }
                        let score = weakest * person.share;
                        if best.as_ref().map_or(true, |(top, _)| score > *top) {
                            let back = 1.0 / scale;
                            let rect = Rect {
                                x: (x0 as f64 * back).round() as u32,
                                y: (y0 as f64 * back).round() as u32,
                                width: (box_w * back).round() as u32,
                                height: (box_h * back).round() as u32,
                            };
                            best = Some((
                                score,
                                Found {
                                    rect,
                                    support: weakest,
                                    face_share: person.share,
                                },
                            ));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, found)| found)
}

/// What a saved search was made from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    version: u32,
    file: String,
    from: f64,
    to: f64,
    settings: u64,
    faces: u64,
    found: Option<Found>,
}

/// The camera of the clip that runs from `from` to `to`, searched for now or read from where it was saved. The
/// faces are those in the clip's `scan`.
pub fn find_in_clip(
    folder: &Path,
    manifest: &Manifest,
    name: &str,
    (from, to): (f64, f64),
    height: u32,
    scan: &Scan,
    settings: &Settings,
) -> Result<Option<Found>> {
    let part = part_for(folder, manifest, from, to, height)?;
    // The faces are the scan's, which is saved with what it was made from.
    let (faces, print) = (fingerprint(&scan.key), fingerprint(&settings.facecam));
    let saved_at = folder
        .join(super::scan::SCANS_FOLDER)
        .join(format!("{name}.facecam.json"));
    let now = Saved {
        version: VERSION,
        file: part.name.clone(),
        from,
        to,
        settings: print,
        faces,
        found: None,
    };
    if let Some(saved) = paths::read_json::<Saved>(&saved_at).filter(|saved| {
        Saved {
            found: None,
            ..saved.clone()
        } == now
    }) {
        return Ok(saved.found);
    }
    let rules = &settings.facecam;
    let (width, height) = even_grid(rules.width, scan.width, scan.height);
    let mut command = ffmpeg(
        &part,
        to - from,
        &format!("fps={},scale={width}:{height}:flags=area", rules.sample_fps),
        "gray",
    )?;
    let mut grey = Vec::new();
    let out = stream_chunks(&mut command, width * height, SCAN_TIME, |chunk| {
        grey.extend_from_slice(chunk);
        Ok(())
    })?;
    if !out.success {
        return Err(bad_picture(&out));
    }
    let samples: Vec<&Sample> = scan.samples_between(from, to).collect();
    let found = find(
        &Looks {
            width,
            height,
            grey,
        },
        &samples,
        scan.width,
        scan.height,
        rules,
    );
    paths::write_atomic(&saved_at, &serde_json::to_string(&Saved { found, ..now })?)?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::scan::Face;

    const W: usize = 192;
    const H: usize = 108;

    /// A game that moves (blocks of random brightness, shifted at random every look) with a camera that does not:
    /// a flat room with a face in it, at `(x, y)` and `cam_w` x `cam_h`.
    fn looks(count: usize, camera: Option<(usize, usize, usize, usize)>) -> Looks {
        let mut seed = 12345u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as usize
        };
        let mut grey = Vec::new();
        for _ in 0..count {
            let (shift_x, shift_y) = (next() % 16, next() % 16);
            let levels: Vec<u8> = (0..16 * 16).map(|_| (next() % 256) as u8).collect();
            for y in 0..H {
                for x in 0..W {
                    let mut value =
                        levels[((y + shift_y) / 16 % 16) * 16 + (x + shift_x) / 16 % 16];
                    if let Some((cx, cy, cw, ch)) = camera {
                        if x >= cx && x < cx + cw && y >= cy && y < cy + ch {
                            value =
                                if (x - cx).abs_diff(cw / 2) < 6 && (y - cy).abs_diff(ch / 2) < 8 {
                                    200
                                } else {
                                    120
                                };
                        }
                    }
                    grey.push(value);
                }
            }
        }
        Looks {
            width: W,
            height: H,
            grey,
        }
    }

    fn rules() -> settings::Facecam {
        Settings::load(&crate::process::scratch("facecam-rules"))
            .unwrap()
            .facecam
    }

    /// Faces seen in the middle of (x, y, w, h), in a source ten times the size of the looks.
    fn faces(of: Option<(usize, usize, usize, usize)>, count: usize) -> Vec<Sample> {
        (0..count)
            .map(|index| {
                let faces = of.map(|(x, y, w, h)| Face {
                    x: ((x + w / 2 - 6) * 10) as f32,
                    y: ((y + h / 2 - 8) * 10) as f32,
                    width: 120.0,
                    height: 160.0,
                    score: 0.9,
                    mouth: None,
                    look: None,
                    blend: None,
                });
                Sample {
                    t: index as f64,
                    faces: faces.into_iter().collect(),
                    tone: String::new(),
                    texts: None,
                }
            })
            .collect()
    }

    #[test]
    fn a_camera_whose_border_stays_still_is_found_where_it_is() {
        let camera = (0, 40, 56, 32);
        let samples = faces(Some(camera), 30);
        let refs: Vec<&Sample> = samples.iter().collect();
        let found = find(&looks(30, Some(camera)), &refs, 1920, 1080, &rules()).expect("a camera");
        let (x, y, w, h) = (
            found.rect.x as i64,
            found.rect.y as i64,
            found.rect.width as i64,
            found.rect.height as i64,
        );
        for (got, want) in [(x, 0), (y, 400), (w, 560), (h, 320)] {
            assert!((got - want).abs() <= 30, "{found:?}");
        }
        assert!(found.support > 0.6 && found.face_share > 0.99);
    }

    #[test]
    fn a_face_with_no_rectangle_around_it_is_no_camera() {
        // The players are overlaid with no border: the faces are there, but the picture is just the moving game.
        let samples = faces(Some((60, 40, 56, 32)), 30);
        let refs: Vec<&Sample> = samples.iter().collect();
        assert_eq!(find(&looks(30, None), &refs, 1920, 1080, &rules()), None);
    }

    #[test]
    fn a_rectangle_with_no_face_is_no_camera_and_neither_is_a_face_seen_only_now_and_then() {
        let camera = (0, 40, 56, 32);
        let none = faces(None, 30);
        let refs: Vec<&Sample> = none.iter().collect();
        assert_eq!(
            find(&looks(30, Some(camera)), &refs, 1920, 1080, &rules()),
            None
        );
        let mut sometimes = faces(Some(camera), 30);
        for sample in sometimes.iter_mut().skip(8) {
            sample.faces.clear();
        }
        let refs: Vec<&Sample> = sometimes.iter().collect();
        assert_eq!(
            find(&looks(30, Some(camera)), &refs, 1920, 1080, &rules()),
            None
        );
    }

    #[test]
    fn lines_are_the_peaks_of_a_share_and_two_next_to_each_other_are_one() {
        let line = [0.0, 0.1, 0.5, 0.6, 0.1, 0.0, 0.9, 0.0];
        assert_eq!(peaks(&line, 0, 8, 0.4), [3, 6]);
        assert_eq!(peaks(&line, 4, 8, 0.4), [6]);
    }
}
