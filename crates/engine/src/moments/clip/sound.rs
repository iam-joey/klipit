//! What the sound of a clip says: where it is loud, where there is laughter, how loud each word is, and where it is quiet.
//!
//! Everything is read from one track of loudness, a value in dB for every twentieth of a second. The clip's own usual
//! levels (the noise floor, and how loud the talk usually is) are the measure, since a podcast and a shouting stream sit at
//! very different levels. Laughter is the one thing that is not simply loud: it is a run of bursts, three or more, a fifth
//! of a second or so apart, each rising clear out of the quiet between, and it is not words.

use std::path::Path;

use anyhow::Result;

use super::series::{self, scaled};
use super::settings::{Laugh, Loud};
use crate::intake::media;
use crate::problem::{Code, Problem};

/// The rate of a video's speech copy.
const RATE: u32 = 16_000;
/// The track has a value for each hop of this many seconds, each from a window of twice that.
pub const HOP: f64 = 0.02;
const SILENCE_DB: f32 = -90.0;
/// The loudness of the talk is the level that this share of the frames are quieter than: high enough that the pauses do not
/// count, and low enough that the shouting (a small part of any clip) does not either.
const TALK_RANK: f32 = 0.7;
/// The noise in the room is the level the quietest tenth of the frames are at.
const FLOOR_RANK: f32 = 0.1;
/// A burst of laughter is sought among the peaks of the track smoothed over this many frames.
const SMOOTH_FRAMES: usize = 1;

/// The loudness of a stretch of a video, in dB for every hop.
#[derive(Debug, Clone, PartialEq)]
pub struct Loudness {
    /// The time of the start of the first frame.
    pub from: f64,
    pub db: Vec<f32>,
}

/// How loud this clip usually is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Levels {
    /// The noise in the room.
    pub floor: f32,
    /// How loud the talk usually is.
    pub talk: f32,
}

impl Loudness {
    /// The loudness of `from` to `to` seconds of the sound in `speech`.
    pub fn read(speech: &Path, from: f64, to: f64) -> Result<Self> {
        let from = from.max(0.0);
        let samples =
            media::decode_mono(speech, from, (to - from).max(0.0), RATE).map_err(|error| {
                Problem::new(Code::BadFile, "The sound of this clip could not be read.")
                    .detail(format!("{error:#}"))
            })?;
        Ok(Self::of(&samples, from))
    }

    /// The loudness of mono `samples` at the speech rate, the first of which is at `from` seconds.
    pub fn of(samples: &[f32], from: f64) -> Self {
        let hop = (HOP * f64::from(RATE)) as usize;
        let mut squares = Vec::with_capacity(samples.len() + 1);
        squares.push(0.0f64);
        let mut sum = 0.0f64;
        for sample in samples {
            sum += f64::from(*sample).powi(2);
            squares.push(sum);
        }
        let db = (0..samples.len().saturating_sub(hop) / hop)
            .map(|frame| {
                // A window of two hops, centred on the frame's own hop.
                let (start, end) = (frame * hop, ((frame + 2) * hop).min(samples.len()));
                let mean = (squares[end] - squares[start]) / (end - start).max(1) as f64;
                ((10.0 * (mean + 1e-9).log10()) as f32).max(SILENCE_DB)
            })
            .collect();
        Self { from, db }
    }

    /// The time at the middle of frame `at`.
    pub fn time(&self, at: usize) -> f64 {
        self.from + (at as f64 + 1.0) * HOP
    }

    /// The frames from `start` to `end` seconds.
    pub fn between(&self, start: f64, end: f64) -> &[f32] {
        let at = |time: f64| {
            (((time - self.from) / HOP - 1.0).round().max(0.0) as usize).min(self.db.len())
        };
        let (first, last) = (at(start), at(end));
        &self.db[first.min(last)..last]
    }

    pub fn levels(&self) -> Levels {
        let mut sorted = self.db.clone();
        sorted.sort_unstable_by(f32::total_cmp);
        let at = |rank: f32| sorted.get(((sorted.len() as f32) * rank) as usize).copied();
        match (at(FLOOR_RANK), at(TALK_RANK)) {
            (Some(floor), Some(talk)) => Levels { floor, talk },
            _ => Levels {
                floor: SILENCE_DB,
                talk: SILENCE_DB,
            },
        }
    }

    /// How loud the loudest frame of `start` to `end` is, or `None` when there is no sound track there.
    pub fn peak(&self, start: f64, end: f64) -> Option<f32> {
        self.between(start, end)
            .iter()
            .copied()
            .max_by(f32::total_cmp)
    }

    /// The stretches that are much louder than the talk usually is, with how loud (0 to 1).
    pub fn loud(&self, levels: Levels, rules: &Loud) -> Vec<(f64, f64, f32)> {
        let excess: Vec<f32> = series::smooth(&self.db, rules.smooth_frames)
            .iter()
            .map(|db| db - levels.talk)
            .collect();
        let times: Vec<f64> = (0..excess.len()).map(|at| self.time(at)).collect();
        let cut = series::Cut {
            enter: rules.from_db,
            leave: rules.from_db - rules.hold_db,
            shortest: rules.shortest,
            join: rules.join,
        };
        series::runs(&times, &excess, HOP, &cut)
            .into_iter()
            .map(|run| {
                (
                    run.start,
                    run.end,
                    scaled(run.peak, rules.from_db * 0.5, rules.full_db),
                )
            })
            .collect()
    }

    /// The bursts of laughter: where each run of them starts and ends, and how sure it is (0 to 1). `spoken` says how much of a
    /// stretch is covered by words, from 0 to 1: laughter is not words, so a run that is mostly words is doubtful.
    pub fn laughter(
        &self,
        levels: Levels,
        spoken: &dyn Fn(f64, f64) -> f32,
        rules: &Laugh,
    ) -> Vec<(f64, f64, f32)> {
        let smooth = series::smooth(&self.db, SMOOTH_FRAMES);
        let reach = (rules.valley / HOP).round() as usize;
        let near = (rules.apart.0 / HOP / 2.0).round().max(1.0) as usize;
        let mut peaks: Vec<(usize, f32)> = Vec::new(); // frame, how far above the valleys either side
        for at in near..smooth.len().saturating_sub(near) {
            let here = smooth[at];
            // The first of a flat top is the peak.
            let is_peak =
                smooth[at - 1] < here && (at - near..=at + near).all(|other| smooth[other] <= here);
            if !is_peak || here < levels.talk - rules.quietest_below_talk {
                continue;
            }
            let valley = |range: std::ops::Range<usize>| {
                smooth[range].iter().copied().fold(f32::MAX, f32::min)
            };
            let left = valley(at.saturating_sub(reach)..at);
            let right = valley(at..(at + reach).min(smooth.len()));
            // The higher of the two valleys: a burst has to stand out on both sides.
            let prominence = here - left.max(right);
            if prominence >= rules.prominence {
                peaks.push((at, prominence));
            }
        }
        // Bursts follow each other at about the same distance, between the two limits.
        let mut found = Vec::new();
        let mut chain: Vec<(usize, f32)> = Vec::new();
        for peak in peaks.into_iter().map(Some).chain([None]) {
            let follows = |last: (usize, f32), next: (usize, f32)| {
                let gap = (next.0 - last.0) as f64 * HOP;
                gap >= rules.apart.0 && gap <= rules.apart.1
            };
            match (chain.last().copied(), peak) {
                (Some(last), Some(next)) if follows(last, next) => chain.push(next),
                (_, next) => {
                    if let Some(laugh) = self.chain_as_laugh(&chain, spoken, rules) {
                        found.push(laugh);
                    }
                    chain.clear();
                    chain.extend(next);
                }
            }
        }
        found
    }

    fn chain_as_laugh(
        &self,
        chain: &[(usize, f32)],
        spoken: &dyn Fn(f64, f64) -> f32,
        rules: &Laugh,
    ) -> Option<(f64, f64, f32)> {
        if chain.len() < rules.bursts {
            return None;
        }
        let gaps: Vec<f64> = chain
            .windows(2)
            .map(|pair| (pair[1].0 - pair[0].0) as f64 * HOP)
            .collect();
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        let spread = (gaps.iter().map(|gap| (gap - mean).powi(2)).sum::<f64>() / gaps.len() as f64)
            .sqrt()
            / mean;
        if spread > rules.uneven {
            return None;
        }
        let (start, end) = (
            self.time(chain[0].0) - HOP,
            self.time(chain[chain.len() - 1].0) + rules.tail,
        );
        let words = spoken(start, end).clamp(0.0, 1.0);
        if words > rules.most_spoken {
            return None;
        }
        let prominence = chain.iter().map(|peak| peak.1).sum::<f32>() / chain.len() as f32;
        let sure = scaled(prominence, rules.prominence, rules.prominence_full)
            * (1.0 - (spread / rules.uneven) as f32 * 0.5)
            * (1.0 - rules.worded * words)
            * scaled(
                chain.len() as f32,
                rules.bursts as f32 - 1.0,
                rules.bursts_full as f32,
            );
        (sure > 0.0).then_some((start, end, sure))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moments::clip::settings::Settings;

    fn rules() -> Settings {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here")).unwrap()
    }

    /// Sound at 16 kHz: a tone of `level` (amplitude) wherever `loud(t)` says so, quiet noise elsewhere.
    fn sound(seconds: f64, loud: impl Fn(f64) -> f32) -> Loudness {
        let samples: Vec<f32> = (0..(seconds * f64::from(RATE)) as usize)
            .map(|at| {
                let t = at as f64 / f64::from(RATE);
                let tone = (t * 2.0 * std::f64::consts::PI * 200.0).sin() as f32;
                tone * loud(t).max(0.002)
            })
            .collect();
        Loudness::of(&samples, 0.0)
    }

    #[test]
    fn loudness_is_in_db_for_every_twentieth_of_a_second() {
        let found = sound(2.0, |_| 0.1);
        assert!(
            (found.db.len() as i32 - 98).abs() <= 1,
            "{}",
            found.db.len()
        );
        // A tone of amplitude 0.1 has a mean square of 0.005: about -23 dB.
        assert!(
            found.db.iter().all(|db| (db + 23.0).abs() < 1.0),
            "{:?}",
            &found.db[..3]
        );
        assert!((found.time(0) - 0.02).abs() < 1e-9);
        assert_eq!(found.between(1.0, 1.1).len(), 5);
        assert!(found.between(5.0, 6.0).is_empty());
    }

    #[test]
    fn the_usual_levels_are_the_noise_and_the_middle_of_the_talk() {
        let found = sound(10.0, |t| if (t % 1.0) < 0.5 { 0.1 } else { 0.0 });
        let levels = found.levels();
        assert!(levels.floor < -45.0, "{levels:?}");
        assert!((levels.talk + 23.0).abs() < 2.0, "{levels:?}");
        assert_eq!(Loudness::of(&[], 0.0).levels().talk, SILENCE_DB);
    }

    #[test]
    fn a_shout_much_louder_than_the_talk_is_loud_and_the_talk_is_not() {
        let found = sound(12.0, |t| if (6.0..7.0).contains(&t) { 0.6 } else { 0.1 });
        let loud = found.loud(found.levels(), &rules().sound.loud);
        assert_eq!(loud.len(), 1, "{loud:?}");
        assert!(
            loud[0].0 > 5.8 && loud[0].1 < 7.2 && loud[0].2 > 0.8,
            "{loud:?}"
        );
    }

    /// Bursts of tone `gap` apart, each 80 ms long, from `from`, over steady quiet talk.
    fn bursts(seconds: f64, from: f64, count: usize, gap: f64) -> Loudness {
        sound(seconds, |t| {
            let into = t - from;
            if into >= 0.0 && into < count as f64 * gap && into % gap < 0.08 {
                0.3
            } else {
                0.0
            }
        })
    }

    #[test]
    fn a_run_of_regular_bursts_is_laughter_and_one_burst_is_not() {
        let rules = rules();
        let found = bursts(6.0, 2.0, 5, 0.2);
        let nothing_said = |_: f64, _: f64| 0.0;
        let laughs = found.laughter(found.levels(), &nothing_said, &rules.sound.laugh);
        assert_eq!(laughs.len(), 1, "{laughs:?}");
        assert!(
            laughs[0].0 > 1.8 && laughs[0].0 < 2.2 && laughs[0].1 > 2.8,
            "{laughs:?}"
        );
        let single = bursts(6.0, 2.0, 1, 0.2);
        assert!(single
            .laughter(single.levels(), &nothing_said, &rules.sound.laugh)
            .is_empty());
        // Bursts a second apart are not a laugh either.
        let slow = bursts(10.0, 2.0, 4, 1.0);
        assert!(slow
            .laughter(slow.levels(), &nothing_said, &rules.sound.laugh)
            .is_empty());
    }

    #[test]
    fn bursts_that_are_words_are_less_sure_than_bursts_that_are_not() {
        let rules = rules();
        let found = bursts(6.0, 2.0, 6, 0.2);
        let sure = |spoken: f32| {
            found
                .laughter(
                    found.levels(),
                    &move |_: f64, _: f64| spoken,
                    &rules.sound.laugh,
                )
                .first()
                .map_or(0.0, |laugh| laugh.2)
        };
        assert!(sure(0.0) > sure(1.0), "{} {}", sure(0.0), sure(1.0));
    }
}
