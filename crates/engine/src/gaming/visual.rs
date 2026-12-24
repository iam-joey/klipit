//! What the picture says about a reaction, read from downloaded parts of the stream: how hard the streamer's camera moves (a lean
//! in, a jump back, hands going up), and what the game does (hard cuts of a cutscene, black bars of a cinematic).
//!
//! The picture is read at four looks a second from a small grey copy, so it costs seconds, not minutes, for each part. The faces
//! themselves (who it is, mouth, eyes, brows) are read in the same look, three times a second, by the engine's own face finder and expression
//! networks (see [`super::face`]); here a face is only "moving hard".

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::intake::media;
use crate::problem::{Code, Problem};
use crate::process::stream_chunks;

/// The looks a second, and the size of the grey copy of each.
pub const FPS: usize = 4;
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 180;
/// The black bars of a cinematic are this share of the picture's height at the top and at the bottom.
const BAR: f32 = 0.07;

/// Where the camera sits as shares of the picture, so that it holds for any size of the same video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The picture's numbers for each second of the stream; a second the picture was not read for is not `covered`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub covered: Vec<bool>,
    /// From 0 to 1: how much harder the camera moves than usual.
    pub motion: Vec<f32>,
    /// Hard cuts of the game picture in the second (the picture changing completely).
    pub cuts: Vec<f32>,
    /// 1 when the game picture has the black bars of a cinematic.
    pub bars: Vec<f32>,
    /// How sharp the game picture is (the mean change from pixel to pixel across it), and how much it moves from look to look. A
    /// blurred "photo" or pause screen has little of the first; a menu, a map or a held screen has none of the second.
    #[serde(default)]
    pub detail: Vec<f32>,
    #[serde(default)]
    pub still: Vec<f32>,
    /// How much the game picture looks like a mosaic of big blocks (a stream's own video breaking up): the steps in brightness sit at
    /// evenly spaced columns. 0.26 to 0.6 for plain pictures, 0.83 for a pixelated one.
    #[serde(default)]
    pub blocky: Vec<f32>,
    /// How bright the game picture is (its mean grey, 0 to 255, outside the camera), read with the rest of the picture; -1 where it was not read (a track made before
    /// brightness was measured). A dark night scene is hard to see on a phone: the picking marks such clips down a little (see [`super::gate::dark_penalty`]).
    #[serde(default)]
    pub bright: Vec<f32>,
    /// Lines of text in the game picture (menus and maps are full of them), read about once a second.
    #[serde(default)]
    pub lines: Vec<f32>,
    /// The face on the camera at each of the second's looks (see [`super::face`]): what it was seen doing and its own print.
    #[serde(default)]
    pub looks: Vec<super::face::Looks>,
    /// From 0 to 1: how strongly the face shows a reaction (mouth wide open, eyes wide, brows up, a sudden lean, hands up), against that
    /// streamer's own usual face.
    #[serde(default)]
    pub expr: Vec<f32>,
    /// The share of the second's looks with a face on the camera, and with the stream's usual face on it; both are -1 where the camera
    /// was not read.
    #[serde(default)]
    pub streamer: Vec<f32>,
    #[serde(default)]
    pub faced: Vec<f32>,
    /// The face that is on the camera most of the stream (a print).
    #[serde(default)]
    pub usual: Option<super::face::Print>,
    /// Which version of the face reading the looks are from; looks of another are read again.
    #[serde(default)]
    pub reading: u32,
}

/// What the picture of one second says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Second {
    pub motion: f32,
    pub cuts: f32,
    pub bars: f32,
    pub detail: f32,
    pub still: f32,
    pub blocky: f32,
    pub bright: f32,
}

impl Track {
    pub fn new(seconds: usize) -> Self {
        Self {
            covered: vec![false; seconds],
            motion: vec![0.0; seconds],
            cuts: vec![0.0; seconds],
            bars: vec![0.0; seconds],
            detail: vec![0.0; seconds],
            still: vec![0.0; seconds],
            blocky: vec![0.0; seconds],
            bright: vec![-1.0; seconds],
            lines: vec![0.0; seconds],
            looks: vec![super::face::Looks::default(); seconds],
            expr: vec![0.0; seconds],
            streamer: vec![-1.0; seconds],
            faced: vec![-1.0; seconds],
            usual: None,
            reading: super::face::READING,
        }
    }

    /// Makes every list `seconds` long: a track saved before the picture was read for sharpness, text and faces has none of those.
    pub fn fit(&mut self, seconds: usize) {
        if self.reading != super::face::READING {
            // Looks made by another reading of the face (other prints) are not mixed with new ones.
            self.reading = super::face::READING;
            self.looks.clear();
            self.faced.clear();
            self.streamer.clear();
            self.expr.clear();
            self.usual = None;
        }
        self.detail.resize(seconds, 0.0);
        self.still.resize(seconds, 0.0);
        self.blocky.resize(seconds, 0.0);
        self.bright.resize(seconds, -1.0);
        self.lines.resize(seconds, 0.0);
        self.looks.resize(seconds, super::face::Looks::default());
        self.expr.resize(seconds, 0.0);
        self.streamer.resize(seconds, -1.0);
        self.faced.resize(seconds, -1.0);
    }

    /// How strongly the face says something for a second: the camera moving hard, or the face itself showing a reaction.
    pub fn face(&self, second: usize) -> f32 {
        let motion = self.motion.get(second).copied().unwrap_or(0.0);
        let expr = self.expr.get(second).copied().unwrap_or(0.0);
        motion.max(expr)
    }

    /// Whether the picture was read for the seconds `from` to `to`.
    pub fn has(&self, from: usize, to: usize) -> bool {
        self.covered[from.min(self.covered.len())..to.min(self.covered.len())]
            .iter()
            .any(|c| *c)
    }

    /// What the picture shows in `from` to `to`, and how strongly, when it shows anything.
    pub fn describe(&self, from: usize, to: usize) -> Option<(f32, String)> {
        let to = to.min(self.covered.len());
        if from >= to || !self.has(from, to) {
            return None;
        }
        let top = |values: &[f32]| values[from..to].iter().copied().fold(0.0f32, f32::max);
        let mut found = Vec::new();
        let motion = top(&self.motion);
        if motion >= 0.4 {
            found.push((
                motion,
                "the streamer's camera moves hard (a lean, a jump back, hands up)".to_string(),
            ));
        }
        let expr = top(&self.expr);
        if expr >= 0.5 {
            found.push((
                expr,
                "the streamer's face reacts (mouth or eyes wide open, brows up, a sudden lean, hands to the face)".to_string(),
            ));
        }
        let cuts = top(&self.cuts);
        if cuts >= 1.0 {
            found.push((
                0.4,
                "the game cuts (a cutscene or a scene change)".to_string(),
            ));
        }
        if self.bars[from..to].iter().any(|b| *b > 0.5) {
            found.push((0.4, "the game picture has cinematic black bars".to_string()));
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().next()
    }
}

/// The picture of `length` seconds of `file`, from `file_from` on, as grey frames of [`WIDTH`] x [`HEIGHT`], [`FPS`] a second, one after the other.
pub fn grey_frames(file: &Path, file_from: f64, length: f64) -> Result<Vec<u8>> {
    let mut command = std::process::Command::new(media::tool("ffmpeg")?);
    command
        .args(media::OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-ss",
            &format!("{:.3}", file_from.max(0.0)),
            "-t",
            &format!("{length:.3}"),
            "-i",
        ])
        .arg(file);
    command.args([
        "-an",
        "-sn",
        "-vf",
        &format!("fps={FPS},scale={WIDTH}:{HEIGHT}:flags=area,format=gray"),
        "-pix_fmt",
        "gray",
        "-f",
        "rawvideo",
        "-",
    ]);
    let mut frames: Vec<u8> = Vec::new();
    let out = stream_chunks(
        &mut command,
        WIDTH * HEIGHT,
        Duration::from_secs(1800),
        |chunk| {
            frames.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    if !out.success {
        return Err(Problem::new(
            Code::BadFile,
            "The picture of this part of the stream could not be read.",
        )
        .detail(out.last_error_line())
        .into());
    }
    Ok(frames)
}

/// The numbers of `length` seconds of `file`, from `file_from` on, written into `track` from second `source_from`.
///
/// `camera` is where the streamer's camera is (shares of the picture), or `None` when it is not known: then the camera's movement is 0 (there is
/// nothing to measure it in) and the whole picture is the game's. The game picture is everything outside the camera.
pub fn measure(
    file: &Path,
    file_from: f64,
    length: f64,
    source_from: f64,
    camera: Option<Camera>,
    track: &mut Track,
) -> Result<()> {
    let frames = grey_frames(file, file_from, length)?;
    let seconds = read(&frames, camera);
    let first = source_from.max(0.0).round() as usize;
    for (at, found) in seconds.into_iter().enumerate() {
        let second = first + at;
        if second < track.covered.len() {
            track.covered[second] = true;
            track.motion[second] = found.motion;
            track.cuts[second] = found.cuts;
            track.bars[second] = found.bars;
            track.detail[second] = found.detail;
            track.still[second] = found.still;
            track.blocky[second] = found.blocky;
            track.bright[second] = found.bright;
        }
    }
    Ok(())
}

/// The camera's box as pixels of the grey frame: left, top, right and bottom (the right and bottom edges are not inside it).
pub fn camera_box(camera: Option<Camera>) -> Option<(usize, usize, usize, usize)> {
    camera.map(|c| {
        let (x0, y0) = (
            (c.x * WIDTH as f64) as usize,
            (c.y * HEIGHT as f64) as usize,
        );
        let (x1, y1) = (
            ((c.x + c.width) * WIDTH as f64).ceil() as usize,
            ((c.y + c.height) * HEIGHT as f64).ceil() as usize,
        );
        (
            x0.min(WIDTH - 1),
            y0.min(HEIGHT - 1),
            x1.clamp(x0 + 1, WIDTH),
            y1.clamp(y0 + 1, HEIGHT),
        )
    })
}

/// For each second of `frames` (grey pictures of [`WIDTH`] x [`HEIGHT`], [`FPS`] a second): the camera's movement (0 to 1, against the
/// usual movement over all of the frames), the hard cuts of the game, and whether the game has cinematic bars.
pub fn read(frames: &[u8], camera: Option<Camera>) -> Vec<Second> {
    let size = WIDTH * HEIGHT;
    let count = frames.len() / size;
    if count < 2 {
        return Vec::new();
    }
    let cam = camera_box(camera);
    let in_cam = |x: usize, y: usize| {
        cam.is_some_and(|(x0, y0, x1, y1)| x >= x0 && x < x1 && y >= y0 && y < y1)
    };
    let mut motion = vec![0.0f32; count];
    let mut game = vec![0.0f32; count];
    // How sharp each look's game picture is: the mean step from one pixel to the next, across and down.
    let sharp: Vec<f32> = (0..count)
        .map(|look| {
            let f = &frames[look * size..(look + 1) * size];
            let (mut sum, mut n) = (0u64, 0u64);
            for y in 0..HEIGHT - 1 {
                for x in 0..WIDTH - 1 {
                    if !in_cam(x, y) {
                        let here = f[y * WIDTH + x];
                        sum += u64::from(here.abs_diff(f[y * WIDTH + x + 1]))
                            + u64::from(here.abs_diff(f[(y + 1) * WIDTH + x]));
                        n += 1;
                    }
                }
            }
            if n > 0 {
                sum as f32 / n as f32
            } else {
                0.0
            }
        })
        .collect();
    // How bright each look's game picture is: its mean grey outside the camera.
    let bright: Vec<f32> = (0..count)
        .map(|look| {
            let f = &frames[look * size..(look + 1) * size];
            let (mut sum, mut n) = (0u64, 0u64);
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    if !in_cam(x, y) {
                        sum += u64::from(f[y * WIDTH + x]);
                        n += 1;
                    }
                }
            }
            if n > 0 {
                sum as f32 / n as f32
            } else {
                0.0
            }
        })
        .collect();
    // How periodic the steps of brightness are along the columns of the game picture (its right 55%, where the game is whatever the camera).
    let blocky: Vec<f32> = (0..count)
        .map(|look| {
            let f = &frames[look * size..(look + 1) * size];
            let from = WIDTH * 45 / 100;
            let steps: Vec<f32> = (from..WIDTH - 1)
                .map(|x| {
                    (0..HEIGHT)
                        .filter(|y| f[y * WIDTH + x].abs_diff(f[y * WIDTH + x + 1]) >= 10)
                        .count() as f32
                })
                .collect();
            periodic(&steps)
        })
        .collect();
    for look in 1..count {
        let (a, b) = (
            &frames[(look - 1) * size..look * size],
            &frames[look * size..(look + 1) * size],
        );
        let (mut cam_sum, mut cam_n, mut game_sum, mut game_n) = (0u64, 0u64, 0u64, 0u64);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let d = u64::from(a[y * WIDTH + x].abs_diff(b[y * WIDTH + x]));
                if in_cam(x, y) {
                    cam_sum += d;
                    cam_n += 1;
                } else {
                    game_sum += d;
                    game_n += 1;
                }
            }
        }
        motion[look] = if cam_n > 0 {
            cam_sum as f32 / cam_n as f32
        } else {
            0.0
        };
        game[look] = if game_n > 0 {
            game_sum as f32 / game_n as f32
        } else {
            0.0
        };
    }
    // Usual movement of the camera over this part: the middle value, and how far above it counts.
    let usual = middle(&motion);
    let spread = middle(&motion.iter().map(|m| (m - usual).abs()).collect::<Vec<_>>()).max(0.3);
    let moving: Vec<f32> = motion
        .iter()
        .map(|m| ((m - usual) / (spread * 8.0)).clamp(0.0, 1.0))
        .collect();
    // A hard cut: the game picture differs completely from the look before, and the look after is like this one.
    let mut cut = vec![0.0f32; count];
    for look in 1..count.saturating_sub(1) {
        if game[look] > 28.0 && game[look + 1] < game[look] * 0.5 {
            cut[look] = 1.0;
        }
    }
    let bars: Vec<f32> = (0..count)
        .map(|look| {
            let f = &frames[look * size..(look + 1) * size];
            let rows = (HEIGHT as f32 * BAR).ceil() as usize;
            let mean = |range: std::ops::Range<usize>| -> f32 {
                let (mut s, mut n) = (0u32, 0u32);
                for y in range {
                    for x in 0..WIDTH {
                        if !in_cam(x, y) {
                            s += u32::from(f[y * WIDTH + x]);
                            n += 1;
                        }
                    }
                }
                if n == 0 {
                    255.0
                } else {
                    s as f32 / n as f32
                }
            };
            let middle_mean = mean(HEIGHT / 3..2 * HEIGHT / 3);
            f32::from(u8::from(
                mean(0..rows) < 10.0 && mean(HEIGHT - rows..HEIGHT) < 10.0 && middle_mean > 30.0,
            ))
        })
        .collect();
    (0..count.div_ceil(FPS))
        .map(|second| {
            let range = second * FPS..((second + 1) * FPS).min(count);
            let mean = |values: &[f32]| {
                range.clone().map(|i| values[i]).sum::<f32>() / range.len().max(1) as f32
            };
            Second {
                motion: range.clone().map(|i| moving[i]).fold(0.0, f32::max),
                cuts: range.clone().map(|i| cut[i]).sum(),
                // Bars count when they are there for the whole second.
                bars: f32::from(u8::from(range.clone().all(|i| bars[i] > 0.5))),
                detail: mean(&sharp),
                still: mean(&game),
                blocky: mean(&blocky),
                bright: mean(&bright),
            }
        })
        .collect()
}

/// The strongest repeat of `values` at a spacing of 4 to 24 (its autocorrelation, 0 to 1): a mosaic's edges come at its block size.
fn periodic(values: &[f32]) -> f32 {
    let mean = values.iter().sum::<f32>() / values.len().max(1) as f32;
    let centred: Vec<f32> = values.iter().map(|v| v - mean).collect();
    let zero: f32 = centred.iter().map(|v| v * v).sum();
    if zero < 1e-3 {
        return 0.0;
    }
    (4..=24)
        .map(|lag| {
            centred
                .iter()
                .zip(&centred[lag.min(centred.len())..])
                .map(|(a, b)| a * b)
                .sum::<f32>()
                / zero
        })
        .fold(0.0, f32::max)
}

fn middle(values: &[f32]) -> f32 {
    let mut sorted: Vec<f32> = values.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(value: u8) -> Vec<u8> {
        vec![value; WIDTH * HEIGHT]
    }

    #[test]
    fn a_camera_that_suddenly_moves_hard_is_motion_and_a_still_one_is_not() {
        let camera = Some(Camera {
            x: 0.0,
            y: 0.0,
            width: 0.25,
            height: 0.25,
        });
        let mut frames = Vec::new();
        for look in 0..40 {
            let mut frame = flat(90);
            // From look 20 to 23 the camera's corner changes a lot from look to look.
            if (20..24).contains(&look) {
                for y in 0..45 {
                    for x in 0..80 {
                        frame[y * WIDTH + x] = if look % 2 == 0 { 40 } else { 200 };
                    }
                }
            }
            frames.extend(frame);
        }
        let seconds = read(&frames, camera);
        assert_eq!(seconds.len(), 10);
        assert!(seconds[5].motion > 0.8, "{:?}", seconds);
        assert_eq!(seconds[1].motion, 0.0);
        // The game outside the camera did not change: no cuts.
        assert!(seconds.iter().all(|s| s.cuts == 0.0));
    }

    #[test]
    fn a_game_picture_that_changes_completely_once_is_a_cut_but_one_that_keeps_changing_is_not() {
        let mut frames = Vec::new();
        for look in 0..24 {
            frames.extend(flat(if look < 12 { 40 } else { 180 }));
        }
        let seconds = read(&frames, None);
        let cuts: f32 = seconds.iter().map(|s| s.cuts).sum();
        assert_eq!(cuts, 1.0);
        // A picture that is different at every look (a flickering effect) is not a cut.
        let mut flicker = Vec::new();
        for look in 0..24 {
            flicker.extend(flat(if look % 2 == 0 { 40 } else { 180 }));
        }
        assert_eq!(
            read(&flicker, None).iter().map(|s| s.cuts).sum::<f32>(),
            0.0
        );
    }

    #[test]
    fn black_bars_at_the_top_and_bottom_of_a_lit_picture_are_cinematic() {
        let mut frame = flat(120);
        for y in (0..13).chain(HEIGHT - 13..HEIGHT) {
            for x in 0..WIDTH {
                frame[y * WIDTH + x] = 2;
            }
        }
        let frames: Vec<u8> = (0..8).flat_map(|_| frame.clone()).collect();
        let seconds = read(&frames, None);
        assert!(seconds.iter().all(|s| s.bars == 1.0));
        assert!(read(&[flat(120), flat(120)].concat(), None)
            .iter()
            .all(|s| s.bars == 0.0));
    }

    #[test]
    fn a_picture_of_big_blocks_is_blocky_and_a_plain_one_is_not() {
        // 16-pixel blocks of changing brightness in the right of the picture, against smooth noise-free gradients with a few edges.
        let blocks: Vec<u8> = (0..HEIGHT)
            .flat_map(|y| {
                (0..WIDTH).map(move |x| (((x / 16) * 37 + (y / 16) * 91) % 200) as u8 + 30)
            })
            .collect();
        let smooth: Vec<u8> = (0..HEIGHT)
            .flat_map(|y| (0..WIDTH).map(move |x| (x / 3 + y / 2) as u8))
            .collect();
        let a = read(&[blocks.clone(), blocks.clone()].concat(), None);
        let b = read(&[smooth.clone(), smooth.clone()].concat(), None);
        assert!(a[0].blocky > 0.7, "{}", a[0].blocky);
        assert!(b[0].blocky < 0.7, "{}", b[0].blocky);
    }

    #[test]
    fn what_the_picture_shows_is_only_said_for_seconds_it_was_read() {
        let mut track = Track::new(100);
        track.motion[50] = 0.9;
        assert!(track.describe(48, 53).is_none());
        track.covered[50] = true;
        let (strength, text) = track.describe(48, 53).unwrap();
        assert!(strength > 0.8 && text.contains("camera"));
    }
}
