//! The face finder that is part of macOS: Apple's Vision framework, asked from Rust.
//!
//! Vision finds the faces of a small picture in a few milliseconds on the Mac's own chips, and answers with a box for each
//! and the outline of the lips, whose two ends are the corners of the mouth. Nothing ships for it: it is a system
//! framework. [`super::faces`] puts it first and keeps the model that ships with the engine as the fallback.

use std::ptr::NonNull;

use anyhow::{anyhow, Result};
use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_core_foundation::{CFRetained, CGSize};
use objc2_core_video::{
    kCVPixelFormatType_32BGRA, kCVReturnSuccess, CVPixelBuffer, CVPixelBufferCreate,
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSDictionary};
use objc2_vision::{
    VNDetectFaceLandmarksRequest, VNFaceLandmarkRegion2D, VNImageRequestHandler,
    VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use super::faces::{Detection, Text};
use super::frames::Rgb;
use super::look::{Landmarks, Look};

/// Vision's boxes cover the face from brow to chin and are square; the face model's, which the planner was tuned on, cover the head
/// and are taller. These bring one to the other, so that the planner (which places the title and captions below a face's bottom edge,
/// and refuses a face that is too small to show) sees what it did: the middle values of 2,000 pairs of the same faces, in podcasts
/// and gaming videos, small faces and large, put the model's box at 1.2 to 1.45 times Vision's height and 0.9 to 1.05 times its width.
const BOX_HEIGHT: f32 = 1.25;
const BOX_WIDTH: f32 = 0.95;
/// Vision's lips run wider than the model's mouth corners; the mouth is measured as the model does.
const MOUTH_WIDTH: f32 = 0.87;

pub struct Finder {
    request: Retained<VNDetectFaceLandmarksRequest>,
    text: Retained<VNRecognizeTextRequest>,
    title: Retained<VNRecognizeTextRequest>,
}

/// A line that Vision reads with less confidence than this is not text (a pattern in the picture, a face).
const TEXT_CONFIDENCE: f32 = 0.5;
/// A line of text is at least this many times wider than it is tall.
const LEAST_WIDE: f32 = 1.5;

impl Finder {
    pub fn new() -> Result<Self> {
        let text = VNRecognizeTextRequest::new();
        // Fast, and with no spelling correction: only where words are on the picture matters, not what they say.
        text.setRecognitionLevel(VNRequestTextRecognitionLevel::Fast);
        text.setUsesLanguageCorrection(false);
        // Accurate, which the quick read is not good enough for: it misses letters as tall as a sixth of the picture.
        let title = VNRecognizeTextRequest::new();
        title.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        title.setUsesLanguageCorrection(false);
        Ok(Self {
            request: unsafe { VNDetectFaceLandmarksRequest::new() },
            text,
            title,
        })
    }

    /// Every line of text in `picture` that Vision reads with some confidence.
    pub fn texts(&self, picture: &Rgb) -> Result<Vec<Text>> {
        read(&self.text, picture)
    }

    /// [`Self::texts`] read slowly and well, for the very large letters of a title card.
    pub fn titles(&self, picture: &Rgb) -> Result<Vec<Text>> {
        read(&self.title, picture)
    }
}

fn read(reader: &Retained<VNRecognizeTextRequest>, picture: &Rgb) -> Result<Vec<Text>> {
    let buffer = pixel_buffer(picture)?;
    autoreleasepool(|_| {
        let handler = unsafe {
            VNImageRequestHandler::initWithCVPixelBuffer_options(
                VNImageRequestHandler::alloc(),
                &buffer,
                &NSDictionary::new(),
            )
        };
        let request: Retained<VNRequest> = Retained::into_super(Retained::into_super(reader.clone()));
        handler
            .performRequests_error(&NSArray::from_retained_slice(&[request]))
            .map_err(|error| anyhow!("Vision could not read the picture: {error:?}"))?;
        let mut found = Vec::new();
        let results = reader.results();
        let lines = results
            .iter()
            .flat_map(|all| (0..all.count()).map(|at| all.objectAtIndex(at)));
        for line in lines {
            let Some(best) = line.topCandidates(1).firstObject() else {
                continue;
            };
            if best.confidence() < TEXT_CONFIDENCE {
                continue;
            }
            let words = best.string().to_string().split_whitespace().count();
            let at = unsafe { line.boundingBox() };
            let text = Text {
                x: at.origin.x as f32 * picture.width as f32,
                y: (1.0 - at.origin.y as f32 - at.size.height as f32) * picture.height as f32,
                width: at.size.width as f32 * picture.width as f32,
                height: at.size.height as f32 * picture.height as f32,
                words,
            };
            // Lines of burned-in text run across: a tall narrow "line" is a face or a body that Vision took for a letter.
            if text.width >= LEAST_WIDE * text.height {
                found.push(text);
            }
        }
        Ok(found)
    })
}

impl Finder {

    /// Every face in `picture` that Vision gives at least `least_score`.
    pub fn detect(&self, picture: &Rgb, least_score: f32) -> Result<Vec<Detection>> {
        let buffer = pixel_buffer(picture)?;
        autoreleasepool(|_| {
            let handler = unsafe {
                VNImageRequestHandler::initWithCVPixelBuffer_options(
                    VNImageRequestHandler::alloc(),
                    &buffer,
                    &NSDictionary::new(),
                )
            };
            let request: Retained<VNRequest> =
                Retained::into_super(Retained::into_super(self.request.clone()));
            handler
                .performRequests_error(&NSArray::from_retained_slice(&[request]))
                .map_err(|error| anyhow!("Vision could not look at the picture: {error:?}"))?;
            let size = CGSize::new(picture.width as f64, picture.height as f64);
            let mut found = Vec::new();
            let results = unsafe { self.request.results() };
            let faces = results
                .iter()
                .flat_map(|all| (0..all.count()).map(|at| all.objectAtIndex(at)));
            for face in faces {
                let score = unsafe { face.confidence() };
                if score < least_score {
                    continue;
                }
                let at = unsafe { face.boundingBox() };
                let Some(landmarks) = (unsafe { face.landmarks() }) else {
                    continue;
                };
                let region = |region: Option<Retained<VNFaceLandmarkRegion2D>>| {
                    region
                        .map(|region| points_of(&region, size, picture.height as f32))
                        .unwrap_or_default()
                };
                let outer_lips = region(unsafe { landmarks.outerLips() });
                if outer_lips.is_empty() {
                    continue;
                }
                let marks = Landmarks {
                    left_eye: region(unsafe { landmarks.leftEye() }),
                    right_eye: region(unsafe { landmarks.rightEye() }),
                    left_brow: region(unsafe { landmarks.leftEyebrow() }),
                    right_brow: region(unsafe { landmarks.rightEyebrow() }),
                    inner_lips: region(unsafe { landmarks.innerLips() }),
                    nose: region(unsafe { landmarks.nose() }),
                    outer_lips,
                };
                let Some(mouth) = mouth_corners(&marks.outer_lips) else {
                    continue;
                };
                found.push(face_box(
                    (
                        at.origin.x as f32 * picture.width as f32,
                        (1.0 - at.origin.y as f32 - at.size.height as f32) * picture.height as f32,
                        at.size.width as f32 * picture.width as f32,
                        at.size.height as f32 * picture.height as f32,
                    ),
                    score,
                    mouth,
                    Look::of(&marks),
                ));
            }
            Ok(found)
        })
    }
}

/// The picture as the pixel buffer Vision reads: blue, green, red and an unused byte for each pixel.
fn pixel_buffer(picture: &Rgb) -> Result<CFRetained<CVPixelBuffer>> {
    let mut made: *mut CVPixelBuffer = std::ptr::null_mut();
    let status = unsafe {
        CVPixelBufferCreate(
            None,
            picture.width,
            picture.height,
            kCVPixelFormatType_32BGRA,
            None,
            NonNull::from(&mut made),
        )
    };
    let Some(made) = NonNull::new(made).filter(|_| status == kCVReturnSuccess) else {
        return Err(anyhow!("a picture for Vision could not be made ({status})"));
    };
    let buffer = unsafe { CFRetained::from_raw(made) };
    let flags = CVPixelBufferLockFlags::empty();
    if unsafe { CVPixelBufferLockBaseAddress(&buffer, flags) } != kCVReturnSuccess {
        return Err(anyhow!("a picture for Vision could not be filled"));
    }
    let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
    let row = CVPixelBufferGetBytesPerRow(&buffer);
    for y in 0..picture.height {
        // SAFETY: the buffer is locked, `row` bytes long for each of `height` rows, and the picture has `width` pixels in a row.
        let out = unsafe { std::slice::from_raw_parts_mut(base.add(y * row), picture.width * 4) };
        let from = &picture.data[y * picture.width * 3..(y + 1) * picture.width * 3];
        for (to, rgb) in out.chunks_exact_mut(4).zip(from.chunks_exact(3)) {
            to.copy_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
        }
    }
    unsafe { CVPixelBufferUnlockBaseAddress(&buffer, flags) };
    Ok(buffer)
}

/// The two ends of the lips, left and right: the corners of the mouth, brought in to the width the model gives.
fn mouth_corners(lips: &[(f32, f32)]) -> Option<[(f32, f32); 2]> {
    let left = lips.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let right = lips.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let (middle_x, middle_y) = ((left.0 + right.0) / 2.0, (left.1 + right.1) / 2.0);
    let narrower = |corner: &(f32, f32)| {
        (
            middle_x + (corner.0 - middle_x) * MOUTH_WIDTH,
            middle_y + (corner.1 - middle_y) * MOUTH_WIDTH,
        )
    };
    Some([narrower(right), narrower(left)])
}

/// A face as the planner knows it, from Vision's box (`x`, `y` of the top left corner, `width`, `height`): the same middle, the
/// size the planner expects.
fn face_box(
    (x, y, width, height): (f32, f32, f32, f32),
    score: f32,
    mouth: [(f32, f32); 2],
    look: Option<Look>,
) -> Detection {
    let (centre_x, centre_y) = (x + width / 2.0, y + height / 2.0);
    let (width, height) = (width * BOX_WIDTH, height * BOX_HEIGHT);
    Detection {
        x: centre_x - width / 2.0,
        y: centre_y - height / 2.0,
        width,
        height,
        score,
        mouth,
        look,
    }
}

/// The points of a landmark region in pixels of the picture, y growing downwards.
fn points_of(region: &VNFaceLandmarkRegion2D, size: CGSize, height: f32) -> Vec<(f32, f32)> {
    let points = unsafe { region.pointsInImageOfSize(size) };
    (0..unsafe { region.pointCount() })
        .map(|index| {
            let point = unsafe { *points.as_ptr().add(index) };
            (point.x as f32, height - point.y as f32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corners_of_the_mouth_are_the_ends_of_the_lips_a_little_closer_in() {
        let lips = [(10.0, 20.0), (14.0, 18.0), (18.0, 20.0), (14.0, 23.0)];
        let [right, left] = mouth_corners(&lips).unwrap();
        assert!(
            (right.0 - (14.0 + 4.0 * MOUTH_WIDTH)).abs() < 1e-4 && (right.1 - 20.0).abs() < 1e-4
        );
        assert!((left.0 - (14.0 - 4.0 * MOUTH_WIDTH)).abs() < 1e-4);
        assert_eq!(mouth_corners(&[]), None);
    }

    #[test]
    fn a_box_of_vision_becomes_the_taller_box_the_planner_expects_about_the_same_middle() {
        let face = face_box((100.0, 100.0, 100.0, 100.0), 0.9, [(0.0, 0.0); 2], None);
        assert!((face.width - 100.0 * BOX_WIDTH).abs() < 1e-4);
        assert!((face.height - 100.0 * BOX_HEIGHT).abs() < 1e-4);
        assert!((face.x + face.width / 2.0 - 150.0).abs() < 1e-4);
        assert!((face.y + face.height / 2.0 - 150.0).abs() < 1e-4);
    }

    #[test]
    fn vision_starts_and_finds_no_face_in_an_empty_picture() {
        let data = vec![90u8; 320 * 180 * 3];
        let picture = Rgb {
            width: 320,
            height: 180,
            data: &data,
        };
        assert!(Finder::new()
            .unwrap()
            .detect(&picture, 0.5)
            .unwrap()
            .is_empty());
    }
}
