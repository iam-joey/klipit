//! A speech model that is only for tests (the browser end-to-end suite): `CLIPKIT_FAKE_SPEECH=1` makes it the one transcribing
//! uses, so no model download and no paid service. It writes a fixed script of words, spread over the length of the sound, and
//! hears nothing. `CLIPKIT_FAKE_SLOW_MS` makes it take about that long, for a test that looks at a job while it runs.

use std::path::Path;

use anyhow::Result;

use super::{Heard, SpeechModel, Word};
use crate::intake;

pub const VARIABLE: &str = "CLIPKIT_FAKE_SPEECH";
pub const ID: &str = "fake-speech";

const SUBJECTS: [&str; 9] = [
    "The first guest",
    "My neighbour",
    "A good editor",
    "Every small team",
    "The old camera",
    "Nobody",
    "Our best listener",
    "The new schedule",
    "Her sister",
];
const VERBS: [&str; 7] = [
    "noticed",
    "explained",
    "forgot about",
    "kept asking about",
    "finally understood",
    "laughed at",
    "wrote down",
];
const OBJECTS: [&str; 11] = [
    "the quiet start",
    "a very long story",
    "the broken microphone",
    "that one strange rule",
    "the second chapter",
    "a cheap blue lamp",
    "the loud ending",
    "every single number",
    "the missing key",
    "a tiny green door",
    "the whole garden",
];

/// Sentence `n` of the script: different from every other for a long while, so that no part of it looks like a repeated teaser.
fn sentence(n: usize) -> String {
    format!(
        "{} {} {}{}",
        SUBJECTS[n % SUBJECTS.len()],
        VERBS[(n * 3 + n / 7) % VERBS.len()],
        OBJECTS[(n * 5 + n / 11) % OBJECTS.len()],
        if n % 4 == 3 { "?" } else { "." }
    )
}
const SECONDS_PER_WORD: f64 = 0.45;

pub fn enabled() -> bool {
    std::env::var(VARIABLE).is_ok_and(|value| !value.is_empty() && value != "0")
}

pub struct FakeSpeech;

impl SpeechModel for FakeSpeech {
    fn id(&self) -> &str {
        ID
    }

    fn ready(&self) -> Result<()> {
        Ok(())
    }

    fn hear(
        &self,
        audio: &Path,
        _language: Option<&str>,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Heard> {
        let seconds = intake::media::probe(audio).map_or(30.0, |probe| probe.duration);
        let slow = std::env::var("CLIPKIT_FAKE_SLOW_MS")
            .ok()
            .and_then(|ms| ms.parse::<u64>().ok())
            .unwrap_or(0);
        for step in 1..=10 {
            std::thread::sleep(std::time::Duration::from_millis(slow / 10));
            on_progress(f64::from(step) / 10.0);
        }
        let mut words = Vec::new();
        let mut at = 0.2;
        'script: for number in 0.. {
            for text in sentence(number).split_whitespace() {
                if at + SECONDS_PER_WORD > seconds {
                    break 'script;
                }
                words.push(Word {
                    text: text.to_string(),
                    start: at,
                    end: at + SECONDS_PER_WORD - 0.05,
                    confidence: 0.95,
                });
                at += SECONDS_PER_WORD;
            }
            at += 0.3;
        }
        Ok(Heard {
            language: "en".into(),
            words,
        })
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
        assert!(all
            .iter()
            .all(|text| text.ends_with('.') || text.ends_with('?')));
    }
}
