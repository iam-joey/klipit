//! What a face's outline says about its expression: how far the mouth is open and how wide, whether its corners are lifted,
//! how high the eyebrows sit, how wide the eyes are, and where the head points.
//!
//! The numbers come from the landmarks Apple's Vision framework gives for each face (the same request that finds the faces,
//! so they cost nothing more to get) and are saved with the scan. Every length is in units of the distance between the
//! two eyes, so that it does not depend on how near the camera the face is. Whether a number is a smile or only that
//! person's usual mouth is decided later, against the rest of the clip ([`crate::moments::clip`]).

use serde::{Deserialize, Serialize};

pub type Point = (f32, f32);

/// The landmark regions of one face, in pixels of the picture, with y growing downwards.
#[derive(Debug, Clone, Default)]
pub struct Landmarks {
    pub left_eye: Vec<Point>,
    pub right_eye: Vec<Point>,
    pub left_brow: Vec<Point>,
    pub right_brow: Vec<Point>,
    pub outer_lips: Vec<Point>,
    pub inner_lips: Vec<Point>,
    pub nose: Vec<Point>,
}

/// The expression numbers of one face at one look. Saved as a list of numbers, in the order of the fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f32; 8]", into = "[f32; 8]")]
pub struct Look {
    /// How far apart the lips are inside the mouth.
    pub open: f32,
    /// How wide the mouth is.
    pub wide: f32,
    /// How far the corners of the mouth sit above the middle of the lips: up in a smile, down in a frown.
    pub lift: f32,
    /// How far the eyebrows sit above the eyes.
    pub brow: f32,
    /// How open the eyes are: their height against their width.
    pub eyes: f32,
    /// Where the head points: how far the line of the eyes is tilted (radians), how far the nose sits to one side of the middle of
    /// the eyes and how far below it, both in units of the distance between the eyes. Vision's own head angles are only
    /// whole steps, so the head's movement is read from these.
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl From<[f32; 8]> for Look {
    fn from([open, wide, lift, brow, eyes, roll, yaw, pitch]: [f32; 8]) -> Self {
        Self {
            open,
            wide,
            lift,
            brow,
            eyes,
            roll,
            yaw,
            pitch,
        }
    }
}

impl From<Look> for [f32; 8] {
    fn from(look: Look) -> Self {
        [
            look.open, look.wide, look.lift, look.brow, look.eyes, look.roll, look.yaw, look.pitch,
        ]
    }
}

/// A number kept to three places, so that a saved scan stays small.
fn round(value: f32) -> f32 {
    (value * 1000.0).round() / 1000.0
}

impl Look {
    /// The expression numbers of a face, or `None` when a part of it was not found or the eyes are not apart.
    pub fn of(marks: &Landmarks) -> Option<Self> {
        let (mut left, mut right) = (centre(&marks.left_eye)?, centre(&marks.right_eye)?);
        if left.0 > right.0 {
            std::mem::swap(&mut left, &mut right);
        }
        let nose = centre(&marks.nose)?;
        let apart = distance(left, right);
        if apart < 1.0 {
            return None;
        }
        let ((outer_left, outer_right), (_, mouth_top, _, mouth_bottom)) =
            (ends(&marks.outer_lips)?, bounds(&marks.outer_lips)?);
        let (_, inner_top, _, inner_bottom) = bounds(&marks.inner_lips)?;
        let corners_y = (outer_left.1 + outer_right.1) / 2.0;
        let eye_shape = |eye: &[Point]| -> Option<f32> {
            let (x0, y0, x1, y1) = bounds(eye)?;
            Some((y1 - y0) / (x1 - x0).max(1.0))
        };
        let brow_above =
            |brow: &[Point], eye: Point| -> Option<f32> { Some(eye.1 - centre(brow)?.1) };
        Some(Self {
            open: round((inner_bottom - inner_top) / apart),
            wide: round((outer_right.0 - outer_left.0) / apart),
            lift: round(((mouth_top + mouth_bottom) / 2.0 - corners_y) / apart),
            brow: round(
                (brow_above(&marks.left_brow, left)? + brow_above(&marks.right_brow, right)?)
                    / 2.0
                    / apart,
            ),
            eyes: round((eye_shape(&marks.left_eye)? + eye_shape(&marks.right_eye)?) / 2.0),
            roll: round((right.1 - left.1).atan2(right.0 - left.0)),
            yaw: round((nose.0 - (left.0 + right.0) / 2.0) / apart),
            pitch: round((nose.1 - (left.1 + right.1) / 2.0) / apart),
        })
    }
}

fn centre(points: &[Point]) -> Option<Point> {
    if points.is_empty() {
        return None;
    }
    let count = points.len() as f32;
    Some((
        points.iter().map(|p| p.0).sum::<f32>() / count,
        points.iter().map(|p| p.1).sum::<f32>() / count,
    ))
}

fn distance(a: Point, b: Point) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// The left, top, right and bottom of the points.
fn bounds(points: &[Point]) -> Option<(f32, f32, f32, f32)> {
    let first = points.first()?;
    Some(points.iter().fold(
        (first.0, first.1, first.0, first.1),
        |(x0, y0, x1, y1), p| (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1)),
    ))
}

/// The points furthest left and right.
fn ends(points: &[Point]) -> Option<(Point, Point)> {
    let left = points.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let right = points.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((*left, *right))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face 100 pixels between the eyes: eyes 20 wide and 8 high, brows 40 above them, a mouth `wide` wide whose lips are
    /// `open` apart inside and whose corners are `lift` above the middle of the lips.
    pub fn face(open: f32, wide: f32, lift: f32, brow: f32) -> Landmarks {
        let eye = |x: f32| vec![(x - 10.0, 100.0), (x, 96.0), (x + 10.0, 100.0), (x, 104.0)];
        let brow_at = |x: f32| vec![(x - 10.0, 100.0 - brow), (x + 10.0, 100.0 - brow)];
        let middle = 250.0;
        Landmarks {
            left_eye: eye(0.0),
            right_eye: eye(100.0),
            left_brow: brow_at(0.0),
            right_brow: brow_at(100.0),
            // The corners are `lift` above the middle of the lips; the lips reach 10 above and below the middle of the opening.
            outer_lips: vec![
                (50.0 - wide / 2.0, middle - lift),
                (50.0 + wide / 2.0, middle - lift),
                (50.0, middle - 10.0),
                (50.0, middle + 10.0),
            ],
            inner_lips: vec![(40.0, middle - open / 2.0), (60.0, middle + open / 2.0)],
            nose: vec![(50.0, 180.0), (50.0, 200.0)],
        }
    }

    #[test]
    fn lengths_are_in_units_of_the_distance_between_the_eyes() {
        let look = Look::of(&face(20.0, 60.0, 5.0, 40.0)).unwrap();
        assert!((look.open - 0.2).abs() < 1e-3);
        assert!((look.wide - 0.6).abs() < 1e-3);
        assert!((look.lift - 0.05).abs() < 1e-3);
        assert!((look.brow - 0.4).abs() < 1e-3);
        assert!((look.eyes - 0.4).abs() < 1e-3);
        assert_eq!((look.roll, look.yaw), (0.0, 0.0));
        assert!((look.pitch - 0.9).abs() < 1e-3);
    }

    #[test]
    fn a_tilted_head_and_a_turned_nose_show_in_the_head_numbers() {
        let mut marks = face(20.0, 60.0, 5.0, 40.0);
        marks.right_eye.iter_mut().for_each(|p| p.1 += 10.0);
        marks.nose = vec![(70.0, 190.0)];
        let look = Look::of(&marks).unwrap();
        assert!((look.roll - (10.0f32).atan2(100.0)).abs() < 1e-3);
        assert!((look.yaw - 0.2).abs() < 1e-2);
        // The eyes may come in either order.
        std::mem::swap(&mut marks.left_eye, &mut marks.right_eye);
        assert_eq!(Look::of(&marks).unwrap(), look);
    }

    #[test]
    fn a_face_twice_the_size_gives_the_same_numbers() {
        let big =
            |points: &mut Vec<Point>| points.iter_mut().for_each(|p| *p = (p.0 * 2.0, p.1 * 2.0));
        let mut marks = face(20.0, 60.0, 5.0, 40.0);
        let small = Look::of(&marks).unwrap();
        for part in [
            &mut marks.left_eye,
            &mut marks.right_eye,
            &mut marks.left_brow,
            &mut marks.right_brow,
            &mut marks.outer_lips,
            &mut marks.inner_lips,
            &mut marks.nose,
        ] {
            big(part);
        }
        assert_eq!(Look::of(&marks).unwrap(), small);
    }

    #[test]
    fn a_face_with_a_part_missing_or_eyes_on_one_point_has_no_numbers() {
        let mut marks = face(20.0, 60.0, 5.0, 40.0);
        marks.inner_lips.clear();
        assert_eq!(Look::of(&marks), None);
        let mut marks = face(20.0, 60.0, 5.0, 40.0);
        marks.right_eye = marks.left_eye.clone();
        assert_eq!(Look::of(&marks), None);
    }

    #[test]
    fn a_look_is_saved_as_a_short_list_and_read_back() {
        let look = Look::of(&face(20.0, 60.0, 5.0, 40.0)).unwrap();
        let text = serde_json::to_string(&look).unwrap();
        assert_eq!(text, "[0.2,0.6,0.05,0.4,0.4,0.0,0.0,0.9]");
        assert_eq!(serde_json::from_str::<Look>(&text).unwrap(), look);
    }
}
