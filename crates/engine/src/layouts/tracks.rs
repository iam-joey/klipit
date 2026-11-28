//! Face tracks: the faces seen in a camera shot, grouped into the people who
//! are there, and smoothed so that a crop made from one does not jitter.

use super::blend::Blend;
use super::frames::median;
use super::look::Look;
use super::scan::{Face, Scan};
use super::settings;

/// How much a jaw that opens counts against lips that part (see [`Person::motion`]).
const JAW_WEIGHT: f64 = 2.0;
/// Looks further apart than this (a face lost for a moment) are not compared.
const LONGEST_STEP: f64 = 0.3;
/// How much a talking mouth's own pixels count against the lips: they move with the head as well.
const MOUTH_WEIGHT: f64 = 0.25;

/// One person in a shot.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    /// Where the face was at each look, smoothed: time, centre x, centre y, width, height, in source pixels.
    pub track: Vec<Point>,
    /// Where the face was at each look, as found, not smoothed (smoothing lags a head that turns quickly).
    pub raw: Vec<Point>,
    /// How much the mouth moved at each look it was seen at.
    pub mouth: Vec<(f64, f32)>,
    /// Where the face was at each look (as found, not smoothed), what its outline said about its expression, and how the
    /// expression networks read it (at the looks they were asked at).
    pub looks: Vec<(Point, Look, Option<Blend>)>,
    /// The share of the shot's looks the person was in.
    pub share: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub t: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Point {
    /// The face as a box, in source pixels.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        (
            self.x - self.width / 2.0,
            self.y - self.height / 2.0,
            self.width,
            self.height,
        )
    }
}

impl Person {
    /// The face at its usual place over `from` to `to`: the middle of where it was. `None` if never seen there.
    pub fn usual(&self, from: f64, to: f64) -> Option<Point> {
        let inside: Vec<&Point> = self
            .track
            .iter()
            .filter(|point| point.t >= from && point.t < to)
            .collect();
        if inside.is_empty() {
            return None;
        }
        Some(middle(from, &inside))
    }

    /// The mouth movement around `from` to `to`, averaged over the looks in it; `None` when there were none.
    pub fn mouth_between(&self, from: f64, to: f64) -> Option<f64> {
        let seen: Vec<f64> = self
            .mouth
            .iter()
            .filter(|(t, _)| *t >= from && *t <= to)
            .map(|(_, moved)| f64::from(*moved))
            .collect();
        (!seen.is_empty()).then(|| seen.iter().sum::<f64>() / seen.len() as f64)
    }

    /// How much this person's mouth moved around `from` to `to`, from the lips and the jaw when they were read, with the change of the
    /// mouth's pixels added in small part; 0 when nothing was seen there.
    pub fn motion(&self, from: f64, to: f64) -> f64 {
        let mut moved = Vec::new();
        for pair in self.looks.windows(2) {
            let ((before, old, old_blend), (after, new, new_blend)) = (
                (pair[0].0.t, pair[0].1, pair[0].2),
                (pair[1].0.t, pair[1].1, pair[1].2),
            );
            if after < from || after > to || after - before > LONGEST_STEP {
                continue;
            }
            let jaw = old_blend
                .zip(new_blend)
                .map_or(0.0, |(old, new)| f64::from((new.jaw_open - old.jaw_open).abs()));
            moved.push(f64::from((new.open - old.open).abs()) + JAW_WEIGHT * jaw);
        }
        let lips = if moved.is_empty() {
            0.0
        } else {
            moved.iter().sum::<f64>() / moved.len() as f64
        };
        lips + MOUTH_WEIGHT * self.mouth_between(from, to).unwrap_or(0.0)
    }
}

/// The people in the shot that runs from `from` to `to`, left to right.
pub fn people(scan: &Scan, from: f64, to: f64, rules: &settings::People) -> Vec<Person> {
    // The looks right at a cut can show the picture before or after it.
    let edge = if to - from > 0.6 { 0.1 } else { 0.0 };
    let looks: Vec<(f64, &[Face])> = scan
        .samples_between(from + edge, to - edge)
        .map(|sample| (sample.t, sample.faces.as_slice()))
        .collect();
    if looks.is_empty() {
        return Vec::new();
    }
    // A shot of a whole group is made of small faces; they are people all the same when they are as big as the biggest are.
    let biggest = looks
        .iter()
        .flat_map(|(_, faces)| faces.iter())
        .map(|face| f64::from(face.height))
        .fold(0.0, f64::max);
    let smallest = (rules.smallest * f64::from(scan.height)).min(biggest / 2.0);
    let mut groups: Vec<Vec<(usize, Face)>> = Vec::new();
    let mut every: Vec<(usize, Face)> = looks
        .iter()
        .enumerate()
        .flat_map(|(index, (_, faces))| {
            faces
                .iter()
                .filter(|face| f64::from(face.height) >= smallest)
                .map(move |face| (index, *face))
        })
        .collect();
    every.sort_by(|a, b| a.1.centre().0.total_cmp(&b.1.centre().0));
    for (index, face) in every {
        let near = |group: &Vec<(usize, Face)>| {
            let mut xs: Vec<f64> = group.iter().map(|(_, other)| other.centre().0).collect();
            (median(&mut xs) - face.centre().0).abs()
                < rules.reach * f64::from(face.height) + rules.reach_floor
        };
        match groups.iter_mut().find(|group| near(group)) {
            Some(group) => group.push((index, face)),
            None => groups.push(vec![(index, face)]),
        }
    }
    let mut people: Vec<Person> = groups
        .into_iter()
        .filter_map(|group| {
            // One face a look, the one nearest the group's middle, in case two overlap in the same group.
            let mut once: Vec<(usize, Face)> = Vec::new();
            for (index, face) in group {
                match once.last_mut() {
                    Some(last) if last.0 == index => {
                        if face.score > last.1.score {
                            *last = (index, face);
                        }
                    }
                    _ => once.push((index, face)),
                }
            }
            let share = once.len() as f64 / looks.len() as f64;
            (share >= rules.share).then(|| {
                let raw: Vec<Point> = once
                    .iter()
                    .map(|(index, face)| point(looks[*index].0, face))
                    .collect();
                let mouth = once
                    .iter()
                    .filter_map(|(index, face)| face.mouth.map(|moved| (looks[*index].0, moved)))
                    .collect();
                // The looks were gathered by where the faces sit; they are told in the order of the time.
                let mut expressions: Vec<(Point, Look, Option<Blend>)> = once
                    .iter()
                    .filter_map(|(index, face)| {
                        face.look
                            .map(|look| (point(looks[*index].0, face), look, face.blend))
                    })
                    .collect();
                expressions.sort_by(|a, b| a.0.t.total_cmp(&b.0.t));
                Person {
                    track: smooth(&raw, rules.smooth),
                    raw,
                    mouth,
                    looks: expressions,
                    share,
                }
            })
        })
        .collect();
    people.sort_by(|a, b| a.track[0].x.total_cmp(&b.track[0].x));
    people
}

/// The point at `t` that is the middle of each of `points`' position and size.
fn middle(t: f64, points: &[&Point]) -> Point {
    let of = |value: fn(&Point) -> f64| {
        median(
            &mut points
                .iter()
                .map(|point| value(point))
                .collect::<Vec<f64>>(),
        )
    };
    Point {
        t,
        x: of(|p| p.x),
        y: of(|p| p.y),
        width: of(|p| p.width),
        height: of(|p| p.height),
    }
}

fn point(t: f64, face: &Face) -> Point {
    let (x, y) = face.centre();
    Point {
        t,
        x,
        y,
        width: f64::from(face.width),
        height: f64::from(face.height),
    }
}

/// Each point replaced by the middle of the points within `seconds` around it, so that a face the finder
/// lost or mis-boxed for a moment does not pull the crop with it.
fn smooth(raw: &[Point], seconds: f64) -> Vec<Point> {
    raw.iter()
        .map(|here| {
            let near: Vec<&Point> = raw
                .iter()
                .filter(|other| (other.t - here.t).abs() <= seconds / 2.0)
                .collect();
            middle(here.t, &near)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::scan::{Key, Sample};
    use crate::layouts::settings::Settings;

    fn rules() -> settings::People {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .people
    }

    fn face(x: f32, y: f32, mouth: Option<f32>) -> Face {
        Face {
            x,
            y,
            width: 200.0,
            height: 250.0,
            score: 0.9,
            mouth,
            look: None,
            blend: None,
        }
    }

    fn scan(samples: Vec<Sample>) -> Scan {
        Scan {
            key: Key {
                version: 1,
                file: String::new(),
                from: 0.0,
                to: 0.0,
                settings: 0,
            },
            from: 0.0,
            to: 10.0,
            width: 1920,
            height: 1080,
            cuts: Vec::new(),
            samples,
            overlays: Vec::new(),
        }
    }

    #[test]
    fn faces_become_people_left_to_right_and_a_passer_by_is_left_out() {
        let samples = (0..20)
            .map(|index| {
                let mut faces = vec![
                    face(1300.0, 200.0, Some(0.8)),
                    face(400.0, 210.0, Some(0.1)),
                ];
                if index == 3 {
                    faces.push(face(900.0, 500.0, None)); // seen once in twenty looks
                }
                Sample {
                    t: 1.0 + index as f64 * 0.2,
                    faces,
                    tone: String::new(),
                    texts: None,
                }
            })
            .collect();
        let found = people(&scan(samples), 1.0, 5.0, &rules());
        assert_eq!(found.len(), 2);
        assert!(found[0].track[0].x < found[1].track[0].x);
        assert_eq!(
            found[1]
                .mouth_between(1.0, 5.0)
                .map(|moved| (moved * 10.0).round()),
            Some(8.0)
        );
        assert!(found.iter().all(|person| person.share > 0.95));
    }

    #[test]
    fn a_face_that_jumps_for_one_look_does_not_move_the_track() {
        let samples = (0..15)
            .map(|index| Sample {
                t: index as f64 * 0.2,
                faces: vec![face(if index == 7 { 1000.0 } else { 700.0 }, 200.0, None)],
                tone: String::new(),
                texts: None,
            })
            .collect();
        let found = people(&scan(samples), 0.0, 3.0, &rules());
        assert_eq!(
            found.len(),
            1,
            "the jump is a separate face seen once, which is ignored"
        );
        assert!(
            found[0]
                .track
                .iter()
                .all(|point| (point.x - 800.0).abs() < 1.0),
            "{:?}",
            found[0].track
        );
    }

    #[test]
    fn the_usual_place_is_the_middle_of_where_the_face_was() {
        let samples = (0..10)
            .map(|index| Sample {
                t: index as f64 * 0.2,
                faces: vec![face(600.0 + index as f32 * 2.0, 200.0, None)],
                tone: String::new(),
                texts: None,
            })
            .collect();
        let found = people(&scan(samples), 0.0, 2.0, &rules());
        let usual = found[0].usual(0.0, 2.0).unwrap();
        assert!((usual.x - 710.0).abs() < 15.0 && (usual.height - 250.0).abs() < 1e-9);
        assert!(found[0].usual(5.0, 6.0).is_none());
        assert!(people(&scan(Vec::new()), 0.0, 2.0, &rules()).is_empty());
    }
}
