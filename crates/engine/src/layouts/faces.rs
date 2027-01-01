//! The face finders. [`Faces`] asks Apple's Vision framework ([`super::vision`]), which does a picture in a few milliseconds
//! on the Mac's own chips, and keeps [`Detector`] for what Vision misses and as the way out when Vision cannot be used: on a system
//! with no Vision, or when `CLIPKIT_VISION=onnx` says so ([`crate::vision`]), it is the only one asked, and it needs nothing fetched.
//!
//! [`Detector`] is the YuNet face model, run in Rust. The model ships inside the engine. It is read once and run with tract, a
//! pure-Rust runtime, so there is no library to install or sign. It sees the picture scaled to fit a 640 x 640 square, and
//! answers with boxes and five points (both eyes, the nose, both corners of the mouth) for every face.

use std::cell::OnceCell;
use std::sync::Arc;

use anyhow::Result;
use tract_onnx::prelude::*;

use super::blend::Blender;
use super::frames::Rgb;
use super::look::Look;
use super::settings::{FaceFinder, Scan};
use crate::problem::{Code, Problem};

const MODEL: &[u8] = include_bytes!("../../../../models/yunet.onnx");
/// The side of the square the model is given.
const SIDE: usize = 640;
const STRIDES: [usize; 3] = [8, 16, 32];

/// A face found in a picture, in the picture's own pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub score: f32,
    /// The right and the left corner of the mouth.
    pub mouth: [(f32, f32); 2],
    /// What the face's outline says about its expression; only Vision's landmarks give it.
    pub look: Option<Look>,
}

impl Detection {
    fn overlap(&self, other: &Self) -> f32 {
        let wide = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let high = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        if wide <= 0.0 || high <= 0.0 {
            return 0.0;
        }
        let both = wide * high;
        both / (self.width * self.height + other.width * other.height - both)
    }
}

/// A line of text seen in a picture, in the picture's own pixels, and how many words it has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Text {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub words: usize,
}

pub struct Detector {
    model: Arc<TypedRunnableModel>,
}

impl Detector {
    pub fn new() -> Result<Self> {
        let started = || -> TractResult<_> {
            tract_onnx::onnx()
                .model_for_read(&mut &MODEL[..])?
                .with_input_fact(0, f32::fact([1, 3, SIDE, SIDE]).into())?
                .into_optimized()?
                .into_runnable()
        };
        let model = started().map_err(|error| {
            Problem::new(Code::Unexpected, "The face finder could not start.")
                .detail(format!("{error:#}"))
        })?;
        Ok(Self { model })
    }

    /// Every face in `picture` that the model gives at least `least_score`, with faces that overlap
    /// by more than `overlap` counted once.
    pub fn detect(&self, picture: &Rgb, least_score: f32, overlap: f32) -> Result<Vec<Detection>> {
        let scale = SIDE as f32 / picture.width.max(picture.height) as f32;
        let (width, height) = (
            ((picture.width as f32 * scale).round() as usize).clamp(1, SIDE),
            ((picture.height as f32 * scale).round() as usize).clamp(1, SIDE),
        );
        let small: std::borrow::Cow<[u8]> = if (width, height) == (picture.width, picture.height) {
            picture.data.into()
        } else {
            picture.scaled(width, height).into()
        };
        // The model reads blue, green, red, as 0 to 255, in a square the picture does not fill.
        let mut input = vec![0f32; 3 * SIDE * SIDE];
        for y in 0..height {
            for x in 0..width {
                for channel in 0..3 {
                    input[channel * SIDE * SIDE + y * SIDE + x] =
                        f32::from(small[(y * width + x) * 3 + 2 - channel]);
                }
            }
        }
        let tensor = Tensor::from_shape(&[1, 3, SIDE, SIDE], &input)?;
        let outputs = self.model.run(tvec!(tensor.into()))?;
        let heads: Vec<Vec<f32>> = (0..12)
            .map(|index| {
                Ok(outputs[index]
                    .to_plain_array_view::<f32>()?
                    .iter()
                    .copied()
                    .collect())
            })
            .collect::<Result<_>>()?;
        let mut found = decode(&heads, least_score);
        for face in &mut found {
            face.x /= scale;
            face.y /= scale;
            face.width /= scale;
            face.height /= scale;
            for corner in &mut face.mouth {
                *corner = (corner.0 / scale, corner.1 / scale);
            }
        }
        Ok(suppress(found, overlap))
    }
}

/// Finds the faces of the pictures of one scan.
pub struct Faces {
    #[cfg(target_os = "macos")]
    vision: Option<super::vision::Finder>,
    /// The model: read the first time it is needed, which may be never.
    yunet: OnceCell<Detector>,
    /// The face expression networks, read the first time they are needed; `None` when they could not start, and then the
    /// expression is read from the outline of the face alone.
    blender: OnceCell<Option<Blender>>,
}

impl Faces {
    pub fn new(finder: FaceFinder) -> Self {
        #[cfg(target_os = "macos")]
        let vision = (finder == FaceFinder::Vision && crate::vision::backend() == crate::vision::Backend::Vision)
            .then(super::vision::Finder::new)
            .and_then(|started| {
                started
                    .map_err(|error| tracing::warn!("Vision could not start: {error:#}"))
                    .ok()
            });
        #[cfg(not(target_os = "macos"))]
        let _ = finder;
        Self {
            #[cfg(target_os = "macos")]
            vision,
            yunet: OnceCell::new(),
            blender: OnceCell::new(),
        }
    }

    /// The expression networks, when they work (`None` when they could not start, and then the expression is read from the
    /// outline of the face alone).
    pub fn blender(&self) -> Option<&Blender> {
        self.blender
            .get_or_init(|| {
                Blender::new()
                    .map_err(|error| {
                        tracing::warn!("{error:#}; expressions come from the outline of the face")
                    })
                    .ok()
            })
            .as_ref()
    }

    /// Every face in `picture`. Vision is asked first; the model is asked when Vision finds none and `look_harder` (a face was
    /// there a moment ago, or this is where the look begins: Vision does not see a face turned away or looking down, which the
    /// model does) and when Vision does not work at all, for the rest of the scan.
    pub fn detect(
        &mut self,
        picture: &Rgb,
        rules: &Scan,
        look_harder: bool,
    ) -> Result<Vec<Detection>> {
        #[cfg(target_os = "macos")]
        if let Some(vision) = &self.vision {
            match vision.detect(picture, rules.face_score) {
                Ok(found) if !found.is_empty() || !look_harder => {
                    return Ok(suppress(found, rules.face_overlap))
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!("Vision failed, the face model is used instead: {error:#}");
                    self.vision = None;
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = look_harder;
        self.yunet()?
            .detect(picture, rules.face_score, rules.face_overlap)
    }

    /// The lines of text in `picture`, in its pixels, when Vision can read them; `None` when it cannot (no Vision, or it failed).
    pub fn texts(&self, picture: &Rgb) -> Option<Vec<Text>> {
        #[cfg(target_os = "macos")]
        if let Some(vision) = &self.vision {
            return vision
                .texts(picture)
                .map_err(|error| tracing::warn!("Vision could not read text: {error:#}"))
                .ok();
        }
        let _ = picture;
        None
    }

    /// The very large lines of text in `picture`, as [`Self::texts`] but read slowly and well.
    pub fn titles(&self, picture: &Rgb) -> Option<Vec<Text>> {
        #[cfg(target_os = "macos")]
        if let Some(vision) = &self.vision {
            return vision
                .titles(picture)
                .map_err(|error| tracing::warn!("Vision could not read titles: {error:#}"))
                .ok();
        }
        let _ = picture;
        None
    }

    /// Whether Vision is what looks for faces (and not only the model).
    pub fn uses_vision(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.vision.is_some();
        #[cfg(not(target_os = "macos"))]
        false
    }

    fn yunet(&self) -> Result<&Detector> {
        if self.yunet.get().is_none() {
            let _ = self.yunet.set(Detector::new()?);
        }
        Ok(self.yunet.get().expect("the model was just set"))
    }
}

/// Turns the model's twelve outputs (for each of three strides: how likely a
/// face is, how sure the box is, the box, the five points) into faces, in the
/// 640 x 640 square.
fn decode<H: AsRef<[f32]>>(heads: &[H], least_score: f32) -> Vec<Detection> {
    let mut found = Vec::new();
    for (level, &stride) in STRIDES.iter().enumerate() {
        let [face, sure, boxes, points] =
            [level, 3 + level, 6 + level, 9 + level].map(|index| heads[index].as_ref());
        let columns = SIDE / stride;
        for cell in 0..face.len() {
            let score = (face[cell].clamp(0.0, 1.0) * sure[cell].clamp(0.0, 1.0)).sqrt();
            if score < least_score {
                continue;
            }
            let (row, column) = ((cell / columns) as f32, (cell % columns) as f32);
            let stride = stride as f32;
            let at = &boxes[cell * 4..cell * 4 + 4];
            let (centre_x, centre_y) = ((column + at[0]) * stride, (row + at[1]) * stride);
            let (width, height) = (at[2].exp() * stride, at[3].exp() * stride);
            let point = |index: usize| {
                (
                    (points[cell * 10 + 2 * index] + column) * stride,
                    (points[cell * 10 + 2 * index + 1] + row) * stride,
                )
            };
            found.push(Detection {
                x: centre_x - width / 2.0,
                y: centre_y - height / 2.0,
                width,
                height,
                score,
                mouth: [point(3), point(4)],
                look: None,
            });
        }
    }
    found
}

/// Keeps the best of faces that overlap.
fn suppress(mut found: Vec<Detection>, overlap: f32) -> Vec<Detection> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Detection> = Vec::new();
    for face in found {
        if kept.iter().all(|better| better.overlap(&face) <= overlap) {
            kept.push(face);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heads_with_one_face(level: usize, cell: usize) -> Vec<Vec<f32>> {
        let sizes = [6400, 1600, 400];
        let mut heads: Vec<Vec<f32>> = (0..12)
            .map(|index| vec![0.0; sizes[index % 3] * [1, 1, 4, 10][index / 3]])
            .collect();
        heads[level][cell] = 0.9;
        heads[3 + level][cell] = 0.9;
        // Centre a quarter of a cell right and down of the cell's corner, twice the stride wide, a third as high again.
        heads[6 + level][cell * 4..cell * 4 + 4].copy_from_slice(&[
            0.25,
            0.25,
            2f32.ln(),
            3f32.ln(),
        ]);
        heads[9 + level][cell * 10 + 6..cell * 10 + 10].copy_from_slice(&[0.0, 1.0, 1.0, 1.0]);
        heads
    }

    #[test]
    fn a_cell_that_holds_a_face_becomes_a_box_with_its_mouth() {
        // Stride 16, cell 41 is row 1, column 1 of a 40-wide grid.
        let heads = heads_with_one_face(1, 41);
        let faces = decode(&heads, 0.6);
        assert_eq!(faces.len(), 1);
        let face = &faces[0];
        assert!((face.score - 0.9).abs() < 1e-6);
        // centre (1.25 * 16, 1.25 * 16) = (20, 20); size 32 x 48.
        assert!(
            (face.x - 4.0).abs() < 1e-3 && (face.y + 4.0).abs() < 1e-3,
            "{face:?}"
        );
        assert!((face.width - 32.0).abs() < 1e-3 && (face.height - 48.0).abs() < 1e-3);
        assert_eq!(face.mouth[0], (16.0, 32.0));
        assert_eq!(face.mouth[1], (32.0, 32.0));
    }

    #[test]
    fn faces_that_overlap_are_counted_once_and_the_better_one_stays() {
        let face = |x: f32, score: f32| Detection {
            x,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            score,
            mouth: [(0.0, 0.0); 2],
            look: None,
        };
        let kept = suppress(vec![face(1.0, 0.7), face(0.0, 0.9), face(50.0, 0.8)], 0.3);
        assert_eq!(
            kept.iter().map(|face| face.x).collect::<Vec<_>>(),
            [0.0, 50.0]
        );
    }

    #[test]
    fn the_model_starts_and_finds_no_face_in_an_empty_picture() {
        let detector = Detector::new().unwrap();
        let data = vec![90u8; 320 * 180 * 3];
        assert!(detector
            .detect(
                &Rgb {
                    width: 320,
                    height: 180,
                    data: &data
                },
                0.6,
                0.3
            )
            .unwrap()
            .is_empty());
    }
}
