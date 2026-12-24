//! What the stream's sound says about a reaction, beyond how loud it is: a shout (loud, with the sound pushed into the shouting
//! range), laughter (a loud, deeply pulsing sound at the rhythm of "ha ha ha"), and a silence that is broken (quiet, then an
//! explosion). One number from 0 to 1 for each of them for every second of the stream.
//!
//! None of this knows words. The laugh and the shout are measured from the sound's shape, so they are signs and not proofs: a
//! game explosion can look like a shout and a rhythmic game sound like a laugh. The picture, the chat and the words check them.

use std::f64::consts::PI;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::intake::media;
use crate::problem::{Code, Problem};

const RATE: u32 = 16_000;
/// The sound is decoded this many seconds at a time, so a six-hour stream never sits in memory whole.
const PIECE_SECONDS: f64 = 600.0;
/// One envelope value covers this many samples (10 ms).
const HOP: usize = 160;
const HOPS_PER_SECOND: usize = RATE as usize / HOP;
const SILENCE_DB: f32 = -80.0;
/// Laughter pulses at about 3 to 8 times a second: the envelope is compared with itself this many hops apart.
const LAUGH_LAGS: std::ops::RangeInclusive<usize> = 12..=30;
/// The envelope is read over a window this many hops long (1.5 s) when looking for a pulse.
const LAUGH_WINDOW: usize = 150;
/// What is usual is the middle value of this many seconds each side.
const USUAL: usize = 30;
/// A burst is measured against the quietest second of this many before it.
pub const BEFORE: usize = 3;

/// For every second of the stream, from 0 to 1 unless it says dB.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// The sound's level, in dB.
    pub level: Vec<f32>,
    /// How far above the usual level of the minute around it, in dB (never below 0).
    pub jump: Vec<f32>,
    /// How rare that jump is in this stream, from 0 to 1 (a stream that is loud all the time needs a bigger one).
    pub loud: Vec<f32>,
    /// A shout: well above the usual level, with the sound pushed up into the shouting range.
    pub scream: Vec<f32>,
    /// Laughter: loud for the moment, deeply pulsing at the rhythm of a laugh.
    pub laugh: Vec<f32>,
    /// Quiet, then an explosion: a rise out of the quietest of the seconds before.
    pub burst: Vec<f32>,
}

impl Track {
    pub fn seconds(&self) -> usize {
        self.level.len()
    }

    /// A few values spread over the track, to tell one track from another.
    pub fn strength_sample(&self) -> Vec<f32> {
        (0..self.seconds())
            .step_by(97)
            .map(|second| self.strength(second))
            .collect()
    }

    /// The strength of the sound for a second: the strongest of its signs, with the next strongest counted a little too, so that a
    /// second that is a shout and a burst and a laugh is worth more than one that is only loud.
    pub fn strength(&self, second: usize) -> f32 {
        self.strength_weighted(second, &[1.0; 4])
    }

    /// The same with each sign (loud, scream, burst, laugh) weighed by how far this stream's chat bears it out (see [`super::lag`]).
    pub fn strength_weighted(&self, second: usize, trust: &[f32; 4]) -> f32 {
        let mut signs = [
            self.loud[second] * 0.8 * trust[0],
            self.scream[second] * trust[1],
            self.burst[second] * 0.9 * trust[2],
            self.laugh[second] * 0.8 * trust[3],
        ];
        signs.sort_by(|a, b| b.total_cmp(a));
        ((signs[0] + 0.35 * signs[1] + 0.15 * signs[2]) / 1.5).clamp(0.0, 1.0)
    }
}

/// Reads the mono 16 kHz sound at `speech`, `duration` seconds long. `cancel` stops it between pieces.
pub fn measure(speech: &Path, duration: f64, cancel: &AtomicBool) -> Result<Track> {
    Ok(calibrate(measure_raw(speech, duration, cancel)?, None))
}

/// The same, before the signs are made rare ([`calibrate`]): the level and the raw signs for every second. What a stream is made of (its breaks)
/// is read from the level, and the scale is then taken over the stretches of real play only.
pub fn measure_raw(speech: &Path, duration: f64, cancel: &AtomicBool) -> Result<Track> {
    let mut meter = Meter::new();
    let mut start = 0.0;
    while start < duration {
        if cancel.load(Ordering::Relaxed) {
            return Err(Problem::cancelled().into());
        }
        let length = PIECE_SECONDS.min(duration - start);
        let samples = media::decode_mono(speech, start, length, RATE).map_err(|error| {
            Problem::new(Code::BadFile, "The sound of this video could not be read.")
                .detail(format!("{error:#}"))
        })?;
        meter.push(&samples);
        start += length;
    }
    Ok(read(&meter.finish()))
}

/// The value at the share `p` (0 to 1) of the way up the sorted values.
fn percentile(values: &[f32], p: f64) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p) as usize]
}

/// Makes the signs rare: a second counts only when it is among the strongest few in this stream. A stream with a game that is loud
/// and a streamer who laughs all the time has a lot of seconds that look like a shout or a laugh in numbers; what makes a moment is
/// being much more than the rest of this stream. Each sign is scaled so that the top 3% of the seconds start to count (3 to 5% of
/// a stream is as many reactions as a stream has) and the top 0.3% count fully.
///
/// With `play` (a second each: whether it is real play, see [`super::segments`]) the scale is taken over those seconds only, so that a break's
/// silence or music does not make the rest of the stream look louder or quieter than it is.
pub fn calibrate(mut track: Track, play: Option<&[bool]>) -> Track {
    let rare = |values: &[f32], least: f32| -> Vec<f32> {
        let counted: Vec<f32> = match play {
            Some(play) if play.iter().any(|p| *p) => values
                .iter()
                .zip(play)
                .filter(|(_, p)| **p)
                .map(|(value, _)| *value)
                .collect(),
            _ => values.to_vec(),
        };
        let low = percentile(&counted, 0.97).max(least);
        let high = percentile(&counted, 0.997).max(low + least);
        values
            .iter()
            .map(|value| ((value - low) / (high - low)).clamp(0.0, 1.0))
            .collect()
    };
    track.loud = rare(&track.jump, 4.0);
    track.scream = rare(&track.scream, 0.1);
    track.laugh = rare(&track.laugh, 0.1);
    track.burst = rare(&track.burst, 0.1);
    track
}

/// What the meter keeps of each second.
#[derive(Debug, Clone, Default)]
pub struct Seconds {
    /// The level in dB.
    pub level: Vec<f32>,
    /// How much of the sound is in the shouting range, as dB under the whole sound (0 is all of it).
    pub shout: Vec<f32>,
    /// The share of the envelope at each lag of the laugh range that repeats itself, at its best, and how deep the pulses are.
    pub pulse: Vec<f32>,
    pub depth: Vec<f32>,
}

/// A filter with two poles (the audio-cookbook formulas).
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(high_pass: bool, hertz: f64) -> Self {
        let (sin, cos) = (2.0 * PI * hertz / f64::from(RATE)).sin_cos();
        let alpha = sin / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let b = if high_pass {
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
        } else {
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
        };
        let a0 = 1.0 + alpha;
        Self {
            b: b.map(|b| b / a0),
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn apply(&mut self, input: f64) -> f64 {
        let output = self.b[0] * input + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [input, self.x[0]];
        self.y = [output, self.y[0]];
        output
    }
}

pub struct Meter {
    low_cut: Biquad,
    high_cut: Biquad,
    in_hop: usize,
    all: f64,
    shout: f64,
    /// The envelope (amplitude per 10 ms) and the shout part of it, for the whole stream so far.
    envelope: Vec<f32>,
    shouting: Vec<f32>,
}

impl Meter {
    pub fn new() -> Self {
        Self {
            low_cut: Biquad::new(true, 1000.0),
            high_cut: Biquad::new(false, 4000.0),
            in_hop: 0,
            all: 0.0,
            shout: 0.0,
            envelope: Vec::new(),
            shouting: Vec::new(),
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        for &sample in samples {
            let sample = f64::from(sample);
            let shout = self.high_cut.apply(self.low_cut.apply(sample));
            self.all += sample * sample;
            self.shout += shout * shout;
            self.in_hop += 1;
            if self.in_hop == HOP {
                self.close_hop();
            }
        }
    }

    fn close_hop(&mut self) {
        let n = self.in_hop as f64;
        self.envelope.push((self.all / n).sqrt() as f32);
        self.shouting.push((self.shout / n).sqrt() as f32);
        (self.in_hop, self.all, self.shout) = (0, 0.0, 0.0);
    }

    /// The per-second numbers.
    pub fn finish(mut self) -> Seconds {
        if self.in_hop > 0 {
            self.close_hop();
        }
        seconds_of(&self.envelope, &self.shouting)
    }
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

fn db(energy: f64) -> f32 {
    ((10.0 * energy.max(1e-12).log10()) as f32).max(SILENCE_DB)
}

/// The level, the shouting share and the laugh measures of each second, from the 10 ms envelope.
pub fn seconds_of(envelope: &[f32], shouting: &[f32]) -> Seconds {
    let count = envelope.len().div_ceil(HOPS_PER_SECOND);
    let mut out = Seconds::default();
    // The envelope with a little smoothing, for the pulse.
    let smooth: Vec<f32> = (0..envelope.len())
        .map(|at| {
            let from = at.saturating_sub(1);
            let to = (at + 2).min(envelope.len());
            envelope[from..to].iter().sum::<f32>() / (to - from) as f32
        })
        .collect();
    for second in 0..count {
        let from = second * HOPS_PER_SECOND;
        let to = (from + HOPS_PER_SECOND).min(envelope.len());
        let energy = |values: &[f32]| {
            values[from..to]
                .iter()
                .map(|v| f64::from(*v).powi(2))
                .sum::<f64>()
                / (to - from) as f64
        };
        let all = db(energy(envelope));
        out.level.push(all);
        out.shout.push(db(energy(shouting)) - all);
        // The pulse is read over 1.5 s centred on the second.
        let centre = from + HOPS_PER_SECOND / 2;
        let low = centre.saturating_sub(LAUGH_WINDOW / 2);
        let high = (low + LAUGH_WINDOW).min(smooth.len());
        let (pulse, depth) = pulse_of(&smooth[low..high]);
        out.pulse.push(pulse);
        out.depth.push(depth);
    }
    out
}

/// How regularly the envelope repeats itself at the rhythm of a laugh (0 to 1) and how deep its dips are (0 to 1).
fn pulse_of(envelope: &[f32]) -> (f32, f32) {
    if envelope.len() < 60 {
        return (0.0, 0.0);
    }
    let mean = envelope.iter().sum::<f32>() / envelope.len() as f32;
    if mean < 1e-5 {
        return (0.0, 0.0);
    }
    let centred: Vec<f32> = envelope.iter().map(|v| v - mean).collect();
    let energy: f32 = centred.iter().map(|v| v * v).sum();
    if energy < 1e-12 {
        return (0.0, 0.0);
    }
    let mut best = 0.0f32;
    for lag in LAUGH_LAGS {
        if lag >= centred.len() {
            break;
        }
        let ac: f32 = centred
            .iter()
            .zip(&centred[lag..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / energy;
        best = best.max(ac);
    }
    let mut sorted = envelope.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let (low, high) = (sorted[sorted.len() / 10], sorted[sorted.len() * 9 / 10]);
    let depth = if high > 0.0 {
        (1.0 - low / high).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (best.clamp(0.0, 1.0), depth)
}

/// The middle value of `radius` seconds either side of each value.
fn usual(values: &[f32], radius: usize) -> Vec<f32> {
    let mut around = Vec::with_capacity(2 * radius + 1);
    (0..values.len())
        .map(|at| {
            around.clear();
            around.extend_from_slice(
                &values[at.saturating_sub(radius)..(at + radius + 1).min(values.len())],
            );
            let middle = around.len() / 2;
            *around.select_nth_unstable_by(middle, f32::total_cmp).1
        })
        .collect()
}

fn scaled(value: f32, from: f32, full: f32) -> f32 {
    ((value - from) / (full - from)).clamp(0.0, 1.0)
}

/// The track from the numbers of each second.
pub fn read(seconds: &Seconds) -> Track {
    let level = &seconds.level;
    let near = usual(level, USUAL);
    let shout_usual = usual(&seconds.shout, USUAL);
    let jump: Vec<f32> = level
        .iter()
        .zip(&near)
        .map(|(now, usual)| (now - usual).max(0.0))
        .collect();
    let scream = (0..level.len())
        .map(|at| {
            scaled(jump[at], 6.0, 13.0) * scaled(seconds.shout[at] - shout_usual[at], 0.5, 4.0)
        })
        .collect();
    let laugh = (0..level.len())
        .map(|at| {
            // A laugh is not the quietest part of the stream: it has to be louder than usual.
            let loud = scaled(level[at] - near[at], 1.0, 5.0);
            scaled(seconds.pulse[at], 0.3, 0.65) * scaled(seconds.depth[at], 0.35, 0.8) * loud
        })
        .collect();
    let burst = (0..level.len())
        .map(|at| {
            if at < BEFORE {
                return 0.0;
            }
            let quietest = level[at - BEFORE..at]
                .iter()
                .copied()
                .fold(f32::MAX, f32::min);
            // Out of near silence, and loud for the stream.
            scaled(level[at] - quietest, 10.0, 22.0) * scaled(level[at] - near[at], 3.0, 8.0)
        })
        .collect();
    let loud = jump.iter().map(|jump| scaled(*jump, 6.0, 14.0)).collect();
    Track {
        level: level.clone(),
        jump,
        loud,
        scream,
        laugh,
        burst,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sound of `seconds` seconds at 10 ms steps, with the amplitude from `f(time)`.
    fn envelope(seconds: usize, f: impl Fn(f64) -> f32) -> Vec<f32> {
        (0..seconds * HOPS_PER_SECOND)
            .map(|i| f(i as f64 / HOPS_PER_SECOND as f64))
            .collect()
    }

    fn track(envelope: &[f32], shout_ratio: impl Fn(f64) -> f32) -> Track {
        let shouting: Vec<f32> = envelope
            .iter()
            .enumerate()
            .map(|(i, v)| v * shout_ratio(i as f64 / HOPS_PER_SECOND as f64))
            .collect();
        read(&seconds_of(envelope, &shouting))
    }

    #[test]
    fn a_pulsing_sound_at_the_rhythm_of_a_laugh_is_a_laugh_and_a_steady_one_is_not() {
        // Talking level 0.02, then a laugh from 40 s to 44 s: 0.15 pulsing five times a second with deep dips.
        let laughing = envelope(80, |t| {
            if (40.0..44.0).contains(&t) {
                0.02 + 0.13 * ((t * 5.0 * 2.0 * PI).sin().max(0.0)) as f32
            } else {
                0.02
            }
        });
        let found = track(&laughing, |_| 0.2);
        assert!(found.laugh[42] > 0.5, "{:?}", &found.laugh[38..46]);
        assert!(found.laugh[10] < 0.05);
        // The same loudness held steady (a game's engine) does not pulse.
        let steady = envelope(80, |t| {
            if (40.0..44.0).contains(&t) {
                0.15
            } else {
                0.02
            }
        });
        assert!(track(&steady, |_| 0.2).laugh[42] < 0.1);
    }

    #[test]
    fn a_shout_is_loud_and_up_in_the_shouting_range_but_a_loud_bass_is_not() {
        let loud = envelope(80, |t| if (40.0..42.0).contains(&t) { 0.4 } else { 0.03 });
        let shout = track(&loud, |t| if (40.0..42.0).contains(&t) { 0.9 } else { 0.2 });
        let bass = track(&loud, |_| 0.2);
        assert!(shout.scream[41] > 0.6, "{:?}", &shout.scream[38..44]);
        assert!(bass.scream[41] < 0.05);
        assert!(shout.scream[10] < 0.05);
    }

    #[test]
    fn a_silence_broken_by_an_explosion_is_a_burst_and_a_slow_swell_is_not() {
        let quiet_then_loud = envelope(80, |t| {
            if t < 38.0 {
                0.03
            } else if t < 40.0 {
                0.0005
            } else if t < 42.0 {
                0.5
            } else {
                0.03
            }
        });
        let found = track(&quiet_then_loud, |_| 0.2);
        assert!(found.burst[40] > 0.5, "{:?}", &found.burst[37..44]);
        let swell = envelope(80, |t| 0.03 + 0.0075 * (t as f32 - 20.0).clamp(0.0, 40.0));
        assert!(track(&swell, |_| 0.2).burst.iter().all(|b| *b < 0.1));
    }

    #[test]
    fn every_second_gets_a_value_and_a_part_second_counts() {
        let found = track(&envelope(5, |_| 0.05)[..450], |_| 0.2);
        assert_eq!(found.seconds(), 5);
        assert_eq!(found.laugh.len(), 5);
        assert!(found.strength(2) <= 1.0);
    }
}
