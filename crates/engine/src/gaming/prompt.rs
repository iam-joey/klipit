//! What the model is shown beside the transcript of a gaming stream: where the sound, the chat and the picture say something happened,
//! in words, so that it can judge a moment from what happened in it and not only from what was said.
//!
//! The model still answers with sentence numbers. A prompt made for a window of the transcript is decorated here: each line that
//! falls in a window of signals gets a tag, and a short list of the windows goes before the transcript.

use std::fmt::Write as _;

use super::windows::{Signals, Window};
use crate::speech::Transcript;

/// The most windows listed before a part of the transcript.
const MOST_LISTED: usize = 60;

/// The text that goes before the transcript: the windows whose payoff falls between `from` and `until` seconds, each with the sentences
/// near it and why it is one. Empty when there are none.
pub fn part(
    transcript: &Transcript,
    from: f64,
    until: f64,
    windows: &[Window],
) -> String {
    let inside: Vec<&Window> = windows
        .iter()
        .filter(|w| w.peak >= from && w.peak <= until)
        .take(MOST_LISTED)
        .collect();
    if inside.is_empty() {
        return String::new();
    }
    let mut text = String::from("Signals that are not words (measured from the stream's sound, its chat and its picture). Each marks a stretch where something probably happened, with the second of the likely payoff. A sentence in one is tagged ⟦…⟧ below. Read these as evidence of a reaction, not as a clip: check what is said and what it means.\n");
    for window in inside {
        let sentences = sentences_in(transcript, window.peak - 4.0, window.peak + 4.0);
        let near = if sentences.is_empty() {
            "no words near it".to_string()
        } else {
            format!(
                "sentences {}–{}",
                sentences.first().unwrap(),
                sentences.last().unwrap()
            )
        };
        let _ = writeln!(
            text,
            "- payoff about {} ({near}): {}",
            crate::moments::clock(window.peak),
            window.reasons.join("; ")
        );
    }
    text.push('\n');
    text
}

/// The sentence numbers (from 1) that overlap `from` to `until` seconds.
pub fn sentences_in(transcript: &Transcript, from: f64, until: f64) -> Vec<usize> {
    transcript
        .sentences
        .iter()
        .enumerate()
        .filter(|(_, s)| s.end > from && s.start < until)
        .map(|(at, _)| at + 1)
        .collect()
}

/// `prompt` (a window's request, ending in "Transcript:\n" and its lines) with the signals listed before the transcript and a tag on
/// each line that falls in a window of them.
pub fn decorate(
    prompt: &str,
    signals: &Signals,
    transcript: &Transcript,
    windows: &[Window],
) -> String {
    let Some((head, lines)) = prompt.split_once("Transcript:\n") else {
        return prompt.to_string();
    };
    let mut from = f64::MAX;
    let mut until = 0.0f64;
    let mut tagged = String::new();
    for line in lines.lines() {
        let number = line
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<usize>().ok());
        let tag = number
            .and_then(|number| transcript.sentences.get(number - 1))
            .map(|sentence| {
                from = from.min(sentence.start);
                until = until.max(sentence.end);
                let (kinds, _) =
                    signals.reasons(sentence.start as usize, sentence.end as usize + 2);
                kinds
            });
        tagged.push_str(line);
        if let Some(kinds) = tag.filter(|kinds| !kinds.is_empty()) {
            let _ = write!(tagged, "  ⟦{}⟧", kinds.join(", "));
        }
        tagged.push('\n');
    }
    format!(
        "{head}{}Transcript:\n{tagged}",
        part(transcript, from, until, windows)
    )
}

/// What `ranking_prompt` shows for each candidate clip, with the signals that fall in it: appended after the candidates.
pub fn ranking_note(
    signals: &Signals,
    transcript: &Transcript,
    spans: &[(usize, usize)],
) -> String {
    let mut text = String::from("\nSignals that are not words, found in each candidate by the sound, the chat and the picture (judge the moment by them as well as by the words):\n");
    for (index, (first, last)) in spans.iter().enumerate() {
        let (Some(first), Some(last)) = (
            transcript.sentences.get(first - 1),
            transcript.sentences.get(last - 1),
        ) else {
            continue;
        };
        let (_, reasons) = signals.reasons(first.start as usize, last.end as usize + 2);
        let _ = writeln!(
            text,
            "id {}: {}",
            index + 1,
            if reasons.is_empty() {
                "none".to_string()
            } else {
                reasons.join("; ")
            }
        );
    }
    text
}

const FINGERPRINT_START: &str = "\n[gaming signals ";

/// The instructions kept with saved picks as they are sent to a model: without [`fingerprint`], which says nothing to it and
/// would make every stream's instructions a text of their own, never read back from a provider's cache.
pub fn without_fingerprint(instructions: &str) -> &str {
    instructions.rsplit_once(FINGERPRINT_START).map_or(instructions, |(before, _)| before)
}

/// A short text that changes when the signals the picking is made from do, so that picks made from other signals are made again: the
/// sound, the chat, and the picture as it was when the look at the windows was finished (`Signals::looked`). The picture that the
/// picking itself reads afterwards, for the clips it chose, is not in it: a second find of the same video finds its picks as it left them.
pub fn fingerprint(signals: &Signals) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for value in signals.audio.strength_sample() {
        hash.update(value.to_le_bytes());
    }
    if let Some(chat) = &signals.chat {
        hash.update(chat.total.to_le_bytes());
    }
    // What the picture said (the gate and the face's expression) changes which clips are good.
    if let Some(looked) = signals.looked {
        hash.update(looked.to_le_bytes());
    }
    // Picks that did not go through the stand-alone pass (see `standalone`), or through another version of it, are made again.
    hash.update(super::standalone::VERSION.to_le_bytes());
    hash.update(signals.delay().to_le_bytes());
    format!(
        "{FINGERPRINT_START}{:x}]",
        hash.finalize()
            .iter()
            .take(6)
            .fold(0u64, |acc, byte| acc << 8 | u64::from(*byte))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaming::audio;
    use crate::speech::Sentence;

    fn transcript() -> Transcript {
        let sentences = (0..30)
            .map(|i| Sentence {
                text: format!("Sentence {}.", i + 1),
                start: i as f64 * 5.0,
                end: i as f64 * 5.0 + 4.0,
                first_word: 0,
                word_count: 1,
            })
            .collect();
        Transcript {
            language: "en".into(),
            model: "x".into(),
            words: Vec::new(),
            sentences,
        }
    }

    fn signals() -> Signals {
        let n = 200;
        let mut audio = audio::Track {
            level: vec![-30.0; n],
            jump: vec![0.0; n],
            loud: vec![0.0; n],
            scream: vec![0.0; n],
            laugh: vec![0.0; n],
            burst: vec![0.0; n],
        };
        audio.scream[62] = 0.9;
        audio.jump[62] = 15.0;
        Signals {
            version: 1,
            seconds: n,
            audio,
            chat: None,
            visual: None,
            lag: None,
            looked: None, ..Default::default()
        }
    }

    #[test]
    fn lines_in_a_signal_window_are_tagged_and_the_windows_are_listed_before_the_transcript() {
        let signals = signals();
        let windows = signals.windows(3, 0.0, 200.0);
        let prompt = "Video: x.\nTranscript:\n12 [0:00:55]    Sentence 12.\n13 [0:01:00] >> Sentence 13.\n14 [0:01:05]    Sentence 14.\n";
        let out = decorate(prompt, &signals, &transcript(), &windows);
        assert!(out.contains("payoff about 0:01:02"), "{out}");
        assert!(out.contains("sentences 12–14"), "{out}");
        let after = out.split_once("Transcript:\n").unwrap().1;
        let tagged: Vec<&str> = after.lines().filter(|l| l.contains('⟦')).collect();
        assert_eq!(tagged.len(), 1, "{out}");
        assert!(tagged[0].starts_with("13 ") && tagged[0].contains("scream"));
        assert!(out.find("payoff about").unwrap() < out.find("Transcript:").unwrap());
    }

    #[test]
    fn a_prompt_with_no_windows_in_the_part_is_left_as_it_was() {
        let signals = signals();
        let prompt = "Video: x.\nTranscript:\n1 [0:00:00]    Sentence 1.\n";
        assert_eq!(
            decorate(
                prompt,
                &signals,
                &transcript(),
                &signals.windows(3, 0.0, 200.0)
            ),
            prompt
        );
    }

    #[test]
    fn the_fingerprint_follows_the_look_at_the_windows_and_not_the_picture_read_later_for_the_picked_clips() {
        let mut signals = signals();
        let unlooked = fingerprint(&signals);
        // The look at the windows is finished: the picture is in the fingerprint as it is then.
        let mut track = crate::gaming::visual::Track::new(signals.seconds);
        track.covered[40..80].fill(true);
        signals.visual = Some(track);
        signals.looked = signals.picture_stamp();
        let looked = fingerprint(&signals);
        assert_ne!(looked, unlooked);
        // The picking reads the picture of the clips it chose (more seconds are covered, a face is read): the fingerprint is the same,
        // so the picks it then saves are found again by the next find.
        let track = signals.visual.as_mut().unwrap();
        track.covered[100..140].fill(true);
        track.expr[120] = 0.9;
        assert_ne!(signals.picture_stamp(), signals.looked);
        assert_eq!(fingerprint(&signals), looked);
        // Another look at the windows is another picture.
        signals.looked = signals.picture_stamp();
        assert_ne!(fingerprint(&signals), looked);
        assert_eq!(without_fingerprint(&format!("Pick well.{looked}")), "Pick well.");
        assert_eq!(without_fingerprint("Pick well."), "Pick well.");
    }

    #[test]
    fn the_ranking_lists_what_signals_fall_in_each_candidate() {
        let note = ranking_note(&signals(), &transcript(), &[(13, 14), (1, 2)]);
        assert!(note.contains("id 1:") && note.contains("shout"));
        assert!(note.contains("id 2: none"));
    }
}
