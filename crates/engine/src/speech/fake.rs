//! A speech model that is only for tests (the browser end-to-end suite): `CLIPKIT_FAKE_SPEECH=1` makes it the one transcribing
//! uses, so no model download and no paid service. It writes a fixed script of words, spread over the length of the sound, and
//! hears nothing. `CLIPKIT_FAKE_SLOW_MS` makes it take about that long, for a test that looks at a job while it runs.
//! `CLIPKIT_FAKE_SPEECH=stumbles` says the same script as a person would without a second take: with an "um", long pauses, a
//! sentence said twice and a "like" between commas, so that a tightened recording has something to cut.
//! `CLIPKIT_FAKE_SPEECH=<transcript>.json` hears the words of a transcript saved before, for a walk through the app with a
//! real recording and no speech service.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::{Heard, SpeechModel, Word};
use crate::intake;

pub const VARIABLE: &str = "CLIPKIT_FAKE_SPEECH";
pub const ID: &str = "fake-speech";

const SUBJECTS: [&str; 9] = ["The first guest", "My neighbour", "A good editor", "Every small team", "The old camera", "Nobody", "Our best listener", "The new schedule", "Her sister"];
const VERBS: [&str; 7] = ["noticed", "explained", "forgot about", "kept asking about", "finally understood", "laughed at", "wrote down"];
const OBJECTS: [&str; 11] = ["the quiet start", "a very long story", "the broken microphone", "that one strange rule", "the second chapter", "a cheap blue lamp", "the loud ending", "every single number", "the missing key", "a tiny green door", "the whole garden"];

/// Sentence `n` of the script: different from every other for a long while, so that no part of it looks like a repeated teaser.
fn sentence(n: usize) -> String {
    format!("{} {} {}{}", SUBJECTS[n % SUBJECTS.len()], VERBS[(n * 3 + n / 7) % VERBS.len()], OBJECTS[(n * 5 + n / 11) % OBJECTS.len()], if n % 4 == 3 { "?" } else { "." })
}
const SECONDS_PER_WORD: f64 = 0.45;

/// Sentence `n` as it is said with stumbles: the silence before it, and its words.
fn stumbled(n: usize) -> (f64, Vec<String>) {
    let mut words: Vec<String> = sentence(n).split_whitespace().map(str::to_string).collect();
    if n % 4 == 1 {
        words.insert(0, "Um,".to_string());
    }
    if n % 5 == 3 {
        words[1].push(',');
        words.insert(2, "like,".to_string());
    }
    // A long silence (cut by every setting) and a shorter one (from "normal" on).
    let pause = match n % 6 {
        2 => 2.0,
        4 => 0.9,
        _ => 0.0,
    };
    (pause, words)
}

pub fn enabled() -> bool {
    std::env::var(VARIABLE).is_ok_and(|value| !value.is_empty() && value != "0")
}

/// The words of the saved transcript `file` that start within `seconds` of sound.
fn saved(file: &Path, seconds: f64) -> Result<Heard> {
    #[derive(Deserialize)]
    struct Saved {
        language: String,
        words: Vec<Word>,
    }
    let read = std::fs::read(file).with_context(|| format!("the saved transcript {} could not be read", file.display()))?;
    let Saved { language, mut words } = serde_json::from_slice(&read)?;
    words.retain(|word| word.start < seconds);
    Ok(Heard { language, words })
}

pub struct FakeSpeech;

impl SpeechModel for FakeSpeech {
    fn id(&self) -> &str {
        ID
    }

    fn ready(&self) -> Result<()> {
        Ok(())
    }

    fn hear(&self, audio: &Path, _language: Option<&str>, on_progress: &mut dyn FnMut(f64)) -> Result<Heard> {
        let seconds = intake::media::probe(audio).map_or(30.0, |probe| probe.duration);
        let slow = std::env::var("CLIPKIT_FAKE_SLOW_MS").ok().and_then(|ms| ms.parse::<u64>().ok()).unwrap_or(0);
        for step in 1..=10 {
            std::thread::sleep(std::time::Duration::from_millis(slow / 10));
            on_progress(f64::from(step) / 10.0);
        }
        let asked = std::env::var(VARIABLE).unwrap_or_default();
        if asked.ends_with(".json") {
            return saved(Path::new(&asked), seconds);
        }
        let stumbles = asked == "stumbles";
        let mut words = Vec::new();
        let mut at = 0.2;
        'script: for number in 0.. {
            let (pause, said) = if stumbles { stumbled(number) } else { (0.0, sentence(number).split_whitespace().map(str::to_string).collect()) };
            at += pause;
            // Every fifth sentence is said again, as after a fluffed take.
            for _ in 0..if stumbles && number % 5 == 1 { 2 } else { 1 } {
                for text in &said {
                    if at + SECONDS_PER_WORD > seconds {
                        break 'script;
                    }
                    words.push(Word { text: text.clone(), start: at, end: at + SECONDS_PER_WORD - 0.05, confidence: 0.95 });
                    at += SECONDS_PER_WORD;
                }
                at += 0.3;
            }
        }
        Ok(Heard { language: "en".into(), words })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_different_sentence_by_sentence_and_ends_with_the_sound() {
        let all: Vec<String> = (0..40).map(sentence).collect();
        let distinct: std::collections::HashSet<&String> = all.iter().collect();
        assert_eq!(distinct.len(), all.len());
        assert!(all.iter().all(|text| text.ends_with('.') || text.ends_with('?')));
    }

    #[test]
    fn a_saved_transcript_is_heard_as_far_as_the_sound_goes() {
        let file = crate::testdir::removed(std::env::temp_dir().join(format!("clipkit-fake-speech-{}.json", std::process::id())));
        std::fs::write(&file, r#"{"language":"hi","model":"whisper","words":[{"text":"aap","start":1.0,"end":1.4,"confidence":0.9},{"text":"later","start":9.0,"end":9.4,"confidence":0.9}]}"#).unwrap();
        let heard = saved(&file, 5.0).unwrap();
        assert_eq!((heard.language.as_str(), heard.words.len(), heard.words[0].text.as_str()), ("hi", 1, "aap"));
        std::fs::remove_file(file).unwrap();
    }
}
