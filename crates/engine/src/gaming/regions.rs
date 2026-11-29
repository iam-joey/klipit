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
/// The list of what was written down, kept with the video.
const LISTED: &str = "gaming-regions.json";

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

/// The parts of `wanted` that are not already written down in `have` (each part that is not wholly inside one saved region, joined with
/// every saved region it touches, so that no sentence is cut where the old and the new meet), in order and apart.
pub fn missing(wanted: &[(f64, f64)], have: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &(start, end) in wanted {
        if have.iter().any(|(s, e)| *s <= start + 1e-6 && *e >= end - 1e-6) {
            continue;
        }
        let (mut from, mut to) = (start, end);
        for (s, e) in have {
            if *s < end && *e > start {
                from = from.min(*s);
                to = to.max(*e);
            }
        }
        out.push((from, to));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut joined: Vec<(f64, f64)> = Vec::new();
    for (from, to) in out {
        match joined.last_mut() {
            Some(last) if from <= last.1 + 1e-6 => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    joined
}

/// The saved regions and the new ones as one list of regions: in order, the ones that touch joined.
pub fn united(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut all: Vec<(f64, f64)> = a.iter().chain(b).copied().collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut joined: Vec<(f64, f64)> = Vec::new();
    for (from, to) in all {
        match joined.last_mut() {
            Some(last) if from <= last.1 + 1e-6 => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    joined
}

/// `saved` with `fresh` written into it: every sentence of `saved` that starts inside one of `spans` (what `fresh` was made for) is
/// replaced by `fresh`'s, and the words are kept in order with the sentences' word numbers made again.
pub fn merge(saved: &Transcript, fresh: &Transcript, spans: &[(f64, f64)]) -> Transcript {
    let inside = |time: f64| spans.iter().any(|(from, to)| time >= *from - 1e-6 && time < *to + 1e-6);
    let mut sentences: Vec<(Sentence, Vec<Word>)> = Vec::new();
    for sentence in &saved.sentences {
        if !inside(sentence.start) {
            let words = saved.words[sentence.first_word..sentence.first_word + sentence.word_count].to_vec();
            sentences.push((sentence.clone(), words));
        }
    }
    for sentence in &fresh.sentences {
        let words = fresh.words[sentence.first_word..sentence.first_word + sentence.word_count].to_vec();
        sentences.push((sentence.clone(), words));
    }
    sentences.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
    let mut words: Vec<Word> = Vec::new();
    let mut out: Vec<Sentence> = Vec::new();
    for (sentence, own) in sentences {
        out.push(Sentence {
            first_word: words.len(),
            word_count: own.len(),
            ..sentence
        });
        words.extend(own);
    }
    Transcript {
        language: saved.language.clone(),
        model: saved.model.clone(),
        words,
        sentences: out,
    }
}

/// Whether the transcript saved for the video in `folder` holds only the regions round its windows, and not the whole video.
pub fn partial(folder: &Path) -> bool {
    folder.join(LISTED).is_file() || folder.join(FOLDER).join("regions.json").is_file()
}

/// Forgets a transcript of regions, so that the video is written down whole the next time: for a video that is not made as a gaming
/// video any more (words outside the regions are not in it, and a podcast is picked from all of its words).
pub fn forget(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(LISTED));
    let _ = std::fs::remove_dir_all(folder.join(FOLDER));
    let _ = std::fs::remove_file(folder.join(speech::TRANSCRIPT_FILE));
}

/// Writes down the stream's `regions` (seconds of the stream, in order and apart) and saves the result as the video's transcript in
/// `folder`. Returns it. What is already written down by the same model is kept and paid for once: only the regions that are not in the
/// saved transcript are sent to the speech service, and their sentences are put in with the saved ones.
pub fn transcribe(
    folder: &Path,
    model: &dyn SpeechModel,
    language: Option<&str>,
    regions: &[(f64, f64)],
    on_progress: &mut dyn FnMut(f64),
) -> Result<Transcript> {
    let marker = folder.join(FOLDER).join("regions.json");
    std::fs::create_dir_all(folder.join(FOLDER))?;
    let listed = folder.join(LISTED);
    // What was written down: the marker beside the joined sound, or the list kept with the video (the sound is deleted to save room).
    let known = paths::read_json::<Vec<(f64, f64)>>(&marker).or_else(|| paths::read_json::<Vec<(f64, f64)>>(&listed));
    if let (Some(have), Ok(done)) = (known, speech::saved(folder)) {
        if done.model == model.id() && language.is_none_or(|language| language == done.language) {
            let more = missing(regions, &have);
            if more.is_empty() {
                return Ok(done);
            }
            if more.iter().map(|(a, b)| b - a).sum::<f64>() < total_seconds(&have) {
                let fresh = transcribe_all(folder, model, language, &more, on_progress)?;
                let merged = merge(&done, &fresh, &more);
                paths::write_atomic(&folder.join(speech::TRANSCRIPT_FILE), &serde_json::to_string(&merged)?)?;
                let all = united(&have, &more);
                paths::write_atomic(&marker, &serde_json::to_string(&all)?)?;
                paths::write_atomic(&listed, &serde_json::to_string(&all)?)?;
                return Ok(merged);
            }
        }
    }
    let written = transcribe_all(folder, model, language, regions, on_progress)?;
    paths::write_atomic(&folder.join(speech::TRANSCRIPT_FILE), &serde_json::to_string(&written)?)?;
    paths::write_atomic(&marker, &serde_json::to_string(&regions)?)?;
    paths::write_atomic(&listed, &serde_json::to_string(&regions)?)?;
    Ok(written)
}

/// Sends `regions` to the speech service and puts the words back on the stream's clock; nothing is saved.
fn transcribe_all(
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
    fn a_transcript_of_regions_is_known_as_one_and_forgetting_it_takes_the_transcript_with_it() {
        let folder = crate::process::scratch("regions-partial");
        let transcript = folder.join(speech::TRANSCRIPT_FILE);
        std::fs::write(&transcript, "{}").unwrap();
        assert!(!partial(&folder), "a whole transcript");
        std::fs::write(folder.join(LISTED), "[[10.0, 40.0]]").unwrap();
        assert!(partial(&folder));
        forget(&folder);
        assert!(!partial(&folder) && !transcript.exists());
        // The marker beside the joined sound says the same.
        std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
        std::fs::write(folder.join(FOLDER).join("regions.json"), "[]").unwrap();
        assert!(partial(&folder));
        forget(&folder);
        assert!(!partial(&folder));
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
    fn only_the_regions_not_yet_written_down_are_asked_for_and_the_ones_they_touch_are_joined_in() {
        let have = [(100.0, 150.0), (400.0, 450.0)];
        // Inside a saved one: nothing. Apart from them: itself. Overlapping one: joined with it. Touching two: the three together.
        assert!(missing(&[(110.0, 140.0)], &have).is_empty());
        assert_eq!(missing(&[(600.0, 650.0)], &have), [(600.0, 650.0)]);
        assert_eq!(missing(&[(130.0, 180.0)], &have), [(100.0, 180.0)]);
        assert_eq!(missing(&[(140.0, 420.0)], &have), [(100.0, 450.0)]);
        assert_eq!(united(&have, &[(130.0, 180.0), (600.0, 650.0)]), [(100.0, 180.0), (400.0, 450.0), (600.0, 650.0)]);
        // Two new regions that overlap are one.
        assert_eq!(missing(&[(600.0, 650.0), (640.0, 700.0)], &have), [(600.0, 700.0)]);
    }

    #[test]
    fn written_down_again_sentences_replace_the_saved_ones_in_their_span_and_the_word_numbers_follow() {
        let say = |text: &str, from: f64| -> (Vec<Word>, Sentence) {
            let words: Vec<Word> = text.split(' ').enumerate().map(|(i, w)| word(w, from + i as f64, from + i as f64 + 0.5)).collect();
            let sentence = Sentence { text: text.into(), start: from, end: from + words.len() as f64 - 0.5, first_word: 0, word_count: words.len() };
            (words, sentence)
        };
        let build = |parts: &[(&str, f64)]| {
            let mut words = Vec::new();
            let mut sentences = Vec::new();
            for (text, from) in parts {
                let (w, mut s) = say(text, *from);
                s.first_word = words.len();
                words.extend(w);
                sentences.push(s);
            }
            Transcript { language: "en".into(), model: "deepgram".into(), words, sentences }
        };
        let saved = build(&[("a b", 100.0), ("old one two", 200.0), ("c d e", 400.0)]);
        let fresh = build(&[("new one", 200.0), ("and two", 205.0)]);
        let merged = merge(&saved, &fresh, &[(195.0, 260.0)]);
        let texts: Vec<&str> = merged.sentences.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["a b", "new one", "and two", "c d e"]);
        // The word numbers point at the right words.
        for sentence in &merged.sentences {
            let first = &merged.words[sentence.first_word].text;
            assert_eq!(first, sentence.text.split(' ').next().unwrap());
            assert_eq!(sentence.word_count, sentence.text.split(' ').count());
        }
        assert_eq!(merged.words.len(), 2 + 2 + 2 + 3);
        assert!(merged.words.windows(2).all(|w| w[0].start <= w[1].start));
    }

    #[test]
    fn the_wav_has_a_header_and_two_bytes_a_sample() {
        let bytes = wav(&[0.0, 0.5, -1.0]);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + 6);
        assert_eq!(i16::from_le_bytes([bytes[46], bytes[47]]), 16383);
    }
}
