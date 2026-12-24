//! Who speaks when, as a speech service tells it (diarization): the stretches in which one voice talks, with a number for the voice.
//!
//! A service that can tell voices apart leaves them next to the sound file as `speakers.json`. The voices have no names, and a
//! number means the same voice only within one video. A video without the file (another speech model, an older transcript) simply has
//! no voices to go by.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths;

pub const SPEAKERS_FILE: &str = "speakers.json";
/// Words of one voice this far apart are still one stretch.
const SAME_STRETCH_GAP: f64 = 1.5;
/// A moment this close to a stretch is in it: the words' times are not exact.
const EDGE: f64 = 0.05;

/// A stretch in which one voice talks. Times are seconds from the start of the video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    pub start: f64,
    pub end: f64,
    pub speaker: u32,
}

/// The stretches of voices for words that carry a speaker number each (`start`, `end`, `speaker`), in the order they are said.
pub fn voices(words: impl IntoIterator<Item = (f64, f64, Option<u32>)>) -> Vec<Voice> {
    let mut found: Vec<Voice> = Vec::new();
    for (start, end, speaker) in words {
        let Some(speaker) = speaker else { continue };
        match found.last_mut() {
            Some(last) if last.speaker == speaker && start - last.end <= SAME_STRETCH_GAP => {
                last.end = last.end.max(end);
            }
            _ => found.push(Voice {
                start,
                end,
                speaker,
            }),
        }
    }
    found
}

/// The voice that talks at `t` seconds, when one does (a hair either side of it counts).
pub fn voice_at(voices: &[Voice], t: f64) -> Option<u32> {
    let before = voices.partition_point(|voice| voice.start - EDGE <= t);
    voices[..before]
        .iter()
        .rev()
        .take(3)
        .find(|voice| t <= voice.end + EDGE)
        .map(|voice| voice.speaker)
}

/// Who says each sentence (the voice at its middle), in the order of `sentences`; empty when there are no voices to go by.
pub fn of_sentences(voices: &[Voice], sentences: &[super::Sentence]) -> Vec<Option<u32>> {
    if voices.is_empty() {
        return Vec::new();
    }
    sentences
        .iter()
        .map(|sentence| voice_at(voices, (sentence.start + sentence.end) / 2.0))
        .collect()
}

/// Saves the voices in `folder`; nothing is saved when there are none, so that a file left by an earlier run does not outlive its transcript.
pub fn save(folder: &Path, voices: &[Voice]) -> anyhow::Result<()> {
    let file = folder.join(SPEAKERS_FILE);
    if voices.is_empty() {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    paths::write_atomic(&file, &serde_json::to_string(voices)?)
}

/// The voices saved in `folder`; none when there is no file.
pub fn read(folder: &Path) -> Vec<Voice> {
    paths::read_json(&folder.join(SPEAKERS_FILE)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_one_voice_join_and_a_long_silence_or_another_voice_starts_a_new_stretch() {
        let said = [
            (0.0, 0.4, Some(0)),
            (0.5, 0.9, Some(0)),
            (1.0, 1.3, Some(1)),
            (1.4, 1.6, None),
            (1.7, 2.0, Some(1)),
            (5.0, 5.4, Some(1)),
        ];
        assert_eq!(
            voices(said),
            [
                Voice {
                    start: 0.0,
                    end: 0.9,
                    speaker: 0
                },
                Voice {
                    start: 1.0,
                    end: 2.0,
                    speaker: 1
                },
                Voice {
                    start: 5.0,
                    end: 5.4,
                    speaker: 1
                },
            ]
        );
        assert!(voices([(0.0, 1.0, None)]).is_empty());
    }

    #[test]
    fn the_voice_at_a_moment_is_the_stretch_that_holds_it() {
        let found = [
            Voice {
                start: 0.0,
                end: 4.0,
                speaker: 0,
            },
            Voice {
                start: 4.2,
                end: 6.0,
                speaker: 1,
            },
            Voice {
                start: 8.0,
                end: 9.0,
                speaker: 0,
            },
        ];
        assert_eq!(voice_at(&found, 2.0), Some(0));
        assert_eq!(voice_at(&found, 4.04), Some(0));
        assert_eq!(voice_at(&found, 4.1), None);
        assert_eq!(voice_at(&found, 5.0), Some(1));
        assert_eq!(voice_at(&found, 7.0), None);
        assert_eq!(voice_at(&found, 8.5), Some(0));
        assert_eq!(voice_at(&[], 1.0), None);
    }
}
