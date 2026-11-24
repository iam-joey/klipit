//! Faces that show something: a smile, surprise, raised eyebrows, a head that moves a lot.
//!
//! The numbers come from the outline of the face ([`Look`]), found with the faces. A number only means something against
//! the face it came from (one person's usual mouth is wide, another's brows sit high), so each is read against what that
//! person's face did elsewhere in the clip: how far it is from its middle, in units of how much it usually varies. A person
//! is followed from one camera shot to the next by where their face sits in the picture, which holds still for a fixed camera.
//! A smile is the mouth wide and its corners up, and not open; surprise is the brows up with the mouth open or the eyes wide;
//! raised brows alone are the brows; and a head that moves a lot is the tilt, turn and nod of the head, and where it is, changing quickly.

use super::series::{self, scaled, smooth, Cut};
use super::settings::Expression;
use crate::layouts::look::Look;
use crate::layouts::tracks::Point;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Smile,
    Surprise,
    Brows,
    Head,
}

impl Label {
    pub fn name(self) -> &'static str {
        match self {
            Label::Smile => "smile",
            Label::Surprise => "surprise",
            Label::Brows => "eyebrows up",
            Label::Head => "head movement",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub start: f64,
    pub end: f64,
    pub strength: f32,
    pub label: Label,
    /// Where the face was, in pixels of the picture, on average over the stretch; `t` is its middle.
    pub at: Point,
}

/// The looks at one person in one shot, in order.
pub type Looks<'a> = &'a [(Point, Look)];

/// The numbers of each look, smoothed, as a person's face in one shot gave them.
struct Columns {
    open: Vec<f32>,
    wide: Vec<f32>,
    lift: Vec<f32>,
    brow: Vec<f32>,
    eyes: Vec<f32>,
    /// How much the head moved at each look.
    head: Vec<f32>,
}

impl Columns {
    fn of(looks: Looks, step: f64, rules: &Expression) -> Self {
        let column = |value: fn(&Look) -> f32| {
            smooth(
                &looks
                    .iter()
                    .map(|(_, look)| value(look))
                    .collect::<Vec<_>>(),
                rules.smooth,
            )
        };
        Self {
            open: column(|look| look.open),
            wide: column(|look| look.wide),
            lift: column(|look| look.lift),
            brow: column(|look| look.brow),
            eyes: column(|look| look.eyes),
            head: smooth(&head_movement(looks, step, rules), rules.smooth),
        }
    }
}

/// What is usual for a person: the middle of each number and how much it varies.
struct Usual {
    open: (f32, f32),
    wide: (f32, f32),
    lift: (f32, f32),
    brow: (f32, f32),
    eyes: (f32, f32),
    head: (f32, f32),
}

impl Usual {
    fn of(shots: &[Columns], rules: &Expression) -> Self {
        let of = |value: fn(&Columns) -> &Vec<f32>, least_spread: f32| {
            let all: Vec<f32> = shots
                .iter()
                .flat_map(|shot| value(shot).iter().copied())
                .collect();
            series::usual(&all, least_spread)
        };
        Self {
            open: of(|shot| &shot.open, rules.spread.open),
            wide: of(|shot| &shot.wide, rules.spread.wide),
            lift: of(|shot| &shot.lift, rules.spread.lift),
            brow: of(|shot| &shot.brow, rules.spread.brow),
            eyes: of(|shot| &shot.eyes, rules.spread.eyes),
            head: of(|shot| &shot.head, rules.spread.head),
        }
    }
}

/// What the face of one person showed in each of the `shots` they were in (all of one camera's views of them), one list of
/// stretches for each shot.
pub fn find(shots: &[Looks], rules: &Expression) -> Vec<Vec<Found>> {
    let steps: Vec<f64> = shots
        .iter()
        .flat_map(|looks| looks.windows(2).map(|pair| pair[1].0.t - pair[0].0.t))
        .collect();
    let step = usual_step(&steps);
    let columns: Vec<Columns> = shots
        .iter()
        .map(|looks| Columns::of(looks, step, rules))
        .collect();
    if shots.iter().map(|looks| looks.len()).sum::<usize>() < rules.least_looks {
        return vec![Vec::new(); shots.len()];
    }
    let usual = Usual::of(&columns, rules);
    shots
        .iter()
        .zip(&columns)
        .map(|(looks, columns)| in_shot(looks, columns, &usual, step, rules))
        .collect()
}

fn in_shot(
    looks: Looks,
    columns: &Columns,
    usual: &Usual,
    step: f64,
    rules: &Expression,
) -> Vec<Found> {
    let times: Vec<f64> = looks.iter().map(|(point, _)| point.t).collect();
    let deviations = |values: &[f32], (middle, spread): (f32, f32)| -> Vec<f32> {
        values
            .iter()
            .map(|value| (value - middle) / spread)
            .collect()
    };
    let (open, wide, lift, brow, eyes, head) = (
        deviations(&columns.open, usual.open),
        deviations(&columns.wide, usual.wide),
        deviations(&columns.lift, usual.lift),
        deviations(&columns.brow, usual.brow),
        deviations(&columns.eyes, usual.eyes),
        deviations(&columns.head, usual.head),
    );
    let both =
        |a: &[f32], b: &[f32]| -> Vec<f32> { a.iter().zip(b).map(|(a, b)| a.min(*b)).collect() };
    // A smile: the mouth wide and its corners up, and the eyes narrowed a little by the cheeks. A mouth that is opening
    // and closing is talking, which widens it too, so a mouth more open than usual takes away from it.
    let smile_signal: Vec<f32> = (0..wide.len())
        .map(|at| {
            (wide[at] + lift[at]) / 2.0
                - rules.squint * eyes[at]
                - rules.talking * open[at].max(0.0)
        })
        .collect();
    let strength = |signal: &[f32], (from, full): (f32, f32)| -> Vec<f32> {
        signal
            .iter()
            .map(|value| scaled(*value, from, full))
            .collect()
    };
    let smile = strength(&smile_signal, rules.smile);
    // Surprise: the brows up, with the mouth open or the eyes wide.
    let wide_open: Vec<f32> = open
        .iter()
        .zip(&eyes)
        .map(|(open, eyes)| open.max(*eyes))
        .collect();
    let surprise = strength(&both(&wide_open, &brow), rules.surprise);
    let mut brows = strength(&brow, rules.brows);
    // Brows that go up with the mouth open are surprise, which says more.
    for (brows, surprise) in brows.iter_mut().zip(&surprise) {
        if *surprise > 0.0 {
            *brows = 0.0;
        }
    }
    let head = strength(&head, rules.head);
    let cut = Cut {
        enter: rules.enter,
        leave: rules.leave,
        shortest: rules.shortest,
        join: rules.join,
    };
    let mut found = Vec::new();
    for (label, signal) in [
        (Label::Smile, &smile),
        (Label::Surprise, &surprise),
        (Label::Brows, &brows),
        (Label::Head, &head),
    ] {
        for run in series::runs(&times, signal, step, &cut) {
            found.push(Found {
                start: run.start,
                end: run.end,
                strength: run.peak,
                label,
                at: average(
                    looks
                        .iter()
                        .map(|(point, _)| point)
                        .filter(|point| point.t > run.start && point.t < run.end),
                ),
            });
        }
    }
    found.sort_by(|a, b| a.start.total_cmp(&b.start));
    found
}

/// How much the head moves at each look: the turn of the head and where it is, per second.
fn head_movement(looks: Looks, step: f64, rules: &Expression) -> Vec<f32> {
    let mut moved = vec![0.0f32; looks.len()];
    for (at, pair) in looks.windows(2).enumerate() {
        let ((before, then), (after, now)) = (&pair[0], &pair[1]);
        let seconds = after.t - before.t;
        if seconds <= 0.0 || seconds > 2.0 * step {
            continue;
        }
        let turn = (now.roll - then.roll).abs()
            + (now.yaw - then.yaw).abs()
            + (now.pitch - then.pitch).abs();
        let shift = ((after.x - before.x).hypot(after.y - before.y) / after.height.max(1.0)) as f32;
        moved[at + 1] = (turn * rules.turn_weight + shift * rules.shift_weight) / seconds as f32;
    }
    moved
}

/// Whether two faces, each as it usually sits in its shot, are the same person: about where the one was, and the size, for a camera that holds still.
pub fn same_face(a: &Point, b: &Point, rules: &Expression) -> bool {
    let height = a.height.max(b.height);
    (a.x - b.x).hypot(a.y - b.y) <= rules.same_apart * height
        && (a.height / b.height - 1.0).abs() <= rules.same_size
}

/// The usual time between two looks.
fn usual_step(steps: &[f64]) -> f64 {
    let mut steps: Vec<f32> = steps.iter().map(|step| *step as f32).collect();
    f64::from(series::middle(&mut steps)).max(0.05)
}

fn average<'a>(points: impl Iterator<Item = &'a Point>) -> Point {
    let points: Vec<&Point> = points.collect();
    let count = points.len().max(1) as f64;
    let mean =
        |value: fn(&Point) -> f64| points.iter().map(|point| value(point)).sum::<f64>() / count;
    Point {
        t: mean(|point| point.t),
        x: mean(|point| point.x),
        y: mean(|point| point.y),
        width: mean(|point| point.width),
        height: mean(|point| point.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moments::clip::settings::Settings;

    fn rules() -> Expression {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .expression
    }

    /// A face looked at five times a second for `seconds`, with the same slight shake every look; `change` alters the numbers
    /// of the look at each time.
    fn looks(seconds: f64, change: impl Fn(f64, &mut Look)) -> Vec<(Point, Look)> {
        (0..(seconds * 5.0) as usize)
            .map(|at| {
                let t = at as f64 * 0.2;
                let shake = if at % 2 == 0 { 0.005 } else { -0.005 };
                let mut look = Look {
                    open: 0.1 + shake,
                    wide: 0.85 + shake,
                    lift: 0.1 + shake,
                    brow: 0.3 + shake,
                    eyes: 0.4,
                    roll: 0.0,
                    yaw: 0.1,
                    pitch: 0.7,
                };
                change(t, &mut look);
                (
                    Point {
                        t,
                        x: 900.0,
                        y: 300.0,
                        width: 300.0,
                        height: 400.0,
                    },
                    look,
                )
            })
            .collect()
    }

    /// What one person's face showed in one shot.
    fn find_one(looks: &[(Point, Look)]) -> Vec<Found> {
        find(&[looks], &rules()).remove(0)
    }

    fn labels(found: &[Found]) -> Vec<(Label, f64, f64)> {
        found
            .iter()
            .map(|found| (found.label, found.start.round(), found.end.round()))
            .collect()
    }

    #[test]
    fn a_still_face_shows_nothing() {
        assert!(find_one(&looks(10.0, |_, _| {})).is_empty());
    }

    #[test]
    fn a_face_seen_too_few_times_is_not_read() {
        assert!(
            find_one(&looks(1.0, |t, look| look.brow += if t > 0.4 { 0.3 } else { 0.0 }))
                .is_empty()
        );
    }

    #[test]
    fn a_wide_mouth_with_its_corners_up_is_a_smile() {
        let found = find_one(&looks(10.0, |t, look| {
            if (4.0..6.0).contains(&t) {
                look.wide += 0.25;
                look.lift += 0.15;
            }
        }));
        assert_eq!(labels(&found), [(Label::Smile, 4.0, 6.0)]);
        assert!(found[0].strength > 0.8);
        assert_eq!(found[0].at.x, 900.0);
    }

    #[test]
    fn a_wide_mouth_that_is_also_wide_open_is_talking_and_not_a_smile() {
        assert!(find_one(&looks(10.0, |t, look| if (4.0..6.0).contains(&t) {
            look.wide += 0.25;
            look.open += 0.3;
        }))
        .is_empty());
    }

    #[test]
    fn mouth_open_with_the_brows_up_is_surprise_and_the_brows_alone_are_only_the_brows() {
        let found = find_one(&looks(12.0, |t, look| {
            if (3.0..5.0).contains(&t) {
                look.open += 0.25;
                look.brow += 0.15;
            }
            if (8.0..10.0).contains(&t) {
                look.brow += 0.15;
            }
        }));
        assert_eq!(
            labels(&found),
            [(Label::Surprise, 3.0, 5.0), (Label::Brows, 8.0, 10.0)]
        );
    }

    #[test]
    fn a_head_that_turns_quickly_for_a_while_is_head_movement() {
        let found = find_one(&looks(12.0, |t, look| {
            if (5.0..7.0).contains(&t) {
                look.yaw += 0.25 * (t * 12.0).sin() as f32;
                look.pitch += 0.15 * (t * 9.0).cos() as f32;
            }
        }));
        assert!(
            found
                .iter()
                .any(|found| found.label == Label::Head && found.start > 4.5 && found.end < 7.5),
            "{found:?}"
        );
        assert!(
            found.iter().all(|found| found.label == Label::Head),
            "{found:?}"
        );
    }

    #[test]
    fn faces_that_sit_in_the_same_place_at_the_same_size_are_the_same_person() {
        let at = |x: f64, height: f64| Point {
            t: 0.0,
            x,
            y: 300.0,
            width: height * 0.75,
            height,
        };
        let rules = rules();
        assert!(same_face(&at(900.0, 400.0), &at(930.0, 410.0), &rules));
        assert!(!same_face(&at(900.0, 400.0), &at(1300.0, 400.0), &rules));
        assert!(!same_face(&at(900.0, 400.0), &at(900.0, 250.0), &rules));
    }

    #[test]
    fn a_smile_that_lasts_a_whole_shot_shows_against_what_the_same_face_did_in_other_shots() {
        let neutral = looks(10.0, |_, _| {});
        let smiling = looks(3.0, |_, look| {
            look.wide += 0.25;
            look.lift += 0.15;
        });
        let found = find(&[&neutral, &smiling], &rules());
        assert!(found[0].is_empty());
        assert_eq!(found[1].len(), 1, "{found:?}");
        assert_eq!(found[1][0].label, Label::Smile);
        // On its own, the same shot has nothing to be measured against.
        assert!(find(&[&smiling], &rules())[0].is_empty());
    }
}
