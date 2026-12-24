//! Clips that open or end on a screen with nothing in it.
//!
//! A clip of a stream can end on the game's loading screen: the streamer dies, the picture goes to the "wasted" screen and then to black
//! while the next scene loads, and the clip runs on for six seconds in which only the streamer's camera moves, until a new night scene
//! begins. Nobody watches that. The pass that finds dead ends from the picture's reading ([`super::gate::dead_tail`]) does not see it,
//! because the clip ends on the new scene, not on the black. So, for the clips that are final (after the stand-alone pass and the cut
//! back to the stretch of play), the game's picture is read again at the two ends of each clip, from the downloaded part of the stream,
//! and measured where only the game is (everywhere but the streamer's camera): how bright it is and how much it varies from pixel to pixel
//! (a black or near-black picture has neither), and whether it changes completely from one look to the next (a hard cut).
//!
//! A picture is also "empty" when it is a dark or flat screen that hardly changes from one look to the next (a loading screen with a spinner or a tip on
//! a dark background, a flat colour with a logo): the mean step of a pixel under [`STILL`] while the picture is dim ([`DIM_MEAN`]) and plain
//! ([`DIM_SPREAD`]) or flat whatever its brightness ([`FLAT_SPREAD`]). Dark gameplay is not that: something always moves in it, the camera, a light, a character, and
//! its steps are many times [`STILL`]; brightness alone never makes a picture empty.
//!
//! * a clip whose last seconds hold a black or empty stretch (two seconds or more, or any that runs to the end) ends where it starts, keeping
//!   up to [`MOST_KEPT`] seconds of it when the streamer is still reacting (words or a laugh), and ending on a finished line, never through a word;
//! * a clip never ends within [`AFTER_CUT`] seconds after a hard cut into another scene (the picture and the one before it have nothing in
//!   common): it ends before the cut;
//! * a clip never opens on a black stretch: it starts where the picture comes.
//!
//! A clip is never left under the least a clip is kept at ([`super::limits::shortest_kept`]), and never ends before its moment (the joke, the
//! striking second, the peak) has had [`AFTERMATH`] seconds: a clip that cannot be mended without that is left as it is, and the pick says why.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Result;

use super::limits::shortest_kept;
use super::visual::{self, Camera, FPS, HEIGHT, WIDTH};
use super::windows::Signals;
use crate::picks::{Adjustment, Pick};
use crate::speech::{Transcript, Word};

/// The mark an adjustment of this pass starts with.
pub const MARK: &str = "blank screen:";
/// A picture is black when its game part is this dark on average (of 255) and varies this little from pixel to pixel. Calibrated on the 18 clips of a
/// Twitch stream: its black loading screen reads 3 or less (12 at the fade), its dark night scenes and its red "wasted" screen 17 and brighter.
const BLACK_MEAN: f32 = 6.0;
const BLACK_SPREAD: f32 = 25.0;
/// A near-static screen: the game part changes from the look before by less than this on average per pixel (of 255). Calibrated on the Kick stream (clip 10's black
/// loading screen reads 0.0 to 0.1 for six seconds; the darkest night driving, 0.3 and up at every look, usually 3 or more).
const STILL: f32 = 0.25;
/// With it, a picture is a dark loading screen when it is this dim (mean, of 255) and this plain (spread), or a flat one whatever its brightness when its spread is under [`FLAT_SPREAD`].
const DIM_MEAN: f32 = 40.0;
const DIM_SPREAD: f32 = 45.0;
const FLAT_SPREAD: f32 = 10.0;
/// A hard cut into another scene: the game part differs from the look before this much (the mean step of a pixel, of 255) and has almost
/// nothing in common with it (the correlation of their 8 x 4 grids of brightness, 1 for the same picture), while the looks on both sides of it are calm (a
/// step under [`CALM`]): a fast turn of the game's camera changes the picture as much, look after look, and is not a cut. And the clip's last look is
/// not the picture from before the cut again (correlation under [`OTHER_SCENE`]). Calibrated on the 18 clips: four of them had a fast pan that
/// a plainer test took for a cut.
const CUT_CHANGE: f32 = 40.0;
const SAME_SCENE: f32 = 0.15;
const CALM: f32 = 20.0;
const OTHER_SCENE: f32 = 0.5;
/// A black stretch counts when it is in the last this many seconds of a clip (or runs into them), and is this long (any length when it runs to the end,
/// from [`LEAST_AT_END`]).
const TAIL: f64 = 10.0;
const LEAST_RUN: f64 = 2.0;
const LEAST_AT_END: f64 = 1.0;
/// How much of a black stretch is kept when the streamer is mid-reaction.
pub const MOST_KEPT: f64 = 1.5;
/// A clip does not end this soon after a hard cut.
pub const AFTER_CUT: f64 = 2.0;
/// The moment of a clip (its joke, its striking second) has at least this long to play out.
pub const AFTERMATH: f64 = 2.0;
/// A finished line that ends this much past what a black stretch keeps ([`MOST_KEPT`]) is still taken ("about a second and a half").
const SLACK: f64 = 0.25;
/// A black stretch at the start counts from this long.
const LEAST_AT_START: f64 = 0.5;
/// How far from each end the picture is read: the end needs the tail and a stretch before it (to find where a black one began), the start a few seconds.
const READ_END: f64 = 20.0;
const READ_START: f64 = 8.0;
/// A laugh or a scream in the sound counts from this strength, as in the cut checks.
const HEARD: f32 = 0.25;
const GRID: (usize, usize) = (8, 4);

/// What one look of the picture (a grey frame, [`FPS`] a second) says of its game part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// The mean brightness and the spread of it (the standard deviation), of 255.
    pub mean: f32,
    pub spread: f32,
    /// The mean step of a pixel from the look before (0 for the first).
    pub change: f32,
    /// The mean brightness of each block of a grid over the picture: -1 where the block is in the camera.
    grid: [f32; GRID.0 * GRID.1],
}

impl Look {
    /// A black or near-black picture.
    pub fn is_black(&self) -> bool {
        self.mean < BLACK_MEAN && self.spread < BLACK_SPREAD
    }

    /// A dark or flat picture that is not moving (see the module's words): a loading screen. (`change` is 0 for the first look of a read, so [`is_empty`] does not ask it of that one.)
    fn is_static_dull(&self) -> bool {
        self.change < STILL && self.is_dull_picture()
    }

    /// A dim, plain picture or a flat one, whether or not it moves.
    fn is_dull_picture(&self) -> bool {
        (self.mean < DIM_MEAN && self.spread < DIM_SPREAD) || self.spread < FLAT_SPREAD
    }
}

/// Whether the look at `index` shows nothing: black, or a dark or flat screen that is still.
fn is_empty(looks: &[Look], index: usize) -> bool {
    // (The first look has nothing before it: whether it is still is what the second look says of it.)
    let still = if index == 0 {
        looks[0].is_dull_picture() && looks.get(1).is_some_and(|next| next.change < STILL)
    } else {
        looks[index].is_static_dull()
    };
    looks[index].is_black() || still
}

/// The looks of grey frames of [`WIDTH`] x [`HEIGHT`], measured outside the camera's box (the whole picture when there is no camera).
pub fn looks(frames: &[u8], camera: Option<Camera>) -> Vec<Look> {
    let size = WIDTH * HEIGHT;
    let cam = visual::camera_box(camera);
    let in_cam = |x: usize, y: usize| {
        cam.is_some_and(|(x0, y0, x1, y1)| x >= x0 && x < x1 && y >= y0 && y < y1)
    };
    let mut found: Vec<Look> = Vec::new();
    for (index, frame) in frames.chunks_exact(size).enumerate() {
        let (mut sum, mut square, mut n) = (0f64, 0f64, 0f64);
        let mut blocks = [(0f64, 0f64); GRID.0 * GRID.1];
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if in_cam(x, y) {
                    continue;
                }
                let value = f64::from(frame[y * WIDTH + x]);
                sum += value;
                square += value * value;
                n += 1.0;
                let block = &mut blocks[y * GRID.1 / HEIGHT * GRID.0 + x * GRID.0 / WIDTH];
                block.0 += value;
                block.1 += 1.0;
            }
        }
        let mean = if n > 0.0 { sum / n } else { 0.0 };
        let spread = if n > 0.0 {
            (square / n - mean * mean).max(0.0).sqrt()
        } else {
            0.0
        };
        let mut grid = [-1f32; GRID.0 * GRID.1];
        for (cell, block) in grid.iter_mut().zip(blocks) {
            if block.1 > 0.0 {
                *cell = (block.0 / block.1) as f32;
            }
        }
        let change = match (index, frames.chunks_exact(size).nth(index.wrapping_sub(1))) {
            (0, _) | (_, None) => 0.0,
            (_, Some(before)) => {
                let (mut diff, mut n) = (0u64, 0u64);
                for y in 0..HEIGHT {
                    for x in 0..WIDTH {
                        if !in_cam(x, y) {
                            diff += u64::from(frame[y * WIDTH + x].abs_diff(before[y * WIDTH + x]));
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    diff as f32 / n as f32
                } else {
                    0.0
                }
            }
        };
        found.push(Look {
            mean: mean as f32,
            spread: spread as f32,
            change,
            grid,
        });
    }
    found
}

/// How alike two looks are: the correlation of their grids of brightness over the blocks both have (0 when too few, or when either is one flat colour).
pub fn alike(a: &Look, b: &Look) -> f32 {
    let pairs: Vec<(f32, f32)> = a
        .grid
        .iter()
        .zip(&b.grid)
        .filter(|(x, y)| **x >= 0.0 && **y >= 0.0)
        .map(|(x, y)| (*x, *y))
        .collect();
    if pairs.len() < 8 {
        return 0.0;
    }
    let n = pairs.len() as f32;
    let (ma, mb) = (
        pairs.iter().map(|p| p.0).sum::<f32>() / n,
        pairs.iter().map(|p| p.1).sum::<f32>() / n,
    );
    let (mut cov, mut va, mut vb) = (0f32, 0f32, 0f32);
    for (x, y) in pairs {
        cov += (x - ma) * (y - mb);
        va += (x - ma) * (x - ma);
        vb += (y - mb) * (y - mb);
    }
    if va < 1.0 || vb < 1.0 {
        return 0.0;
    }
    cov / (va * vb).sqrt()
}

/// Whether the look at `index` is a hard cut into another scene (see [`CUT_CHANGE`]).
fn is_cut(looks: &[Look], index: usize) -> bool {
    index > 0
        && looks[index].change >= CUT_CHANGE
        && alike(&looks[index - 1], &looks[index]) < SAME_SCENE
        && (index < 2 || looks[index - 1].change < CALM)
        && looks
            .get(index + 1)
            .map_or(true, |after| after.change < CALM)
}

/// The runs of empty looks (black, or a dark or flat screen that is still): from the first look of each to one past the last.
pub fn black_runs(looks: &[Look]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < looks.len() {
        if is_empty(looks, at) {
            let first = at;
            while at < looks.len() && is_empty(looks, at) {
                at += 1;
            }
            runs.push((first, at));
        } else {
            at += 1;
        }
    }
    runs
}

/// What was done with one end of a clip.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Fine,
    /// The new time, and what was wrong.
    Moved(f64, String),
    /// Something is wrong and cannot be mended without breaking a rule (the length, the moment): why.
    Left(String),
}

/// What the cut of a clip must keep.
#[derive(Clone, Copy)]
pub struct Keep {
    /// The moment's last second (the joke's, the striking second, the peak): the clip does not end sooner than [`AFTERMATH`] after it.
    pub moment_end: f64,
    /// The moment's first second: the clip does not start later than a second before it.
    pub moment_start: f64,
}

/// What the streamer does in the sound.
pub struct Heard<'a> {
    pub transcript: &'a Transcript,
    /// Whether a laugh or a scream is heard in the stream's second.
    pub reacting: &'a dyn Fn(usize) -> bool,
}

fn at(from: f64, index: usize) -> f64 {
    from + index as f64 / FPS as f64
}

/// The breath left after a word that ends at `end`: never into the next word.
fn breath(end: f64, words: &[Word]) -> f64 {
    let gap = words
        .iter()
        .find(|word| word.start >= end - 0.01)
        .map_or(9.0, |word| word.start - end);
    0.15f64.min((gap - 0.03).max(0.0))
}

/// The latest finished line that ends by `limit` and not before `floor`: the end of a sentence (a breath after it), else of a word, else `limit` itself
/// when it holds no word (`plain` is `limit` less its slack, the time to end at when nothing finished is in reach). `None` when nothing fits.
fn settled(transcript: &Transcript, limit: f64, plain: f64, floor: f64) -> Option<f64> {
    let words = &transcript.words;
    let sentence = transcript
        .sentences
        .iter()
        .rev()
        .find(|sentence| sentence.end + 0.01 <= limit)
        .map(|sentence| sentence.end);
    let word = words
        .iter()
        .rev()
        .find(|word| word.end + 0.01 <= limit)
        .map(|word| word.end);
    for end in [sentence, word].into_iter().flatten() {
        let end = (end + breath(end, words)).min(limit.max(end));
        if end >= floor {
            return Some(end);
        }
    }
    // Nothing finished is in reach: `plain` itself (the limit without its slack), if no word is being said then.
    let through_a_word = words
        .iter()
        .any(|word| word.start < plain - 0.01 && word.end > plain + 0.01);
    (plain >= floor && !through_a_word).then_some(plain)
}

/// Whether the streamer is mid-reaction in the stream seconds `from` to `to`: a word is said, or a laugh or a scream is heard.
fn reacting_in(heard: &Heard, from: f64, to: f64) -> bool {
    heard
        .transcript
        .words
        .iter()
        .any(|word| word.start < to && word.end > from)
        || (from.max(0.0) as usize..=to.max(0.0) as usize).any(|second| (heard.reacting)(second))
}

/// Where a clip whose picture reads `looks` (the first look at stream second `from`, the last just before the clip's `end`) ends, so that it
/// does not end on, or soon after, a screen with nothing in it.
pub fn end_for(
    looks: &[Look],
    from: f64,
    start: f64,
    end: f64,
    keep: Keep,
    heard: &Heard,
) -> Verdict {
    let floor = (start + shortest_kept()).max(keep.moment_end + AFTERMATH);
    let tail = end - TAIL;
    let runs = black_runs(looks);
    let reaches_end = |run: &(usize, usize)| at(from, run.1) >= end - 1.0 / FPS as f64 - 0.01;
    let wanted = |run: &&(usize, usize)| {
        let (first, last) = (at(from, run.0), at(from, run.1));
        last > tail
            && ((last - first >= LEAST_RUN && first < end - 0.5)
                || (reaches_end(run) && last - first >= LEAST_AT_END))
    };
    // A black stretch in the tail: the clip ends where it starts.
    if let Some(run) = runs.iter().find(wanted) {
        let black = at(from, run.0).max(start);
        let kept = if reacting_in(heard, black, black + MOST_KEPT) {
            MOST_KEPT
        } else {
            0.0
        };
        let mut plain = black + kept;
        let mut limit = plain + if kept > 0.0 { SLACK } else { 0.0 };
        // The moment's aftermath may run a little into the black (a "wasted" screen that fades to black): the clip then ends where the aftermath does, never after more than
        // [`MOST_KEPT`] seconds of the black, so that the rule of the aftermath and the rule of the black do not shut each other out.
        if plain < floor && floor - black <= MOST_KEPT {
            plain = floor;
            limit = floor + SLACK;
        }
        let why = format!("the clip's last seconds were a black or empty screen from {black:.1} s");
        return match settled(heard.transcript, limit.min(end), plain.min(end), floor) {
            Some(new) if new < end - 0.1 => Verdict::Moved(new, why),
            Some(_) => Verdict::Fine,
            None => Verdict::Left(format!("{why}, but ending there would cut the moment ({:.1} s) or leave the clip under {:.0} s", keep.moment_end, shortest_kept())),
        };
    }
    // A hard cut into another scene within the last seconds.
    let last = looks.len().saturating_sub(1);
    let cut = (1..looks.len()).rev().find(|index| {
        let moment = at(from, *index);
        end - moment < AFTER_CUT
            && end - moment > 0.0
            && is_cut(looks, *index)
            && alike(&looks[*index - 1], &looks[last]) < OTHER_SCENE
    });
    if let Some(index) = cut {
        let moment = at(from, index);
        let why = format!(
            "the clip ended {:.1} s after a hard cut into another scene (at {moment:.1} s)",
            end - moment
        );
        return match settled(heard.transcript, moment - 0.05, moment - 0.05, floor) {
            Some(new) if new < end - 0.1 => Verdict::Moved(new, why),
            Some(_) => Verdict::Fine,
            None => Verdict::Left(format!(
                "{why}, but ending before it would cut the moment or leave the clip under {:.0} s",
                shortest_kept()
            )),
        };
    }
    Verdict::Fine
}

/// Where a clip that opens on a black picture starts instead: where the picture comes, at the start of the line said then (a breath ahead of it),
/// when that is within three seconds of it.
pub fn start_for(
    looks: &[Look],
    from: f64,
    start: f64,
    end: f64,
    keep: Keep,
    heard: &Heard,
) -> Verdict {
    let black = (0..looks.len())
        .take_while(|index| is_empty(looks, *index))
        .count();
    if (black as f64) / (FPS as f64) < LEAST_AT_START {
        return Verdict::Fine;
    }
    let picture = at(from, black);
    // (Starting later than the first look of the picture by up to a breath is fine; a start through a word is not.)
    let sentence = heard
        .transcript
        .sentences
        .iter()
        .find(|sentence| sentence.start >= picture - 0.3)
        .filter(|sentence| sentence.start <= picture + 3.0)
        .map(|sentence| sentence.start);
    let word = heard
        .transcript
        .words
        .iter()
        .find(|word| word.start >= picture - 0.3)
        .filter(|word| word.start <= picture + 1.0)
        .map(|word| word.start);
    let new = match sentence.or(word) {
        Some(first) => first - 0.25f64.min(first - (picture - 0.3)).max(0.0),
        None => picture,
    }
    .max(start);
    let why = format!("the clip opened on a black or empty screen until {picture:.1} s");
    if end - new < shortest_kept() || new > keep.moment_start - 1.0 {
        return Verdict::Left(format!(
            "{why}, but starting after it would leave the clip under {:.0} s or cut its moment",
            shortest_kept()
        ));
    }
    Verdict::Moved(new, why)
}

/// What [`apply`] did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    /// Each clip that was changed or left, by its position among the picks: old and new ends, old and new starts.
    pub moved: Vec<Change>,
    pub left: usize,
    /// Clips whose picture could not be read (left as they were).
    pub unread: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub pick: usize,
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub why: String,
}

/// The moment of a pick: where its joke, striking second and peak are.
fn keep_of(pick: &Pick) -> Keep {
    let peak = pick
        .peak_at
        .map(|at| pick.start + f64::from(at) * (pick.end - pick.start));
    let joke = pick.joke.as_ref().map(|joke| (joke.start, joke.end));
    let (mut first, mut last) = (f64::MAX, f64::MIN);
    for time in [peak, pick.striking_at]
        .into_iter()
        .flatten()
        .chain(joke.iter().flat_map(|(a, b)| [*a, *b]))
    {
        first = first.min(time);
        last = last.max(time);
    }
    if first > last {
        // Nothing is known: the middle of the clip.
        first = (pick.start + pick.end) / 2.0;
        last = first;
    }
    Keep {
        moment_start: first,
        moment_end: last,
    }
}

/// The game picture at the ends of the clip `start..end`, from the downloaded part of the stream: the looks of the first [`READ_START`] seconds and of the
/// last [`READ_END`], each with the stream second of its first look. A part that is not on disk is an error.
pub fn read_ends(
    folder: &Path,
    manifest: &crate::intake::Manifest,
    start: f64,
    end: f64,
) -> Result<((f64, Vec<Look>), (f64, Vec<Look>))> {
    let one = |from: f64, to: f64| -> Result<(f64, Vec<Look>)> {
        let part = crate::layouts::scan::part_for(folder, manifest, from, to, super::LOOK_WIDTH)?;
        let camera = super::camera::saved_at(folder, (from + to) / 2.0)
            .filter(|found| !found.none)
            .map(|found| found.camera);
        let frames = visual::grey_frames(&part.file, part.file_from, to - from)?;
        Ok((from, looks(&frames, camera)))
    };
    let head_to = (start + READ_START).min(end);
    let tail_from = (end - READ_END).max(start);
    Ok((one(start, head_to)?, one(tail_from, end)?))
}

/// Mends the ends of the final `picks` that open or close on a screen with nothing in it (see the module's words). The picture is read from the
/// downloaded parts of the stream (fetched again when they are gone). Returns what was done; a clip whose picture cannot be read is left as it is.
pub fn apply(
    folder: &Path,
    picks: &mut [Pick],
    transcript: &Transcript,
    signals: &Signals,
    duration: f64,
    cancel: &AtomicBool,
) -> Result<Report> {
    let mut report = Report::default();
    if picks.is_empty() {
        return Ok(report);
    }
    let ranges: Vec<(f64, f64)> = picks
        .iter()
        .map(|pick| (pick.start.max(0.0), pick.end.min(duration)))
        .collect();
    let manifest =
        crate::intake::fetch_sections(folder, &ranges, super::LOOK_WIDTH, cancel, &mut |_| {})?;
    let reacting = |second: usize| {
        [&signals.audio.laugh, &signals.audio.scream]
            .iter()
            .any(|track| track.get(second).is_some_and(|value| *value >= HEARD))
    };
    let heard = Heard {
        transcript,
        reacting: &reacting,
    };
    for (index, pick) in picks.iter_mut().enumerate() {
        let ((head_from, head), (tail_from, tail)) =
            match read_ends(folder, &manifest, pick.start, pick.end) {
                Ok(read) => read,
                Err(error) => {
                    if crate::problem::Problem::is_cancelled(&error) {
                        return Err(error);
                    }
                    tracing::warn!("the ends of a clip were not read for blank screens: {error:#}");
                    report.unread += 1;
                    continue;
                }
            };
        let keep = keep_of(pick);
        let (old_start, old_end) = (pick.start, pick.end);
        let mut said: Vec<String> = Vec::new();
        let mut note = |text: String| said.push(text);
        let (mut start, mut end) = (pick.start, pick.end);
        match end_for(&tail, tail_from, start, end, keep, &heard) {
            Verdict::Moved(new, why) => {
                note(format!("{why}: end {end:.1} -> {new:.1} s"));
                end = new;
            }
            Verdict::Left(why) => {
                note(format!("left as it is: {why}"));
                report.left += 1;
            }
            Verdict::Fine => {}
        }
        match start_for(&head, head_from, start, end, keep, &heard) {
            Verdict::Moved(new, why) => {
                note(format!("{why}: start {start:.1} -> {new:.1} s"));
                start = new;
            }
            Verdict::Left(why) => {
                note(format!("left as it is: {why}"));
                report.left += 1;
            }
            Verdict::Fine => {}
        }
        if (start, end) != (old_start, old_end) {
            let moment = (keep.moment_start + keep.moment_end) / 2.0;
            super::shape::retarget(pick, transcript, start, end, moment.clamp(start, end));
        }
        for text in &said {
            pick.adjustments.push(Adjustment {
                points: 0.0,
                reason: format!("{MARK} {text}"),
            });
        }
        if (start, end) != (old_start, old_end) {
            report.moved.push(Change {
                pick: index,
                start: (old_start, start),
                end: (old_end, end),
                why: said.join("; "),
            });
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::Sentence;

    fn look(mean: f32, spread: f32, change: f32, shade: f32) -> Look {
        // A grid whose blocks vary with `shade` (so two shades are two different pictures).
        let mut grid = [0f32; GRID.0 * GRID.1];
        for (index, cell) in grid.iter_mut().enumerate() {
            *cell = if shade == 0.0 {
                5.0
            } else {
                40.0 + ((index as f32 * shade) % 150.0)
            };
        }
        Look {
            mean,
            spread,
            change,
            grid,
        }
    }
    fn play(shade: f32) -> Look {
        look(60.0, 50.0, 3.0, shade)
    }
    fn black() -> Look {
        look(1.0, 3.0, 0.0, 0.0)
    }
    /// `count` looks of the kind `make` makes.
    fn many(count: usize, make: impl Fn() -> Look) -> Vec<Look> {
        (0..count).map(|_| make()).collect()
    }

    fn transcript(lines: &[(&str, f64, f64)]) -> Transcript {
        let mut words = Vec::new();
        let mut sentences = Vec::new();
        for (text, start, end) in lines {
            let first_word = words.len();
            let pieces: Vec<&str> = text.split(' ').collect();
            let step = (end - start) / pieces.len() as f64;
            for (n, piece) in pieces.iter().enumerate() {
                words.push(Word {
                    text: (*piece).to_string(),
                    start: start + n as f64 * step,
                    end: start + (n + 1) as f64 * step - 0.05,
                    confidence: 1.0,
                });
            }
            sentences.push(Sentence {
                text: (*text).to_string(),
                start: *start,
                end: end - 0.05,
                first_word,
                word_count: pieces.len(),
            });
        }
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences,
        }
    }

    fn quiet(_second: usize) -> bool {
        false
    }

    #[test]
    fn a_black_picture_is_one_that_is_dark_and_flat_and_a_dark_scene_with_its_lights_is_not() {
        assert!(black().is_black());
        assert!(look(4.0, 14.0, 0.0, 1.0).is_black());
        // A night scene (dim but with its lights) and a bright one are not.
        assert!(!look(24.0, 52.0, 2.0, 1.0).is_black());
        assert!(!look(17.0, 24.0, 2.0, 1.0).is_black());
        assert!(!look(90.0, 5.0, 2.0, 1.0).is_black());
        assert_eq!(
            black_runs(&[play(1.0), black(), black(), play(1.0), black()]),
            vec![(1, 3), (4, 5)]
        );
    }

    #[test]
    fn a_dark_or_flat_screen_that_hardly_changes_is_empty_and_dark_gameplay_that_moves_is_not() {
        // A dark loading screen with a spinner: dim, plain, still.
        assert!(look(22.0, 30.0, 0.05, 1.0).is_static_dull());
        // A flat bright screen with a logo, still.
        assert!(look(180.0, 6.0, 0.0, 1.0).is_static_dull());
        // Dark gameplay: the steps are many times the still limit even in the darkest night driving (the Kick stream's read 0.3 or more, mostly over 3).
        assert!(!look(15.0, 25.0, 1.5, 1.0).is_static_dull());
        assert!(!look(15.0, 25.0, 0.4, 1.0).is_static_dull());
        // A bright, detailed picture that holds still (a pause screen) is not a loading screen by this rule, and neither is a dim but detailed one.
        assert!(!look(100.0, 45.0, 0.0, 1.0).is_static_dull());
        assert!(!look(30.0, 60.0, 0.0, 1.0).is_static_dull());
        // Brightness alone never counts: a dim, moving picture is play.
        assert!(!look(8.0, 30.0, 6.0, 1.0).is_static_dull());
        // Runs: the first look of a read is judged by the second, and a dull stretch is a run as a black one is.
        let mut looks = many(FPS, || play(1.0));
        looks.extend(many(3 * FPS, || look(22.0, 30.0, 0.05, 1.0)));
        looks.extend(many(FPS, || play(1.0)));
        assert_eq!(black_runs(&looks), vec![(FPS, 4 * FPS)]);
        assert_eq!(
            black_runs(&[
                look(22.0, 30.0, 0.0, 1.0),
                look(22.0, 30.0, 0.0, 1.0),
                play(1.0)
            ]),
            vec![(0, 2)]
        );
    }

    #[test]
    fn a_clip_that_ends_on_a_dark_loading_screen_ends_where_it_starts_and_dark_play_is_left_alone()
    {
        let transcript = transcript(&[("so that is it", 108.0, 111.8)]);
        let heard = Heard {
            transcript: &transcript,
            reacting: &quiet,
        };
        let keep = Keep {
            moment_start: 90.0,
            moment_end: 92.0,
        };
        // 12 s of play from 100 s, then 6 s of a dark loading screen with a tip (not black: it has a spinner and text), to the clip's end at 118 s.
        let mut loading = many(12 * FPS, || play(1.0));
        loading.extend(many(6 * FPS, || look(20.0, 32.0, 0.05, 2.0)));
        match end_for(&loading, 100.0, 80.0, 118.0, keep, &heard) {
            Verdict::Moved(end, why) => {
                assert!(end > 111.7 && end <= 112.0, "{end}");
                assert!(why.contains("black or empty screen from 112.0"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        // The same dark scene but moving (night driving) is play: the clip is as it is.
        let mut night = many(12 * FPS, || play(1.0));
        night.extend(many(6 * FPS, || look(20.0, 32.0, 2.5, 2.0)));
        assert_eq!(
            end_for(&night, 100.0, 80.0, 118.0, keep, &heard),
            Verdict::Fine
        );
        // A clip that opens on one starts where the picture comes.
        let mut opening = many(3 * FPS, || look(20.0, 32.0, 0.05, 2.0));
        opening.extend(many(5 * FPS, || play(1.0)));
        assert!(
            matches!(start_for(&opening, 100.0, 100.0, 150.0, Keep { moment_start: 130.0, moment_end: 132.0 }, &Heard { transcript: &Transcript { words: vec![], sentences: vec![], ..transcript.clone() }, reacting: &quiet }), Verdict::Moved(start, _) if (start - 103.0).abs() < 0.01)
        );
    }

    #[test]
    fn a_wasted_screen_that_fades_to_black_inside_the_aftermath_ends_the_clip_at_the_end_of_the_aftermath(
    ) {
        // The moment ends at 91 s; the picture is black from 91.75 s (to 98 s), the clip 70..110 ends in the next scene. The aftermath runs to 93 s, 1.25 s into the black.
        let silent = Transcript {
            words: vec![],
            sentences: vec![],
            language: "en".into(),
            model: "test".into(),
        };
        let heard = Heard {
            transcript: &silent,
            reacting: &quiet,
        };
        let mut looks = many(7 * FPS + 3, || play(1.0));
        looks.extend(many(7 * FPS, black));
        looks.extend(many(6 * FPS, || play(3.0)));
        let keep = Keep {
            moment_start: 89.0,
            moment_end: 91.0,
        };
        match end_for(&looks, 84.0, 70.0, 104.5, keep, &heard) {
            Verdict::Moved(end, _) => assert!((end - 93.0).abs() < 0.01, "{end}"),
            other => panic!("{other:?}"),
        }
        // With the black starting more than 1.5 s before the aftermath ends, the clip is left (the moment would be cut).
        let late = Keep {
            moment_start: 94.0,
            moment_end: 96.0,
        };
        assert!(matches!(
            end_for(&looks, 84.0, 70.0, 104.5, late, &heard),
            Verdict::Left(_)
        ));
    }

    #[test]
    fn a_clip_whose_last_seconds_go_black_before_a_new_scene_ends_where_the_black_starts() {
        // Looks from stream second 100: 9 s of play, 6 s of black, 4 s of a new scene; the clip is 70..119 and ends in the new scene.
        let mut looks = many(9 * FPS, || play(1.0));
        looks.extend(many(6 * FPS, black));
        looks.extend(many(4 * FPS, || play(3.0)));
        let transcript = transcript(&[
            ("Did you hear that curse too", 106.0, 108.5),
            ("That is a crazy timing death", 109.0, 112.0),
        ]);
        let heard = Heard {
            transcript: &transcript,
            reacting: &quiet,
        };
        let keep = Keep {
            moment_start: 100.0,
            moment_end: 102.0,
        };
        // The streamer talks through the first of the black: the end is the last finished line within 1.5 s of it, not a cut through the next.
        match end_for(&looks, 100.0, 70.0, 119.0, keep, &heard) {
            Verdict::Moved(end, why) => {
                assert!(end > 108.4 && end < 109.2, "{end}");
                assert!(why.contains("black or empty screen from 109.0"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        // Nobody reacting in the black: the end is just before it.
        let silent = Transcript {
            words: vec![],
            sentences: vec![],
            ..transcript.clone()
        };
        let heard = Heard {
            transcript: &silent,
            reacting: &quiet,
        };
        match end_for(&looks, 100.0, 70.0, 119.0, keep, &heard) {
            Verdict::Moved(end, _) => assert!((end - 109.0).abs() < 0.01, "{end}"),
            other => panic!("{other:?}"),
        }
        // A laugh heard in the first of the black keeps up to 1.5 s of it.
        let laughing = |second: usize| second == 109;
        let heard = Heard {
            transcript: &silent,
            reacting: &laughing,
        };
        match end_for(&looks, 100.0, 70.0, 119.0, keep, &heard) {
            Verdict::Moved(end, _) => assert!((end - 110.5).abs() < 0.01, "{end}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_short_flash_of_black_in_the_middle_of_play_does_not_move_the_end_and_one_that_runs_to_the_end_does(
    ) {
        let transcript = transcript(&[("something", 90.0, 92.0)]);
        let heard = Heard {
            transcript: &transcript,
            reacting: &quiet,
        };
        let keep = Keep {
            moment_start: 100.0,
            moment_end: 102.0,
        };
        let mut flash = many(10 * FPS, || play(1.0));
        flash.extend(many(FPS, black));
        flash.extend(many(9 * FPS, || play(1.0)));
        assert_eq!(
            end_for(&flash, 100.0, 70.0, 120.0, keep, &heard),
            Verdict::Fine
        );
        // A second and a half of black at the very end is a dead end.
        let mut at_end = many(18 * FPS, || play(1.0));
        at_end.extend(many(FPS + 2, black));
        assert!(
            matches!(end_for(&at_end, 100.0, 70.0, 119.6, keep, &heard), Verdict::Moved(end, _) if (end - 118.0).abs() < 0.01)
        );
    }

    #[test]
    fn a_clip_is_never_cut_under_its_least_length_or_before_its_moment_has_played_out() {
        let transcript = transcript(&[("a line", 80.0, 82.0)]);
        let heard = Heard {
            transcript: &transcript,
            reacting: &quiet,
        };
        let mut looks = many(9 * FPS, || play(1.0));
        looks.extend(many(10 * FPS, black));
        // Black from 109 s in a clip of 90..119: ending there leaves 19 s (fine); of 100..119, 9 s (under 15): left.
        let keep = Keep {
            moment_start: 95.0,
            moment_end: 97.0,
        };
        assert!(matches!(
            end_for(&looks, 100.0, 90.0, 119.0, keep, &heard),
            Verdict::Moved(..)
        ));
        assert!(
            matches!(end_for(&looks, 100.0, 100.0, 119.0, keep, &heard), Verdict::Left(note) if note.contains("under 15"))
        );
        // The moment's last second is 109.5 s: the clip needs 2 s of aftermath, which is 2.5 s into the black (more than the 1.5 s of it that is kept), so it cannot end at 109.
        let late = Keep {
            moment_start: 106.0,
            moment_end: 109.5,
        };
        assert!(
            matches!(end_for(&looks, 100.0, 70.0, 119.0, late, &heard), Verdict::Left(note) if note.contains("moment"))
        );
    }

    #[test]
    fn a_clip_does_not_end_within_two_seconds_after_a_hard_cut_into_another_scene_but_a_cut_inside_the_same_scene_is_fine(
    ) {
        let transcript = transcript(&[("first line", 100.0, 104.0), ("then more", 105.0, 107.0)]);
        let heard = Heard {
            transcript: &transcript,
            reacting: &quiet,
        };
        let keep = Keep {
            moment_start: 90.0,
            moment_end: 92.0,
        };
        let mut cut = many(8 * FPS, || play(1.0));
        let mut new_scene = play(50.0);
        assert!(
            alike(&play(1.0), &new_scene) < SAME_SCENE,
            "{}",
            alike(&play(1.0), &new_scene)
        );
        new_scene.change = 80.0;
        cut.push(new_scene);
        cut.extend(many(FPS + 1, || play(50.0)));
        // 8 s of play from 100 s, a cut at 108 s, the clip ends at 109.5 s.
        match end_for(&cut, 100.0, 80.0, 109.5, keep, &heard) {
            Verdict::Moved(end, why) => {
                assert!(end <= 107.95 && end > 106.9, "{end}");
                assert!(why.contains("hard cut"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        // 3 s after the cut is far enough.
        assert_eq!(
            end_for(&cut, 100.0, 80.0, 111.0, keep, &heard),
            Verdict::Fine
        );
        // The same picture after a big change (a camera whip inside one scene) is not another scene.
        let mut same = many(8 * FPS, || play(1.0));
        let mut whip = play(1.0);
        whip.change = 80.0;
        same.push(whip);
        same.extend(many(FPS + 1, || play(1.0)));
        assert_eq!(
            end_for(&same, 100.0, 80.0, 109.5, keep, &heard),
            Verdict::Fine
        );
        // A fast pan (the picture changing a lot at every look, with nothing in common between looks) is not a cut either, even at 2 s from the end.
        let mut pan = many(6 * FPS, || play(1.0));
        for n in 0..(3 * FPS) {
            let mut turning = play(1.0 + n as f32 * 2.0);
            turning.change = 55.0;
            pan.push(turning);
        }
        assert_eq!(
            end_for(&pan, 100.0, 80.0, 109.5, keep, &heard),
            Verdict::Fine
        );
    }

    #[test]
    fn a_clip_that_opens_on_black_starts_where_the_picture_comes_at_the_start_of_a_line() {
        let transcript = transcript(&[("so here we go", 52.9, 54.5), ("and more", 56.0, 57.0)]);
        let heard = Heard {
            transcript: &transcript,
            reacting: &quiet,
        };
        let keep = Keep {
            moment_start: 80.0,
            moment_end: 82.0,
        };
        let mut looks = many(3 * FPS, black);
        looks.extend(many(5 * FPS, || play(1.0)));
        // Black for 3 s from 50 s: the picture is at 53 s, the line starts at 52.9 s (inside the 0.3 s before it): start a breath ahead of that.
        match start_for(&looks, 50.0, 50.0, 110.0, keep, &heard) {
            Verdict::Moved(start, why) => {
                assert!(start >= 52.65 && start <= 52.9, "{start}");
                assert!(why.contains("black or empty screen until 53.0"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        // A clip that does not open on black is as it is, and a shorter clip is left.
        assert_eq!(
            start_for(
                &many(8 * FPS, || play(1.0)),
                50.0,
                50.0,
                110.0,
                keep,
                &heard
            ),
            Verdict::Fine
        );
        assert!(matches!(
            start_for(&looks, 50.0, 50.0, 66.0, keep, &heard),
            Verdict::Left(_)
        ));
    }

    #[test]
    fn the_looks_of_a_frame_are_measured_outside_the_camera_and_a_black_game_with_a_moving_camera_is_black(
    ) {
        let size = WIDTH * HEIGHT;
        // The camera covers the left half and is bright; the game is black.
        let camera = Camera {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        };
        let mut frame = vec![0u8; size];
        for y in 0..HEIGHT {
            for x in 0..WIDTH / 2 {
                frame[y * WIDTH + x] = 200;
            }
        }
        let found = looks(&[frame.clone(), frame].concat(), Some(camera));
        assert_eq!(found.len(), 2);
        assert!(found[0].is_black() && found[0].mean < 1.0);
        // With no camera the whole picture counts and it is not black.
        let whole = looks(&vec![100u8; size], None);
        assert!(!whole[0].is_black() && whole[0].spread < 1.0);
    }
}
