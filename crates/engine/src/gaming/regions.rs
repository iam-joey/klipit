//! Transcribing only the parts of a long stream that matter.
//!
//! A six-hour stream is mostly the streamer talking about nothing in particular; the cloud service charges for every minute it
//! listens to. The regions around the candidate windows are cut out of the stream's sound, joined with a few seconds of silence
//! between them (so that no sentence runs from one region into the next), and written down in one go by the same code that writes
//! down a whole video (all its Hindi and Hinglish care included). The times are then put back to where each word was said in the
//! stream. The result is saved as the video's transcript: words outside the regions are simply not there.

use std::path::Path;

use anyhow::{Context, Result};

use crate::intake::{self, media};
use crate::paths;
use crate::speech::{self, Sentence, SpeechModel, Transcript, Word};

const RATE: u32 = 16_000;
/// Silence between two regions: longer than the pause that ends a sentence.
pub const GAP: f64 = 3.0;
const FOLDER: &str = "gaming-regions";

/// Where a region of the stream sits in the joined sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joined {
    /// The region's own seconds of the stream.
    pub start: f64,
    pub end: f64,
    /// When it starts in the joined sound.
    pub at: f64,
}

/// The regions as laid end to end with a gap between them.
pub fn lay_out(regions: &[(f64, f64)]) -> Vec<Joined> {
    let mut at = 0.0;
    regions
        .iter()
        .map(|&(start, end)| {
            let joined = Joined { start, end, at };
            at += (end - start) + GAP;
            joined
        })
        .collect()
}

/// Where a time of the joined sound was said in the stream, or `None` in a gap.
pub fn source_time(layout: &[Joined], time: f64) -> Option<f64> {
    // A word that ends right at a region's end belongs to it.
    let region = layout
        .iter()
        .rev()
        .find(|region| region.at <= time + 1e-6)?;
    (time <= region.at + (region.end - region.start) + 1e-6)
        .then(|| region.start + (time - region.at))
}

/// How many seconds of sound the regions come to, with the gaps.
pub fn total_seconds(regions: &[(f64, f64)]) -> f64 {
    regions.iter().map(|(start, end)| end - start).sum()
}

/// A mono 16-bit WAV of the samples.
fn wav(samples: &[f32]) -> Vec<u8> {
    let bytes = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(bytes as u32).to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// Puts a transcript of the joined sound back on the stream's clock: each word and sentence where it was said.
pub fn restore(joined: &Transcript, layout: &[Joined]) -> Transcript {
    let mut words: Vec<Word> = Vec::new();
    let mut kept: Vec<Option<usize>> = Vec::with_capacity(joined.words.len());
    for word in &joined.words {
        match (
            source_time(layout, word.start),
            source_time(layout, word.end.max(word.start)),
        ) {
            (Some(start), Some(end)) if end >= start => {
                kept.push(Some(words.len()));
                words.push(Word {
                    start,
                    end,
                    ..word.clone()
                });
            }
            // A word in a gap is noise (the silence heard as a word).
            _ => kept.push(None),
        }
    }
    let mut sentences: Vec<Sentence> = Vec::new();
    for sentence in &joined.sentences {
        let own: Vec<usize> = (sentence.first_word..sentence.first_word + sentence.word_count)
            .filter_map(|i| kept.get(i).copied().flatten())
            .collect();
        let (Some(first), Some(last)) = (own.first(), own.last()) else {
            continue;
        };
        sentences.push(Sentence {
            text: sentence.text.clone(),
            start: words[*first].start,
            end: words[*last].end,
            first_word: *first,
            word_count: own.len(),
        });
    }
    Transcript {
        language: joined.language.clone(),
        model: joined.model.clone(),
        words,
        sentences,
    }
}

/// Writes down the stream's `regions` (seconds of the stream, in order and apart) and saves the result as the video's transcript in
/// `folder`. Returns it. A transcript already saved by the same model for the same regions is kept.
pub fn transcribe(
    folder: &Path,
    model: &dyn SpeechModel,
    language: Option<&str>,
    regions: &[(f64, f64)],
    on_progress: &mut dyn FnMut(f64),
) -> Result<Transcript> {
    let layout = lay_out(regions);
    let seconds = total_seconds(regions);
    let work = folder.join(FOLDER);
    std::fs::create_dir_all(&work)?;
    let marker = work.join("regions.json");
    if let (Some(saved), Ok(done)) = (
        paths::read_json::<Vec<(f64, f64)>>(&marker),
        speech::saved(folder),
    ) {
        if saved == regions
            && done.model == model.id()
            && language.is_none_or(|language| language == done.language)
        {
            return Ok(done);
        }
    }
    let source = intake::speech_file(folder)?;
    let mut samples: Vec<f32> =
        Vec::with_capacity(((seconds + GAP * regions.len() as f64) * f64::from(RATE)) as usize);
    for (start, end) in regions {
        samples.extend(
            media::decode_mono(&source, *start, end - start, RATE).with_context(|| {
                format!("could not read {start:.0} to {end:.0} s of the stream's sound")
            })?,
        );
        samples.extend(std::iter::repeat_n(
            0.0f32,
            (GAP * f64::from(RATE)) as usize,
        ));
    }
    std::fs::write(work.join(intake::SPEECH_FILE), wav(&samples))?;
    drop(samples);
    // The joined sound is its own small video folder, so that the whole transcription code runs on it as it is.
    let _ = std::fs::remove_file(work.join(speech::TRANSCRIPT_FILE));
    let (_, joined) = speech::transcribe(&work, model, language, on_progress)?;
    let restored = restore(&joined, &layout);
    paths::write_atomic(
        &folder.join(speech::TRANSCRIPT_FILE),
        &serde_json::to_string(&restored)?,
    )?;
    paths::write_atomic(&marker, &serde_json::to_string(&regions)?)?;
    let _ = std::fs::remove_file(work.join(intake::SPEECH_FILE));
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64, end: f64) -> Word {
        Word {
            text: text.into(),
            start,
            end,
            confidence: 0.9,
        }
    }

    #[test]
    fn regions_are_laid_end_to_end_with_a_gap_and_times_go_back_to_the_stream() {
        let layout = lay_out(&[(100.0, 130.0), (500.0, 520.0)]);
        assert_eq!(layout[1].at, 33.0);
        assert_eq!(source_time(&layout, 10.0), Some(110.0));
        assert_eq!(source_time(&layout, 31.0), None, "in the gap");
        assert_eq!(source_time(&layout, 34.5), Some(501.5));
        assert_eq!(source_time(&layout, 30.0), Some(130.0));
        assert_eq!(total_seconds(&[(100.0, 130.0), (500.0, 520.0)]), 50.0);
    }

    #[test]
    fn a_transcript_of_the_joined_sound_is_put_back_where_each_word_was_said_and_gap_noise_is_dropped(
    ) {
        let layout = lay_out(&[(100.0, 130.0), (500.0, 520.0)]);
        let joined = Transcript {
            language: "en".into(),
            model: "deepgram".into(),
            words: vec![
                word("no", 10.0, 10.4),
                word("way", 10.5, 11.0),
                word("hmm", 31.0, 31.5),
                word("what", 34.0, 34.5),
            ],
            sentences: vec![
                Sentence {
                    text: "No way".into(),
                    start: 10.0,
                    end: 11.0,
                    first_word: 0,
                    word_count: 2,
                },
                Sentence {
                    text: "Hmm".into(),
                    start: 31.0,
                    end: 31.5,
                    first_word: 2,
                    word_count: 1,
                },
                Sentence {
                    text: "What".into(),
                    start: 34.0,
                    end: 34.5,
                    first_word: 3,
                    word_count: 1,
                },
            ],
        };
        let back = restore(&joined, &layout);
        assert_eq!(
            back.words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>(),
            ["no", "way", "what"]
        );
        assert_eq!((back.words[0].start, back.words[2].start), (110.0, 501.0));
        assert_eq!(back.sentences.len(), 2);
        assert_eq!(
            (
                back.sentences[1].first_word,
                back.sentences[1].word_count,
                back.sentences[1].start
            ),
            (2, 1, 501.0)
        );
    }

    #[test]
    fn the_wav_has_a_header_and_two_bytes_a_sample() {
        let bytes = wav(&[0.0, 0.5, -1.0]);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + 6);
        assert_eq!(i16::from_le_bytes([bytes[46], bytes[47]]), 16383);
    }
}
