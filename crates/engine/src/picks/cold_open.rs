//! The show's own cold open: many podcasts start with a teaser, 1 to 3 minutes of the best lines of the episode (often with the
//! show's burned-in captions, a countdown and music), and then play the whole conversation, in which the same lines come again.
//! A clip made from the teaser has captions and music of its own under ours, and the real moment is later in the video, so the
//! teaser is not picked from.
//!
//! It is found from the transcript: a run of sentences at the start of the video, most of whose longer sentences are said again,
//! nearly word for word, later on.

use std::collections::BTreeSet;

use crate::speech::Sentence;

/// The teaser is looked for in the first this many seconds.
const WINDOW: f64 = 300.0;
/// A sentence needs this many words to count as said again (shorter ones are said again by chance).
const LONGEST_SHORT: usize = 5;
/// It counts as said again when this share of its words are in a later sentence, and that one starts at least this many seconds after.
const SAME: f64 = 0.6;
const LATER: f64 = 20.0;
/// At least this many sentences repeated, and this share of the long ones in the teaser, and the first repeat this near the start.
const LEAST_REPEATS: usize = 3;
const LEAST_SHARE: f64 = 0.5;
const FIRST_WITHIN: usize = 5;

fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|letter: char| !letter.is_alphanumeric() && letter != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn alike(one: &BTreeSet<String>, other: &BTreeSet<String>) -> bool {
    let same = one.intersection(other).count() as f64;
    let all = one.union(other).count().max(1) as f64;
    same / all >= SAME
}

/// The number (from 1) of the last sentence of the show's cold open, or `None` when the video does not open with one.
pub fn last_sentence(sentences: &[Sentence]) -> Option<usize> {
    let early = sentences
        .iter()
        .take_while(|sentence| sentence.start < WINDOW)
        .count();
    let mut long = 0;
    let mut repeated: Vec<usize> = Vec::new();
    let mut last = None;
    for (index, sentence) in sentences[..early].iter().enumerate() {
        let these = words(&sentence.text);
        if sentence.text.split_whitespace().count() <= LONGEST_SHORT {
            continue;
        }
        long += 1;
        let again = sentences[index + 1..]
            .iter()
            .filter(|later| later.start >= sentence.end + LATER)
            .any(|later| alike(&these, &words(&later.text)));
        if again {
            repeated.push(index);
            if repeated.len() >= LEAST_REPEATS && repeated.len() as f64 / long as f64 >= LEAST_SHARE
            {
                last = Some(index + 1);
            }
        }
    }
    last.filter(|_| repeated.first().is_some_and(|&first| first < FIRST_WITHIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(lines: &[(&str, f64)]) -> Vec<Sentence> {
        lines
            .iter()
            .enumerate()
            .map(|(index, &(text, start))| Sentence {
                text: text.into(),
                start,
                end: start + 3.0,
                first_word: index,
                word_count: 1,
            })
            .collect()
    }

    #[test]
    fn a_teaser_whose_lines_come_again_in_the_conversation_is_found() {
        let lines = [
            ("Chats with Luke have built my mindset so much.", 0.0),
            ("There is life and death in the power of the tongue.", 5.0),
            ("Yes.", 9.0),
            ("This lady didn't know she was getting chemotherapy.", 12.0),
            (
                "But when we feed fear that is our biggest disability.",
                16.0,
            ),
            (
                "Chats with Luke have built my mindset over time so much.",
                120.0,
            ),
            ("Thank you for being back on the show today.", 126.0),
            (
                "There is life and death in the power of the tongue, really.",
                140.0,
            ),
            (
                "This lady didn't know that she was getting chemotherapy.",
                300.0,
            ),
            ("When we feed fear, that is our biggest disability.", 320.0),
        ];
        // The last sentence of the teaser is the fifth.
        assert_eq!(last_sentence(&said(&lines)), Some(5));
    }

    #[test]
    fn an_ordinary_start_or_a_line_said_twice_by_chance_is_not_a_teaser() {
        let talk = [
            (
                "Welcome back to the show everybody, glad you are here.",
                0.0,
            ),
            ("Today we are talking about how to build a business.", 6.0),
            ("Thank you so much for being here with us today.", 12.0),
            ("It is a pleasure to be here and to talk with you.", 18.0),
            ("Thank you so much for being here with us today.", 400.0),
        ];
        assert_eq!(last_sentence(&said(&talk)), None);
        assert_eq!(last_sentence(&[]), None);
    }
}
