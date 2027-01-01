//! What the recording sounds like, 10 ms at a time, so that a cut lands where it is quiet and a pause is only what is
//! quiet. The words' times come from speech to text, which ends words early, starts them late and now and then leaves a
//! whole stretch of talk out: a cut made by the times alone takes sound with it.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;

use crate::problem::{Code, Problem};
use crate::process::run_bytes;
use crate::speech::{ms, Word};
use crate::intake::media::tool;

const RATE: usize = 16_000;
/// The length of one measure, in seconds, and in samples.
const STEP: f64 = 0.01;
const SAMPLES: usize = RATE / 100;
/// Sounds with less quiet than this between them are one sound.
const ONE_SOUND: f64 = 0.25;
/// Anything shorter is a click.
const CLICK: f64 = 0.03;
/// The longest a word is taken to sound on after the end it was given.
const TAIL: f64 = 0.4;
/// The least the loud has to stand over the quiet, in dB, for the two to be told apart.
const SPREAD: f32 = 10.0;
/// What a word keeps, however quiet most of it is.
const LEAST_WORD: f64 = 0.05;

#[derive(Debug, Clone, Default)]
pub struct Sound {
    loud: Vec<bool>,
    /// The level of each measure, in dB.
    level: Vec<f32>,
}

impl Sound {
    /// The first sound of `file`, as far as `seconds`; `None` when quiet cannot be told from talk in it.
    pub fn read(file: &Path, seconds: f64) -> Result<Option<Sound>> {
        let mut command = std::process::Command::new(tool("ffmpeg")?);
        command
            .args(crate::intake::media::OPEN_ONLY)
            .args(["-v", "error", "-t", &format!("{seconds:.3}"), "-i"])
            .arg(file)
            .args(["-vn", "-ac", "1", "-ar", &RATE.to_string(), "-f", "f32le", "-"]);
        let (ok, bytes, stderr) = run_bytes(&mut command, None, Duration::from_secs(300))?;
        if !ok {
            return Err(Problem::new(Code::BadFile, "The sound of this video could not be read.").detail(stderr).into());
        }
        let samples: Vec<f32> = bytes.chunks_exact(4).map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])).collect();
        Ok(Sound::of(&samples))
    }

    /// Of mono samples at 16 kHz.
    pub(super) fn of(samples: &[f32]) -> Option<Sound> {
        let level: Vec<f32> = samples
            .chunks(SAMPLES)
            .map(|chunk| {
                let power = chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32;
                10.0 * (power + 1e-12).log10()
            })
            .collect();
        let mut sorted = level.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |share: usize| sorted.get(sorted.len() * share / 100).copied().unwrap_or(0.0);
        // A level that hardly moves (a hum over everything, a tone) says nothing: the words' times are all there is.
        let (room, loudest) = (at(10), at(95));
        if loudest - room < SPREAD {
            return None;
        }
        // Loud is well over the room's own noise, and not far under the talk: a studio is silent between words, a street
        // or a music bed is not. Where three quarters are silence, the talk is in what is left.
        let talk = if at(75) - room < SPREAD { loudest } else { at(75) };
        let threshold = (room + 12.0).max(talk - 25.0).min(talk - 8.0);
        Some(Sound { loud: level.iter().map(|level| *level > threshold).collect(), level })
    }

    /// Puts the words' times where they are heard: a word stamped to start in silence starts when its sound does, and one
    /// that ends before or after its sound ends with it. Speech to text is often a few tenths off either way.
    pub(super) fn retime(&self, words: &mut [Word]) {
        for index in 0..words.len() {
            let next = words.get(index + 1).map_or(f64::INFINITY, |next| next.start);
            let word = &mut words[index];
            let (first, last) = (self.frame(word.start), self.frame(word.end).min(self.loud.len()));
            let heard = |frame: &usize| self.loud.get(*frame).copied().unwrap_or(false);
            // A word with no sound at all (soft, or stamped somewhere else) is left as it is.
            let (Some(from), Some(to)) = ((first..last).find(heard), (first..last).rfind(heard)) else { continue };
            let mut to = to + 1;
            if to == last {
                while heard(&to) && (to as f64 * STEP) < (word.end + TAIL).min(next) {
                    to += 1;
                }
            }
            // The order of the words is what everything else goes by.
            let start = if from > first { (from as f64 * STEP).min(next).min(word.end - LEAST_WORD).max(word.start) } else { word.start };
            let end = if to != last { (to as f64 * STEP).max(start + LEAST_WORD) } else { word.end };
            (word.start, word.end) = (ms(start), ms(end));
        }
    }

    fn frame(&self, at: f64) -> usize {
        ((at.max(0.0) / STEP).round() as usize).min(self.loud.len())
    }

    /// The sounds between `from` and `to`, in order.
    pub(super) fn sounds(&self, from: f64, to: f64) -> Vec<(f64, f64)> {
        let mut found: Vec<(f64, f64)> = Vec::new();
        for frame in self.frame(from)..self.frame(to) {
            if !self.loud[frame] {
                continue;
            }
            let (start, end) = (frame as f64 * STEP, (frame + 1) as f64 * STEP);
            match found.last_mut() {
                Some(last) if start - last.1 < ONE_SOUND => last.1 = end,
                _ => found.push((start, end)),
            }
        }
        found.retain(|(start, end)| end - start >= CLICK);
        found
    }

    /// The quiet moment nearest to `at` between `low` and `high`, or the quietest there is.
    pub(super) fn quiet_near(&self, at: f64, low: f64, high: f64) -> f64 {
        let (low, high) = (self.frame(low), self.frame(high));
        let here = self.frame(at).clamp(low, high.max(low));
        // Quiet on both sides, so that the crossfade has room.
        let quiet = |frame: usize| (frame.saturating_sub(1)..=frame + 1).all(|near| !self.loud.get(near).copied().unwrap_or(false));
        let found = (low..=high).filter(|&frame| quiet(frame)).min_by_key(|&frame| frame.abs_diff(here));
        let found = found.or_else(|| (low..=high.min(self.level.len().saturating_sub(1))).min_by(|&a, &b| self.level[a].total_cmp(&self.level[b])));
        match found {
            Some(frame) if frame != here => frame as f64 * STEP,
            _ => at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Heard in `heard` and silent elsewhere.
    fn sound(heard: &[(usize, usize)]) -> Sound {
        let mut samples = vec![0.0f32; 100 * SAMPLES * 4];
        for &(from, to) in heard {
            for (index, sample) in samples[from * SAMPLES..to * SAMPLES].iter_mut().enumerate() {
                *sample = if index % 2 == 0 { 0.2 } else { -0.2 };
            }
        }
        Sound::of(&samples).unwrap()
    }

    fn word(start: f64, end: f64) -> Word {
        Word { text: "word".into(), start, end, confidence: 1.0 }
    }

    #[test]
    fn words_are_put_where_they_are_heard() {
        // Hundredths of a second: heard from 0.50 to 1.30, and from 2.00 to 2.40.
        let sound = sound(&[(50, 130), (200, 240)]);
        // Stamped to start in the silence and to end before its sound does; and to end long after it.
        let mut words = vec![word(0.2, 1.1), word(2.0, 3.0)];
        sound.retime(&mut words);
        assert_eq!((words[0].start, words[0].end), (0.5, 1.3));
        assert_eq!((words[1].start, words[1].end), (2.0, 2.4));
        // One with no sound at all stays where it was.
        let mut words = vec![word(3.0, 3.3)];
        sound.retime(&mut words);
        assert_eq!((words[0].start, words[0].end), (3.0, 3.3));
    }

    #[test]
    fn a_level_that_never_moves_says_nothing() {
        let tone: Vec<f32> = (0..RATE * 2).map(|index| if index % 2 == 0 { 0.2 } else { -0.2 }).collect();
        assert!(Sound::of(&tone).is_none());
        // Mostly silence is still told apart.
        assert_eq!(sound(&[(100, 150)]).sounds(0.0, 4.0), [(1.0, 1.5)]);
    }

    #[test]
    fn an_edge_moves_to_the_nearest_quiet() {
        let sound = sound(&[(100, 200), (205, 300)]);
        assert!((sound.quiet_near(1.9, 1.5, 2.5) - 2.01).abs() < 1e-9);
        // Already quiet: it stays.
        assert_eq!(sound.quiet_near(0.5, 0.3, 0.7), 0.5);
        assert_eq!(sound.sounds(0.0, 4.0), [(1.0, 3.0)]);
    }
}
