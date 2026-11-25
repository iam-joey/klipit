//! Beats of a track: where the pulse falls, found cheaply from the sound itself, and a helper that moves cuts onto them.
//!
//! The track is split into a low band (the kick) and the rest; each band's energy is followed in 5 ms steps, and the
//! rises in it make the onset curve. The tempo is the spacing whose comb of beats collects the most onset, between 60
//! and 200 BPM (found from how the curve repeats, with a pull towards 70 to 160 so that a half or a double of the pulse is not
//! picked, and then fitted finely); the phase is where that comb sits. Each beat of the grid is then moved onto the strongest onset next to it. A track that keeps its tempo
//! (loops, beds, most songs the study found) comes out right; one that drifts keeps its beats close but not exact.

use serde::{Deserialize, Serialize};

use super::dsp::{energy, Biquad};

/// The onset curve is kept in steps of this many seconds.
const HOP: f64 = 0.005;
const SLOWEST: f64 = 60.0;
const FASTEST: f64 = 200.0;
/// The tempo most beds sit around, and how many octaves of room round it before the pull is strong.
const USUAL: f64 = 112.0;
const SPREAD: f64 = 0.8;
/// A beat is moved onto an onset this close (seconds) to the grid.
const SNAP: f64 = 0.03;
/// Only this much of a track is listened to.
pub const LISTEN_SECONDS: f64 = 120.0;

/// What listening to a track found. Kept with the track, so it is done once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    pub bpm: f64,
    /// Beat times in seconds from the start of the track (as far as it was listened to).
    pub beats: Vec<f64>,
    /// How long the track is, as far as it was listened to.
    pub seconds: f64,
    /// Where its strongest section starts (the drop: the sound steps up to the loudest stretch), on a beat, in seconds. `None` for a
    /// track that stays level, such as a loop.
    #[serde(default)]
    pub drop: Option<f64>,
}

/// The sound is followed in steps of this many seconds to find its drop.
const LEVEL_STEP: f64 = 0.5;
/// A drop compares the stretch after it with the same length before it.
const SECTION_SECONDS: f64 = 8.0;
/// The least a section must step up by, in dB, to be a drop.
const DROP_DB: f64 = 3.0;
/// A drop is not at the very start: the first seconds only have nothing before them.
const FIRST_DROP_SECONDS: f64 = 2.0;

/// Where the sound steps up the most: the start of the stretch whose level is the furthest above the stretch before it, among the stretches
/// that are among the louder half of the track. `None` when no step is as big as [`DROP_DB`].
fn drop_at(samples: &[f32], rate: u32) -> Option<f64> {
    let step = (f64::from(rate) * LEVEL_STEP) as usize;
    let levels: Vec<f64> = energy(samples, step)
        .into_iter()
        .map(|power| 10.0 * power.max(1e-12).log10())
        .collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let median = *sorted.get(sorted.len() / 2)?;
    let (section, first) = (
        (SECTION_SECONDS / LEVEL_STEP) as usize,
        (FIRST_DROP_SECONDS / LEVEL_STEP) as usize,
    );
    let mean = |from: usize, to: usize| levels[from..to].iter().sum::<f64>() / (to - from) as f64;
    (first..levels.len().saturating_sub(section))
        .map(|at| {
            (
                at,
                mean(at, at + section) - mean(at.saturating_sub(section), at),
            )
        })
        .filter(|(at, rise)| *rise >= DROP_DB && mean(*at, at + section) > median)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(at, _)| at as f64 * LEVEL_STEP)
}

/// How much the sound rises at each step: the low band and the whole sound, in log energy, summed.
fn onsets(samples: &[f32], rate: u32) -> Vec<f64> {
    let hop = (f64::from(rate) * HOP) as usize;
    let low = Biquad::low_pass(180.0, rate).run(samples);
    let bands = [energy(&low, hop), energy(samples, hop)];
    let mut flux = vec![0.0; bands[0].len()];
    for band in &bands {
        let mean = (band.iter().sum::<f64>() / band.len().max(1) as f64).max(1e-12);
        let log: Vec<f64> = band.iter().map(|e| (1.0 + 10.0 * e / mean).ln()).collect();
        for (at, pair) in log.windows(2).enumerate() {
            flux[at + 1] += (pair[1] - pair[0]).max(0.0);
        }
    }
    // What stands out from its own surroundings (a second either side) is the onset.
    let wide = (1.0 / HOP) as usize;
    let sums: Vec<f64> = std::iter::once(0.0)
        .chain(flux.iter().scan(0.0, |total, value| {
            *total += value;
            Some(*total)
        }))
        .collect();
    (0..flux.len())
        .map(|at| {
            let (from, to) = (at.saturating_sub(wide), (at + wide).min(flux.len()));
            let local = (sums[to] - sums[from]) / (to - from).max(1) as f64;
            (flux[at] - local).max(0.0)
        })
        .collect()
}

/// The onset curve at fractional position `at` (in steps).
fn value(curve: &[f64], at: f64) -> f64 {
    if at < 0.0 {
        return 0.0;
    }
    let (low, share) = (at.floor() as usize, at.fract());
    match (curve.get(low), curve.get(low + 1)) {
        (Some(a), Some(b)) => a * (1.0 - share) + b * share,
        (Some(a), None) => *a,
        _ => 0.0,
    }
}

/// How much onset a comb of beats `period` steps apart, the first at `phase`, collects.
fn comb(curve: &[f64], period: f64, phase: f64) -> f64 {
    let count = ((curve.len() as f64 - phase) / period).floor().max(0.0) as usize;
    (0..count)
        .map(|k| value(curve, phase + k as f64 * period))
        .sum::<f64>()
        / count.max(1) as f64
}

/// How alike the curve is to itself `lag` steps later (a curve blurred over a few steps, so that a tempo that is a little off still agrees).
fn likeness(blurred: &[f64], lag: usize) -> f64 {
    let n = blurred.len().saturating_sub(lag);
    blurred[..n]
        .iter()
        .zip(&blurred[lag..])
        .map(|(a, b)| a * b)
        .sum::<f64>()
        / n.max(1) as f64
}

/// The best comb: its period and its phase, in steps. The tempo is looked for in how the curve repeats (with the pull towards the usual tempos), then the period is fitted finely round it, since a
/// beat that is a hundredth of a step out each time is a whole step out after a hundred beats.
fn best_comb(curve: &[f64]) -> Option<(f64, f64)> {
    let (slow, fast) = (
        (60.0 / FASTEST / HOP) as usize,
        (60.0 / SLOWEST / HOP) as usize,
    );
    if curve.len() < fast * 4 {
        return None;
    }
    let blurred: Vec<f64> = (0..curve.len())
        .map(|at| {
            (at.saturating_sub(2)..(at + 3).min(curve.len()))
                .map(|i| curve[i])
                .sum()
        })
        .collect();
    let pull = |period: f64| {
        let octaves = (60.0 / (period * HOP) / USUAL).log2();
        (-(octaves / SPREAD).powi(2) / 2.0).exp()
    };
    let rough = (slow..=fast).max_by(|a, b| {
        (likeness(&blurred, *a) * pull(*a as f64))
            .total_cmp(&(likeness(&blurred, *b) * pull(*b as f64)))
    })? as f64;
    let mut best: Option<(f64, f64, f64)> = None;
    let mut period = rough - 1.0;
    while period <= rough + 1.0 {
        let mut phase = 0.0;
        while phase < period {
            let score = comb(curve, period, phase);
            if best.is_none_or(|(top, _, _)| score > top) {
                best = Some((score, period, phase));
            }
            phase += 0.5;
        }
        period += 0.01;
    }
    best.map(|(_, period, phase)| (period, phase))
}

/// Listens to `samples` (mono, at `rate`) and finds the tempo and the beats. `None` when the sound is too short or has no pulse.
pub fn analyse(samples: &[f32], rate: u32) -> Option<Analysis> {
    let listened = &samples[..samples
        .len()
        .min((LISTEN_SECONDS * f64::from(rate)) as usize)];
    let curve = onsets(listened, rate);
    if curve.iter().sum::<f64>() <= 0.0 {
        return None;
    }
    let (period, phase) = best_comb(&curve)?;
    let seconds = listened.len() as f64 / f64::from(rate);
    // Each beat of the grid goes to the strongest onset within SNAP of it, when there is one.
    let reach = (SNAP / HOP) as i64;
    let beats: Vec<f64> = (0..)
        .map(|k| phase + f64::from(k) * period)
        .take_while(|at| at * HOP < seconds)
        .map(|at| {
            let centre = at.round() as i64;
            let near = (centre - reach..=centre + reach)
                .filter(|step| *step >= 0)
                .max_by(|a, b| value(&curve, *a as f64).total_cmp(&value(&curve, *b as f64)))
                .filter(|step| value(&curve, *step as f64) > 0.0);
            // Kept to the millisecond, so that what is saved reads back as it was.
            (near.map_or(at * HOP, |step| step as f64 * HOP) * 1000.0).round() / 1000.0
        })
        .collect();
    // The drop goes onto the beat next to it, so that the bar the strongest section opens on starts on a beat.
    let drop = drop_at(listened, rate).map(|at| nearest(&beats, at).unwrap_or(at));
    Some(Analysis {
        bpm: (60.0 / (period * HOP) * 10.0).round() / 10.0,
        beats,
        seconds: (seconds * 1000.0).round() / 1000.0,
        drop,
    })
}

/// The beat nearest to `time`.
pub fn nearest(beats: &[f64], time: f64) -> Option<f64> {
    let at = beats.partition_point(|beat| *beat < time);
    [at.checked_sub(1), Some(at)]
        .into_iter()
        .flatten()
        .filter_map(|index| beats.get(index).copied())
        .min_by(|a, b| (a - time).abs().total_cmp(&(b - time).abs()))
}

/// Moves a moment onto the nearest beat, if one is within `reach` seconds and the move stays inside `room` (the earliest and
/// latest the moment may be, such as the silence a cut may sit anywhere in). Otherwise it stays where it was.
pub fn snap(time: f64, room: (f64, f64), beats: &[f64], reach: f64) -> f64 {
    let (earliest, latest) = room;
    // The beats the room holds, and the one closest to the moment among them.
    let inside: Vec<f64> = beats
        .iter()
        .copied()
        .filter(|beat| (earliest..=latest).contains(beat))
        .collect();
    match nearest(&inside, time) {
        Some(beat) if (beat - time).abs() <= reach => beat,
        _ => time,
    }
}

/// `times` moved onto the beats (see [`snap`]), each inside its own room. How many ended up on a beat is the second value.
pub fn align(times: &[(f64, (f64, f64))], beats: &[f64], reach: f64) -> (Vec<f64>, usize) {
    let moved: Vec<f64> = times
        .iter()
        .map(|(time, room)| snap(*time, *room, beats, reach))
        .collect();
    let on = moved
        .iter()
        .filter(|time| nearest(beats, **time).is_some_and(|beat| (beat - **time).abs() < 1e-9))
        .count();
    (moved, on)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click track: a short burst every `period` seconds from `first`, for `seconds`.
    fn clicks(bpm: f64, first: f64, seconds: f64) -> Vec<f32> {
        let rate = 48_000.0;
        let mut samples = vec![0.0f32; (seconds * rate) as usize];
        let mut at = first;
        while at < seconds - 0.05 {
            for i in 0..600 {
                let t = f64::from(i) / rate;
                samples[(at * rate) as usize + i as usize] =
                    ((std::f64::consts::TAU * 90.0 * t).sin() * (-t * 120.0).exp()) as f32;
            }
            at += 60.0 / bpm;
        }
        samples
    }

    #[test]
    fn a_click_track_gives_its_tempo_and_beats_on_the_clicks() {
        for (bpm, first) in [(120.0, 0.3), (96.0, 0.11), (140.0, 0.45)] {
            let found = analyse(&clicks(bpm, first, 24.0), 48_000).unwrap();
            assert!(
                (found.bpm - bpm).abs() < 1.0,
                "{bpm} BPM found as {}",
                found.bpm
            );
            // Each real click has a beat within 15 ms, and no beat is far from a click.
            let period = 60.0 / bpm;
            for beat in found.beats.iter().skip(1) {
                let off = (beat - first).rem_euclid(period);
                assert!(
                    off.min(period - off) < 0.015,
                    "{bpm}: beat at {beat} is off the clicks by {off}"
                );
            }
            assert!(
                found.beats.len() as f64 > 20.0 / period,
                "{} beats",
                found.beats.len()
            );
        }
    }

    #[test]
    fn the_drop_is_where_the_sound_steps_up_and_a_level_sound_has_none() {
        let tone = |seconds: f64, amplitude: f32| -> Vec<f32> {
            (0..(seconds * 48_000.0) as usize)
                .map(|i| amplitude * (i as f32 * 0.05).sin())
                .collect()
        };
        let quiet_then_loud = [tone(12.0, 0.05), tone(20.0, 0.5)].concat();
        let at = drop_at(&quiet_then_loud, 48_000).unwrap();
        assert!((at - 12.0).abs() <= 1.0, "{at}");
        assert_eq!(drop_at(&tone(30.0, 0.3), 48_000), None);
        // Loud then quiet is a fall, not a drop.
        assert_eq!(
            drop_at(&[tone(20.0, 0.5), tone(12.0, 0.05)].concat(), 48_000),
            None
        );
    }

    #[test]
    fn silence_and_a_sound_too_short_have_no_beats() {
        assert!(analyse(&vec![0.0; 48_000 * 10], 48_000).is_none());
        assert!(analyse(&clicks(120.0, 0.1, 1.0), 48_000).is_none());
    }

    #[test]
    fn a_moment_moves_onto_the_nearest_beat_only_inside_its_room_and_reach() {
        let beats = [1.0, 1.5, 2.0, 2.5];
        assert_eq!(nearest(&beats, 1.7), Some(1.5));
        assert_eq!(nearest(&beats, 9.0), Some(2.5));
        assert_eq!(nearest(&[], 1.0), None);
        // Within reach and room: moved.
        assert_eq!(snap(1.45, (1.2, 1.9), &beats, 0.1), 1.5);
        // The beat is out of the room (a cut may not move into a word): stays.
        assert_eq!(snap(1.45, (1.2, 1.4), &beats, 0.1), 1.45);
        // Too far: stays.
        assert_eq!(snap(1.75, (1.0, 2.5), &beats, 0.1), 1.75);
        let (moved, on) = align(&[(1.45, (1.0, 2.0)), (1.75, (1.7, 1.8))], &beats, 0.1);
        assert_eq!((moved, on), (vec![1.5, 1.75], 1));
    }
}
