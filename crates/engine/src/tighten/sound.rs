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
/// With no quiet to go to, an edge moves only to a dip this much below where it is (dB).
const DIP: f32 = 6.0;
/// What a word keeps, however quiet most of it is.
const LEAST_WORD: f64 = 0.05;
/// The rate the sound is also kept at, to tell what it is made of; the window looked at for one measure of that (40 ms),
/// and the periods a voice's pitch has (70 to 400 Hz).
const LOW_RATE: usize = RATE / 2;
const WINDOW: usize = 320;
const PERIODS: std::ops::RangeInclusive<usize> = 20..=114;
/// How alike the sound must be to itself one period on to be a voice.
const VOICED: f64 = 0.5;
/// An "uh" or "um" that speech to text left out: a sound with quiet on both sides, this long, a voice nearly all through,
/// held on one note (semitones) with the mouth still. Strict on purpose: words are held sounds too, and one cut wrongly
/// costs more than an "um" left in. A word stamped over such a sound must be heard for `OWN_WORD` seconds beside it.
const HELD: std::ops::RangeInclusive<f64> = 0.25..=1.2;
const HELD_VOICED: f64 = 0.85;
const HELD_PITCH: f64 = 3.0;
const HELD_SHAPE: f64 = 0.14;
const OWN_WORD: f64 = 0.25;
/// Sounds with this much quiet between them are apart. More than the stop inside a word ("to-day"), whose drawn-out last
/// syllable would else be taken for an "um".
const APART: f64 = 0.15;

#[derive(Debug, Clone, Default)]
pub struct Sound {
    loud: Vec<bool>,
    /// The level of each measure, in dB.
    level: Vec<f32>,
    /// The sound itself at [`LOW_RATE`].
    low: Vec<i16>,
}

/// What a sound is like from start to end.
#[derive(Debug, Clone, Copy)]
struct Held {
    /// The share of it that is a voice.
    voiced: f64,
    /// How far the pitch moves, in semitones, leaving out the tenth at each end.
    pitch: f64,
    /// How much the mouth moves: how far the makeup of the sound strays from its own middle.
    shape: f64,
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
        let low = samples.chunks(2).map(|pair| (pair.iter().sum::<f32>() / pair.len() as f32 * 32767.0) as i16).collect();
        Some(Sound { loud: level.iter().map(|level| *level > threshold).collect(), level, low })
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

    /// The pitch (in semitones) and the makeup of the sound at `frame`, when it is a voice.
    fn voice(&self, frame: usize) -> Option<(f64, [f64; 10])> {
        let start = frame * (LOW_RATE / 100);
        let window = self.low.get(start..start + WINDOW + PERIODS.end() + 1)?;
        let sample = |at: usize| f64::from(window[at]);
        let power = |from: usize| (from..from + WINDOW).map(|at| sample(at) * sample(at)).sum::<f64>();
        let own = power(0);
        // How alike the window is to itself `lag` samples on, from -1 to 1.
        let alike = |lag: usize| (0..WINDOW).map(|at| sample(at) * sample(at + lag)).sum::<f64>() / (own * power(lag)).sqrt().max(1.0);
        let found: Vec<f64> = PERIODS.map(alike).collect();
        let best = found.iter().copied().fold(0.0, f64::max);
        if best < VOICED {
            return None;
        }
        // The shortest period that does nearly as well: twice the period does as well as the period itself.
        let mut at = found.iter().position(|&found| found >= 0.9 * best)?;
        while found.get(at + 1).is_some_and(|&next| next > found[at]) {
            at += 1;
        }
        let period = (PERIODS.start() + at) as f64;
        let mut shape = [0.0; 10];
        for (lag, value) in shape.iter_mut().enumerate() {
            *value = alike(lag + 1);
        }
        Some((12.0 * (LOW_RATE as f64 / period).log2(), shape))
    }

    /// What the sound of frames `from` to `to` is like.
    fn held(&self, from: usize, to: usize) -> Held {
        let frames = from..to;
        let all = frames.len().max(1) as f64;
        let voices: Vec<(f64, [f64; 10])> = frames.filter_map(|frame| self.voice(frame)).collect();
        let count = voices.len().max(1) as f64;
        let mut pitches: Vec<f64> = voices.iter().map(|(pitch, _)| *pitch).collect();
        pitches.sort_by(f64::total_cmp);
        let at = |share: usize| pitches.get(pitches.len() * share / 100).copied().unwrap_or(0.0);
        let mut middle = [0.0; 10];
        for (_, shape) in &voices {
            for (sum, value) in middle.iter_mut().zip(shape) {
                *sum += value / count;
            }
        }
        let strays = voices.iter().map(|(_, shape)| (shape.iter().zip(&middle).map(|(value, middle)| (value - middle).powi(2)).sum::<f64>() / 10.0).sqrt()).sum::<f64>() / count;
        Held { voiced: voices.len() as f64 / all, pitch: at(90) - at(10), shape: strays }
    }

    /// The "uh"s and "um"s in the sound that no word was made of. A word whose time was stretched over one is moved off it,
    /// so call this after [`Sound::retime`].
    pub(super) fn hesitations(&self, words: &mut [Word]) -> Vec<(f64, f64)> {
        let mut islands: Vec<(usize, usize)> = Vec::new();
        for frame in (0..self.loud.len()).filter(|&frame| self.loud[frame]) {
            match islands.last_mut() {
                Some(last) if ((frame - last.1) as f64) * STEP < APART => last.1 = frame + 1,
                _ => islands.push((frame, frame + 1)),
            }
        }
        let mut found = Vec::new();
        // The first word that may still reach the sound looked at.
        let mut next = 0;
        for (first, last) in islands {
            let (start, end) = (first as f64 * STEP, last as f64 * STEP);
            if !HELD.contains(&(end - start)) {
                continue;
            }
            while words.get(next).is_some_and(|word| word.end <= start) {
                next += 1;
            }
            let over: Vec<usize> = (next..words.len()).take_while(|&index| words[index].start < end).filter(|&index| words[index].end.min(end) - words[index].start.max(start) > 0.02).collect();
            // Each word over it is heard well enough beside it, on one side of it only.
            let heard = |from: usize, to: usize| (from..to).filter(|&frame| self.loud[frame]).count() as f64 * STEP;
            let beside: Option<Vec<(usize, bool)>> = over
                .iter()
                .map(|&index| {
                    let (from, to) = (self.frame(words[index].start), self.frame(words[index].end));
                    let (before, after) = (heard(from, first.max(from)), heard(last.min(to), to));
                    match (before >= OWN_WORD, after >= OWN_WORD) {
                        (true, false) if after == 0.0 => Some((index, true)),
                        (false, true) if before == 0.0 => Some((index, false)),
                        _ => None,
                    }
                })
                .collect();
            let Some(beside) = beside else { continue };
            let held = self.held(first, last);
            if held.voiced < HELD_VOICED || held.pitch > HELD_PITCH || held.shape > HELD_SHAPE {
                continue;
            }
            for (index, before) in beside {
                // The order of the words is what everything else goes by: never past the next one's start.
                let next = words.get(index + 1).map_or(f64::INFINITY, |next| next.start);
                let word = &mut words[index];
                if before {
                    word.end = ms(start).max(word.start);
                } else {
                    let heard_again = (self.frame(end)..self.loud.len()).find(|&frame| self.loud[frame]).map_or(end, |frame| frame as f64 * STEP);
                    word.start = ms(heard_again).min(next);
                    word.end = word.end.max(word.start);
                }
            }
            found.push((start, end));
        }
        found
    }

    /// The quiet moment nearest to `at` between `low` and `high`, or else a clear dip there, or else `at`. Never outside them.
    pub(super) fn quiet_near(&self, at: f64, low: f64, high: f64) -> f64 {
        // Whole measures inside the bounds.
        let (low, high) = ((low.max(0.0) / STEP - 1e-6).ceil() as usize, (high / STEP + 1e-6).floor().min(self.level.len().saturating_sub(1) as f64) as usize);
        if low > high {
            return at;
        }
        let here = self.frame(at).clamp(low, high);
        // Quiet on both sides, so that the crossfade has room.
        let quiet = |frame: usize| (frame.saturating_sub(1)..=frame + 1).all(|near| !self.loud.get(near).copied().unwrap_or(false));
        let found = (low..=high).filter(|&frame| quiet(frame)).min_by_key(|&frame| frame.abs_diff(here));
        let clear = self.level.get(here).map_or(f32::NEG_INFINITY, |level| level - DIP);
        let found = found.or_else(|| (low..=high).min_by(|&a, &b| self.level[a].total_cmp(&self.level[b])).filter(|&frame| self.level[frame] <= clear));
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

    /// A second of a voice from `start`: its pitch goes from `from` to `to` Hz.
    fn voice(samples: &mut [f32], start: f64, seconds: f64, (from, to): (f64, f64)) {
        let mut phase = 0.0;
        for index in 0..(seconds * RATE as f64) as usize {
            let along = index as f64 / (seconds * RATE as f64);
            phase += std::f64::consts::TAU * (from + (to - from) * along) / RATE as f64;
            samples[(start * RATE as f64) as usize + index] = (1..=4).map(|harmonic| 0.1 / f64::from(harmonic) * (phase * f64::from(harmonic)).sin()).sum::<f64>() as f32;
        }
    }

    #[test]
    fn a_held_voice_on_one_note_is_an_um_and_nothing_else_is() {
        let mut samples = vec![0.0f32; RATE * 8];
        // An "um"; a word, whose pitch moves; one short "a"; an "um" a word's time was stretched over, before the word.
        voice(&mut samples, 1.0, 0.5, (120.0, 118.0));
        voice(&mut samples, 2.0, 0.5, (110.0, 220.0));
        voice(&mut samples, 3.0, 0.15, (120.0, 120.0));
        voice(&mut samples, 4.0, 0.4, (130.0, 130.0));
        voice(&mut samples, 4.6, 0.5, (100.0, 190.0));
        // A hiss, which is no voice.
        let mut state = 1u32;
        for sample in &mut samples[6 * RATE..6 * RATE + RATE / 2] {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *sample = (state % 1000) as f32 / 2500.0 - 0.2;
        }
        let sound = Sound::of(&samples).unwrap();
        let mut words = vec![word(2.0, 2.5), word(3.0, 3.15), word(4.0, 5.1)];
        let found: Vec<(f64, f64)> = sound.hesitations(&mut words).into_iter().map(|(from, to)| (ms(from), ms(to))).collect();
        assert_eq!(found, [(1.0, 1.5), (4.0, 4.4)]);
        assert_eq!((words[2].start, words[2].end), (4.6, 5.1));
        // A held sound that is all there is of a word is the word.
        let mut words = vec![word(1.0, 1.5)];
        assert_eq!(sound.hesitations(&mut words).len(), 1);
    }

    #[test]
    fn a_drawn_out_syllable_after_a_stop_is_part_of_its_word() {
        let mut samples = vec![0.0f32; RATE * 4];
        // "to-day": 80 ms of quiet inside the word, and the second syllable held.
        voice(&mut samples, 1.0, 0.35, (110.0, 190.0));
        voice(&mut samples, 1.43, 0.57, (120.0, 119.0));
        let sound = Sound::of(&samples).unwrap();
        let mut words = vec![word(1.0, 2.0)];
        assert!(sound.hesitations(&mut words).is_empty());
        assert_eq!((words[0].start, words[0].end), (1.0, 2.0));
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
