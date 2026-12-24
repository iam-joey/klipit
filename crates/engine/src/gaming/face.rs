//! The streamer's face on the camera, read from the downloaded picture: whether it is the streamer's, and what it is doing.
//!
//! Three looks a second at the camera's own part of the picture. The finder and the expression networks are the engine's own (Apple
//! Vision for the face and its outline, MediaPipe's blendshape networks for how wide the mouth and the eyes are open, how high the
//! brows are). For each look the biggest face gives:
//!
//! * a **print** of who it is: the colour of the cheeks and of the hair above the head, and the shape of the face, which is what tells the
//!   streamer from a friend who sits down in front of the same camera (the shirt is left out, see [`Print`]);
//! * what it **shows**: mouth open, eyes wide, brows up, how fast it leaned in (its size and place changing) and whether it
//!   disappeared behind hands or out of the frame.
//!
//! Which print is the streamer's is the one that is on the camera most of the stream (see [`super::gate`]); what counts as wide open
//! is read against this streamer's own usual face, so a streamer with a wide mouth is not always "reacting".

use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::visual::Camera;
use crate::intake::media;
use crate::layouts::blend::{Blend, Blender, Prepared, SHAPE};
use crate::layouts::faces::{Detection, Faces};
use crate::layouts::frames::Rgb;
use crate::layouts::settings::Scan;
use crate::problem::{Code, Problem};
use crate::process::stream_chunks;

/// Goes up when what a look holds changes, so that looks saved by an older reading are read again.
pub const READING: u32 = 4;
/// Looks a second at the camera.
pub const FPS: usize = 3;
/// The camera's part is scaled to this width (or kept, when it is smaller).
const WIDTH: usize = 384;
/// A face smaller than this share of the camera's height is not the streamer's (a poster behind them, a far-off friend).
const SMALLEST: f32 = 0.12;
/// The expression networks are asked for this many faces together.
const BATCH: usize = 24;

/// Who a face is: the colour of the cheeks (red and green share, brightness) and of the hair above the head, and the shape of the face
/// (ratios of distances between points that do not move with an expression). The shirt is left out: streamers and their friends change
/// clothes in a long stream. A part that is not there (the hair is cut off by the top of the camera) is -1 and is left out when two
/// prints are compared (JSON has no NaN).
pub type Print = [f32; PRINT];
/// What a print has: the cheeks' colour (3), the hair's (3), the shape of the face (6 ratios, see [`Blender::read_shaped`]) and where the
/// face sits on the camera (middle and height as shares of it: a streamer sits in the same place all stream and a friend does not).
pub const PRINT: usize = 15;

/// A face as the camera showed it at one look.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// The face's middle and height, as shares of the camera's part of the picture.
    pub x: f32,
    pub y: f32,
    pub h: f32,
    /// The mouth open, the eyes wide, the brows up (the higher of the two ends); each from 0 to 1.
    pub jaw: f32,
    pub eyes: f32,
    pub brows: f32,
    /// How fast the face moved at this look against the one before it: its height changing (a lean in or back) and its middle moving,
    /// both in face heights. 0 at the first look.
    pub lean: f32,
    pub print: Print,
}

/// What one second of the camera showed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Looks {
    /// The faces seen at each look of the second, in order; `None` at a look with no face.
    pub seen: [Option<Seen>; FPS],
}

/// The weights of the parts of a print's looks: cheek colour, cheek brightness, hair colour, hair brightness, each ratio of the shape.
const WEIGHTS: (f32, f32, f32, f32, f32) = (2.0, 0.4, 0.8, 0.2, 4.0);
/// How far a face may sit from where the streamer's usually does before it counts as another person (shares of the camera: across, down,
/// and the face's height), and how much of a print's distance one such step is.
const PLACE: (f32, f32, f32) = (0.15, 0.20, 0.15);
const PLACE_WEIGHT: f32 = 0.2;
/// The looks (colour and shape) count this much beside the place.
const LOOKS_WEIGHT: f32 = 0.3;

/// How different two prints are, from 0 (the same) up: where the face sits counts most (a friend sits elsewhere, closer or farther),
/// what it looks like less (the stream's coloured lights change colours, a head turns). Parts that either lacks are left out of the looks.
pub fn distance(a: &Print, b: &Print) -> f32 {
    const WEIGHT: [f32; 12] = [
        WEIGHTS.0, WEIGHTS.0, WEIGHTS.1, WEIGHTS.2, WEIGHTS.2, WEIGHTS.3, WEIGHTS.4, WEIGHTS.4,
        WEIGHTS.4, WEIGHTS.4, WEIGHTS.4, WEIGHTS.4,
    ];
    let (mut sum, mut weight) = (0.0f32, 0.0f32);
    for at in 0..12 {
        if a[at] < 0.0 || b[at] < 0.0 {
            continue;
        }
        sum += WEIGHT[at] * (a[at] - b[at]).abs();
        weight += WEIGHT[at];
    }
    if weight < 4.0 {
        return f32::MAX;
    }
    let looks = sum / weight * 9.0;
    let place = ((a[12] - b[12]).abs() / PLACE.0)
        .max((a[13] - b[13]).abs() / PLACE.1)
        .max((a[14] - b[14]).abs() / PLACE.2);
    LOOKS_WEIGHT * looks + PLACE_WEIGHT * place
}

/// The mean colour of a patch: its red and green share of the total and its brightness (0 to 1); -1 when the patch has no pixels in
/// the picture.
fn patch(picture: &Rgb, x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 3] {
    let (x0, y0) = (x0.max(0.0) as usize, y0.max(0.0) as usize);
    let (x1, y1) = (
        (x1.min(picture.width as f32)) as usize,
        (y1.min(picture.height as f32)) as usize,
    );
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return [-1.0; 3];
    }
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * picture.width + x) * 3;
            r += u64::from(picture.data[at]);
            g += u64::from(picture.data[at + 1]);
            b += u64::from(picture.data[at + 2]);
            n += 1;
        }
    }
    let total = (r + g + b).max(1) as f32;
    [
        r as f32 / total,
        g as f32 / total,
        total / (3.0 * n as f32 * 255.0),
    ]
}

/// The print of the face `found` in `picture`: the colours; the shape is put in when the expression networks have read the face.
pub fn print_of(picture: &Rgb, found: &Detection) -> Print {
    let (x, y, w, h) = (found.x, found.y, found.width, found.height);
    // Both cheeks, beside the nose and above the mouth.
    let left = patch(
        picture,
        x + 0.12 * w,
        y + 0.45 * h,
        x + 0.30 * w,
        y + 0.70 * h,
    );
    let right = patch(
        picture,
        x + 0.70 * w,
        y + 0.45 * h,
        x + 0.88 * w,
        y + 0.70 * h,
    );
    let cheek: [f32; 3] = std::array::from_fn(|i| match (left[i] >= 0.0, right[i] >= 0.0) {
        (true, true) => (left[i] + right[i]) / 2.0,
        (true, false) => left[i],
        (false, true) => right[i],
        _ => -1.0,
    });
    let hair = patch(
        picture,
        x + 0.2 * w,
        y - 0.30 * h,
        x + 0.8 * w,
        y - 0.05 * h,
    );
    let mut print = [-1.0; PRINT];
    print[..3].copy_from_slice(&cheek);
    print[3..6].copy_from_slice(&hair);
    let (pw, ph) = (picture.width as f32, picture.height as f32);
    print[12] = ((x + w / 2.0) / pw).clamp(0.0, 1.0);
    print[13] = ((y + h / 2.0) / ph).clamp(0.0, 1.0);
    print[14] = (h / ph).clamp(0.0, 1.0);
    print
}

/// The camera's part of `file` as pixels of the picture: even sizes, kept inside it.
fn crop_of(camera: &Camera, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let even = |v: f64| (v / 2.0).round() as u32 * 2;
    let x = even(camera.x * f64::from(width)).min(width.saturating_sub(16));
    let y = even(camera.y * f64::from(height)).min(height.saturating_sub(16));
    let w = even(camera.width * f64::from(width)).clamp(16, width - x);
    let h = even(camera.height * f64::from(height)).clamp(16, height - y);
    (x, y, w & !1, h & !1)
}

/// Reads `length` seconds of `file` from `file_from`: the face on the camera at each look, [`FPS`] a second.
pub fn read(
    file: &std::path::Path,
    file_from: f64,
    length: f64,
    camera: &Camera,
    faces: &mut Faces,
    rules: &Scan,
) -> Result<Vec<Option<Seen>>> {
    let probe = media::probe(file)?;
    let (x, y, w, h) = crop_of(camera, probe.width, probe.height);
    let (out_w, out_h) = if w as usize > WIDTH {
        (WIDTH, (h as usize * WIDTH / w as usize) & !1)
    } else {
        (w as usize, h as usize)
    };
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
        .arg(file)
        .args([
            "-an",
            "-sn",
            "-vf",
            &format!("fps={FPS},crop={w}:{h}:{x}:{y},scale={out_w}:{out_h}:flags=area"),
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ]);
    let mut seen: Vec<Option<Seen>> = Vec::new();
    // The faces still to be read by the expression networks: the look they are of, the crop, the face.
    let mut asked: Vec<(usize, Prepared)> = Vec::new();
    let flush =
        |seen: &mut Vec<Option<Seen>>, asked: &mut Vec<(usize, Prepared)>, faces: &Faces| {
            let (places, crops): (Vec<usize>, Vec<Prepared>) = asked.drain(..).unzip();
            let Some(blender) = faces.blender().filter(|_| !crops.is_empty()) else {
                return;
            };
            for (at, read) in places.into_iter().zip(blender.read_all_shaped(&crops)) {
                if let (Some(face), Some((blend, shape))) = (seen[at].as_mut(), read) {
                    apply(face, &blend, &shape);
                }
            }
        };
    let out = stream_chunks(
        &mut command,
        out_w * out_h * 3,
        Duration::from_secs(1800),
        |chunk| {
            let picture = Rgb {
                width: out_w,
                height: out_h,
                data: chunk,
            };
            let found = faces.detect(&picture, rules, true)?;
            let biggest = found
                .into_iter()
                .filter(|face| face.height >= SMALLEST * out_h as f32)
                .max_by(|a, b| a.height.total_cmp(&b.height));
            match biggest {
                Some(face) => {
                    let (width, height) = (out_w as f32, out_h as f32);
                    let mut own = Seen {
                        x: (face.x + face.width / 2.0) / width,
                        y: (face.y + face.height / 2.0) / height,
                        h: face.height / height,
                        jaw: 0.0,
                        eyes: 0.0,
                        brows: 0.0,
                        lean: 0.0,
                        print: print_of(&picture, &face),
                    };
                    own.lean = seen
                        .last()
                        .copied()
                        .flatten()
                        .map_or(0.0, |before| lean_of(&before, &own));
                    // Without the networks the outline's own numbers stand in for the blendshapes (the networks' replace them below).
                    if let Some(outline) = face.look {
                        own.jaw = (outline.open * 2.0).clamp(0.0, 1.0);
                        own.eyes = ((outline.eyes - 0.2) * 3.0).clamp(0.0, 1.0);
                        own.brows = (outline.brow * 0.5).clamp(0.0, 1.0);
                        if faces.blender().is_some() {
                            asked.push((
                                seen.len(),
                                Blender::prepare(&picture, &face, face.look.as_ref()),
                            ));
                        }
                    }
                    seen.push(Some(own));
                }
                None => seen.push(None),
            }
            if asked.len() >= BATCH {
                flush(&mut seen, &mut asked, faces);
            }
            Ok(())
        },
    )?;
    flush(&mut seen, &mut asked, faces);
    if !out.success {
        return Err(Problem::new(
            Code::BadFile,
            "The camera of this part of the stream could not be read.",
        )
        .detail(out.last_error_line())
        .into());
    }
    Ok(seen)
}

fn apply(face: &mut Seen, blend: &Blend, shape: &[f32; SHAPE]) {
    face.print[6..12].copy_from_slice(shape);
    face.jaw = blend.jaw_open;
    face.eyes = blend.eye_wide;
    face.brows = blend.brow_inner.max(blend.brow_outer);
}

/// How far a face moved between two looks, in face heights: its size changing (a lean in or back) and its middle moving.
pub fn lean_of(before: &Seen, now: &Seen) -> f32 {
    let size = (now.h / before.h.max(1e-3)).ln().abs();
    let moved = ((now.x - before.x).hypot(now.y - before.y)) / before.h.max(1e-3);
    // The camera is wider than it is tall, so a share of its width is more than the same share of its height; the face's own height
    // is the unit and the camera's shape is left out (a lean is big against the face whatever the camera's shape).
    size + moved * 0.5
}

/// The looks of a part (3 a second) as seconds: `Looks` for each.
pub fn by_second(seen: &[Option<Seen>]) -> Vec<Looks> {
    seen.chunks(FPS)
        .map(|chunk| {
            let mut looks = Looks::default();
            for (slot, face) in looks.seen.iter_mut().zip(chunk) {
                *slot = *face;
            }
            looks
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: usize, height: usize, rgb: [u8; 3]) -> Vec<u8> {
        (0..width * height).flat_map(|_| rgb).collect()
    }

    fn face_at(x: f32, y: f32, w: f32, h: f32) -> Detection {
        Detection {
            x,
            y,
            width: w,
            height: h,
            score: 0.9,
            mouth: [(0.0, 0.0); 2],
            look: None,
        }
    }

    #[test]
    fn two_people_of_different_colouring_have_prints_far_apart_and_one_person_twice_has_prints_close(
    ) {
        let (w, h) = (200, 200);
        let tan = flat(w, h, [200, 150, 120]);
        let pale = flat(w, h, [235, 200, 190]);
        let a = Rgb {
            width: w,
            height: h,
            data: &tan,
        };
        let b = Rgb {
            width: w,
            height: h,
            data: &pale,
        };
        let face = face_at(60.0, 60.0, 60.0, 60.0);
        let (pa, pb) = (print_of(&a, &face), print_of(&b, &face));
        assert!(distance(&pa, &print_of(&a, &face_at(62.0, 61.0, 58.0, 60.0))) < 0.01);
        assert!(distance(&pa, &pb) > 0.08, "{}", distance(&pa, &pb));
    }

    #[test]
    fn a_part_of_the_picture_that_is_cut_off_is_left_out_of_the_comparison() {
        let (w, h) = (100, 100);
        let data = flat(w, h, [180, 140, 110]);
        let picture = Rgb {
            width: w,
            height: h,
            data: &data,
        };
        // The head touches the top of the frame: no hair patch.
        let top = print_of(&picture, &face_at(20.0, 2.0, 40.0, 40.0));
        assert!(top[3] < 0.0 && top[0] >= 0.0);
        let mut full = print_of(&picture, &face_at(20.0, 20.0, 20.0, 20.0));
        // Sitting in the same place, only the colours are compared, and those are the same.
        full[12..15].copy_from_slice(&top[12..15]);
        assert!(distance(&top, &full) < 0.05);
        // Prints with too little in common say nothing.
        assert_eq!(
            distance(
                &{
                    let mut p = [-1.0; PRINT];
                    p[12] = 0.5;
                    p
                },
                &full
            ),
            f32::MAX
        );
    }

    fn seen(x: f32, y: f32, h: f32) -> Seen {
        Seen {
            x,
            y,
            h,
            jaw: 0.0,
            eyes: 0.0,
            brows: 0.0,
            lean: 0.0,
            print: [0.3; PRINT],
        }
    }

    #[test]
    fn a_face_that_jumps_closer_leans_far_and_a_still_one_does_not() {
        let still = lean_of(&seen(0.5, 0.5, 0.4), &seen(0.5, 0.5, 0.41));
        let jump = lean_of(&seen(0.5, 0.5, 0.4), &seen(0.5, 0.45, 0.6));
        assert!(still < 0.05 && jump > 0.4, "{still} {jump}");
    }

    #[test]
    fn the_looks_of_a_part_are_grouped_by_the_second() {
        let looks: Vec<Option<Seen>> = vec![
            None,
            Some(seen(0.5, 0.5, 0.4)),
            None,
            None,
            None,
            Some(seen(0.5, 0.5, 0.3)),
            None,
        ];
        let seconds = by_second(&looks);
        assert_eq!(seconds.len(), 3);
        assert!(seconds[0].seen[1].is_some() && seconds[1].seen[2].is_some());
        assert!(seconds[2].seen[1].is_none());
    }

    #[test]
    fn the_camera_part_is_cut_inside_the_picture_with_even_sizes() {
        let (x, y, w, h) = crop_of(
            &Camera {
                x: 0.0,
                y: 0.424,
                width: 0.201,
                height: 0.224,
            },
            1280,
            720,
        );
        assert_eq!((x, y), (0, 306));
        assert!(w % 2 == 0 && h % 2 == 0 && x + w <= 1280 && y + h <= 720);
    }
}
