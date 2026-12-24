//! The streamer's camera, found once for the whole stream.
//!
//! The layouts already look for a camera in each clip (a rectangle that stays where it is while the game moves, with a face in it).
//! A stream's camera is the same all stream long, so it is looked for in several far-apart parts and the answer that most of them
//! agree on is kept. A clip whose own look finds nothing (a stretch where the streamer leans out of the frame) then still has its
//! camera, and a clip whose look found something odd (a face in the game) is held to the one the stream shows again and again.
//!
//! Shares of the picture are kept, not pixels, so the answer holds for any size of the same stream.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::visual::Camera;
use crate::intake::Manifest;
use crate::layouts::facecam;
use crate::layouts::faces::Faces;
use crate::layouts::scan;
use crate::layouts::settings::Settings;
use crate::paths;

pub const FILE: &str = "gaming-camera.json";
/// The cameras of the stretches of a stream that have one of their own (the streamer moves the camera, or hides it, between chapters).
pub const SEGMENTS_FILE: &str = "gaming-camera-segments.json";
/// The probes' pictures are read at this height at most.
const PROBE_HEIGHT: u32 = 720;
/// Two answers are the same camera when this much of the smaller lies in the other.
const SAME: f64 = 0.85;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamCamera {
    pub camera: Camera,
    /// How many of the parts that were looked at found this camera, and how many were looked at.
    pub votes: usize,
    pub probes: usize,
    /// The stream has no camera: most of the parts that were looked at found none.
    pub none: bool,
    /// The streamer is cut out and laid over the game with no border round the camera (a green screen): there is no rectangle with
    /// edges to find, so the camera is the part of the picture round the face that is in the same place all stream long.
    #[serde(default)]
    pub cutout: bool,
    /// The face of a cut-out streamer, as shares of the picture (see [`FaceShare`]): the crop is made round it and kept inside the picture, so where the
    /// face is cannot be worked out from the crop afterwards. Not there for a stream looked at before it was kept, or one with no cut-out streamer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<FaceShare>,
    /// The camera is a round bubble in a corner of the game (see [`round_bubble`]); `camera` is the tight crop of it.
    #[serde(default)]
    pub round: bool,
}

/// The camera saved for the stream in `folder`: `None` when it has not been looked for, `Some` with `none` when the stream shows no
/// camera.
pub fn saved(folder: &Path) -> Option<StreamCamera> {
    paths::read_json(&folder.join(FILE))
}

/// The camera of a stretch of the stream, found on its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentCamera {
    pub start: f64,
    pub end: f64,
    pub camera: StreamCamera,
}

pub fn segment_cameras(folder: &Path) -> Vec<SegmentCamera> {
    paths::read_json(&folder.join(SEGMENTS_FILE)).unwrap_or_default()
}

/// The camera that holds at `second` of the stream: the one found for the stretch it is in when that stretch has its own, else the stream's.
pub fn saved_at(folder: &Path, second: f64) -> Option<StreamCamera> {
    segment_cameras(folder)
        .into_iter()
        .find(|part| part.start <= second && second < part.end)
        .map(|part| part.camera)
        .or_else(|| saved(folder))
}

pub fn save(folder: &Path, camera: &StreamCamera) -> Result<()> {
    paths::write_atomic(&folder.join(FILE), &serde_json::to_string(camera)?)
}

/// How much of the smaller of two cameras lies inside the other, from 0 to 1.
pub fn overlap(a: &Camera, b: &Camera) -> f64 {
    let wide = ((a.x + a.width).min(b.x + b.width) - a.x.max(b.x)).max(0.0);
    let high = ((a.y + a.height).min(b.y + b.height) - a.y.max(b.y)).max(0.0);
    wide * high / (a.width * a.height).min(b.width * b.height).max(1e-9)
}

/// The camera most of `answers` agree on (each `None` is a part that found none), or "none" when most found none.
pub fn consensus(answers: &[Option<Camera>]) -> StreamCamera {
    let probes = answers.len();
    let found: Vec<&Camera> = answers.iter().flatten().collect();
    let mut best: Option<(usize, &Camera)> = None;
    for candidate in &found {
        let votes = found
            .iter()
            .filter(|other| overlap(candidate, other) >= SAME)
            .count();
        if best.is_none_or(|(most, _)| votes > most) {
            best = Some((votes, candidate));
        }
    }
    match best {
        // Half of the probes at least, and not a single lucky one among many.
        Some((votes, camera)) if votes * 2 >= probes && (votes >= 2 || probes <= 2) => {
            // The answer is the middle of the agreeing ones, so one odd edge does not shift it.
            let mut agreeing: Vec<&Camera> = found
                .iter()
                .copied()
                .filter(|other| overlap(camera, other) >= SAME)
                .collect();
            let middle = |key: fn(&Camera) -> f64, agreeing: &mut Vec<&Camera>| {
                agreeing.sort_by(|a, b| key(a).total_cmp(&key(b)));
                key(agreeing[agreeing.len() / 2])
            };
            let (x, y, width, height) = (
                middle(|c| c.x, &mut agreeing),
                middle(|c| c.y, &mut agreeing),
                middle(|c| c.width, &mut agreeing),
                middle(|c| c.height, &mut agreeing),
            );
            StreamCamera {
                camera: Camera {
                    x,
                    y,
                    width,
                    height,
                },
                votes,
                probes,
                none: false,
                cutout: false,
                face: None,
                round: false,
            }
        }
        _ => StreamCamera {
            camera: Camera {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
            votes: found.len(),
            probes,
            none: true,
            cutout: false,
            face: None,
            round: false,
        },
    }
}

/// A face as shares of the picture: its middle and its height.
pub type FaceShare = (f64, f64, f64);

/// The face of a streamer who is cut out and laid over the game: a face that is in about the same place in most of the parts that were looked at
/// (`faces` has the faces seen in each part, as shares of the picture). The camera is the area round it (see [`camera_round`]).
pub fn cutout_face(faces: &[Vec<FaceShare>]) -> Option<FaceShare> {
    // Each part's steadiest big face: the one most others in the part are near.
    let mut found: Vec<FaceShare> = Vec::new();
    for part in faces {
        let big: Vec<&FaceShare> = part
            .iter()
            .filter(|(_, _, height)| *height >= 0.07)
            .collect();
        let near =
            |a: &FaceShare, b: &FaceShare| (a.0 - b.0).abs() < 0.08 && (a.1 - b.1).abs() < 0.08;
        let best = big
            .iter()
            .max_by_key(|one| big.iter().filter(|other| near(one, other)).count());
        // It has to be seen in a good share of the part's looks, not once.
        if let Some(best) = best {
            if big.iter().filter(|other| near(best, other)).count() * 3 >= part.len().max(1)
                && part.len() >= 4
            {
                found.push(**best);
            }
        }
    }
    if found.len() < 2 || found.len() * 2 < faces.len() {
        return None;
    }
    // The place most parts agree on.
    let near = |a: &FaceShare, b: &FaceShare| (a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1;
    let agreed = found
        .iter()
        .max_by_key(|one| found.iter().filter(|other| near(one, other)).count())?;
    let votes: Vec<&FaceShare> = found.iter().filter(|other| near(agreed, other)).collect();
    if votes.len() < 2 || votes.len() * 2 < faces.len() {
        return None;
    }
    let mean =
        |key: fn(&FaceShare) -> f64| votes.iter().map(|v| key(v)).sum::<f64>() / votes.len() as f64;
    Some((mean(|v| v.0), mean(|v| v.1), mean(|v| v.2)))
}

/// The area round a cut-out streamer's face (middle and height as shares of the picture): three times the face's width, about two and a
/// half times its height, with the face in the upper middle of it, kept inside the picture. It has the shape of the camera panel
/// (1080 x 710, 1.52 : 1) so that nothing is cut off or stretched. The picture is 16:9, so shares of its width are 9/16 of shares of its
/// height at the same size.
fn camera_round((cx, cy, fh): FaceShare) -> Camera {
    let height = (fh * 2.7).clamp(0.2, 0.7);
    let width = (height * PANEL).clamp(0.12, 0.5);
    let x = (cx - width / 2.0).clamp(0.0, 1.0 - width);
    let y = (cy - height * 0.36).clamp(0.0, 1.0 - height);
    Camera {
        x,
        y,
        width,
        height,
    }
}

/// Frames a round camera's rim is looked for in (grey, a square round the face, taken a while apart), the step in brightness that is an
/// edge, the share of the frames a rim pixel has it in, and the share of the rim's angles that must have such a pixel.
const RIM_STEP: i32 = 20;
const RIM_SHARE: f32 = 0.5;
const RIM_ANGLES: usize = 96;
const RIM_FOUND: f32 = 0.8;
/// The crop of a round camera: this share of the circle's diameter tall (the face with some hair and chin; the game shows at the sides).
const BUBBLE_CROP: f64 = 0.9;

/// The circle of a round camera bubble (a streamer's picture cut to a circle and put in a corner of the game): its middle and diameter, in
/// pixels of the square `frames` were cut from, or `None`. `frames` are `size` x `size` grey pictures one after another, taken a while
/// apart, with the steady face at `at` in each and `face` pixels tall. The game behind the bubble moves and the rim does not, so
/// the rim is where a step in brightness is in most of the frames: a circle of such pixels, with the face in it, is the bubble. A rim
/// that is only partly there (a bubble with a faint border on a dark game) is found where at least [`RIM_FOUND`] of its angles are.
pub fn round_bubble(
    frames: &[u8],
    size: usize,
    face: f64,
    at: (f64, f64),
) -> Option<(f64, f64, f64)> {
    let area = size * size;
    let count = frames.len() / area.max(1);
    if count < 4 || size < 32 || face < 8.0 {
        return None;
    }
    // Where each pixel has a step in brightness (sideways or down, two pixels apart) in at least RIM_SHARE of the frames.
    let mut hits = vec![0u16; area];
    for frame in frames.chunks_exact(area) {
        for y in 1..size - 1 {
            for x in 1..size - 1 {
                let at = |xx: usize, yy: usize| i32::from(frame[yy * size + xx]);
                if (at(x + 1, y) - at(x - 1, y)).abs() > RIM_STEP
                    || (at(x, y + 1) - at(x, y - 1)).abs() > RIM_STEP
                {
                    hits[y * size + x] += 1;
                }
            }
        }
    }
    let least = (RIM_SHARE * count as f32).ceil() as u16;
    let still: Vec<bool> = hits.iter().map(|h| *h >= least).collect();
    // The share of a circle's angles that have a still edge pixel within two pixels of the circle.
    let ring = |cx: f64, cy: f64, r: f64| -> f32 {
        let mut on = 0;
        for k in 0..RIM_ANGLES {
            let angle = std::f64::consts::TAU * k as f64 / RIM_ANGLES as f64;
            let (dx, dy) = (angle.cos(), angle.sin());
            let near = (-2..=2).any(|d| {
                let (px, py) = (cx + dx * (r + f64::from(d)), cy + dy * (r + f64::from(d)));
                px >= 1.0
                    && py >= 1.0
                    && (px as usize) < size - 1
                    && (py as usize) < size - 1
                    && still[py as usize * size + px as usize]
            });
            if near {
                on += 1;
            }
        }
        on as f32 / RIM_ANGLES as f32
    };
    let mut best: Option<(f32, f64, f64, f64)> = None;
    // The circle's middle is near the face's: looked for within a third of a face of it, four pixels apart.
    let reach = (face / 3.0 / 4.0).floor() as i32;
    let mut r = face * 0.55;
    while r <= face * 1.6 {
        for sx in -reach..=reach {
            for sy in -reach..=reach {
                let (cx, cy) = (at.0 + f64::from(sx) * 4.0, at.1 + f64::from(sy) * 4.0);
                // The whole circle has to be inside the picture that was cut.
                if cx - r < 2.0
                    || cy - r < 2.0
                    || cx + r > size as f64 - 2.0
                    || cy + r > size as f64 - 2.0
                {
                    continue;
                }
                let score = ring(cx, cy, r);
                if best.is_none_or(|(most, ..)| score > most) {
                    best = Some((score, cx, cy, r));
                }
            }
        }
        r += 2.0;
    }
    let (score, cx, cy, r) = best?;
    if score < RIM_FOUND {
        return None;
    }
    // A circle, not the edge of something big and square that has a bit of everything: a circle a third bigger or smaller, on the same
    // middle, is much less there.
    let (bigger, smaller) = (ring(cx, cy, r * 1.3), ring(cx, cy, r * 0.75));
    (bigger + 0.2 <= score && smaller + 0.2 <= score).then_some((cx, cy, 2.0 * r))
}

/// The camera panel's crop of a round bubble: its middle, [`BUBBLE_CROP`] of its diameter tall, the camera panel's shape, kept inside the
/// picture. `(x, y, diameter)` are shares of the picture's height for the diameter and of its width and height for the middle.
pub fn bubble_camera(middle: (f64, f64), diameter: f64) -> Camera {
    let height = (diameter * BUBBLE_CROP).clamp(0.1, 0.7);
    let width = (height * PANEL).clamp(0.08, 0.5);
    Camera {
        x: (middle.0 - width / 2.0).clamp(0.0, 1.0 - width),
        y: (middle.1 - height / 2.0).clamp(0.0, 1.0 - height),
        width,
        height,
    }
}

/// Seconds of a probe the picture of the camera's border is read from, and the frames taken.
const EDGE_FRAMES: usize = 10;
/// How far from a side of the found camera a static edge is looked for (a share of the camera's width or height, and at least this many
/// pixels), and how far inside the edge the picture starts.
const EDGE_REACH: f64 = 0.08;
const EDGE_LEAST: usize = 6;
const EDGE_INSET: usize = 2;
/// A step this big between pixels two apart is an edge, and a line that has it in this share of the frames and rows is a static one.
const EDGE_STEP: i32 = 40;
const EDGE_SHARE: f32 = 0.5;

/// A camera's rectangle in pixels of a frame: left, top, width, height.
pub type Pixels = (usize, usize, usize, usize);

/// The camera rectangle moved onto the camera picture itself. The finder's rectangle is the camera's border to a pixel or two (it works
/// on a small copy of the picture), so it can take in a strip of the stream's own overlay (a counter, the border's gradient) above the
/// picture, or leave out its last row. A side of the picture is a straight line that has a step in brightness in every frame, because
/// the overlay does not move while the picture behind it does: the static edge nearest each side of `camera` (within
/// [`EDGE_REACH`]) is that side, and the picture starts [`EDGE_INSET`] pixels inside it. A side with no static edge near it stays.
///
/// `frames` are grey frames of `width` x `height`, one after another, taken a while apart.
pub fn snap_to_edges(frames: &[u8], width: usize, height: usize, camera: Pixels) -> Pixels {
    let size = width * height;
    let count = frames.len() / size;
    let (x, y, w, h) = camera;
    if count < 4 || w < 16 || h < 16 {
        return camera;
    }
    // Static edges along the columns (steps sideways, over the camera's middle rows) and along the rows (steps down, over its middle columns).
    let (row_from, row_to) = (y + h / 5, y + h - h / 5);
    let (col_from, col_to) = (x + w / 5, x + w - w / 5);
    let mut column = vec![0f32; width];
    let mut row = vec![0f32; height];
    for frame in frames.chunks_exact(size) {
        for cx in 1..width - 1 {
            let hits = (row_from..row_to.min(height))
                .filter(|ry| {
                    (i32::from(frame[ry * width + cx + 1]) - i32::from(frame[ry * width + cx - 1]))
                        .abs()
                        > EDGE_STEP
                })
                .count();
            column[cx] += hits as f32 / (row_to - row_from).max(1) as f32;
        }
        for ry in 1..height - 1 {
            let hits = (col_from..col_to.min(width))
                .filter(|cx| {
                    (i32::from(frame[(ry + 1) * width + cx])
                        - i32::from(frame[(ry - 1) * width + cx]))
                    .abs()
                        > EDGE_STEP
                })
                .count();
            row[ry] += hits as f32 / (col_to - col_from).max(1) as f32;
        }
    }
    column.iter_mut().for_each(|v| *v /= count as f32);
    row.iter_mut().for_each(|v| *v /= count as f32);
    // The static line nearest `at` within `reach` of it, or `None`: the camera's border is the line next to where the finder put the side, and a
    // line further in (the room behind the streamer has edges that stay still too) is not the border however strong it is. Of two lines
    // equally near the stronger one.
    let nearest = |profile: &[f32], at: usize, reach: usize| -> Option<usize> {
        let (low, high) = (
            at.saturating_sub(reach),
            (at + reach).min(profile.len() - 1),
        );
        (low..=high)
            .filter(|i| profile[*i] >= EDGE_SHARE)
            .min_by(|a, b| {
                a.abs_diff(at)
                    .cmp(&b.abs_diff(at))
                    .then(profile[*b].total_cmp(&profile[*a]))
            })
    };
    let (reach_x, reach_y) = (
        ((w as f64 * EDGE_REACH) as usize).max(EDGE_LEAST),
        ((h as f64 * EDGE_REACH) as usize).max(EDGE_LEAST),
    );
    let left = nearest(&column, x, reach_x).map_or(x, |edge| edge + EDGE_INSET);
    let right =
        nearest(&column, x + w, reach_x).map_or(x + w, |edge| edge.saturating_sub(EDGE_INSET));
    let top = nearest(&row, y, reach_y).map_or(y, |edge| edge + EDGE_INSET);
    let bottom =
        nearest(&row, y + h, reach_y).map_or(y + h, |edge| edge.saturating_sub(EDGE_INSET));
    if right <= left + w / 2 || bottom <= top + h / 2 {
        return camera;
    }
    (left, top, right - left, bottom - top)
}

/// The camera of the stream moved onto its picture, from frames of `parts` (the stream's downloaded parts, each as the file and the second
/// in it to read from): `camera` itself when a part cannot be read. Frames are read at full size, a few from each part.
pub fn refine(
    parts: &[(std::path::PathBuf, f64)],
    camera: Camera,
    cancel: &AtomicBool,
) -> Result<Camera> {
    use crate::intake::media;
    // The crop of the frame the edges are looked for in: the camera and a margin round it, and where the camera is inside it.
    type Crop = (usize, usize, usize, usize, Pixels, (usize, usize));
    let mut grey: Vec<u8> = Vec::new();
    let mut geometry: Option<Crop> = None;
    for (file, from) in parts {
        super::check(cancel)?;
        let probe = media::probe(file)?;
        let (fw, fh) = (probe.width as usize, probe.height as usize);
        let pixels = (
            (camera.x * fw as f64).round() as usize,
            (camera.y * fh as f64).round() as usize,
            (camera.width * fw as f64).round() as usize,
            (camera.height * fh as f64).round() as usize,
        );
        let margin = |side: usize| ((side as f64 * EDGE_REACH) as usize).max(EDGE_LEAST) + 4;
        let (mx, my) = (margin(pixels.2), margin(pixels.3));
        let (cx, cy) = (pixels.0.saturating_sub(mx), pixels.1.saturating_sub(my));
        let (cw, ch) = (
            (pixels.2 + 2 * mx).min(fw.saturating_sub(cx)) & !1,
            (pixels.3 + 2 * my).min(fh.saturating_sub(cy)) & !1,
        );
        let this: Crop = (
            cx,
            cy,
            cw,
            ch,
            (pixels.0 - cx, pixels.1 - cy, pixels.2, pixels.3),
            (fw, fh),
        );
        if cw < 32 || ch < 32 || geometry.is_some_and(|g| (g.2, g.3) != (cw, ch)) {
            continue;
        }
        geometry = Some(this);
        let mut command = std::process::Command::new(media::tool("ffmpeg")?);
        command
            .args(media::OPEN_ONLY)
            .args([
                "-v",
                "error",
                "-ss",
                &format!("{:.3}", from.max(0.0)),
                "-t",
                "40",
                "-i",
            ])
            .arg(file)
            .args([
                "-an",
                "-sn",
                "-vf",
                &format!("fps=0.25,crop={cw}:{ch}:{cx}:{cy},format=gray"),
                "-frames:v",
                &EDGE_FRAMES.to_string(),
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ]);
        crate::process::stream_chunks(
            &mut command,
            cw * ch,
            std::time::Duration::from_secs(120),
            |chunk| {
                grey.extend_from_slice(chunk);
                Ok(())
            },
        )?;
    }
    let Some((cx, cy, cw, ch, inside, (fw, fh))) = geometry else {
        return Ok(camera);
    };
    let snapped = snap_to_edges(&grey, cw, ch, inside);
    Ok(Camera {
        x: (cx + snapped.0) as f64 / fw as f64,
        y: (cy + snapped.1) as f64 / fh as f64,
        width: snapped.2 as f64 / fw as f64,
        height: snapped.3 as f64 / fh as f64,
    })
}

/// A line of text as shares of the picture: left, top, right, bottom.
pub type Words = (f64, f64, f64, f64);

/// The shape of the camera panel (1080 x 710) as width over height of a crop of the 16:9 picture, in shares of it.
const PANEL: f64 = 1.52 * 9.0 / 16.0;

/// How much of a crop's area the lines of text in `words` cover.
fn covered(crop: &Camera, words: &[Words]) -> f64 {
    words
        .iter()
        .map(|(l, t, r, b)| {
            let wide = ((crop.x + crop.width).min(*r) - crop.x.max(*l)).max(0.0);
            let high = ((crop.y + crop.height).min(*b) - crop.y.max(*t)).max(0.0);
            wide * high
        })
        .sum::<f64>()
        / (crop.width * crop.height).max(1e-9)
}

/// The camera of a streamer who is cut out and laid over the game, moved and made tighter so that the game's own lines of text (subtitles,
/// a HUD) that run behind them are not in the crop where that can be helped. The face (middle and height, as shares of the picture) stays in
/// it with room for the hair above and the neck below; among the crops that hold it the one with the least text in it wins, the largest
/// of the equal ones, so that a clip with no text behind the streamer keeps the crop it had. `None` when `camera` is already clear.
pub fn avoid_text(camera: &Camera, face: Option<FaceShare>, words: &[Words]) -> Option<Camera> {
    if covered(camera, words) < 0.003 {
        return None;
    }
    // The face this cut-out camera was made round (see `camera_round`): three times the face's width, 2.7 faces tall, the face a third of the way down.
    // The crop was kept inside the picture, so where the face is can be told from it only when it was not moved or cut to fit; a stream looked at
    // before the face was kept, and a crop against an edge, are left as they are rather than moved by a face that is not there.
    let (cx, cy, face_height) = face.or_else(|| face_in(camera))?;
    let mut best: Option<(f64, f64, Camera)> = None;
    for faces_tall in [2.7, 2.4, 2.1, 1.9] {
        for above in [0.36, 0.42, 0.48] {
            for shift in [-0.12, -0.06, 0.0, 0.06, 0.12] {
                let height = face_height * faces_tall;
                let width = height * PANEL;
                let candidate = Camera {
                    x: (cx - width / 2.0 + shift * width).clamp(0.0, 1.0 - width),
                    y: (cy - height * above).clamp(0.0, 1.0 - height),
                    width,
                    height,
                };
                // The face, with hair above and neck below, inside: the head's top is half a face above its middle and the chin as far below.
                let head = (cy - face_height * 0.85, cy + face_height * 0.8);
                let sides = (
                    cx - face_height * PANEL * 0.9,
                    cx + face_height * PANEL * 0.9,
                );
                if candidate.y > head.0
                    || candidate.y + candidate.height < head.1
                    || candidate.x > sides.0
                    || candidate.x + candidate.width < sides.1
                {
                    continue;
                }
                let text = covered(&candidate, words);
                let better = best.as_ref().is_none_or(|(least, area, _)| {
                    text < *least - 0.002
                        || ((text - *least).abs() <= 0.002
                            && candidate.width * candidate.height > *area)
                });
                if better {
                    best = Some((text, candidate.width * candidate.height, candidate));
                }
            }
        }
    }
    best.filter(|(text, _, _)| *text < covered(camera, words) - 0.003)
        .map(|(_, _, crop)| crop)
}

/// The face a crop of [`camera_round`] was made round, when the crop was not moved or cut to fit the picture (it touches no edge of it and has
/// neither the least nor the most height): `None` otherwise.
fn face_in(camera: &Camera) -> Option<FaceShare> {
    const EDGE: f64 = 1e-6;
    let loose = camera.x > EDGE
        && camera.y > EDGE
        && camera.x + camera.width < 1.0 - EDGE
        && camera.y + camera.height < 1.0 - EDGE;
    let sized = camera.height > 0.2 + EDGE && camera.height < 0.7 - EDGE;
    (loose && sized).then(|| {
        (
            camera.x + camera.width / 2.0,
            camera.y + camera.height * 0.36,
            camera.height / 2.7,
        )
    })
}

/// Frames taken from each probe for the rim of a round camera, and how long a stretch of it they are spread over.
const RIM_FRAMES: usize = 6;
const RIM_SECONDS: f64 = 30.0;

/// A circle found in one part of the stream: its middle as shares of the picture, and its diameter as a share of the picture's height.
type Circle = (f64, f64, f64);

/// The circle most of `found` agree on (their mean), when at least two do and they are at least half of the `looked` parts that could be
/// looked at: the bubble is in the same place all video long, and a part where it is covered, or where the video shows something else
/// for a while (an intro, a cutaway), says nothing against it. A single part that could be looked at is taken at its word.
fn agreed_circle(found: &[Circle], looked: usize) -> Option<Circle> {
    // The same circle: middles within a quarter of the diameter (the picture is 16:9, so a share of its width is 16/9 of the same share
    // of its height), diameters within a sixth.
    let same = |a: &Circle, b: &Circle| {
        let size = a.2.max(b.2);
        ((a.0 - b.0) * 16.0 / 9.0).abs() < size / 4.0
            && (a.1 - b.1).abs() < size / 4.0
            && (a.2 - b.2).abs() < size / 6.0
    };
    let best = found
        .iter()
        .max_by_key(|one| found.iter().filter(|other| same(one, other)).count())?;
    let votes: Vec<&Circle> = found.iter().filter(|other| same(best, other)).collect();
    if (votes.len() < 2 && looked > 1) || votes.len() * 2 < looked {
        return None;
    }
    let mean = |key: fn(&Circle) -> f64| {
        votes.iter().map(|vote| key(vote)).sum::<f64>() / votes.len() as f64
    };
    Some((mean(|c| c.0), mean(|c| c.1), mean(|c| c.2)))
}

/// The crop of a round camera bubble round `face` (see [`round_bubble`]), looked for in the picture of each of the probes on its own: `None`
/// when the face is not in a circle that stays put in most of them (see [`agreed_circle`]).
fn bubble_of(
    folder: &Path,
    manifest: &Manifest,
    windows: &[(f64, f64)],
    face: FaceShare,
    cancel: &AtomicBool,
) -> Result<Option<Camera>> {
    use crate::intake::media;
    let mut circles: Vec<Circle> = Vec::new();
    let mut looked = 0;
    for &(from, to) in windows {
        super::check(cancel)?;
        let Ok(part) = scan::part_for(folder, manifest, from, to, PROBE_HEIGHT * 16 / 9) else {
            continue;
        };
        let probe = media::probe(&part.file)?;
        let (fw, fh) = (probe.width as usize, probe.height as usize);
        let face_px = face.2 * fh as f64;
        // A square round the face, big enough for a circle up to 1.6 faces across the radius, moved to lie inside the picture.
        let side = (face_px * 3.6).round() as usize & !1;
        if side < 64 || side > fw.min(fh) {
            continue;
        }
        let x0 =
            ((face.0 * fw as f64 - side as f64 / 2.0).round().max(0.0) as usize).min(fw - side);
        let y0 =
            ((face.1 * fh as f64 - side as f64 / 2.0).round().max(0.0) as usize).min(fh - side);
        let mut grey: Vec<u8> = Vec::new();
        let mut command = std::process::Command::new(media::tool("ffmpeg")?);
        command
            .args(media::OPEN_ONLY)
            .args([
                "-v",
                "error",
                "-ss",
                &format!("{:.3}", part.file_from.max(0.0) + 1.0),
                "-t",
                &format!("{RIM_SECONDS}"),
                "-i",
            ])
            .arg(&part.file)
            .args([
                "-an",
                "-sn",
                "-vf",
                &format!(
                    "fps={},crop={side}:{side}:{x0}:{y0},format=gray",
                    RIM_FRAMES as f64 / RIM_SECONDS
                ),
                "-frames:v",
                &RIM_FRAMES.to_string(),
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ]);
        crate::process::stream_chunks(
            &mut command,
            side * side,
            std::time::Duration::from_secs(120),
            |chunk| {
                grey.extend_from_slice(chunk);
                Ok(())
            },
        )?;
        looked += 1;
        let at = (
            face.0 * fw as f64 - x0 as f64,
            face.1 * fh as f64 - y0 as f64,
        );
        let circle = round_bubble(&grey, side, face_px, at).map(|(cx, cy, diameter)| {
            (
                (x0 as f64 + cx) / fw as f64,
                (y0 as f64 + cy) / fh as f64,
                diameter / fh as f64,
            )
        });
        tracing::info!(
            from = from.round(),
            found = circle.is_some(),
            "gaming: a round camera looked for in a part of the stream"
        );
        circles.extend(circle);
    }
    Ok(agreed_circle(&circles, looked).map(|(x, y, diameter)| bubble_camera((x, y), diameter)))
}

/// Looks for the camera in each of `windows` (seconds of the stream whose picture is downloaded) and keeps what they agree on.
pub fn find(
    folder: &Path,
    manifest: &Manifest,
    windows: &[(f64, f64)],
    settings: &Settings,
    cancel: &AtomicBool,
) -> Result<StreamCamera> {
    find_in(folder, manifest, windows, settings, cancel, true)
}

/// The same; with `keep` false the answer is given back and not saved as the stream's (it is for one stretch of it).
pub fn find_in(
    folder: &Path,
    manifest: &Manifest,
    windows: &[(f64, f64)],
    settings: &Settings,
    cancel: &AtomicBool,
    keep: bool,
) -> Result<StreamCamera> {
    let mut faces = Faces::new(settings.scan.face_finder);
    let mut answers = Vec::new();
    let mut seen: Vec<Vec<FaceShare>> = Vec::new();
    for (index, &(from, to)) in windows.iter().enumerate() {
        super::check(cancel)?;
        let name = format!("gaming-probe-{index}");
        let probe = scan::scan(
            folder,
            manifest,
            &name,
            (from, to),
            PROBE_HEIGHT,
            settings,
            &mut faces,
        )
        .and_then(|scan| {
            facecam::find_in_clip(
                folder,
                manifest,
                &name,
                (from, to),
                PROBE_HEIGHT,
                &scan,
                settings,
            )
            .map(|found| (scan, found))
        });
        if let Ok((scan, _)) = &probe {
            seen.push(
                scan.samples
                    .iter()
                    .flat_map(|sample| sample.faces.iter())
                    .filter(|face| face.score >= 0.6)
                    .map(|face| {
                        (
                            (f64::from(face.x) + f64::from(face.width) / 2.0)
                                / f64::from(scan.width),
                            (f64::from(face.y) + f64::from(face.height) / 2.0)
                                / f64::from(scan.height),
                            f64::from(face.height) / f64::from(scan.height),
                        )
                    })
                    .collect(),
            );
        }
        match probe {
            Ok((scan, Some(found))) => answers.push(Some(Camera {
                x: f64::from(found.rect.x) / f64::from(scan.width),
                y: f64::from(found.rect.y) / f64::from(scan.height),
                width: f64::from(found.rect.width) / f64::from(scan.width),
                height: f64::from(found.rect.height) / f64::from(scan.height),
            })),
            Ok((_, None)) => answers.push(None),
            // A part that could not be read says nothing either way.
            Err(error) => tracing::warn!(
                "the camera could not be looked for in {from:.0} to {to:.0} s: {error:#}"
            ),
        }
    }
    let mut found = consensus(&answers);
    // No part could be looked at (a short stream, windows too near its ends, every scan failed): that says nothing about a camera, so nothing is
    // saved and each clip looks for its own.
    if answers.is_empty() {
        tracing::warn!("no part of the stream could be looked at for the camera");
        return Ok(found);
    }
    if found.none {
        if let Some(face) = cutout_face(&seen) {
            // A face in a round bubble (a corner of the game, cut to a circle) is cropped to the bubble; any other cut-out streamer to the
            // area round the face.
            let round = match bubble_of(folder, manifest, windows, face, cancel) {
                Ok(bubble) => bubble,
                Err(error) => {
                    tracing::warn!("a round camera was not looked for: {error:#}");
                    None
                }
            };
            found = StreamCamera {
                camera: round.unwrap_or_else(|| camera_round(face)),
                votes: found.votes,
                probes: found.probes,
                none: false,
                cutout: true,
                face: Some(face),
                round: round.is_some(),
            };
        }
    }
    super::check(cancel)?;
    if keep {
        save(folder, &found)?;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(x: f64, y: f64, w: f64, h: f64) -> Camera {
        Camera {
            x,
            y,
            width: w,
            height: h,
        }
    }

    /// `count` frames of `size` x `size`: a moving game (a different pattern in each), and on it a still circle of `radius` at `(cx, cy)`
    /// with a bright rim and a face-like blob inside that moves.
    fn frames_with_bubble(size: usize, count: usize, circle: Option<(f64, f64, f64)>) -> Vec<u8> {
        let mut all = Vec::new();
        for n in 0..count {
            for y in 0..size {
                for x in 0..size {
                    // The game: stripes and blocks that are somewhere else in every frame.
                    let game = (((x + n * 53) / 37 + (y + n * 31) / 41) % 2) as u8 * 120 + 40;
                    let value = match circle {
                        Some((cx, cy, r)) => {
                            let d = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt();
                            if (r - 1.5..=r + 1.5).contains(&d) {
                                250
                            } else if d < r {
                                // Inside: a dark picture with a lighter blob that moves from frame to frame.
                                let blob = ((x as f64 - cx - 10.0 * (n as f64).sin()).powi(2)
                                    + (y as f64 - cy).powi(2))
                                .sqrt();
                                if blob < r * 0.5 {
                                    150
                                } else {
                                    60
                                }
                            } else {
                                game
                            }
                        }
                        None => game,
                    };
                    all.push(value);
                }
            }
        }
        all
    }

    #[test]
    fn the_bubble_is_the_circle_most_parts_agree_on_and_parts_that_show_something_else_do_not_hide_it(
    ) {
        let bubble = (0.878, 0.281, 0.316);
        // Four parts were looked at; the bubble is in two (the others are an intro and a cutaway with no bubble): it is the camera.
        let found = [bubble, (0.880, 0.279, 0.318)];
        let agreed = agreed_circle(&found, 4).unwrap();
        assert!(
            (agreed.0 - 0.879).abs() < 1e-9
                && (agreed.1 - 0.280).abs() < 1e-9
                && (agreed.2 - 0.317).abs() < 1e-9,
            "{agreed:?}"
        );
        // One part of four is not most of them, and two that found circles in other places do not agree.
        assert_eq!(agreed_circle(&[bubble], 4), None);
        assert_eq!(agreed_circle(&[bubble, (0.2, 0.7, 0.3)], 2), None);
        assert_eq!(
            agreed_circle(&[bubble, (0.878, 0.281, 0.45)], 2),
            None,
            "another size is another circle"
        );
        // Two of five are under half; three of five are the bubble, whatever a fourth found.
        assert_eq!(agreed_circle(&found, 5), None);
        assert!(agreed_circle(&[bubble, (0.2, 0.7, 0.3), found[1], bubble], 5).is_some());
        // A video with one part to look at is taken at its word; none found is none.
        assert_eq!(agreed_circle(&[bubble], 1), Some(bubble));
        assert_eq!(agreed_circle(&[], 3), None);
    }

    #[test]
    fn a_round_bubble_is_found_by_its_rim_that_stays_put_and_a_game_alone_has_none() {
        let size = 240;
        let frames = frames_with_bubble(size, 6, Some((130.0, 110.0, 60.0)));
        // The face is where the bubble is, 70 pixels tall.
        let (cx, cy, diameter) =
            round_bubble(&frames, size, 70.0, (124.0, 110.0)).expect("the bubble");
        assert!(
            (cx - 130.0).abs() <= 4.0
                && (cy - 110.0).abs() <= 4.0
                && (diameter - 120.0).abs() <= 6.0,
            "{cx} {cy} {diameter}"
        );
        assert!(round_bubble(
            &frames_with_bubble(size, 6, None),
            size,
            70.0,
            (124.0, 110.0)
        )
        .is_none());
        // Too few frames to say what stays put.
        assert!(round_bubble(&frames[..2 * size * size], size, 70.0, (124.0, 110.0)).is_none());
    }

    #[test]
    fn a_bubbles_crop_is_the_camera_panels_shape_round_its_middle_and_stays_in_the_picture() {
        let crop = bubble_camera((0.91, 0.28), 0.315);
        assert!((crop.height - BUBBLE_CROP * 0.315).abs() < 1e-9);
        assert!((crop.width / crop.height - PANEL).abs() < 1e-9);
        assert!(crop.x + crop.width <= 1.0 + 1e-9 && crop.x >= 0.0 && crop.y >= 0.0);
        // The bubble is in the crop with the game at its left, not cut off at its right.
        assert!(crop.x < 0.91 - 0.1 && crop.x + crop.width > 0.91 + 0.08);
    }

    #[test]
    fn the_camera_most_probes_agree_on_wins_and_a_lone_odd_answer_is_ignored() {
        let answers = [
            Some(cam(0.0, 0.0, 0.25, 0.3)),
            Some(cam(0.0, 0.0, 0.26, 0.3)),
            Some(cam(0.6, 0.5, 0.2, 0.2)),
            Some(cam(0.0, 0.0, 0.25, 0.31)),
        ];
        let found = consensus(&answers);
        assert!(!found.none);
        assert_eq!((found.votes, found.probes), (3, 4));
        assert!(found.camera.x < 0.01 && (found.camera.width - 0.25).abs() < 0.02);
    }

    #[test]
    fn a_stream_where_most_probes_find_nothing_has_no_camera() {
        let answers = [None, None, Some(cam(0.7, 0.0, 0.2, 0.2)), None];
        assert!(consensus(&answers).none);
        assert!(consensus(&[]).none);
        // One probe that found one is enough when only one or two were made.
        assert!(!consensus(&[Some(cam(0.0, 0.0, 0.3, 0.3))]).none);
    }

    #[test]
    fn a_cut_out_streamer_is_found_from_a_face_that_stays_put_and_the_game_characters_that_move_are_not(
    ) {
        // Four parts: the streamer's face at the bottom left in each (with a few looks missed), game faces elsewhere each time.
        let part = |game: FaceShare| -> Vec<FaceShare> {
            vec![
                (0.15, 0.82, 0.14),
                (0.16, 0.83, 0.14),
                (0.15, 0.82, 0.13),
                (0.15, 0.81, 0.14),
                game,
                (0.15, 0.82, 0.14),
            ]
        };
        let parts = [
            part((0.6, 0.3, 0.1)),
            part((0.8, 0.5, 0.12)),
            part((0.4, 0.2, 0.09)),
            part((0.7, 0.6, 0.1)),
        ];
        let camera = camera_round(cutout_face(&parts).unwrap());
        // Round the face, kept inside the picture, at the left and the bottom.
        assert!(
            camera.x < 0.1 && camera.y + camera.height <= 1.0 + 1e-9,
            "{camera:?}"
        );
        assert!(
            camera.x + camera.width > 0.15 + 0.05
                && camera.y < 0.82
                && camera.y + camera.height > 0.82
        );
        // Faces that are not in the same place twice are no camera, and neither is a face seen only once in a part.
        let moving = [
            vec![(0.2, 0.5, 0.1); 5],
            vec![(0.7, 0.4, 0.1); 5],
            vec![(0.5, 0.8, 0.1); 5],
        ];
        assert!(cutout_face(&moving).is_none());
        assert!(cutout_face(&[vec![(0.15, 0.82, 0.14)], vec![(0.15, 0.82, 0.14)]]).is_none());
        // Small faces (characters in the game, far away) are not a camera.
        assert!(cutout_face(&[vec![(0.3, 0.3, 0.03); 6], vec![(0.3, 0.3, 0.03); 6]]).is_none());
    }

    /// Grey frames of 120 x 90: a camera picture at (20, 15) to (100, 75) whose content changes from frame to frame, with a static
    /// overlay border of 3 pixels round it of brightness `border` that is a little off from where the finder put its rectangle, and
    /// when `stripe` is a column, a bright line that stays still inside the picture there (a door frame in the room behind the streamer).
    fn frames_with_border(border: u8, stripe: Option<usize>) -> Vec<u8> {
        let (w, h) = (120usize, 90usize);
        let mut out = Vec::new();
        for look in 0..12usize {
            let mut frame = vec![30u8; w * h];
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= 20 && x < 100 && y >= 15 && y < 75;
                    let outline = x >= 17 && x < 103 && y >= 12 && y < 78;
                    frame[y * w + x] = if inside && stripe.is_some_and(|at| x == at || x == at + 1)
                    {
                        255
                    } else if inside {
                        // A picture that is different in every look.
                        (((x * 7 + y * 13 + look * 61) % 97) as u8) + 80
                    } else if outline {
                        border
                    } else {
                        // The game outside: also moving.
                        (((x * 11 + y * 3 + look * 29) % 53) as u8) + 20
                    };
                }
            }
            out.extend(frame);
        }
        out
    }

    #[test]
    fn a_camera_rectangle_a_few_pixels_off_is_moved_onto_the_picture_inside_the_static_border() {
        let frames = frames_with_border(230, None);
        // The finder's rectangle: a pixel or two above and to the left of the border, and short at the bottom.
        let found = snap_to_edges(&frames, 120, 90, (15, 10, 88, 66));
        // The border's own lines are the static edges; the picture is inside them (a pixel is lost to the line itself).
        let (x, y, w, h) = found;
        assert!(x >= 17 && x <= 22 && y >= 12 && y <= 17, "{found:?}");
        assert!(
            x + w >= 98 && x + w <= 103 && y + h >= 73 && y + h <= 78,
            "{found:?}"
        );
        // No static edge near any side: the rectangle stays.
        let moving: Vec<u8> = (0..12usize)
            .flat_map(|look| (0..120 * 90).map(move |i| (((i * 7 + look * 61) % 97) as u8) + 60))
            .collect();
        assert_eq!(
            snap_to_edges(&moving, 120, 90, (15, 10, 88, 66)),
            (15, 10, 88, 66)
        );
        // Too few frames to say anything.
        assert_eq!(
            snap_to_edges(&frames[..120 * 90 * 2], 120, 90, (15, 10, 88, 66)),
            (15, 10, 88, 66)
        );
    }

    #[test]
    fn a_cut_out_streamers_crop_moves_and_tightens_off_text_that_runs_behind_them_and_stays_when_there_is_none(
    ) {
        // Carry's: the streamer at the bottom left, the face a little left of the middle of the crop.
        let face_height = 0.12;
        let (cx, cy) = (0.30, 0.76);
        let height = face_height * 2.7;
        let width = height * PANEL;
        let camera = Camera {
            x: cx - width / 2.0,
            y: cy - height * 0.36,
            width,
            height,
        };
        // No text: nothing to do. A subtitle line along the bottom right of the crop and into it: avoided.
        assert!(avoid_text(&camera, None, &[]).is_none());
        let line: Words = (cx + 0.02, cy + 0.10, cx + 0.40, cy + 0.14);
        let moved = avoid_text(&camera, None, &[line]).expect("the line is in the crop");
        assert!(
            covered(&moved, &[line]) < covered(&camera, &[line]) * 0.8,
            "{moved:?}"
        );
        // Still holds the face with room for the hair, and is the panel's shape.
        assert!(
            moved.y <= cy - face_height * 0.85 && moved.y + moved.height >= cy + face_height * 0.8
        );
        assert!(moved.x <= cx && moved.x + moved.width >= cx);
        assert!((moved.width / moved.height - PANEL).abs() < 1e-6);
        // Text far away from the crop is no reason to change it.
        assert!(avoid_text(&camera, None, &[(0.7, 0.1, 0.9, 0.15)]).is_none());
    }

    #[test]
    fn a_line_inside_the_camera_picture_is_not_taken_for_its_border_however_strong_it_is() {
        // A faint border (a static edge in about half the looks against the game) and a sharp stripe 5 pixels inside it: the border is the line next to
        // where the finder put the side, so the camera keeps its picture.
        let frames = frames_with_border(90, Some(24));
        let (x, ..) = snap_to_edges(&frames, 120, 90, (15, 10, 88, 66));
        assert!(x <= 20, "the left side moved to {x}, onto the stripe");
    }

    #[test]
    fn a_crop_that_was_moved_to_fit_the_picture_keeps_the_real_face_when_text_is_avoided() {
        // A streamer low in the picture and one at its left side: `camera_round` moves the crop up and right, so the face is not where the crop's
        // proportions say. The subtitle line runs through the bottom of each crop.
        for (face, line) in [
            ((0.5, 0.86, 0.18), (0.2, 0.90, 0.8, 0.95)),
            ((0.15, 0.82, 0.14), (0.0, 0.88, 0.6, 0.93)),
        ] {
            let camera = camera_round(face);
            let moved = avoid_text(&camera, Some(face), &[line]);
            // The head, as the function means it: half a face above the middle to four fifths of a face below, as wide as the crop of a face is.
            let (top, bottom) = (face.1 - face.2 * 0.85, face.1 + face.2 * 0.8);
            if let Some(moved) = moved {
                assert!(
                    moved.y <= top && moved.y + moved.height >= bottom.min(1.0),
                    "{face:?}: {moved:?} cuts the face"
                );
            }
            // Told only by the crop, which touches the picture's edge, there is nothing it can be trusted to move by.
            assert_eq!(avoid_text(&camera, None, &[line]), None, "{face:?}");
        }
    }

    #[test]
    fn a_stream_none_of_whose_parts_could_be_looked_at_is_not_saved_as_having_no_camera_and_a_stop_ends_the_look(
    ) {
        let folder = crate::process::scratch("camera-no-probes");
        let manifest: Manifest = serde_json::from_value(serde_json::json!({
            "info": {"key": "x", "kind": "link", "origin": "https://example.com/x", "title": "x", "channel": null, "duration": 20.0,
                     "width": 1920, "height": 1080, "fps": 25.0, "chapters": [], "has_captions": false, "language": null},
            "audio": null, "speech": "speech.wav", "sections": []
        }))
        .unwrap();
        let settings = Settings::load(&folder.join("no-settings-here")).unwrap();
        let go = AtomicBool::new(false);
        let found = find(&folder, &manifest, &[], &settings, &go).unwrap();
        // The answer of nothing looked at is "none" for this call, but it is not written down, so the clips look for their own camera.
        assert!(found.none && found.probes == 0);
        assert!(saved(&folder).is_none());
        // Stopped: the first part is not looked at.
        let stopped = AtomicBool::new(true);
        let error = find(&folder, &manifest, &[(0.0, 10.0)], &settings, &stopped).unwrap_err();
        assert_eq!(
            crate::problem::Problem::of(&error).code,
            crate::problem::Code::Cancelled,
            "{error:#}"
        );
        assert!(saved(&folder).is_none());
    }

    #[test]
    fn overlap_is_the_share_of_the_smaller_inside_the_other() {
        assert!((overlap(&cam(0.0, 0.0, 0.2, 0.2), &cam(0.0, 0.0, 0.4, 0.4)) - 1.0).abs() < 1e-9);
        assert_eq!(
            overlap(&cam(0.0, 0.0, 0.2, 0.2), &cam(0.5, 0.5, 0.2, 0.2)),
            0.0
        );
    }

    #[test]
    fn a_clip_gets_the_camera_of_the_stretch_it_is_from_and_the_streams_where_no_stretch_has_its_own(
    ) {
        let folder = crate::process::scratch("camera-at");
        let camera = |x: f64, none: bool| StreamCamera {
            camera: cam(x, 0.5, 0.2, 0.3),
            votes: 3,
            probes: 4,
            none,
            cutout: false,
            face: None,
            round: false,
        };
        save(&folder, &camera(0.0, false)).unwrap();
        assert_eq!(
            saved_at(&folder, 500.0).unwrap().camera.x,
            0.0,
            "no stretch has its own"
        );
        let own = vec![
            SegmentCamera {
                start: 1000.0,
                end: 2000.0,
                camera: camera(0.7, false),
            },
            SegmentCamera {
                start: 3000.0,
                end: 4000.0,
                camera: camera(0.0, true),
            },
        ];
        paths::write_atomic(
            &folder.join(SEGMENTS_FILE),
            &serde_json::to_string(&own).unwrap(),
        )
        .unwrap();
        assert_eq!(saved_at(&folder, 1500.0).unwrap().camera.x, 0.7);
        assert_eq!(saved_at(&folder, 500.0).unwrap().camera.x, 0.0);
        // A stretch where the camera is hidden says so: its clips have none.
        assert!(saved_at(&folder, 3500.0).unwrap().none);
        assert_eq!(
            saved_at(&folder, 2000.0).unwrap().camera.x,
            0.0,
            "the end of a stretch is not in it"
        );
    }
}
