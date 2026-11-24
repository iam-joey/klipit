//! What the sound alone says: how loud each second is compared with the whole
//! video, whether it is a jump above its surroundings, whether the voice is
//! raised, and whether it turns from quiet to loud.
//!
//! The audio is read once, in pieces so a two-hour stream never sits in memory
//! whole. The raised-voice measure needs no FFT: the sound is passed through a
//! band-pass filter for the range where shouting sits, and the share of the
//! sound that comes through is compared with what is usual around it.

use std::f64::consts::PI;
use std::path::Path;

use anyhow::Result;

use crate::intake::media;
use crate::problem::{Code, Problem};

/// The rate of the video's speech copy, so nothing is resampled on the way in.
const RATE: u32 = 16_000;
/// How much sound is decoded at a time.
const PIECE_SECONDS: f64 = 600.0;
/// A second quieter than this is silence; it keeps the maths away from zero.
const SILENCE_DB: f32 = -80.0;
/// Shouting pushes more of the sound into this range than talking does.
const SHOUT_LOW_HZ: f64 = 1000.0;
const SHOUT_HIGH_HZ: f64 = 4000.0;
/// A jump is measured against the stretch this many seconds either side of the
/// second, about fifteen minutes in all. Much shorter and a stream that stays
/// loud for minutes at a time makes its biggest moments look ordinary.
pub const JUMP_SURROUNDINGS: usize = 450;
/// A raised voice is measured against the stretch this many seconds either side.
const VOICE_SURROUNDINGS: usize = 60;
/// A turn from quiet to loud is measured against this many seconds before it.
const BEFORE: usize = 5;

/// How much each second stands out. Never below zero: only a second that is
/// louder than usual counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    /// The share of the video's seconds that are quieter, from 0 to 1 (a rank, not dB).
    pub loudness_rank: Vec<f32>,
    /// Louder than the stretch of about fifteen minutes around it.
    pub jump: Vec<f32>,
    /// More of the sound in the shouting range than is usual around it.
    pub voice: Vec<f32>,
    /// Louder than the few seconds just before it.
    pub turn: Vec<f32>,
}

/// Measures the sound of `speech`, a mono sound file `duration` seconds long.
pub fn measure(speech: &Path, duration: f64) -> Result<Sound> {
    let mut meter = Meter::new();
    let mut start = 0.0;
    while start < duration {
        let length = PIECE_SECONDS.min(duration - start);
        let samples = media::decode_mono(speech, start, length, RATE).map_err(|error| {
            Problem::new(Code::BadFile, "The sound of this video could not be read.")
                .detail(format!("{error:#}"))
        })?;
        meter.push(&samples);
        start += length;
    }
    let (loudness, shout_share) = meter.finish();
    Ok(read(&loudness, &shout_share))
}

/// What stands out in a loudness track and a track of how much of the sound is
/// in the shouting range, both in dB with one value per second.
fn read(loudness: &[f32], shout_share: &[f32]) -> Sound {
    let wide_loudness = surrounding_median(loudness, JUMP_SURROUNDINGS);
    let jump: Vec<f32> = loudness
        .iter()
        .zip(&wide_loudness)
        .map(|(now, usual)| (now - usual).max(0.0))
        .collect();
    let near_loudness = surrounding_median(loudness, VOICE_SURROUNDINGS);
    let near_share = surrounding_median(shout_share, VOICE_SURROUNDINGS);
    // A higher share in a second that is not louder than usual is only a
    // change of subject (music, a game sound), not a voice being raised.
    let voice = (0..loudness.len())
        .map(|at| {
            if loudness[at] > near_loudness[at] {
                (shout_share[at] - near_share[at]).max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let turn = (0..loudness.len())
        .map(|at| {
            // Too near the start to know what came before.
            if at < BEFORE {
                return 0.0;
            }
            let before = &loudness[at - BEFORE..at];
            (loudness[at] - before.iter().sum::<f32>() / BEFORE as f32).max(0.0)
        })
        .collect();
    Sound {
        loudness_rank: loudness_rank(loudness),
        jump,
        voice,
        turn,
    }
}

/// The middle value of the `radius` seconds either side of each second,
/// itself included. The middle and not the average, so a few shouts do not
/// raise what counts as usual.
fn surrounding_median(values: &[f32], radius: usize) -> Vec<f32> {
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

/// How loud each second is next to the whole video: the share of its seconds
/// that are quieter, from 0 to 1. A rank and not a number of dB, because how
/// far the loud seconds rise above the usual level varies a lot between a
/// quiet podcast and a shouting stream.
fn loudness_rank(loudness: &[f32]) -> Vec<f32> {
    let mut sorted = loudness.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    loudness
        .iter()
        .map(|now| sorted.partition_point(|other| other < now) as f32 / sorted.len() as f32)
        .collect()
}

/// A filter with one stage of two poles, from the standard audio-cookbook
/// formulas.
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    // The last two inputs and outputs.
    x: [f64; 2],
    y: [f64; 2],
}

impl Filter {
    fn new(high_pass: bool, hertz: f64) -> Self {
        let (sin, cos) = (2.0 * PI * hertz / RATE as f64).sin_cos();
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

/// Turns a stream of samples into one loudness and one shouting-range share
/// per second. Samples can arrive in pieces of any size.
struct Meter {
    low_cut: Filter,
    high_cut: Filter,
    in_second: u32,
    all_energy: f64,
    shout_energy: f64,
    loudness: Vec<f32>,
    shout_share: Vec<f32>,
}

impl Meter {
    fn new() -> Self {
        Self {
            low_cut: Filter::new(true, SHOUT_LOW_HZ),
            high_cut: Filter::new(false, SHOUT_HIGH_HZ),
            in_second: 0,
            all_energy: 0.0,
            shout_energy: 0.0,
            loudness: Vec::new(),
            shout_share: Vec::new(),
        }
    }

    fn push(&mut self, samples: &[f32]) {
        for &sample in samples {
            let sample = sample as f64;
            let shout = self.high_cut.apply(self.low_cut.apply(sample));
            self.all_energy += sample * sample;
            self.shout_energy += shout * shout;
            self.in_second += 1;
            if self.in_second == RATE {
                self.close_second();
            }
        }
    }

    /// The tracks, with the last part-second counted as a second.
    fn finish(mut self) -> (Vec<f32>, Vec<f32>) {
        if self.in_second > 0 {
            self.close_second();
        }
        (self.loudness, self.shout_share)
    }

    fn close_second(&mut self) {
        let count = self.in_second as f64;
        let loudness = db(self.all_energy / count);
        self.loudness.push(loudness);
        self.shout_share
            .push(db(self.shout_energy / count) - loudness);
        (self.in_second, self.all_energy, self.shout_energy) = (0, 0.0, 0.0);
    }
}

/// Mean energy as dB, with silence floored.
fn db(energy: f64) -> f32 {
    ((10.0 * energy.max(1e-12).log10()) as f32).max(SILENCE_DB)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f64, loudness: f32, seconds: usize) -> Vec<f32> {
        // A sine of amplitude a has mean energy a² / 2.
        let amplitude = (2.0 * 10f64.powf(loudness as f64 / 10.0)).sqrt();
        (0..RATE as usize * seconds)
            .map(|i| (amplitude * (2.0 * PI * hertz * i as f64 / RATE as f64).sin()) as f32)
            .collect()
    }

    fn measured(samples: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut meter = Meter::new();
        // Pieces that do not line up with the seconds must give the same answer.
        for piece in samples.chunks(10_007) {
            meter.push(piece);
        }
        meter.finish()
    }

    #[test]
    fn loudness_is_in_db_per_second_and_a_part_second_counts() {
        let (loudness, _) = measured(&tone(300.0, -20.0, 3)[..RATE as usize * 5 / 2]);
        assert_eq!(loudness.len(), 3);
        assert!(
            loudness.iter().all(|value| (value + 20.0).abs() < 0.5),
            "{loudness:?}"
        );
        assert_eq!(measured(&[0.0; 16_000]).0, [SILENCE_DB]);
    }

    #[test]
    fn a_higher_tone_puts_more_of_the_sound_in_the_shouting_range() {
        let (_, low) = measured(&tone(200.0, -20.0, 2));
        let (_, high) = measured(&tone(2000.0, -20.0, 2));
        assert!(low[1] < -15.0, "{low:?}");
        assert!(high[1] > -3.0, "{high:?}");
    }

    #[test]
    fn a_shout_in_a_quiet_stretch_is_a_jump_and_loudness_all_through_is_not() {
        let quiet = [-40.0; 200];
        let mut shouted = quiet;
        shouted[100] = -15.0;
        shouted[101] = -15.0;
        let share = [-20.0; 200];
        let found = read(&shouted, &share);
        assert_eq!((found.jump[100], found.jump[50]), (25.0, 0.0));
        // The jump into the shout is also a turn from quiet to loud; a second later it is less of one.
        assert_eq!(
            (found.turn[100], found.turn[101], found.turn[102]),
            (25.0, 20.0, 0.0)
        );

        let loud_all_through = read(&[-15.0; 200], &share);
        assert_eq!(loud_all_through.jump, vec![0.0; 200]);
    }

    #[test]
    fn a_stretch_that_stays_loud_still_has_its_shouts_stand_out_from_the_video_around_it() {
        // 400 loud seconds in 1000: a shout in the middle of them is 8 dB above the loud
        // stretch, but 28 dB above what is usual over the fifteen minutes around it.
        let mut loudness = vec![-40.0; 1000];
        loudness[300..700].fill(-20.0);
        loudness[500] = -12.0;
        let found = read(&loudness, &[-20.0; 1000]);
        assert_eq!(
            (found.jump[500], found.jump[400], found.jump[100]),
            (28.0, 20.0, 0.0)
        );
    }

    #[test]
    fn loudness_is_the_share_of_the_video_that_is_quieter() {
        assert_eq!(
            loudness_rank(&[-30.0, -10.0, -20.0, -20.0]),
            [0.0, 0.75, 0.25, 0.25]
        );
        assert!(loudness_rank(&[]).is_empty());
    }

    #[test]
    fn a_raised_voice_needs_both_more_share_and_more_loudness() {
        let mut loudness = vec![-40.0; 200];
        let mut share = vec![-20.0; 200];
        share[100] = -8.0;
        share[150] = -8.0;
        loudness[100] = -20.0;
        let found = read(&loudness, &share);
        assert_eq!(found.voice[100], 12.0);
        // Same share, but no louder than usual: not a raised voice.
        assert_eq!(found.voice[150], 0.0);
    }

    #[test]
    fn the_middle_value_ignores_a_few_loud_seconds() {
        let mut values = vec![1.0; 21];
        values[10] = 100.0;
        assert_eq!(surrounding_median(&values, 5)[10], 1.0);
        assert_eq!(surrounding_median(&[3.0], 5), [3.0]);
    }
}
