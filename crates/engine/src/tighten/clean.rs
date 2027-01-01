//! The clean look of "Edit my video": the few words it opens with, and punch-ins on the starts of sentences in place of
//! the zooms that hide jump cuts. The captions' part (two to four words, one of them highlighted) is drawn by
//! `packages/captions`, and the framing (`layouts::plan`) drops a punch-in where the person is already close.

use std::collections::{BTreeMap, BTreeSet};

use crate::clips::{self, Span};
use crate::speech::{ms, Sentence, Word};

/// How close a punch-in comes.
pub const PUNCH: f64 = 1.12;
/// A punch in, or back out, no sooner and no later than this after the last one (seconds of the finished video).
const LEAST: f64 = 4.0;
const MOST: f64 = 8.0;
/// None this close to the end: it would not be seen.
const END: f64 = 1.5;
/// A gap before a word that reads as a breath.
const BREATH: f64 = 0.15;

/// In and out in turn, each 4 to 8 seconds after the last: on the start of a sentence, else after a breath or a comma,
/// else on any word, and so never inside one.
pub(super) fn punches(kept: &[Span], words: &[Word], sentences: &[Sentence]) -> Vec<clips::Zoom> {
    let starts: BTreeSet<usize> = sentences.iter().map(|sentence| sentence.first_word).collect();
    // Each kept word: when it is said in the finished video, how good a place it is, and when it is in the recording.
    let mut said: Vec<(f64, u8, f64)> = Vec::new();
    let mut before = 0.0;
    for span in kept {
        for (place, word) in words.iter().enumerate().filter(|(_, word)| word.start >= span.start && word.start < span.end) {
            let rank = match place.checked_sub(1).map(|last| &words[last]) {
                None => 0,
                Some(_) if starts.contains(&place) => 2,
                Some(last) if word.start - last.end >= BREATH || last.text.ends_with(',') => 1,
                Some(_) => 0,
            };
            said.push((before + word.start - span.start, rank, word.start));
        }
        before += span.seconds();
    }
    let mut steps: Vec<clips::Zoom> = Vec::new();
    let (mut last, mut close) = (0.0, false);
    loop {
        let mut ahead = said.iter().filter(|(at, ..)| at - last >= LEAST && *at <= before - END).peekable();
        let Some(&&first) = ahead.peek() else { return steps };
        // The best place in the window, the soonest of the best; after a long silence, the first there is.
        let (at, _, source) = ahead.take_while(|(at, ..)| at - last <= MOST).copied().reduce(|best, next| if next.1 > best.1 { next } else { best }).unwrap_or(first);
        close = !close;
        steps.push(clips::Zoom { at: ms(source), zoom: if close { PUNCH } else { 1.0 } });
        last = at;
    }
}

/// Words that are stressed but say nothing on their own, in English and in Hindi written in Roman letters.
const PLAIN: [&str; 85] = [
    "that", "this", "with", "have", "just", "like", "your", "they", "them", "what", "when", "then", "than", "because", "about", "would", "could", "should", "really", "very", "going", "there", "their", "from", "will", "been", "were", "some", "also", "into", "which", "where", "here", "want", "know", "thing", "things", "actually", "basically", "these", "those", "only", "even", "much", "more", "most", "hain", "nahi", "nahin", "bahut", "kuch", "lekin", "agar", "phir", "matlab", "apna", "apne", "karna", "karte", "liye", "mean", "obviously", "honestly", "personally", "definitely", "probably", "totally", "absolutely", "literally", "guys", "okay", "yeah", "well", "sure", "maybe", "kind", "sort", "feel", "guess", "think", "won't", "don't", "can't", "it's", "that's",
];
/// The most stressed words a video is given to highlight.
const MOST_STRESSED: usize = 8;

/// The words to highlight among `stressed` (each with its strength): those that say something, the strongest first.
pub(super) fn highlights<'a>(stressed: impl Iterator<Item = (&'a str, f32)>) -> Vec<String> {
    let mut best: BTreeMap<String, f32> = BTreeMap::new();
    for (text, strength) in stressed {
        let word: String = text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == '\'').collect();
        if word.chars().count() >= 4 && !PLAIN.contains(&word.as_str()) {
            let held = best.entry(word).or_insert(strength);
            *held = held.max(strength);
        }
    }
    let mut best: Vec<(String, f32)> = best.into_iter().collect();
    best.sort_by(|a, b| b.1.total_cmp(&a.1));
    best.into_iter().take(MOST_STRESSED).map(|(word, _)| word).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word every half second; every twelfth starts a sentence.
    fn talk(count: usize) -> (Vec<Word>, Vec<Sentence>) {
        let words = (0..count).map(|n| Word { text: format!("w{n}"), start: n as f64 * 0.5, end: n as f64 * 0.5 + 0.4, confidence: 1.0 }).collect();
        let sentences = (0..count).step_by(12).map(|first| Sentence { text: String::new(), start: first as f64 * 0.5, end: first as f64 * 0.5 + 5.9, first_word: first, word_count: 12 }).collect();
        (words, sentences)
    }

    #[test]
    fn punches_go_in_and_out_on_sentence_starts_and_never_inside_a_word() {
        let (words, sentences) = talk(60);
        let steps = punches(&[Span { start: 0.0, end: 30.0 }], &words, &sentences);
        assert_eq!(steps.iter().map(|step| (step.at, step.zoom)).collect::<Vec<_>>(), [(6.0, PUNCH), (12.0, 1.0), (18.0, PUNCH), (24.0, 1.0), (28.0, PUNCH)]);
        // A stretch cut out moves the times of the finished video: each step is still on the start of a word of what is kept.
        let kept = [Span { start: 0.0, end: 5.0 }, Span { start: 11.0, end: 30.0 }];
        let steps = punches(&kept, &words, &sentences);
        let mut last = 0.0;
        for step in &steps {
            assert!(words.iter().any(|word| (word.start - step.at).abs() < 1e-9), "{}", step.at);
            let at = if step.at < 5.0 { step.at } else { step.at - 6.0 };
            assert!((LEAST..=MOST).contains(&(at - last)) && at <= 24.0 - END, "{at} after {last}");
            last = at;
        }
        assert!(!steps.is_empty());
        assert!(punches(&[Span { start: 0.0, end: 5.0 }], &words, &sentences).is_empty());
    }

    #[test]
    fn only_words_that_say_something_are_highlighted_the_strongest_first() {
        let stressed = [("because", 0.9), ("Nothing,", 0.5), ("sab", 0.9), ("exams", 0.8), ("nothing", 0.7)];
        assert_eq!(highlights(stressed.into_iter()), ["exams", "nothing"]);
    }
}
