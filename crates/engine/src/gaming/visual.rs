//! What the picture says about a reaction, read from downloaded parts of the stream: how hard the streamer's camera moves (a lean
//! in, a jump back, hands going up), and what the game does (hard cuts of a cutscene, black bars of a cinematic).
//!
//! The picture is read at four looks a second from a small grey copy, so it costs seconds, not minutes, for each part. The faces
//! themselves (smile, surprise, a laugh) are read later, for the clips that are made, by the engine's own expression networks (see
//! `clip-moments`); here a face is only "moving hard".

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::intake::media;
use crate::problem::{Code, Problem};
use crate::process::stream_chunks;

/// The looks a second, and the size of the grey copy of each.
const FPS: usize = 4;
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
}

impl Track {
    pub fn new(seconds: usize) -> Self {
        Self {
            covered: vec![false; seconds],
            motion: vec![0.0; seconds],
            cuts: vec![0.0; seconds],
            bars: vec![0.0; seconds],
        }
    }

    /// How strongly the face says something for a second.
    pub fn face(&self, second: usize) -> f32 {
        self.motion.get(second).copied().unwrap_or(0.0)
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

/// The numbers of `length` seconds of `file`, from `file_from` on, written into `track` from second `source_start + file_from`.
///
/// `camera` is where the streamer's camera is (shares of the picture), or `None` when it is not known: then the whole picture is
/// both. The game picture is everything outside the camera.
pub fn measure(
    file: &Path,
    file_from: f64,
    length: f64,
    source_from: f64,
    camera: Option<Camera>,
    track: &mut Track,
) -> Result<()> {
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
    let seconds = read(&frames, camera);
    let first = source_from.max(0.0).round() as usize;
    for (at, (motion, cuts, bars)) in seconds.into_iter().enumerate() {
        let second = first + at;
        if second < track.covered.len() {
            track.covered[second] = true;
            track.motion[second] = motion;
            track.cuts[second] = cuts;
            track.bars[second] = bars;
        }
    }
    Ok(())
}

/// For each second of `frames` (grey pictures of [`WIDTH`] x [`HEIGHT`], [`FPS`] a second): the camera's movement (0 to 1, against the
/// usual movement over all of the frames), the hard cuts of the game, and whether the game has cinematic bars.
pub fn read(frames: &[u8], camera: Option<Camera>) -> Vec<(f32, f32, f32)> {
    let size = WIDTH * HEIGHT;
    let count = frames.len() / size;
    if count < 2 {
        return Vec::new();
    }
    let cam = camera.map(|c| {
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
    });
    let in_cam = |x: usize, y: usize| {
        cam.is_some_and(|(x0, y0, x1, y1)| x >= x0 && x < x1 && y >= y0 && y < y1)
    };
    let mut motion = vec![0.0f32; count];
    let mut game = vec![0.0f32; count];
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
            (
                range.clone().map(|i| moving[i]).fold(0.0, f32::max),
                range.clone().map(|i| cut[i]).sum(),
                // Bars count when they are there for the whole second.
                f32::from(u8::from(range.clone().all(|i| bars[i] > 0.5))),
            )
        })
        .collect()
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
        assert!(seconds[5].0 > 0.8, "{:?}", seconds);
        assert_eq!(seconds[1].0, 0.0);
        // The game outside the camera did not change: no cuts.
        assert!(seconds.iter().all(|s| s.1 == 0.0));
    }

    #[test]
    fn a_game_picture_that_changes_completely_once_is_a_cut_but_one_that_keeps_changing_is_not() {
        let mut frames = Vec::new();
        for look in 0..24 {
            frames.extend(flat(if look < 12 { 40 } else { 180 }));
        }
        let seconds = read(&frames, None);
        let cuts: f32 = seconds.iter().map(|s| s.1).sum();
        assert_eq!(cuts, 1.0);
        // A picture that is different at every look (a flickering effect) is not a cut.
        let mut flicker = Vec::new();
        for look in 0..24 {
            flicker.extend(flat(if look % 2 == 0 { 40 } else { 180 }));
        }
        assert_eq!(read(&flicker, None).iter().map(|s| s.1).sum::<f32>(), 0.0);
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
        assert!(seconds.iter().all(|s| s.2 == 1.0));
        assert!(read(&[flat(120), flat(120)].concat(), None)
            .iter()
            .all(|s| s.2 == 0.0));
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
