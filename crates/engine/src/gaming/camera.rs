//! The streamer's camera, found once for the whole stream.
//!
//! The layouts already look for a camera in each clip (a rectangle that stays where it is while the game moves, with a face in it).
//! A stream's camera is the same all stream long, so it is looked for in several far-apart parts and the answer that most of them
//! agree on is kept. A clip whose own look finds nothing (a stretch where the streamer leans out of the frame) then still has its
//! camera, and a clip whose look found something odd (a face in the game) is held to the one the stream shows again and again.
//!
//! Shares of the picture are kept, not pixels, so the answer holds for any size of the same stream.

use std::path::Path;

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
    /// Which part of the stream says there is no camera at all, when most parts found none.
    pub none: bool,
    /// The streamer is cut out and laid over the game with no border round the camera (a green screen): there is no rectangle with
    /// edges to find, so the camera is the part of the picture round the face that is in the same place all stream long.
    #[serde(default)]
    pub cutout: bool,
}

/// The camera saved for the stream in `folder`: `None` when it has not been looked for, `Some` with `none` when the stream shows no
/// camera.
pub fn saved(folder: &Path) -> Option<StreamCamera> {
    paths::read_json(&folder.join(FILE))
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
        },
    }
}

/// A face as shares of the picture: its middle and its height.
pub type FaceShare = (f64, f64, f64);

/// The camera of a streamer who is cut out and laid over the game: a face that is in about the same place in most of the parts that
/// were looked at (`faces` has the faces seen in each part, as shares of the picture). The camera is the area round it: three times
/// the face's width, about two and a half times its height, with the face in the upper middle of it, kept inside the picture.
pub fn cutout_camera(faces: &[Vec<FaceShare>]) -> Option<Camera> {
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
    let (cx, cy, fh) = (mean(|v| v.0), mean(|v| v.1), mean(|v| v.2));
    // The area has the shape of the camera panel (1080 x 710, 1.52 : 1) so that nothing is cut off or stretched. The picture is 16:9, so
    // shares of its width are 9/16 of shares of its height at the same size.
    let height = (fh * 2.7).clamp(0.2, 0.7);
    let width = (height * 1.52 * 9.0 / 16.0).clamp(0.12, 0.5);
    let x = (cx - width / 2.0).clamp(0.0, 1.0 - width);
    let y = (cy - height * 0.36).clamp(0.0, 1.0 - height);
    Some(Camera {
        x,
        y,
        width,
        height,
    })
}

/// Looks for the camera in each of `windows` (seconds of the stream whose picture is downloaded) and keeps what they agree on.
pub fn find(
    folder: &Path,
    manifest: &Manifest,
    windows: &[(f64, f64)],
    settings: &Settings,
) -> Result<StreamCamera> {
    let mut faces = Faces::new(settings.scan.face_finder);
    let mut answers = Vec::new();
    let mut seen: Vec<Vec<FaceShare>> = Vec::new();
    for (index, &(from, to)) in windows.iter().enumerate() {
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
    if found.none {
        if let Some(camera) = cutout_camera(&seen) {
            found = StreamCamera {
                camera,
                votes: found.votes,
                probes: found.probes,
                none: false,
                cutout: true,
            };
        }
    }
    paths::write_atomic(&folder.join(FILE), &serde_json::to_string(&found)?)?;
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
        let camera = cutout_camera(&parts).unwrap();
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
        assert!(cutout_camera(&moving).is_none());
        assert!(cutout_camera(&[vec![(0.15, 0.82, 0.14)], vec![(0.15, 0.82, 0.14)]]).is_none());
        // Small faces (characters in the game, far away) are not a camera.
        assert!(cutout_camera(&[vec![(0.3, 0.3, 0.03); 6], vec![(0.3, 0.3, 0.03); 6]]).is_none());
    }

    #[test]
    fn overlap_is_the_share_of_the_smaller_inside_the_other() {
        assert!((overlap(&cam(0.0, 0.0, 0.2, 0.2), &cam(0.0, 0.0, 0.4, 0.4)) - 1.0).abs() < 1e-9);
        assert_eq!(
            overlap(&cam(0.0, 0.0, 0.2, 0.2), &cam(0.5, 0.5, 0.2, 0.2)),
            0.0
        );
    }
}
