//! The moment map: which parts of a long video are worth reading closely.
//!
//! The language model is slow and costs money, so cheap code goes first. Every
//! second gets a score from the sound (a sudden jump in loudness, a raised
//! voice, a turn from quiet to loud) and from the words (exclamations,
//! questions, quick back-and-forth, a pause before a line), each signal added
//! with its weight. The best stretches, kept apart so they do not pile up on
//! one scene, are the moments. None of this looks at the picture.

mod settings;
mod sound;
mod words;

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::intake::{self, media};
use crate::paths;
use crate::speech::Transcript;
use settings::Weights;
use sound::Sound;
use words::Words;

pub const MOMENTS_FILE: &str = "moments.json";
/// Raised whenever the way moments are found changes, so that files made the old way are made again.
const METHOD: u32 = 1;

/// A moment is the best stretch of this many seconds.
const MOMENT_SECONDS: usize = 8;
/// Two moments start at least this many seconds apart.
const SPACING: usize = 45;
/// One moment is kept for every this many seconds of video, and never fewer
/// than the minimum, so a short video still has something to show.
const SECONDS_PER_MOMENT: f64 = 240.0;
const FEWEST_MOMENTS: usize = 5;
/// A signal that gives less than this share of a moment's score is not named as a reason.
const MINOR_SHARE: f32 = 0.15;
/// How far above its surroundings a second must be before it counts at all
/// (ordinary ups and downs of a voice are not a moment), and how far for it
/// to count fully, in dB. Chosen from how these vary on streams and podcasts:
/// the first is about the top tenth of seconds, the second the top hundredth.
const JUMP_DB: (f32, f32) = (4.0, 10.0);
const VOICE_DB: (f32, f32) = (1.5, 5.0);
const TURN_DB: (f32, f32) = (6.0, 15.0);

/// A stretch of the video worth reading closely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Seconds from the start of the video.
    pub start: f64,
    pub end: f64,
    /// The average score of its seconds.
    pub score: f32,
    /// Why it was picked, strongest reason first, in plain words.
    pub reasons: Vec<String>,
}

/// Everything a moment file was made from. When any of it changes the file is made again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Basis {
    method: u32,
    transcript_model: String,
    transcript_words: usize,
    language: String,
    content_type: Option<String>,
    weights: Weights,
    /// The exclamations looked for, or `None` when there is no list for the
    /// language and the words were not used.
    exclamations: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moments {
    made_from: Basis,
    /// The score of every second of the video, in order.
    pub scores: Vec<f32>,
    /// The strongest moments, best first.
    pub moments: Vec<Moment>,
}

impl Basis {
    /// What a moment file for `transcript` is made from, with the settings found in `home`.
    fn new(home: &Path, transcript: &Transcript, content_type: Option<&str>) -> Result<Self> {
        let content_type = content_type.map(str::to_lowercase);
        Ok(Self {
            method: METHOD,
            transcript_model: transcript.model.clone(),
            transcript_words: transcript.words.len(),
            language: transcript.language.clone(),
            weights: settings::weights(home)?,
            exclamations: settings::phrases(home, &transcript.language, content_type.as_deref())?,
            content_type,
        })
    }
}

impl Moments {
    /// How many seconds of video were scored.
    pub fn seconds(&self) -> usize {
        self.scores.len()
    }

    /// Whether the words were scored too. They are not for a language with no word list.
    pub fn used_words(&self) -> bool {
        self.made_from.exclamations.is_some()
    }
}

/// Finds the moments of the video in `folder`, from its sound and its
/// `transcript`, and saves them there. A moment file made from the same
/// transcript and settings is returned as it is. `content_type` picks the
/// word list: "podcast" or "gaming".
pub fn find(folder: &Path, transcript: &Transcript, content_type: Option<&str>) -> Result<(PathBuf, Moments)> {
    let made_from = Basis::new(&paths::home(), transcript, content_type)?;
    let file = folder.join(MOMENTS_FILE);
    if let Some(saved) = paths::read_json::<Moments>(&file) {
        if saved.made_from == made_from {
            return Ok((file, saved));
        }
    }
    let audio = intake::speech_file(folder)?;
    let sound = sound::measure(&audio, media::probe(&audio)?.duration)?;
    let words = words::read(transcript, made_from.exclamations.as_deref().unwrap_or(&[]), sound.jump.len());
    let (scores, moments) = score(&sound, &words, &made_from.weights);
    let found = Moments { made_from, scores, moments };
    paths::write_atomic(&file, &serde_json::to_string(&found)?)?;
    Ok((file, found))
}

/// Seconds as hours, minutes and seconds: 3725 -> "1:02:05".
pub fn clock(seconds: f64) -> String {
    let whole = seconds as u64;
    format!("{}:{:02}:{:02}", whole / 3600, whole / 60 % 60, whole % 60)
}

/// The transcript's sentences as lines of text for the model, each starting
/// with its time, and `>>` on the lines that fall in a moment.
pub fn lines_for_model(transcript: &Transcript, moments: &[Moment]) -> String {
    let mut text = String::new();
    for sentence in &transcript.sentences {
        let strong = moments.iter().any(|moment| sentence.start < moment.end && sentence.end > moment.start);
        let marker = if strong { ">>" } else { "  " };
        text.push_str(&format!("[{}] {marker} {}\n", clock(sentence.start), sentence.text));
    }
    text
}

/// The signals that make up a second's score.
#[derive(Clone, Copy)]
enum Signal {
    Jump,
    Voice,
    Turn,
    Exclamation,
    Question,
    Exchange,
    Pause,
}

const SIGNALS: [Signal; 7] = [Signal::Jump, Signal::Voice, Signal::Turn, Signal::Exclamation, Signal::Question, Signal::Exchange, Signal::Pause];

impl Signal {
    fn weight(self, weights: &Weights) -> f32 {
        match self {
            Signal::Jump => weights.jump,
            Signal::Voice => weights.voice,
            Signal::Turn => weights.turn,
            Signal::Exclamation => weights.exclamation,
            Signal::Question => weights.question,
            Signal::Exchange => weights.exchange,
            Signal::Pause => weights.pause,
        }
    }

    /// How strong the signal is in each second, from 0 to 1.
    fn strength(self, sound: &Sound, words: &Words) -> Vec<f32> {
        let scaled = |decibels: &[f32], (from, full): (f32, f32)| decibels.iter().map(|db| ((db - from) / (full - from)).clamp(0.0, 1.0)).collect();
        match self {
            Signal::Jump => scaled(&sound.jump, JUMP_DB),
            Signal::Voice => scaled(&sound.voice, VOICE_DB),
            Signal::Turn => scaled(&sound.turn, TURN_DB),
            Signal::Exclamation => words.exclamation.clone(),
            Signal::Question => words.question.clone(),
            Signal::Exchange => words.exchange.clone(),
            Signal::Pause => words.pause.clone(),
        }
    }

    /// What this signal means for a moment, in words, from the seconds it covers.
    fn reason(self, sound: &Sound, words: &Words, seconds: std::ops::Range<usize>) -> String {
        let peak = |decibels: &[f32]| decibels[seconds.clone()].iter().copied().fold(0.0, f32::max);
        match self {
            Signal::Jump => format!("much louder than the two minutes around it (up to {:.0} dB more)", peak(&sound.jump)),
            Signal::Voice => "raised voice".to_string(),
            Signal::Turn => "sudden turn from quiet to loud".to_string(),
            Signal::Exclamation => {
                let mut said: Vec<&str> = words.phrases.iter().filter(|(second, _)| seconds.contains(second)).map(|(_, phrase)| phrase.as_str()).collect();
                said.dedup();
                format!("exclamation: {}", said.iter().map(|phrase| format!("\"{phrase}\"")).collect::<Vec<_>>().join(", "))
            }
            Signal::Question => "a question is asked".to_string(),
            Signal::Exchange => "fast back-and-forth of short lines".to_string(),
            Signal::Pause => "a pause before a line".to_string(),
        }
    }
}

/// The score of every second, and the moments picked from them.
fn score(sound: &Sound, words: &Words, weights: &Weights) -> (Vec<f32>, Vec<Moment>) {
    let strengths: Vec<Vec<f32>> = SIGNALS.iter().map(|signal| signal.strength(sound, words)).collect();
    let seconds = sound.jump.len();
    let scores: Vec<f32> = (0..seconds).map(|at| SIGNALS.iter().zip(&strengths).map(|(signal, strength)| signal.weight(weights) * strength[at]).sum()).collect();

    // A moment is the stretch with the best average, so one loud second does
    // not outweigh eight good ones.
    let mut starts: Vec<(usize, f32)> = (0..seconds).map(|start| (start, average(&scores[start..(start + MOMENT_SECONDS).min(seconds)]))).collect();
    starts.sort_by(|a, b| b.1.total_cmp(&a.1));
    let wanted = FEWEST_MOMENTS.max((seconds as f64 / SECONDS_PER_MOMENT).ceil() as usize);
    let mut chosen: Vec<(usize, f32)> = Vec::new();
    for (start, score) in starts {
        if chosen.len() == wanted || score <= 0.0 {
            break;
        }
        if chosen.iter().all(|(other, _)| other.abs_diff(start) >= SPACING) {
            chosen.push((start, score));
        }
    }
    let moments = chosen
        .into_iter()
        .map(|(start, score)| {
            let end = (start + MOMENT_SECONDS).min(seconds);
            let reasons = reasons(sound, words, weights, &strengths, start..end);
            Moment { start: start as f64, end: end as f64, score: round(score), reasons }
        })
        .collect();
    (scores.into_iter().map(round).collect(), moments)
}

fn average(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len() as f32
}

/// Two decimals are plenty, and keep the file small.
fn round(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

/// The signals that gave a stretch most of its score, strongest first.
fn reasons(sound: &Sound, words: &Words, weights: &Weights, strengths: &[Vec<f32>], seconds: std::ops::Range<usize>) -> Vec<String> {
    let mut shares: Vec<(Signal, f32)> = SIGNALS.iter().zip(strengths).map(|(signal, strength)| (*signal, signal.weight(weights) * average(&strength[seconds.clone()]))).collect();
    let total: f32 = shares.iter().map(|(_, share)| share).sum();
    shares.sort_by(|a, b| b.1.total_cmp(&a.1));
    shares.into_iter().filter(|(_, share)| *share > 0.0 && *share >= MINOR_SHARE * total).map(|(signal, _)| signal.reason(sound, words, seconds.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::problem::{Code, Problem};
    use crate::speech::{Sentence, Word};

    fn quiet_sound(seconds: usize) -> Sound {
        Sound { jump: vec![0.0; seconds], voice: vec![0.0; seconds], turn: vec![0.0; seconds] }
    }

    fn no_words(seconds: usize) -> Words {
        Words { exclamation: vec![0.0; seconds], question: vec![0.0; seconds], exchange: vec![0.0; seconds], pause: vec![0.0; seconds], phrases: Vec::new() }
    }

    fn weights() -> Weights {
        Weights { jump: 1.0, voice: 0.5, turn: 0.5, exclamation: 1.0, question: 0.25, exchange: 0.5, pause: 0.25 }
    }

    #[test]
    fn a_second_scores_each_signal_times_its_weight() {
        let mut sound = quiet_sound(300);
        let mut said = no_words(300);
        sound.jump[100] = 12.0;
        sound.voice[100] = 5.0;
        said.question[100] = 1.0;
        let (scores, _) = score(&sound, &said, &weights());
        assert_eq!((scores[100], scores[101]), (1.0 + 0.5 + 0.25, 0.0));
        assert_eq!(scores.len(), 300);
    }

    #[test]
    fn a_jump_in_the_sound_gives_a_moment_and_says_why() {
        let mut sound = quiet_sound(600);
        let mut said = no_words(600);
        for second in 200..206 {
            sound.jump[second] = 14.0;
            sound.turn[second] = 15.0;
        }
        said.exclamation[201..205].fill(1.0);
        said.phrases.push((203, "no way".into()));
        let (_, moments) = score(&sound, &said, &weights());
        assert_eq!(moments.len(), 1);
        assert_eq!((moments[0].start, moments[0].end), (198.0, 206.0));
        assert_eq!(moments[0].reasons.len(), 3, "{:?}", moments[0].reasons);
        assert_eq!(moments[0].reasons[0], "much louder than the two minutes around it (up to 14 dB more)");
        assert!(moments[0].reasons.contains(&"exclamation: \"no way\"".to_string()));
        assert!(moments[0].reasons.contains(&"sudden turn from quiet to loud".to_string()));
    }

    #[test]
    fn moments_are_kept_apart_and_best_first() {
        let mut sound = quiet_sound(1200);
        for second in [100, 120, 400, 900] {
            sound.jump[second] = 12.0;
        }
        // The shout at 400 lasts longer than the others, so it is the best.
        sound.jump[401] = 12.0;
        sound.jump[402] = 12.0;
        let (_, moments) = score(&sound, &no_words(1200), &weights());
        let starts: Vec<f64> = moments.iter().map(|moment| moment.start).collect();
        // 120 is within 45 seconds of 100's moment, so only one of the two is kept.
        assert_eq!(starts.len(), 3, "{starts:?}");
        assert_eq!(moments.iter().filter(|moment| (90.0..=130.0).contains(&moment.start)).count(), 1);
        assert!(starts[0] >= 393.0 && starts[0] <= 400.0, "{starts:?}");
        assert!(moments.windows(2).all(|pair| pair[0].score >= pair[1].score));
    }

    #[test]
    fn a_long_video_keeps_more_moments_and_a_flat_one_keeps_none() {
        let mut sound = quiet_sound(7200);
        for second in (100..7000).step_by(100) {
            sound.jump[second] = 12.0;
        }
        assert_eq!(score(&sound, &no_words(7200), &weights()).1.len(), 30);
        assert!(score(&quiet_sound(7200), &no_words(7200), &weights()).1.is_empty());
    }

    #[test]
    fn a_time_reads_as_hours_minutes_seconds() {
        assert_eq!((clock(5.9).as_str(), clock(3725.0).as_str()), ("0:00:05", "1:02:05"));
    }

    #[test]
    fn a_video_shorter_than_a_moment_does_not_panic() {
        let mut sound = quiet_sound(3);
        sound.jump[1] = 12.0;
        let (scores, moments) = score(&sound, &no_words(3), &weights());
        assert_eq!((scores.len(), moments[0].end), (3, 3.0));
        assert!(score(&quiet_sound(0), &no_words(0), &weights()).1.is_empty());
    }

    /// A work folder holding a moment file made from `transcript`, and no sound.
    fn with_moments_file(name: &str, transcript: &Transcript, content_type: Option<&str>) -> (PathBuf, Moments) {
        let folder = crate::process::scratch(name);
        let made_from = Basis::new(&paths::home(), transcript, content_type).unwrap();
        let found = Moments { made_from, scores: vec![0.5; 10], moments: Vec::new() };
        std::fs::write(folder.join(MOMENTS_FILE), serde_json::to_string(&found).unwrap()).unwrap();
        (folder, found)
    }

    #[test]
    fn a_moment_file_made_from_the_same_things_is_reused_and_otherwise_made_again() {
        let transcript = lines(&[("Hello.", 0.0, 1.0)]);
        let (folder, saved) = with_moments_file("moments-cache", &transcript, Some("gaming"));
        // The folder has no sound, so a file that is reused is the only way this can succeed.
        assert_eq!(find(&folder, &transcript, Some("Gaming")).unwrap().1, saved);

        // Another content type, or another transcript, means making it again, which needs the sound.
        for (other, content_type) in [(&transcript, Some("podcast")), (&lines(&[("Hello.", 0.0, 1.0)]), None)] {
            let problem = Problem::of(&find(&folder, &Transcript { model: "other".into(), ..other.clone() }, content_type).unwrap_err());
            assert_eq!(problem.code, Code::BadFile);
        }
    }

    #[test]
    fn a_content_type_with_no_word_list_is_a_plain_problem() {
        let problem = Problem::of(&find(&crate::process::scratch("moments-type"), &lines(&[]), Some("cooking")).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
    }

    fn lines(spoken: &[(&str, f64, f64)]) -> Transcript {
        let sentences = spoken.iter().map(|(text, start, end)| Sentence { text: text.to_string(), start: *start, end: *end, first_word: 0, word_count: 1 }).collect();
        Transcript { language: "en".into(), model: "test".into(), words: Vec::<Word>::new(), sentences }
    }

    #[test]
    fn lines_for_the_model_are_marked_where_they_fall_in_a_moment() {
        let transcript = lines(&[("Hello everyone.", 3.0, 5.0), ("No way!", 3725.0, 3727.5), ("Okay.", 3740.0, 3741.0)]);
        let moment = Moment { start: 3720.0, end: 3728.0, score: 1.0, reasons: Vec::new() };
        assert_eq!(lines_for_model(&transcript, &[moment]), "[0:00:03]    Hello everyone.\n[1:02:05] >> No way!\n[1:02:20]    Okay.\n");
        assert_eq!(lines_for_model(&transcript, &[]), "[0:00:03]    Hello everyone.\n[1:02:05]    No way!\n[1:02:20]    Okay.\n");
    }
}
