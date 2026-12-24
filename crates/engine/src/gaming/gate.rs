//! The visual gate: is a candidate clip the streamer playing, with a real picture of the game?
//!
//! The picker reads words; it cannot see that the game panel is the game's blurred "photo" screen, that a friend sits in front of the
//! camera, or that the stream's own video is a mosaic. The picture of each candidate window is read (see [`super::look`]) and this says
//! what it showed:
//!
//! * the **game panel** is dead when it is blurred (little detail against this stream's usual: a pause or photo screen) or when it is a
//!   menu or map (a lot of text lines on a picture that does not move). A few seconds of a map is fine; a clip that is mostly dead is not;
//! * the **camera** has the streamer's face when the face on it is the one that is on it most of the stream (a print of colours, see
//!   [`super::face`]); a friend, an empty chair or no camera picture is not.
//!
//! A clip that fails is dropped, a weak one loses points, and what was seen is told to the model.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;

use super::face::{self, Print, Seen};
use super::visual::{Camera, Track};
use crate::intake::media;
use crate::layouts::faces::Faces;
use crate::layouts::frames::Rgb;
use crate::problem::{Code, Problem};
use crate::process::stream_chunks;

/// A second's game picture is blurred (a pause or photo screen: soft and held) when its detail is under this share of the stream's usual
/// and it moves less than [`STILL`]; a dark scene that moves is not. Measured on Speed's pause screens: 0.53 to 0.59 of the usual detail,
/// moving 0.8 to 1.6, against 0.9 and a movement of 6.8 for plain play.
const BLURRED: f32 = 0.7;
/// A second's game picture is a menu when it has this many lines of text and moves less than [`STILL`]; one that moves hardly at all is
/// frozen or black, whatever it shows.
const MENU_LINES: f32 = 6.0;
const STILL: f32 = 2.0;
const FROZEN: f32 = 0.5;
/// A second whose game picture is a mosaic of blocks (the stream's own video breaking up) is dead.
const MOSAIC: f32 = 0.72;
/// A clip with this share of dead seconds fails, and loses points above the lower one.
const DEAD_FAIL: f32 = 0.5;
const DEAD_WEAK: f32 = 0.3;
/// A stream whose read seconds are dead for more than this share is one the dead-screen tests do not fit (a game whose picture holds still, a stream with
/// a chat box or a HUD of many lines all through): the picture has nothing to say about its clips, and the gate says nothing.
const DEAD_STREAM: f32 = 0.5;
/// A clip whose camera has the streamer's face for less than this share of its looks fails, and loses points under the higher one.
const STREAMER_FAIL: f32 = 0.30;
const STREAMER_WEAK: f32 = 0.60;
/// Fewest looks that say anything about who is on the camera.
const LEAST_LOOKS: usize = 6;
/// Two prints are the same person when they are this close (before the stream's own spread widens it). Measured on Speed: 85% of the faces
/// on his camera are within 0.30 of the usual one and the rest sit elsewhere (a friend, a lean far in).
const SAME: f32 = 0.20;
/// Fewest faces a stream must show to have a usual one.
const LEAST_FACES: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Weak,
    Fail,
}

/// What the picture of a stretch showed.
#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    /// Seconds of the stretch the game picture was read for.
    pub seen: usize,
    /// Shares of them that were blurred, menus or maps, and either.
    pub blurred: f32,
    pub menu: f32,
    pub dead: f32,
    /// The share of the camera's looks that had the streamer's face (`None` when the camera was not read, or too few looks).
    pub streamer: Option<f32>,
    pub verdict: Verdict,
    /// What is wrong, for a person and for the model.
    pub notes: Vec<String>,
}

impl Gate {
    /// The points a weak clip loses from its score (a failing one is dropped).
    pub fn penalty(&self) -> f32 {
        match self.verdict {
            Verdict::Good => 0.0,
            Verdict::Weak => 1.5,
            Verdict::Fail => 4.0,
        }
    }
}

/// How much a second of the stream counts in a ranking, from what the picture showed round it: 1 for most, [`WEAK_FACTOR`] where the
/// stretch round it is weak and 0 where it fails. Seconds the picture was not read for count fully.
pub fn factors(track: &Track, before: usize, after: usize) -> Vec<f32> {
    let usual = usual_detail(track);
    if mostly_dead(track, usual) {
        return vec![1.0; track.covered.len()];
    }
    (0..track.covered.len())
        .map(|second| {
            if !track.covered[second] {
                return 1.0;
            }
            match check_with(track, usual, second.saturating_sub(before), second + after) {
                Some(gate) => match gate.verdict {
                    Verdict::Good => 1.0,
                    Verdict::Weak => WEAK_FACTOR,
                    Verdict::Fail => 0.0,
                },
                None => 1.0,
            }
        })
        .collect()
}

/// What happened to the picks at the gate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Passed {
    pub dropped: usize,
    pub weakened: usize,
    /// Picks marked down for dark footage.
    pub darkened: usize,
}

/// Puts every pick through the gate for the stretch it was shaped to: a failing pick is dropped, a weak one loses [`Gate::penalty`] points
/// (and says why in its adjustments), and the rest stay. The picks are left best first. When every pick fails, none is dropped: that says more
/// about the tests than about the picks, and a find that gives no clips at all is worse than one that gives weak ones; they lose the points of
/// a failing clip instead.
pub fn apply(picks: &mut Vec<crate::picks::Pick>, signals: &super::windows::Signals) -> Passed {
    let gates: Vec<Option<Gate>> = picks
        .iter()
        .map(|pick| signals.gate(pick.start.floor() as usize, pick.end.ceil() as usize))
        .collect();
    let all_fail = !picks.is_empty()
        && gates.iter().all(|gate| {
            gate.as_ref()
                .is_some_and(|gate| gate.verdict == Verdict::Fail)
        });
    let mut passed = Passed::default();
    let mut gates = gates.into_iter();
    picks.retain_mut(|pick| {
        let Some(gate) = gates.next().flatten() else {
            return true;
        };
        match gate.verdict {
            Verdict::Good => true,
            Verdict::Fail if !all_fail => {
                passed.dropped += 1;
                false
            }
            Verdict::Weak | Verdict::Fail => {
                passed.weakened += 1;
                pick.total -= gate.penalty();
                pick.adjustments.push(crate::picks::Adjustment {
                    points: -gate.penalty(),
                    reason: format!("gaming picture: {}", gate.notes.join("; ")),
                });
                true
            }
        }
    });
    // A clip that is hard to see for being dark (a night drive, a tunnel) is marked down a little: a brighter moment of the same quality comes first.
    passed.darkened = darken(picks, signals);
    picks.sort_by(|a, b| b.total.total_cmp(&a.total));
    passed
}

/// What the note of a clip marked down for dark footage starts with.
pub const DARK_MARK: &str = "dark footage:";

/// Marks the `picks` whose game picture was read and is dim down by [`dark_penalty`] (never below the least a clip is kept at), once each (a pick that has the note already is not marked again), and says how many were
/// marked. The order of the picks is not changed: the caller puts them in order of their totals when it wants to.
pub fn darken(picks: &mut [crate::picks::Pick], signals: &super::windows::Signals) -> usize {
    let Some(track) = signals.visual.as_ref() else {
        return 0;
    };
    let mut marked = 0;
    for pick in picks.iter_mut().filter(|pick| {
        !pick
            .adjustments
            .iter()
            .any(|a| a.reason.starts_with(DARK_MARK))
    }) {
        let Some((mean, penalty)) =
            dark_penalty(track, pick.start.floor() as usize, pick.end.ceil() as usize)
                .filter(|found| found.1 > 0.0)
        else {
            continue;
        };
        // A penalty and never a drop: a clip that was good enough to keep is not marked down below the least a clip is kept at (it only falls behind the lit ones).
        let loss = penalty.min((pick.total - super::limits::weakest_kept()).max(0.0));
        if loss <= 0.0 {
            continue;
        }
        pick.total -= loss;
        pick.adjustments.push(crate::picks::Adjustment { points: -loss, reason: format!("{DARK_MARK} the game picture is dim (mean {mean:.0} of 255), hard to see on a phone") });
        marked += 1;
    }
    marked
}

/// A clip whose game picture is dimmer than [`DARK_FROM`] on average (mean grey of 255) is marked down, by up to [`DARK_MOST`] points at [`DARK_FULL`] or darker: a mild
/// penalty, never a drop, so that a brighter moment of about the same quality wins and a great dark one still makes it (the totals are out of 10, and the clips
/// of a find are a few tenths of a point apart).
pub const DARK_FROM: f32 = 45.0;
pub const DARK_FULL: f32 = 12.0;
pub const DARK_MOST: f32 = 0.6;

/// How bright the game picture is in the seconds `from` to `to` (the mean over the seconds that were read for it), and the points a clip that dim loses (0 for a lit
/// one). `None` when under half of the seconds have a reading (a track made before brightness was measured says nothing).
pub fn dark_penalty(track: &Track, from: usize, to: usize) -> Option<(f32, f32)> {
    let to = to.min(track.bright.len());
    if from >= to {
        return None;
    }
    let seen: Vec<f32> = track.bright[from..to]
        .iter()
        .copied()
        .filter(|b| *b >= 0.0)
        .collect();
    if seen.len() * 2 < to - from {
        return None;
    }
    let mean = seen.iter().sum::<f32>() / seen.len() as f32;
    let share = ((DARK_FROM - mean) / (DARK_FROM - DARK_FULL)).clamp(0.0, 1.0);
    Some((mean, DARK_MOST * share))
}

/// What a second counts for where its stretch is weak.
pub const WEAK_FACTOR: f32 = 0.6;

fn middle(values: &mut Vec<f32>) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// The usual sharpness of this stream's game picture: the middle of the seconds that were read and have any detail.
pub fn usual_detail(track: &Track) -> f32 {
    let mut seen: Vec<f32> = (0..track.covered.len())
        .filter(|s| track.covered[*s])
        .map(|s| track.detail.get(s).copied().unwrap_or(0.0))
        .filter(|d| *d > 0.0)
        .collect();
    middle(&mut seen)
}

/// The picture the text of a game panel is read from: 960 x 540, once a second (a menu's writing is small).
const TEXT_WIDTH: usize = 960;
const TEXT_HEIGHT: usize = 540;

/// How many lines of text the game panel shows at each second of `length` seconds of `file` (from `file_from`): the lines outside the
/// camera, which is where menus, maps and inventories have their writing.
pub fn lines_of_text(
    file: &Path,
    file_from: f64,
    length: f64,
    camera: Option<Camera>,
    faces: &Faces,
) -> Result<Vec<f32>> {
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
            &format!("fps=1,scale={TEXT_WIDTH}:{TEXT_HEIGHT}:flags=area"),
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ]);
    let mut counts: Vec<f32> = Vec::new();
    let out = stream_chunks(
        &mut command,
        TEXT_WIDTH * TEXT_HEIGHT * 3,
        Duration::from_secs(1800),
        |chunk| {
            let picture = Rgb {
                width: TEXT_WIDTH,
                height: TEXT_HEIGHT,
                data: chunk,
            };
            let lines = faces.texts(&picture).unwrap_or_default();
            let in_camera = |x: f32, y: f32| {
                camera.is_some_and(|c| {
                    let (x, y) = (
                        f64::from(x) / TEXT_WIDTH as f64,
                        f64::from(y) / TEXT_HEIGHT as f64,
                    );
                    x >= c.x && x <= c.x + c.width && y >= c.y && y <= c.y + c.height
                })
            };
            counts.push(
                lines
                    .iter()
                    .filter(|line| {
                        !in_camera(line.x + line.width / 2.0, line.y + line.height / 2.0)
                    })
                    .count() as f32,
            );
            Ok(())
        },
    )?;
    if !out.success {
        return Err(Problem::new(
            Code::BadFile,
            "The text of this part of the stream could not be read.",
        )
        .detail(out.last_error_line())
        .into());
    }
    Ok(counts)
}

/// What the picture says about the seconds `from` to `to`; `None` when it was not read for most of them, and for a stream that is mostly dead
/// screens (see [`DEAD_STREAM`]).
pub fn check(track: &Track, from: usize, to: usize) -> Option<Gate> {
    let usual = usual_detail(track);
    if mostly_dead(track, usual) {
        return None;
    }
    check_with(track, usual, from, to)
}

/// Whether more of the stream's read seconds are dead screens than [`DEAD_STREAM`] allows, given its `usual` sharpness: the dead-screen tests do not fit
/// such a stream, and what they say of its clips is left out.
pub fn mostly_dead(track: &Track, usual: f32) -> bool {
    let read = (0..track.covered.len())
        .filter(|second| track.covered[*second])
        .count();
    let dead = (0..track.covered.len())
        .filter(|second| dead_second(track, usual, *second))
        .count();
    read > 0 && dead as f32 > DEAD_STREAM * read as f32
}

/// The dead seconds of the picture's reading as a test on a time in the stream (a pause screen, a menu, a map, a mosaic); the rest, what was
/// not read, and every second of a stream that is [`mostly_dead`] are not.
pub fn dead_seconds(track: Option<&Track>) -> impl Fn(f64) -> bool + '_ {
    let usual = track.map_or(0.0, usual_detail);
    let off = track.is_some_and(|track| mostly_dead(track, usual));
    move |at: f64| {
        !off && track.is_some_and(|track| dead_second(track, usual, at.max(0.0) as usize))
    }
}

/// What a second's game picture is: blurred (a pause or photo screen), a menu or map, a mosaic of blocks.
fn kinds_of_dead(track: &Track, usual: f32, second: usize) -> (bool, bool, bool) {
    let detail = track.detail.get(second).copied().unwrap_or(0.0);
    let still = track.still.get(second).copied().unwrap_or(f32::MAX);
    let is_blurred = usual > 0.0 && (detail < BLURRED * usual && still < STILL || still < FROZEN);
    let is_menu = track.lines.get(second).copied().unwrap_or(0.0) >= MENU_LINES && still < STILL;
    let is_mosaic = track.blocky.get(second).copied().unwrap_or(0.0) >= MOSAIC;
    (is_blurred, is_menu, is_mosaic)
}

/// Whether the game picture of `second` is a dead screen (a pause screen, a menu, a map, a mosaic), given the stream's `usual` sharpness
/// (see [`usual_detail`]). A second the picture was not read for is not.
pub fn dead_second(track: &Track, usual: f32, second: usize) -> bool {
    track.covered.get(second).copied().unwrap_or(false) && {
        let (blurred, menu, mosaic) = kinds_of_dead(track, usual, second);
        blurred || menu || mosaic
    }
}

/// Where the dead stretch (a pause screen, a menu, a map, a mosaic) that runs to the end of `from..to` starts, when it is at least `least`
/// seconds long: the first second of it. `None` when the clip ends on play, or the picture was not read.
pub fn dead_tail(track: &Track, from: usize, to: usize, least: usize) -> Option<usize> {
    let usual = usual_detail(track);
    if mostly_dead(track, usual) {
        return None;
    }
    let to = to.min(track.covered.len());
    let mut start = to;
    while start > from && track.covered[start - 1] && {
        let (b, m, k) = kinds_of_dead(track, usual, start - 1);
        b || m || k
    } {
        start -= 1;
    }
    (to - start >= least).then_some(start)
}

/// [`check`], with the stream's usual sharpness given (it is the same for every stretch of a stream, and slow to find).
pub fn check_with(track: &Track, usual: f32, from: usize, to: usize) -> Option<Gate> {
    let to = to.min(track.covered.len());
    if from >= to {
        return None;
    }
    let read: Vec<usize> = (from..to).filter(|s| track.covered[*s]).collect();
    if read.len() * 2 < to - from {
        return None;
    }
    let (mut blurred, mut menu, mut mosaic, mut dead) = (0usize, 0usize, 0usize, 0usize);
    for &s in &read {
        let (is_blurred, is_menu, is_mosaic) = kinds_of_dead(track, usual, s);
        blurred += usize::from(is_blurred);
        menu += usize::from(is_menu && !is_blurred);
        mosaic += usize::from(is_mosaic);
        dead += usize::from(is_blurred || is_menu || is_mosaic);
    }
    let share = |n: usize| n as f32 / read.len() as f32;
    let (blurred, menu, mosaic, dead) = (share(blurred), share(menu), share(mosaic), share(dead));
    // Who was on the camera: the looks of the seconds that were read, matched against the stream's usual face.
    let mut looks = 0usize;
    let mut matched = 0usize;
    for s in from..to {
        if track.faced.get(s).copied().unwrap_or(-1.0) < 0.0 {
            continue;
        }
        looks += face::FPS;
        matched +=
            (track.streamer.get(s).copied().unwrap_or(0.0) * face::FPS as f32).round() as usize;
    }
    let streamer =
        (looks >= LEAST_LOOKS && track.usual.is_some()).then(|| matched as f32 / looks as f32);
    let mut notes = Vec::new();
    let mut verdict = Verdict::Good;
    let mut worse = |to: Verdict| {
        if (to as u8) > (verdict as u8) {
            verdict = to;
        }
    };
    if dead >= DEAD_FAIL {
        worse(Verdict::Fail);
    } else if dead >= DEAD_WEAK {
        worse(Verdict::Weak);
    }
    if blurred >= DEAD_WEAK {
        notes.push(format!(
            "the game panel is a blurred pause or photo screen for {:.0}% of it",
            100.0 * blurred
        ));
    }
    if mosaic >= DEAD_WEAK {
        notes.push(format!(
            "the stream's own picture is pixelated (a mosaic of blocks) for {:.0}% of it",
            100.0 * mosaic
        ));
    }
    if menu >= DEAD_WEAK {
        notes.push(format!(
            "the game panel is a menu or map for {:.0}% of it",
            100.0 * menu
        ));
    }
    if let Some(streamer) = streamer {
        if streamer < STREAMER_FAIL {
            worse(Verdict::Fail);
        } else if streamer < STREAMER_WEAK {
            worse(Verdict::Weak);
        }
        if streamer < STREAMER_WEAK {
            notes.push(format!(
                "the streamer's own face is on the camera for only {:.0}% of it (someone else, or no one)",
                100.0 * streamer
            ));
        }
    }
    Some(Gate {
        seen: read.len(),
        blurred,
        menu,
        dead,
        streamer,
        verdict,
        notes,
    })
}

/// The print that is on the camera most of the stream, and how far from it a face still counts as the same person: the print with the most
/// others near it, as the mean of those, and a spread from how far they sit from it.
pub fn usual_print(prints: &[Print]) -> Option<(Print, f32)> {
    if prints.len() < LEAST_FACES {
        return None;
    }
    // Candidates spread over the prints (a few hundred are enough to find the crowd).
    let step = (prints.len() / 400).max(1);
    let (mut best, mut most) = (0usize, 0usize);
    for candidate in (0..prints.len()).step_by(step) {
        let near = prints
            .iter()
            .step_by(step)
            .filter(|other| face::distance(&prints[candidate], other) <= SAME)
            .count();
        if near > most {
            (best, most) = (candidate, near);
        }
    }
    let crowd: Vec<&Print> = prints
        .iter()
        .filter(|other| face::distance(&prints[best], other) <= SAME)
        .collect();
    if crowd.len() < LEAST_FACES / 2 {
        return None;
    }
    let mean: Print = std::array::from_fn(|at| {
        let known: Vec<f32> = crowd.iter().map(|p| p[at]).filter(|v| *v >= 0.0).collect();
        if known.len() * 2 < crowd.len() {
            -1.0
        } else {
            known.iter().sum::<f32>() / known.len() as f32
        }
    });
    let mut spread: Vec<f32> = crowd.iter().map(|p| face::distance(p, &mean)).collect();
    let usual_spread = middle(&mut spread);
    Some((mean, (usual_spread * 3.0).clamp(SAME * 1.1, SAME * 1.5)))
}

/// What a value is against this streamer's own: 0 at their usual, 1 at the most they ever show (their 98th percentile), kept to a floor
/// of what counts as a difference.
fn scaled(values: &mut Vec<f32>, floor: f32) -> impl Fn(f32) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    let at = |p: f32| {
        values
            .get(((values.len().saturating_sub(1)) as f32 * p) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let (low, high) = (at(0.5), at(0.98));
    let range = (high - low).max(floor);
    move |v| ((v - low) / range).clamp(0.0, 1.0)
}

/// Works out, from the looks of the camera that were read, the stream's usual face, which looks are the streamer's, and how strongly the
/// face reacts at each second. Run after all of a stream's parts were read; it can be run again.
pub fn finish(track: &mut Track) {
    let seconds = track.covered.len();
    let prints: Vec<Print> = track
        .looks
        .iter()
        .flat_map(|looks| looks.seen.iter().flatten().map(|seen| seen.print))
        .collect();
    let usual = usual_print(&prints);
    track.usual = usual.map(|(print, _)| print);
    let is_streamer = |seen: &Seen| {
        usual.is_some_and(|(print, radius)| face::distance(&seen.print, &print) <= radius)
    };
    // The seconds the camera was read for are marked (0 or more); the others are -1.
    if track.faced.len() != seconds {
        track.faced = vec![-1.0; seconds];
    }
    track.streamer = vec![-1.0; seconds];
    for second in 0..seconds {
        if track.faced[second] < 0.0 {
            continue;
        }
        let looks = &track.looks[second];
        track.faced[second] = looks.seen.iter().flatten().count() as f32 / face::FPS as f32;
        track.streamer[second] = looks
            .seen
            .iter()
            .flatten()
            .filter(|s| is_streamer(s))
            .count() as f32
            / face::FPS as f32;
    }
    // Expression, against the streamer's own usual face.
    let mut jaws = Vec::new();
    let mut eyes = Vec::new();
    let mut brows = Vec::new();
    let mut leans = Vec::new();
    for looks in &track.looks {
        for seen in looks
            .seen
            .iter()
            .flatten()
            .filter(|s| is_streamer(s) || usual.is_none())
        {
            jaws.push(seen.jaw);
            eyes.push(seen.eyes);
            brows.push(seen.brows);
            leans.push(seen.lean);
        }
    }
    let (jaw, eye, brow, lean) = (
        scaled(&mut jaws, 0.15),
        scaled(&mut eyes, 0.10),
        scaled(&mut brows, 0.10),
        scaled(&mut leans, 0.15),
    );
    track.expr = vec![0.0; seconds];
    for second in 0..seconds {
        let mut top = 0.0f32;
        for seen in track.looks[second]
            .seen
            .iter()
            .flatten()
            .filter(|s| is_streamer(s) || usual.is_none())
        {
            // Mouth wide open, eyes wide, brows up (the strongest of them, a little less when only one of them is up), a sudden lean.
            let face = jaw(seen.jaw)
                .max(eye(seen.eyes))
                .max(brow(seen.brows) * 0.8);
            top = top.max(face).max(lean(seen.lean) * 0.9);
        }
        track.expr[second] = top;
    }
    // Hands to the face or out of the frame: the face is there, gone for a moment (at most two seconds), and there again.
    for second in 1..seconds.saturating_sub(1) {
        if track.faced[second] < -0.5 || track.faced[second] > 0.5 {
            continue;
        }
        // A second with at most one look of three that has a face, in the middle of seconds that do.
        let around = |at: usize| track.faced.get(at).copied().unwrap_or(-1.0);
        let before = (second.saturating_sub(2)..second).any(|s| around(s) >= 0.99);
        let after = (second + 1..(second + 3).min(seconds)).any(|s| around(s) >= 0.99);
        if before && after {
            track.expr[second] = track.expr[second].max(0.6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaming::face::Looks;

    fn seen_with(print: Print, jaw: f32) -> Seen {
        Seen {
            x: 0.5,
            y: 0.5,
            h: 0.4,
            jaw,
            eyes: 0.1,
            brows: 0.1,
            lean: 0.02,
            print,
        }
    }

    const SPEED: Print = [
        0.40, 0.31, 0.55, 0.30, 0.30, 0.12, 0.86, 0.45, 0.50, 1.30, 0.80, 0.52, 0.45, 0.45, 0.42,
    ];
    // Another person: sits to the right and smaller.
    const FRIEND: Print = [
        0.36, 0.33, 0.70, 0.34, 0.33, 0.45, 0.80, 0.52, 0.44, 1.18, 0.90, 0.47, 0.66, 0.50, 0.30,
    ];

    /// A stream of `n` seconds, all read; seconds in `friend` show the friend, the others the streamer.
    fn stream(n: usize, friend: std::ops::Range<usize>) -> Track {
        let mut track = Track::new(n);
        for s in 0..n {
            track.covered[s] = true;
            track.detail[s] = 10.0;
            track.still[s] = 5.0;
            let who = if friend.contains(&s) { FRIEND } else { SPEED };
            track.looks[s] = Looks {
                seen: [Some(seen_with(who, 0.1)); 3],
            };
            track.faced[s] = 0.0;
        }
        track
    }

    #[test]
    fn the_face_that_is_on_the_camera_most_of_the_stream_is_the_streamers_and_a_friend_is_not() {
        let mut track = stream(400, 100..130);
        finish(&mut track);
        assert!(track.usual.is_some());
        assert!(track.streamer[50] > 0.99 && track.streamer[110] < 0.01);
        let good = check(&track, 40, 70).unwrap();
        assert_eq!(good.verdict, Verdict::Good);
        assert_eq!(good.streamer, Some(1.0));
        let bad = check(&track, 100, 125).unwrap();
        assert_eq!(bad.verdict, Verdict::Fail, "{bad:?}");
        assert!(bad.notes.iter().any(|n| n.contains("streamer's own face")));
        // Half and half is weak, not a failure... a third of a clip with the friend leaves it good only when the share is above 60%.
        let mixed = check(&track, 85, 135).unwrap();
        assert_eq!(mixed.verdict, Verdict::Weak, "{mixed:?}");
    }

    #[test]
    fn a_clip_that_ends_on_a_pause_screen_has_its_dead_tail_found() {
        let mut track = stream(100, 0..0);
        // From 80 s the game is a held, blurred pause screen.
        for s in 80..100 {
            track.detail[s] = 3.0;
            track.still[s] = 0.3;
        }
        assert_eq!(dead_tail(&track, 60, 84, 2), Some(80));
        // Play to the end: no dead tail; one second of it is too little to cut for.
        assert_eq!(dead_tail(&track, 40, 70, 2), None);
        assert_eq!(dead_tail(&track, 60, 81, 2), None);
    }

    #[test]
    fn a_blurred_or_menu_game_panel_is_dead_but_a_few_seconds_of_a_map_is_fine() {
        let mut track = stream(450, 0..0);
        // 100..130: a blurred photo screen; 200..206: a map (text, nothing moves) in the middle of a clip.
        for s in 100..130 {
            // Soft and held: a pause screen.
            track.detail[s] = 5.0;
            track.still[s] = 1.0;
        }
        // A dark scene that moves is not a pause screen, and neither is a sharp one that is held (a cutscene's still shot).
        for s in 250..280 {
            track.detail[s] = 5.0;
        }
        for s in 280..290 {
            track.still[s] = 1.0;
        }
        for s in 200..206 {
            track.lines[s] = 9.0;
            track.still[s] = 1.0;
        }
        finish(&mut track);
        assert_eq!(check(&track, 250, 280).unwrap().verdict, Verdict::Good);
        assert_eq!(check(&track, 270, 295).unwrap().verdict, Verdict::Good);
        // A mosaic of blocks (the stream's own video breaking up).
        for s in 400..420 {
            track.blocky[s] = 0.85;
        }
        let broken = check(&track, 400, 420).unwrap();
        assert_eq!(broken.verdict, Verdict::Fail);
        assert!(
            broken.notes.iter().any(|n| n.contains("pixelated")),
            "{broken:?}"
        );
        let photo = check(&track, 100, 130).unwrap();
        assert_eq!(
            (photo.verdict, photo.blurred > 0.99),
            (Verdict::Fail, true),
            "{photo:?}"
        );
        assert!(photo.notes[0].contains("blurred"));
        let map = check(&track, 195, 225).unwrap();
        assert_eq!(map.verdict, Verdict::Good, "{map:?}");
        let mostly_map = check(&track, 200, 210).unwrap();
        assert_eq!(mostly_map.verdict, Verdict::Fail);
        assert!(mostly_map.notes.iter().any(|n| n.contains("menu or map")));
    }

    #[test]
    fn nothing_is_said_where_the_picture_was_not_read() {
        let mut track = Track::new(200);
        for s in 0..50 {
            track.covered[s] = true;
            track.detail[s] = 9.0;
            track.still[s] = 5.0;
        }
        assert!(check(&track, 100, 130).is_none());
        // Read, but with no camera looks: only the game panel has a say.
        let game_only = check(&track, 10, 40).unwrap();
        assert_eq!(
            (game_only.verdict, game_only.streamer),
            (Verdict::Good, None)
        );
    }

    #[test]
    fn the_face_reacts_when_the_mouth_or_eyes_open_far_beyond_that_streamers_usual() {
        let mut track = stream(450, 0..0);
        // A streamer who always has the jaw a little open: 0.3 is nothing; 0.9 is a scream.
        for s in 0..300 {
            for look in track.looks[s].seen.iter_mut().flatten() {
                look.jaw = 0.3;
            }
        }
        for look in track.looks[150].seen.iter_mut().flatten() {
            look.jaw = 0.9;
        }
        finish(&mut track);
        assert!(
            track.expr[150] > 0.95 && track.expr[100] < 0.05,
            "{} {}",
            track.expr[150],
            track.expr[100]
        );
    }

    #[test]
    fn a_face_that_goes_behind_hands_for_a_moment_and_comes_back_is_a_reaction() {
        let mut track = stream(200, 0..0);
        track.looks[100] = Looks::default();
        track.looks[101] = Looks::default();
        finish(&mut track);
        assert!(track.expr[100] >= 0.6 && track.expr[101] >= 0.6);
        assert!(track.expr[50] < 0.1);
        // Gone for good (the streamer left) is not.
        let mut left = stream(200, 0..0);
        for s in 100..200 {
            left.looks[s] = Looks::default();
        }
        finish(&mut left);
        assert!(left.expr[110] < 0.1);
    }

    #[test]
    fn picks_that_fail_are_dropped_weak_ones_lose_points_and_the_rest_are_left_best_first() {
        use crate::gaming::windows::Signals;
        let mut track = stream(600, 100..130);
        for s in 300..306 {
            // A few dead seconds in a clip: weak.
            track.detail[s] = 1.0;
            track.still[s] = 0.2;
        }
        finish(&mut track);
        let signals = Signals {
            visual: Some(track),
            seconds: 600,
            ..Signals::default()
        };
        let pick = |start: f64, total: f32| {
            crate::gaming::shape::tests::a_pick_scored(start, start + 15.0, total)
        };
        // Good, friend on the camera, weak (6 dead seconds of 15), good but better scored than the weak one after its penalty.
        let mut picks = vec![
            pick(40.0, 8.0),
            pick(105.0, 9.5),
            pick(300.0, 9.0),
            pick(400.0, 8.0),
        ];
        let passed = apply(&mut picks, &signals);
        assert_eq!(
            passed,
            Passed {
                dropped: 1,
                weakened: 1,
                ..Passed::default()
            }
        );
        assert_eq!(picks.len(), 3);
        assert!(picks.iter().all(|p| p.start != 105.0));
        let weak = picks.iter().find(|p| p.start == 300.0).unwrap();
        assert!((weak.total - 7.5).abs() < 1e-4 && weak.adjustments.last().unwrap().points < 0.0);
        // Best first again: 8, 8, 7.5.
        assert!(picks.windows(2).all(|w| w[0].total >= w[1].total));
    }

    #[test]
    fn dark_footage_is_marked_down_a_little_by_how_dark_it_is_and_never_dropped_and_an_unmeasured_track_says_nothing(
    ) {
        use crate::gaming::windows::Signals;
        let mut track = stream(600, 0..0);
        // Lit from 0 to 99 s (mean grey 90), a dim night from 100 to 199 s (25), a very dark tunnel from 200 to 299 s (6), the rest not measured (-1).
        for s in 0..300 {
            track.bright[s] = if s < 100 {
                90.0
            } else if s < 200 {
                25.0
            } else {
                6.0
            };
        }
        finish(&mut track);
        let (mean, none) = dark_penalty(&track, 10, 40).map(|(m, p)| (m, p)).unwrap();
        assert!((mean - 90.0).abs() < 1e-3 && none == 0.0);
        let (_, dim) = dark_penalty(&track, 110, 140).unwrap();
        let (_, black) = dark_penalty(&track, 210, 240).unwrap();
        assert!(
            dim > 0.2 && dim < DARK_MOST && (black - DARK_MOST).abs() < 1e-6,
            "{dim} {black}"
        );
        // Not measured (or measured for under half of the seconds): nothing.
        assert!(
            dark_penalty(&track, 400, 430).is_none() && dark_penalty(&track, 280, 400).is_none()
        );
        // At the gate the dark ones lose only that, are never dropped, and a lit pick of a little less quality comes before a dark one of a little more.
        let signals = Signals {
            visual: Some(track),
            seconds: 600,
            ..Signals::default()
        };
        let pick = |start: f64, total: f32| {
            crate::gaming::shape::tests::a_pick_scored(start, start + 15.0, total)
        };
        let mut picks = vec![pick(110.0, 8.0), pick(10.0, 7.8), pick(210.0, 9.0)];
        let passed = apply(&mut picks, &signals);
        assert_eq!((passed.dropped, passed.darkened), (0, 2));
        assert_eq!(
            picks.iter().map(|p| p.start as i64).collect::<Vec<_>>(),
            vec![210, 10, 110]
        );
        // A dim pick just over the least a clip is kept at loses only what keeps it there: marked down behind the lit ones, never dropped for it.
        let mut near = vec![pick(110.0, super::super::limits::weakest_kept() + 0.1)];
        assert_eq!(darken(&mut near, &signals), 1);
        assert!(
            (near[0].total - super::super::limits::weakest_kept()).abs() < 1e-5,
            "{}",
            near[0].total
        );
        let mut under = vec![pick(110.0, super::super::limits::weakest_kept())];
        assert_eq!(darken(&mut under, &signals), 0);
        // (the 9 of the tunnel loses 0.6 and stays first: a great dark moment can still make it; the 8 of the night loses 0.4 and falls behind the lit 7.8)
        assert!(
            picks[0]
                .adjustments
                .last()
                .unwrap()
                .reason
                .starts_with(DARK_MARK)
                && picks[0].adjustments.last().unwrap().points < 0.0
        );
    }

    #[test]
    fn a_sharp_picture_that_does_not_move_at_all_is_dead_and_a_busy_one_that_moves_a_little_is_not_a_menu(
    ) {
        let mut track = stream(100, 0..0);
        // A sharp second (as sharp as the usual) that is frozen, or black: dead whatever it shows. The same second moving a little is alive.
        track.still[10] = 0.3;
        track.still[11] = 1.0;
        // A HUD or a chat box of nine lines: a menu when the picture holds still, play when it moves more than a held picture does.
        track.lines[20] = 9.0;
        track.still[20] = 1.5;
        track.lines[21] = 9.0;
        track.still[21] = 2.5;
        let usual = usual_detail(&track);
        assert!(dead_second(&track, usual, 10) && !dead_second(&track, usual, 11));
        assert!(dead_second(&track, usual, 20) && !dead_second(&track, usual, 21));
    }

    #[test]
    fn a_second_counts_for_all_in_a_ranking_a_weak_stretch_for_less_and_a_failing_one_for_nothing()
    {
        let mut track = stream(300, 0..0);
        // 100..130 is a pause screen, 200..204 a short dead stretch.
        for s in (100..130).chain(200..204) {
            track.detail[s] = 2.0;
            track.still[s] = 0.3;
        }
        finish(&mut track);
        // Each second counts for the ten seconds from it on.
        let factors = factors(&track, 0, 10);
        assert_eq!(
            (factors[50], factors[100], factors[195]),
            (1.0, 0.0, WEAK_FACTOR)
        );
        // A second the picture was not read for counts fully.
        let mut unread = track.clone();
        unread.covered[100] = false;
        assert_eq!(super::factors(&unread, 0, 10)[100], 1.0);
    }

    #[test]
    fn a_stream_whose_screens_are_mostly_dead_is_not_judged_by_them_and_a_find_never_loses_every_pick_to_the_gate(
    ) {
        use crate::gaming::windows::Signals;
        // A game whose picture holds still (cards, chess): seven seconds of ten are dead, so no clip of it is judged by that.
        let mut held = stream(300, 0..0);
        for s in 0..300 {
            if s % 10 < 7 {
                held.detail[s] = 2.0;
                held.still[s] = 0.3;
            }
        }
        finish(&mut held);
        assert!(mostly_dead(&held, usual_detail(&held)));
        assert!(check(&held, 100, 130).is_none());
        assert!(factors(&held, 0, 10).iter().all(|f| *f == 1.0));
        assert_eq!(dead_tail(&held, 100, 107, 2), None);
        let signals = Signals {
            visual: Some(held),
            seconds: 300,
            ..Signals::default()
        };
        let pick = |start: f64, total: f32| {
            crate::gaming::shape::tests::a_pick_scored(start, start + 15.0, total)
        };
        let mut picks = vec![pick(100.0, 8.0), pick(200.0, 7.0)];
        assert_eq!(apply(&mut picks, &signals), Passed::default());
        assert_eq!((picks[0].total, picks[1].total), (8.0, 7.0));
        // A normal stream with a few dead stretches in which every pick lands: the picks stay, with the points of a failing clip off.
        let mut track = stream(600, 0..0);
        for s in (100..130).chain(300..330) {
            track.detail[s] = 2.0;
            track.still[s] = 0.3;
        }
        finish(&mut track);
        assert!(!mostly_dead(&track, usual_detail(&track)));
        let signals = Signals {
            visual: Some(track),
            seconds: 600,
            ..Signals::default()
        };
        let mut every = vec![pick(105.0, 9.0), pick(305.0, 8.0)];
        let passed = apply(&mut every, &signals);
        assert_eq!(
            passed,
            Passed {
                dropped: 0,
                weakened: 2,
                ..Passed::default()
            }
        );
        assert_eq!(every.len(), 2);
        assert!(
            (every[0].total - 5.0).abs() < 1e-4 && (every[1].total - 4.0).abs() < 1e-4,
            "{:?}",
            every.iter().map(|p| p.total).collect::<Vec<_>>()
        );
        // One pick that does not fail is a reason to drop the ones that do, as before.
        let mut some = vec![pick(105.0, 9.0), pick(400.0, 8.0)];
        assert_eq!(
            apply(&mut some, &signals),
            Passed {
                dropped: 1,
                weakened: 0,
                ..Passed::default()
            }
        );
        assert_eq!(some.len(), 1);
    }

    #[test]
    fn a_stream_with_too_few_faces_has_no_usual_one() {
        assert!(usual_print(&[SPEED; 10]).is_none());
        let (print, radius) = usual_print(&[SPEED; 100]).unwrap();
        assert!(face::distance(&print, &SPEED) < 0.01 && radius > 0.0);
    }
}
