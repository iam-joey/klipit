//! How a face moves, from Google's MediaPipe Face Landmarker, run on the face crops Vision has found.
//!
//! Two small neural networks, converted to ONNX and run with tract (the way the YuNet face model is, so nothing is
//! installed): the first reads a 256 x 256 crop of a face and places 478 points on it; the second turns 146 of those points into
//! 52 blendshape coefficients, such as how much the mouth smiles or the jaw is open, each from 0 to 1. They are built into the
//! program. The models are Apache-2.0 (https://github.com/google-ai-edge/mediapipe); only a few coefficients are kept.
//!
//! The crop is the face box Vision gave, made larger and turned so the eyes are level, as MediaPipe does for its own detector's
//! box. Both networks do not care how big or where the face is, so the crop's own pixels are used for the points.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;

use super::faces::Detection;
use super::frames::Rgb;
use super::look::Look;

const LANDMARKS: &[u8] = include_bytes!("../../../../models/face_landmarks.onnx");
const BLENDSHAPES: &[u8] = include_bytes!("../../../../models/face_blendshapes.onnx");
/// The side of the square the first network is given.
const SIDE: usize = 256;
/// The points the network places on a face.
const POINTS: usize = 478;
/// Which of them the second network is given.
const SUBSET: [usize; 146] = [
    0, 1, 4, 5, 6, 7, 8, 10, 13, 14, 17, 21, 33, 37, 39, 40, 46, 52, 53, 54, 55, 58, 61, 63, 65,
    66, 67, 70, 78, 80, 81, 82, 84, 87, 88, 91, 93, 95, 103, 105, 107, 109, 127, 132, 133, 136,
    144, 145, 146, 148, 149, 150, 152, 153, 154, 155, 157, 158, 159, 160, 161, 162, 163, 168, 172,
    173, 176, 178, 181, 185, 191, 195, 197, 234, 246, 249, 251, 263, 267, 269, 270, 276, 282, 283,
    284, 285, 288, 291, 293, 295, 296, 297, 300, 308, 310, 311, 312, 314, 317, 318, 321, 323, 324,
    332, 334, 336, 338, 356, 361, 362, 365, 373, 374, 375, 377, 378, 379, 380, 381, 382, 384, 385,
    386, 387, 388, 389, 390, 397, 398, 400, 402, 405, 409, 415, 454, 466, 468, 469, 470, 471, 472,
    473, 474, 475, 476, 477,
];
/// How much larger than the face box (its longer side, as [`super::vision`] gives it) the crop is. Found by running the first
/// network on 1,300 faces of a podcast at several sizes: at this one the points span about two thirds of the crop, as they do in
/// MediaPipe's own pipeline, and the network finds a face in all but a few. Much wider and it loses faces (at 1.9 it lost half).
const CROP: f32 = 1.25;
/// The first network's face score (before the sigmoid) below which it says there is no face in the crop.
/// The most threads the networks are run on at once.
const MOST_THREADS: usize = 6;
const NO_FACE: f32 = 0.0;
/// The places of the coefficients that are kept, in the 52 the second network gives.
const SMILE: [usize; 2] = [44, 45];
const JAW_OPEN: [usize; 1] = [25];
const BROW_INNER: [usize; 1] = [3];
const BROW_OUTER: [usize; 2] = [4, 5];
const EYE_WIDE: [usize; 2] = [21, 22];
const SQUINT: [usize; 2] = [19, 20];
const FROWN: [usize; 2] = [30, 31];
/// How many ratios [`Blender::read_shaped`] gives.
pub const SHAPE: usize = 6;

/// The few blendshape coefficients that say what a face is doing, each from 0 to 1. Saved as a list of numbers in this order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f32; 7]", into = "[f32; 7]")]
pub struct Blend {
    /// The corners of the mouth pulled up and back.
    pub smile: f32,
    pub jaw_open: f32,
    /// The inner and the outer ends of the eyebrows raised.
    pub brow_inner: f32,
    pub brow_outer: f32,
    pub eye_wide: f32,
    /// The eyes narrowed.
    pub squint: f32,
    pub frown: f32,
}

impl From<[f32; 7]> for Blend {
    fn from([smile, jaw_open, brow_inner, brow_outer, eye_wide, squint, frown]: [f32; 7]) -> Self {
        Self {
            smile,
            jaw_open,
            brow_inner,
            brow_outer,
            eye_wide,
            squint,
            frown,
        }
    }
}

impl From<Blend> for [f32; 7] {
    fn from(blend: Blend) -> Self {
        [
            blend.smile,
            blend.jaw_open,
            blend.brow_inner,
            blend.brow_outer,
            blend.eye_wide,
            blend.squint,
            blend.frown,
        ]
    }
}

impl Blend {
    /// The coefficients that are kept, from the 52 the second network gives (kept to two places, so that a saved scan stays small).
    fn of(all: &[f32]) -> Self {
        let mean = |places: &[usize]| {
            let value = places.iter().map(|&at| all[at]).sum::<f32>() / places.len() as f32;
            (value.clamp(0.0, 1.0) * 100.0).round() / 100.0
        };
        Self {
            smile: mean(&SMILE),
            jaw_open: mean(&JAW_OPEN),
            brow_inner: mean(&BROW_INNER),
            brow_outer: mean(&BROW_OUTER),
            eye_wide: mean(&EYE_WIDE),
            squint: mean(&SQUINT),
            frown: mean(&FROWN),
        }
    }
}

pub struct Blender {
    landmarks: Arc<TypedRunnableModel>,
    blendshapes: Arc<TypedRunnableModel>,
}

impl Blender {
    pub fn new() -> Result<Self> {
        let started = |bytes: &[u8], shape: [usize; 4]| -> TractResult<_> {
            tract_onnx::onnx()
                .model_for_read(&mut &bytes[..])?
                .with_input_fact(0, f32::fact(shape).into())?
                .into_optimized()?
                .into_runnable()
        };
        let load = |bytes, shape| {
            started(bytes, shape)
                .map_err(|error| anyhow!("a face expression model could not start: {error:#}"))
        };
        Ok(Self {
            landmarks: load(LANDMARKS, [1, SIDE, SIDE, 3])?,
            blendshapes: tract_onnx::onnx()
                .model_for_read(&mut &BLENDSHAPES[..])
                .and_then(|model| model.with_input_fact(0, f32::fact([1, SUBSET.len(), 2]).into()))
                .and_then(|model| model.into_optimized())
                .and_then(|model| model.into_runnable())
                .map_err(|error| anyhow!("a face expression model could not start: {error:#}"))?,
        })
    }

    /// The crop of `face` in `picture` that the networks read, cut out now so that the picture need not be kept. `look` gives the
    /// tilt of the face (when Vision found its outline), to turn the crop so that the eyes are level.
    pub fn prepare(picture: &Rgb, face: &Detection, look: Option<&Look>) -> Prepared {
        let crop = Crop {
            centre: (face.x + face.width / 2.0, face.y + face.height / 2.0),
            side: face.width.max(face.height) * CROP,
            turn: look.map_or(0.0, |look| look.roll),
        };
        Prepared {
            pixels: crop.pixels(picture),
            crop,
        }
    }

    /// The blendshape coefficients of a face, or `None` when the first network finds no face in its crop.
    pub fn read(&self, face: &Prepared) -> Result<Option<Blend>> {
        Ok(self.read_shaped(face)?.map(|(blend, _)| blend))
    }

    /// The blendshapes of a face and the shape of it: ratios of distances between points that do not move with an expression (the
    /// width between the eyes against the width of the face, the nose's width, the length of the face against its width, the jaw's width),
    /// from the 478 points of the first network, in 3D so that a turned head changes them little. They tell one face from another: the
    /// same person's stay within a few hundredths, two people's differ by more.
    pub fn read_shaped(&self, face: &Prepared) -> Result<Option<(Blend, [f32; SHAPE])>> {
        let pixels: Vec<f32> = face
            .pixels
            .iter()
            .map(|&value| f32::from(value) / 255.0)
            .collect();
        let input = Tensor::from_shape(&[1, SIDE, SIDE, 3], &pixels)?;
        let out = self.landmarks.run(tvec!(input.into()))?;
        let points = out[0].to_plain_array_view::<f32>()?;
        let score = out[1].to_plain_array_view::<f32>()?;
        let (points, score) = (
            points.as_slice().ok_or_else(|| anyhow!("odd points"))?,
            score.iter().next().copied().unwrap_or(f32::MIN),
        );
        if score < NO_FACE || points.len() < POINTS * 3 {
            return Ok(None);
        }
        let at = |index: usize| {
            (
                points[index * 3],
                points[index * 3 + 1],
                points[index * 3 + 2],
            )
        };
        let gap = |a: usize, b: usize| {
            let (a, b) = (at(a), at(b));
            ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2))
                .sqrt()
                .max(1e-3)
        };
        let width = gap(234, 454);
        let shape = [
            gap(33, 263) / width,
            gap(129, 358) / gap(33, 263),
            gap(168, 1) / gap(10, 152),
            gap(10, 152) / width,
            gap(172, 397) / width,
            gap(133, 362) / gap(33, 263),
        ];
        let mut subset = Vec::with_capacity(SUBSET.len() * 2);
        for &at in &SUBSET {
            let (x, y) = face.crop.to_picture(points[at * 3], points[at * 3 + 1]);
            subset.extend([x, y]);
        }
        let input = Tensor::from_shape(&[1, SUBSET.len(), 2], &subset)?;
        let out = self.blendshapes.run(tvec!(input.into()))?;
        let all = out[0].to_plain_array_view::<f32>()?;
        let all = all.as_slice().ok_or_else(|| anyhow!("odd blendshapes"))?;
        Ok((all.len() >= 52).then(|| (Blend::of(all), shape)))
    }

    /// Every one of `faces`, read at the same time on as many threads as there are cores (up to a few: the networks take
    /// tens of milliseconds a face, and the work is the same for each). A face that fails to read is `None`.
    pub fn read_all(&self, faces: &[Prepared]) -> Vec<Option<Blend>> {
        self.read_all_shaped(faces)
            .into_iter()
            .map(|read| read.map(|(blend, _)| blend))
            .collect()
    }

    /// [`Self::read_all`] with the shape of each face (see [`Self::read_shaped`]).
    pub fn read_all_shaped(&self, faces: &[Prepared]) -> Vec<Option<(Blend, [f32; SHAPE])>> {
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .clamp(1, MOST_THREADS);
        let mut out: Vec<Option<(Blend, [f32; SHAPE])>> = vec![None; faces.len()];
        let offline = crate::model::Offline::current();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads.min(faces.len()))
                .map(|first| {
                    scope.spawn(move || {
                        let _offline = offline.enter();
                        (first..faces.len())
                            .step_by(threads)
                            .map(|at| (at, self.read_shaped(&faces[at])))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            for handle in handles {
                for (at, read) in handle.join().unwrap_or_default() {
                    out[at] = read
                        .map_err(|error| {
                            tracing::warn!("a face expression could not be read: {error:#}")
                        })
                        .ok()
                        .flatten();
                }
            }
        });
        out
    }
}

/// A face cut out of a picture, ready for the networks: the square as 8-bit red, green, blue for each pixel, and where it was.
pub struct Prepared {
    pixels: Vec<u8>,
    crop: Crop,
}

/// The square of the picture the first network is given: its middle, its side, and how far it is turned (radians, the way
/// the line of the eyes tilts in the picture).
struct Crop {
    centre: (f32, f32),
    side: f32,
    turn: f32,
}

impl Crop {
    /// Where the point `(u, v)` of the square, each from 0 to `SIDE`, is in the picture.
    fn to_picture(&self, u: f32, v: f32) -> (f32, f32) {
        let (across, down) = (
            (u / SIDE as f32 - 0.5) * self.side,
            (v / SIDE as f32 - 0.5) * self.side,
        );
        let (sin, cos) = self.turn.sin_cos();
        (
            self.centre.0 + across * cos - down * sin,
            self.centre.1 + across * sin + down * cos,
        )
    }

    /// The square cut out of `picture`, turned level and made `SIDE` pixels on a side, as the network reads it: red, green and
    /// blue for each pixel. What lies outside the picture is the nearest edge.
    fn pixels(&self, picture: &Rgb) -> Vec<u8> {
        let mut out = Vec::with_capacity(SIDE * SIDE * 3);
        for v in 0..SIDE {
            for u in 0..SIDE {
                let (x, y) = self.to_picture(u as f32 + 0.5, v as f32 + 0.5);
                let (x, y) = (
                    (x - 0.5).clamp(0.0, (picture.width - 1) as f32),
                    (y - 0.5).clamp(0.0, (picture.height - 1) as f32),
                );
                let (x0, y0) = (x.floor() as usize, y.floor() as usize);
                let (x1, y1) = (
                    (x0 + 1).min(picture.width - 1),
                    (y0 + 1).min(picture.height - 1),
                );
                let (tx, ty) = (x.fract(), y.fract());
                for channel in 0..3 {
                    let at = |px: usize, py: usize| {
                        f32::from(picture.data[(py * picture.width + px) * 3 + channel])
                    };
                    let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
                    let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
                    out.push((top * (1.0 - ty) + bottom * ty).round() as u8);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coefficients_that_are_kept_are_picked_from_the_fifty_two_and_averaged_for_both_sides() {
        let mut all = vec![0.0f32; 52];
        all[44] = 0.8;
        all[45] = 0.6;
        all[25] = 0.333;
        all[3] = 1.4;
        all[21] = 0.5;
        let blend = Blend::of(&all);
        assert_eq!((blend.smile, blend.jaw_open), (0.7, 0.33));
        // A coefficient is held between 0 and 1.
        assert_eq!(
            (blend.brow_inner, blend.eye_wide, blend.frown),
            (1.0, 0.25, 0.0)
        );
        let text = serde_json::to_string(&blend).unwrap();
        assert_eq!(text, "[0.7,0.33,1.0,0.0,0.25,0.0,0.0]");
        assert_eq!(serde_json::from_str::<Blend>(&text).unwrap(), blend);
    }

    #[test]
    fn points_of_the_square_are_found_in_the_picture_turned_about_its_middle() {
        let flat = Crop {
            centre: (100.0, 50.0),
            side: 128.0,
            turn: 0.0,
        };
        assert_eq!(flat.to_picture(128.0, 128.0), (100.0, 50.0));
        assert_eq!(flat.to_picture(0.0, 0.0), (36.0, -14.0));
        // Turned a quarter, the square's right is the picture's down.
        let turned = Crop {
            turn: std::f32::consts::FRAC_PI_2,
            ..flat
        };
        let (x, y) = turned.to_picture(256.0, 128.0);
        assert!(
            (x - 100.0).abs() < 1e-3 && (y - 114.0).abs() < 1e-3,
            "{x} {y}"
        );
    }

    #[test]
    fn the_crop_is_read_from_the_picture_as_bytes_with_the_edge_held() {
        let data: Vec<u8> = (0..64 * 64)
            .flat_map(|at| [(at % 64) as u8 * 4, 0, 255])
            .collect();
        let picture = Rgb {
            width: 64,
            height: 64,
            data: &data,
        };
        let crop = Crop {
            centre: (32.0, 32.0),
            side: 64.0,
            turn: 0.0,
        };
        let pixels = crop.pixels(&picture);
        assert_eq!(pixels.len(), SIDE * SIDE * 3);
        // Blue is full everywhere and green nothing; red grows to the right.
        assert!(pixels.chunks(3).all(|rgb| rgb[1] == 0 && rgb[2] == 255));
        assert!(pixels[0] < 12 && pixels[(SIDE - 1) * 3] > 230);
        // A crop partly off the picture holds its edge instead of failing.
        let off = Crop {
            centre: (0.0, 0.0),
            side: 64.0,
            turn: 0.3,
        };
        assert_eq!(off.pixels(&picture).len(), SIDE * SIDE * 3);
    }

    #[test]
    fn the_two_networks_start_and_a_flat_grey_picture_has_no_face_or_only_a_weak_one() {
        let blender = Blender::new().unwrap();
        let data = vec![110u8; 200 * 200 * 3];
        let picture = Rgb {
            width: 200,
            height: 200,
            data: &data,
        };
        let face = Detection {
            x: 50.0,
            y: 50.0,
            width: 100.0,
            height: 100.0,
            score: 1.0,
            mouth: [(0.0, 0.0); 2],
            look: None,
        };
        // Whatever it makes of a flat picture, it answers with numbers in range and does not fail, one face or several.
        let prepared = Blender::prepare(&picture, &face, None);
        let all: Vec<Option<Blend>> =
            blender.read_all(&[prepared, Blender::prepare(&picture, &face, None)]);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], all[1]);
        if let Some(blend) = all[0] {
            let numbers: [f32; 7] = blend.into();
            assert!(numbers.iter().all(|value| (0.0..=1.0).contains(value)));
        }
    }
}
