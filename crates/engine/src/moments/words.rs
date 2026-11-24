//! What the words say: exclamations, questions, fast back-and-forth, and
//! pauses before a line.
//!
//! The transcript has no speaker labels, so "back-and-forth" is guessed from
//! the shape of the talk: many short lines, one right after another.

use crate::speech::{plain, Transcript};

/// A line this short or shorter can be one side of a quick exchange.
const SHORT_LINE_WORDS: usize = 4;
/// A line that starts within this many seconds of the one before it follows it straight on.
const QUICK_GAP: f64 = 0.7;
/// Quick short lines are counted this many seconds either side of a second.
/// A streamer who narrates in short lines has a few of them all the time, so
/// an exchange starts at this many and is full at the larger number.
const EXCHANGE_REACH: usize = 4;
const EXCHANGE_FROM: usize = 3;
const EXCHANGE_FULL: usize = 8;
/// A silence this long before a line is a pause, and one of this length is a full one.
const PAUSE_FROM: f64 = 1.5;
const PAUSE_FULL: f64 = 4.0;
/// Two exclamations in one second are a full signal.
const EXCLAMATIONS_FULL: f32 = 2.0;

/// Each signal has one value per second, from 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub exclamation: Vec<f32>,
    pub question: Vec<f32>,
    pub exchange: Vec<f32>,
    pub pause: Vec<f32>,
    /// The phrases found and the second each one starts in, for saying why a
    /// moment was picked.
    pub phrases: Vec<(usize, String)>,
}

/// The word signals of `transcript` for a video `seconds` long, looking for `exclamations`.
pub fn read(transcript: &Transcript, exclamations: &[String], seconds: usize) -> Words {
    let mut words = Words {
        exclamation: vec![0.0; seconds],
        question: vec![0.0; seconds],
        exchange: vec![0.0; seconds],
        pause: vec![0.0; seconds],
        phrases: Vec::new(),
    };
    find_exclamations(transcript, exclamations, &mut words);
    find_questions(transcript, &mut words);
    find_exchanges(transcript, &mut words);
    find_pauses(transcript, &mut words);
    words
}

/// The second a time falls in, kept inside the video.
fn second(time: f64, seconds: usize) -> usize {
    (time.max(0.0) as usize).min(seconds.saturating_sub(1))
}

/// Raises `values` by `amount` on every second from `start` to `end`.
fn add(values: &mut [f32], start: f64, end: f64, amount: f32) {
    let seconds = values.len();
    if seconds == 0 {
        return;
    }
    for value in &mut values[second(start, seconds)..=second(end, seconds)] {
        *value = (*value + amount).min(1.0);
    }
}

/// Phrases are compared word by word with punctuation and capitals ignored, so
/// "Oh my God!" finds "oh my god" and "can't" finds "cant".
fn find_exclamations(transcript: &Transcript, exclamations: &[String], found: &mut Words) {
    let spoken: Vec<String> = transcript
        .words
        .iter()
        .map(|word| plain(&word.text))
        .collect();
    let seconds = found.exclamation.len();
    for (first, last, phrase) in phrase_matches(&spoken, exclamations) {
        let (first, last) = (&transcript.words[first], &transcript.words[last]);
        add(
            &mut found.exclamation,
            first.start,
            last.end,
            1.0 / EXCLAMATIONS_FULL,
        );
        found
            .phrases
            .push((second(first.start, seconds), phrase.to_string()));
    }
}

/// Where each of `phrases` is said among the `spoken` words (already reduced with [`plain`]): the numbers of its first and
/// last word, and the phrase, in the order the words come.
pub(super) fn phrase_matches<'a>(
    spoken: &[String],
    phrases: &'a [String],
) -> Vec<(usize, usize, &'a String)> {
    let parts: Vec<(&String, Vec<String>)> = phrases
        .iter()
        .map(|phrase| {
            (
                phrase,
                phrase.split_whitespace().map(plain).collect::<Vec<_>>(),
            )
        })
        .filter(|(_, parts)| !parts.is_empty())
        .collect();
    let mut found = Vec::new();
    for at in 0..spoken.len() {
        for (phrase, parts) in &parts {
            if spoken[at..].starts_with(parts) {
                found.push((at, at + parts.len() - 1, *phrase));
            }
        }
    }
    found
}

fn find_questions(transcript: &Transcript, found: &mut Words) {
    for sentence in transcript
        .sentences
        .iter()
        .filter(|sentence| sentence.text.trim_end().ends_with('?'))
    {
        add(&mut found.question, sentence.start, sentence.end, 1.0);
    }
}

fn find_exchanges(transcript: &Transcript, found: &mut Words) {
    let seconds = found.exchange.len();
    if seconds == 0 {
        return;
    }
    let mut quick = vec![0usize; seconds];
    for pair in transcript.sentences.windows(2) {
        if pair[1].word_count <= SHORT_LINE_WORDS && pair[1].start - pair[0].end <= QUICK_GAP {
            quick[second(pair[1].start, seconds)] += 1;
        }
    }
    for (at, value) in found.exchange.iter_mut().enumerate() {
        let around: usize = quick
            [at.saturating_sub(EXCHANGE_REACH)..(at + EXCHANGE_REACH + 1).min(seconds)]
            .iter()
            .sum();
        *value = (around.saturating_sub(EXCHANGE_FROM) as f32
            / (EXCHANGE_FULL - EXCHANGE_FROM) as f32)
            .min(1.0);
    }
}

/// The pause counts in the second the line after it starts.
fn find_pauses(transcript: &Transcript, found: &mut Words) {
    for pair in transcript.sentences.windows(2) {
        let silence = pair[1].start - pair[0].end;
        if silence >= PAUSE_FROM {
            add(
                &mut found.pause,
                pair[1].start,
                pair[1].start,
                (silence / PAUSE_FULL).min(1.0) as f32,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::{Sentence, Word};

    /// A transcript of lines given as (start, text); each word lasts a quarter
    /// of a second and follows the one before it straight on.
    fn said(lines: &[(f64, &str)]) -> Transcript {
        let (mut words, mut sentences) = (Vec::new(), Vec::new());
        for (start, text) in lines {
            let first_word = words.len();
            for (index, word) in text.split_whitespace().enumerate() {
                let begins = start + index as f64 * 0.25;
                words.push(Word {
                    text: word.to_string(),
                    start: begins,
                    end: begins + 0.25,
                    confidence: 0.9,
                });
            }
            let spoken = &words[first_word..];
            sentences.push(Sentence {
                text: text.to_string(),
                start: spoken[0].start,
                end: spoken.last().unwrap().end,
                first_word,
                word_count: spoken.len(),
            });
        }
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences,
        }
    }

    fn phrases(list: &[&str]) -> Vec<String> {
        list.iter().map(|phrase| phrase.to_string()).collect()
    }

    #[test]
    fn exclamations_are_found_whatever_the_capitals_and_punctuation() {
        let transcript = said(&[
            (2.0, "Oh my God!"),
            (3.0, "I can't believe it."),
            (20.0, "Fine, whatever."),
        ]);
        let found = read(&transcript, &phrases(&["oh my god", "i can't believe"]), 30);
        assert_eq!(
            found.phrases,
            [
                (2, "oh my god".to_string()),
                (3, "i can't believe".to_string())
            ]
        );
        assert_eq!(
            (
                found.exclamation[2],
                found.exclamation[3],
                found.exclamation[4],
                found.exclamation[20]
            ),
            (0.5, 0.5, 0.0, 0.0)
        );
    }

    #[test]
    fn two_exclamations_in_a_second_are_a_full_signal_and_no_more() {
        let found = read(
            &said(&[(5.0, "wow no way")]),
            &phrases(&["wow", "no way", "no"]),
            10,
        );
        assert_eq!(found.exclamation[5], 1.0);
    }

    #[test]
    fn a_question_covers_the_seconds_it_is_asked_in() {
        let found = read(
            &said(&[(3.0, "Wait, what is that?"), (10.0, "It is nothing.")]),
            &[],
            20,
        );
        assert_eq!(
            (
                found.question[2],
                found.question[3],
                found.question[4],
                found.question[10]
            ),
            (0.0, 1.0, 1.0, 0.0)
        );
    }

    #[test]
    fn short_lines_in_quick_succession_are_an_exchange_and_one_long_line_is_not() {
        let lines: Vec<(f64, &str)> = (0..10)
            .map(|index| (10.0 + index as f64 * 0.9, "Yeah, really?"))
            .collect();
        let found = read(&said(&lines), &[], 40);
        assert_eq!((found.exchange[14], found.exchange[30]), (1.0, 0.0));
        // Three quick short lines are what any chatty person has.
        assert_eq!(read(&said(&lines[..4]), &[], 40).exchange[12], 0.0);

        let slow = read(
            &said(&[
                (1.0, "a long line that goes on and on for quite a while"),
                (10.0, "short"),
            ]),
            &[],
            20,
        );
        assert_eq!(slow.exchange, vec![0.0; 20]);
    }

    #[test]
    fn a_silence_before_a_line_marks_the_line() {
        let found = read(
            &said(&[(0.0, "and then"), (4.0, "boom"), (5.0, "wow")]),
            &[],
            10,
        );
        // "and then" ends at 0.5 and "boom" starts at 4.0: a 3.5 second silence. "wow" follows "boom" after only 0.75.
        assert_eq!(found.pause[4], 0.875);
        assert_eq!(found.pause[5], 0.0);
    }

    #[test]
    fn a_video_with_no_seconds_does_not_panic() {
        let found = read(&said(&[(0.0, "hello?")]), &phrases(&["hello"]), 0);
        assert!(found.question.is_empty() && found.exclamation.is_empty());
    }
}
