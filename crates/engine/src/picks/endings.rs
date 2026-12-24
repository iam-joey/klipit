//! Whether a clip that ends on a sentence is finished, judged from what is said there and right after it.
//!
//! A clip that stops on "...you'll understand it." and leaves "Right? So they do it really well." on the floor ends like it
//! was cut off. Ending on a full stop is not enough: the thought has to be done. Three things say it is not:
//!
//! * the sentence is a set-up that promises something ("here's the thing", "the reason is") and the clip ends before it,
//! * the next sentence carries on with what this one said ("because...", "which means...", "for example..."),
//! * the speaker is still going: a tag ("Right?") or an "and"/"so"/"but" follows with no pause at all.
//!
//! The word lists are English, with the Roman-Hindi words that mean the same ("kyunki", "isliye", "lekin", "aur"), since a Hindi
//! video is written that way.

use crate::speech::Sentence;

/// A pause shorter than this, in seconds, between two sentences is the speaker still going.
const STILL_GOING: f64 = 0.2;
/// The most a pause between a set-up and what it sets up, or an explanation and the sentence it explains, may be.
const SAME_BREATH: f64 = 3.0;
/// A tag ("Right?") has at most this many words.
const TAG_WORDS: usize = 3;

/// Phrases that end a sentence which is not finished: it promises what comes next.
const SETUPS: &[&str] = &[
    "here's the thing",
    "here is the thing",
    "here's the deal",
    "here's why",
    "here is why",
    "here's how",
    "here's what",
    "here's what happened",
    "here's what i mean",
    "here's the crazy part",
    "here's the kicker",
    "the reason is",
    "the reason being",
    "the answer is",
    "the thing is",
    "the problem is",
    "the point is",
    "the truth is",
    "the secret is",
    "the key is",
    "the difference is",
    "the trick is",
    "what happened was",
    "what i mean is",
    "this is how it works",
    "this is what happens",
    "let me explain",
    "let me tell you",
    "let me show you",
    "i'll tell you why",
    "i'll tell you what",
    "you know what",
    "guess what",
    "listen to this",
    "get this",
    "check this out",
    "for example",
    "for instance",
    "such as",
    "the first thing is",
    "the second thing is",
    "i'll be honest with you",
    "to be honest with you",
    "let me be honest",
    "let me tell you a story",
    "i'm gonna explain",
    "i'm going to explain",
    "i'm gonna use a couple of technical terms",
    "i'm gonna tell you",
    "i'm going to tell you",
    "here's a story",
];

/// Phrases a sentence may start with (after one lead word) when it goes on with the one before: an explanation, a result, an example.
const CONTINUES: &[&str] = &[
    "because",
    "'cause",
    "cause",
    "since",
    "that's because",
    "that is because",
    "the reason",
    "that's the reason",
    "which is why",
    "which is because",
    "that's why",
    "that is why",
    "which means",
    "meaning",
    "so that",
    "in other words",
    "for example",
    "for instance",
    "like for example",
    "like for instance",
    "i mean",
    "otherwise",
    "which",
    "whereas",
    "kyunki",
    "kyuki",
    "isliye",
    "iska matlab",
    "matlab",
    "yaani",
    "yani",
    "jaise ki",
    "isi liye",
    "isiliye",
    "is wajah se",
    "isi wajah se",
    "iski wajah se",
];

/// Words a sentence may start with, before the phrase that shows it goes on: "And the reason...", "So because...".
const LEAD: &[&str] = &[
    "and", "but", "so", "yeah", "well", "now", "aur", "toh", "haan", "achha", "accha", "dekho",
];

/// Words that start a sentence the speaker has not finished with when nothing but a breath lies between: they join to what came before.
/// ("so" and "like" are left out: they as often open a new thought or are only filler.)
/// The Roman-Hindi ones are the same: "aur" (and), "lekin", "magar" and "par" (but), "ya" (or), "phir" (then). "toh" (so) and "jaise" (like)
/// are left out like "so" and "like": they as often open a new thought.
const JOINS: &[&str] = &[
    "and", "but", "or", "then", "plus", "also", "yet", "aur", "lekin", "magar", "par", "ya",
    "phir", "jabki", "warna", "varna", "balki",
];

/// What a short question after a statement is, when it checks the point just made ("Right?", "You know?"): the speaker's own tag.
const TAGS: &[&str] = &[
    "right",
    "yeah",
    "okay",
    "ok",
    "you know",
    "isn't it",
    "no",
    "huh",
    "see",
    "correct",
    "yes",
    "eh",
    "na",
    "hai na",
    "hain na",
    "theek hai",
    "sahi hai",
    "samjhe",
    "samjhe na",
    "samajh gaye",
    "samajh rahe ho",
    "dekha",
    "hai ki nahi",
];

/// Words that, at the start of a sentence, turn to what comes next: "Next, ...", "Chalo", "Ab ...".
const NEXT_STEPS: &[&str] = &["next", "chalo", "ab"];
/// "Let's go find a plane" turns to a next step, but "Let's go." (two words or fewer) is a cheer, the streamer's reaction.
const LETS: &[&str] = &["let's", "lets"];
/// Words a streamer says when moving on: alone ("Okay.") or before another turn ("Okay, so ...", "Alright, now ..."). A sentence such as
/// "Okay, that was crazy" is a reaction and is not one of these.
const MOVES_ON: &[&str] = &[
    "okay", "ok", "alright", "achha", "accha", "so", "now", "toh",
];

/// Whether `text` (a sentence) is a question: it ends on a question mark.
pub fn is_question(text: &str) -> bool {
    text.trim_end().ends_with('?')
}

/// Whether `text` (a sentence) opens the next thing and not the end of the one before: it turns to a next step ("Let's go find a plane",
/// "Chalo"), or it is a moving-on word alone or before another ("Okay.", "Okay, so ..."). A clip should not end on it.
pub fn starts_the_next_thing(text: &str) -> bool {
    let said: Vec<String> = text
        .split_whitespace()
        .map(plain_word)
        .filter(|word| !word.is_empty())
        .collect();
    let Some(first) = said.first() else {
        return false;
    };
    NEXT_STEPS.contains(&first.as_str())
        || (LETS.contains(&first.as_str()) && said.len() >= 3)
        || (MOVES_ON.contains(&first.as_str())
            && (said.len() == 1
                || said.get(1).is_some_and(|word| {
                    NEXT_STEPS.contains(&word.as_str()) || ["so", "now"].contains(&word.as_str())
                })))
}

/// How sure it is that a clip which ends here is cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// What is said next explains or finishes it, or this sentence sets something up: a clip that cannot be ended elsewhere is dropped.
    Midway,
    /// The speaker is still going (a tag, an "and"): the end is moved on when a finished one is near, and left otherwise.
    Flowing,
}

/// What is unfinished about ending on sentence `last` (numbered from 1), and how sure that is; `None` when it is done.
pub fn unfinished(sentences: &[Sentence], last: usize) -> Option<(Cut, String)> {
    let this = sentences.get(last.checked_sub(1)?)?;
    let plain = plain_text(&this.text);
    if this.text.trim_end().ends_with(':') {
        return Some((
            Cut::Midway,
            "ends on a colon, and what it introduces comes next".into(),
        ));
    }
    if let Some(setup) = SETUPS.iter().find(|setup| ends_with_phrase(&plain, setup)) {
        return Some((
            Cut::Midway,
            format!("ends on \"{setup}\", which sets up what comes next"),
        ));
    }
    let next = sentences.get(last)?;
    let gap = next.start - this.end;
    let said: Vec<String> = next
        .text
        .split_whitespace()
        .map(plain_word)
        .filter(|word| !word.is_empty())
        .collect();
    if gap <= SAME_BREATH {
        let after_lead = said
            .iter()
            .take(1)
            .filter(|word| LEAD.contains(&word.as_str()))
            .count();
        for skip in [0, after_lead] {
            if let Some(phrase) = CONTINUES
                .iter()
                .find(|phrase| starts_with_phrase(&said[skip..], phrase))
            {
                return Some((
                    Cut::Midway,
                    format!("is followed by a sentence that goes on with \"{phrase}\""),
                ));
            }
        }
    }
    if gap <= STILL_GOING {
        let tag = said.join(" ");
        if said.len() <= TAG_WORDS
            && next.text.trim_end().ends_with('?')
            && TAGS.contains(&tag.as_str())
        {
            return Some((
                Cut::Flowing,
                format!(
                    "is cut off before the speaker's own \"{}\"",
                    next.text.trim()
                ),
            ));
        }
        if let Some(word) = said.first().filter(|word| JOINS.contains(&word.as_str())) {
            return Some((
                Cut::Flowing,
                format!("is cut off: the speaker goes straight on with \"{word}\""),
            ));
        }
    }
    None
}

fn plain_word(word: &str) -> String {
    word.chars()
        .map(|letter| if letter == '’' { '\'' } else { letter })
        .filter(|letter| letter.is_alphanumeric() || *letter == '\'')
        .flat_map(char::to_lowercase)
        .collect()
}

fn plain_text(text: &str) -> String {
    text.split_whitespace()
        .map(plain_word)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn ends_with_phrase(plain: &str, phrase: &str) -> bool {
    plain == phrase || plain.ends_with(&format!(" {phrase}"))
}

fn starts_with_phrase(words: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split_whitespace().collect();
    words.len() >= wanted.len() && words.iter().zip(&wanted).all(|(said, want)| said == want)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sentences given as (text, gap in seconds before it); each is two seconds long.
    fn talk(parts: &[(&str, f64)]) -> Vec<Sentence> {
        let mut at = 0.0;
        parts
            .iter()
            .map(|&(text, gap)| {
                let start = at + gap;
                at = start + 2.0;
                Sentence {
                    text: text.into(),
                    start,
                    end: at,
                    first_word: 0,
                    word_count: 1,
                }
            })
            .collect()
    }

    fn verdict(parts: &[(&str, f64)], last: usize) -> Option<Cut> {
        unfinished(&talk(parts), last).map(|(cut, _)| cut)
    }

    #[test]
    fn a_question_and_a_sentence_that_turns_to_the_next_thing_are_known() {
        assert!(
            is_question("Okay. Where are the jets?")
                && is_question("What am I doing? ")
                && !is_question("We are in.")
        );
        // A moving-on word alone, or before another turn, and a turn to a next step, in English and Roman Hindi.
        for text in [
            "Okay.",
            "Alright.",
            "Okay, so we need a plane.",
            "Let's go find a plane.",
            "Let's go get the jets.",
            "Next, the jets.",
            "Chalo.",
            "Ab hum jet dhoondte hain.",
            "Now.",
        ] {
            assert!(starts_the_next_thing(text), "{text}");
        }
        // A reaction that happens to begin with such a word is not the next thing.
        for text in [
            "Okay, that was crazy!",
            "So that happened.",
            "We are in.",
            "Now that is insane.",
            "Bingo.",
            "Let's go.",
            "Let's go!",
            "",
        ] {
            assert!(!starts_the_next_thing(text), "{text}");
        }
    }

    #[test]
    fn a_sentence_that_sets_something_up_is_midway() {
        assert_eq!(
            verdict(
                &[
                    ("And honestly, here's the thing.", 0.0),
                    ("It is simple.", 0.5)
                ],
                1
            ),
            Some(Cut::Midway)
        );
        assert_eq!(
            verdict(&[("I'll tell you why.", 0.0), ("It is simple.", 0.5)], 1),
            Some(Cut::Midway)
        );
        assert_eq!(
            verdict(&[("The reason is.", 0.0), ("Money.", 0.5)], 1),
            Some(Cut::Midway)
        );
        assert_eq!(
            verdict(&[("Here's the thing.", 0.0), ("Money.", 0.5)], 1),
            Some(Cut::Midway)
        );
        assert_eq!(
            verdict(&[("Let me explain:", 0.0), ("Money.", 0.5)], 1),
            Some(Cut::Midway)
        );
        assert_eq!(
            verdict(
                &[("Because I'll be honest with you.", 0.0), ("It hurt.", 0.5)],
                1
            ),
            Some(Cut::Midway)
        );
        // A sentence that only has such words inside it is not a set-up.
        assert_eq!(
            verdict(&[("The point is made well.", 0.0), ("Next.", 2.0)], 1),
            None
        );
    }

    #[test]
    fn an_explanation_that_follows_means_the_clip_is_midway() {
        let found = verdict(
            &[
                ("They rename it.", 0.0),
                ("Because they can sell it back.", 0.4),
            ],
            1,
        );
        assert_eq!(found, Some(Cut::Midway));
        let found = verdict(
            &[
                ("They rename it.", 0.0),
                ("And the reason is, nobody checks.", 0.4),
            ],
            1,
        );
        assert_eq!(found, Some(Cut::Midway));
        assert_eq!(
            verdict(
                &[("They rename it.", 0.0), ("Which means you pay more.", 1.0)],
                1
            ),
            Some(Cut::Midway)
        );
        assert_eq!(
            verdict(
                &[
                    ("Woh naam badal dete hain.", 0.0),
                    ("Kyunki wo bech sakte hain.", 0.5)
                ],
                1
            ),
            Some(Cut::Midway)
        );
        // Far from it, or a new thought: not a continuation.
        assert_eq!(
            verdict(&[("They rename it.", 0.0), ("Because they can.", 5.0)], 1),
            None
        );
        assert_eq!(
            verdict(
                &[("They rename it.", 0.0), ("Anyway, India is huge.", 0.4)],
                1
            ),
            None
        );
    }

    #[test]
    fn a_tag_or_an_and_with_no_pause_means_the_speaker_is_still_going() {
        assert_eq!(
            verdict(
                &[
                    ("You will understand it.", 0.0),
                    ("Right?", 0.0),
                    ("So they do it well.", 1.2)
                ],
                1
            ),
            Some(Cut::Flowing)
        );
        assert_eq!(
            verdict(&[("You know?", 0.0), ("Right?", 0.1)], 1),
            Some(Cut::Flowing)
        );
        assert_eq!(
            verdict(
                &[
                    ("They rename it.", 0.0),
                    ("And then they sell it back.", 0.0)
                ],
                1
            ),
            Some(Cut::Flowing)
        );
        // With a breath in between it is a new sentence, and a reply with a full stop is somebody else.
        assert_eq!(
            verdict(
                &[
                    ("They rename it.", 0.0),
                    ("And then they sell it back.", 0.6)
                ],
                1
            ),
            None
        );
        assert_eq!(
            verdict(&[("They rename it.", 0.0), ("Right.", 0.0)], 1),
            None
        );
        assert_eq!(
            verdict(&[("They rename it.", 0.0), ("Yeah?", 0.5)], 1),
            None
        );
    }

    #[test]
    fn the_last_sentence_of_a_video_is_never_unfinished_for_what_comes_after() {
        assert_eq!(verdict(&[("They rename it.", 0.0)], 1), None);
        assert_eq!(unfinished(&[], 1), None);
    }

    #[test]
    fn hinglish_continuations_and_tags_are_found_as_the_english_ones_are() {
        // The speaker goes straight on with "lekin", "aur", "toh", "par", "jaise": cut off, flowing.
        for next in [
            "Lekin woh nahi aaya.",
            "Aur phir woh chala gaya.",
            "Phir isliye hum aaye.",
            "Par kuch nahi hua.",
            "Magar yeh sach hai.",
            "Ya phir woh aaye.",
        ] {
            assert_eq!(
                verdict(&[("Maine usse kaha tha.", 0.0), (next, 0.1)], 1),
                Some(Cut::Flowing),
                "{next}"
            );
        }
        // With a breath between them they are new sentences.
        assert_eq!(
            verdict(
                &[("Maine usse kaha tha.", 0.0), ("Lekin woh nahi aaya.", 0.8)],
                1
            ),
            None
        );
        // What is said next explains it: midway.
        for next in [
            "Yani woh darta tha.",
            "Isi liye hum aaye.",
            "Jaise ki Delhi mein.",
            "Is wajah se sab roye.",
        ] {
            assert_eq!(
                verdict(&[("Maine usse kaha tha.", 0.0), (next, 0.5)], 1),
                Some(Cut::Midway),
                "{next}"
            );
        }
        // The speaker's own tag in Hinglish.
        for tag in ["Theek hai?", "Samjhe?", "Hai na?", "Sahi hai?"] {
            assert_eq!(
                verdict(&[("Yeh kaam aasaan hai.", 0.0), (tag, 0.0)], 1),
                Some(Cut::Flowing),
                "{tag}"
            );
        }
        // "Toh" and "jaise" open a new thought as often as they go on: not a cut.
        assert_eq!(
            verdict(
                &[("Maine usse kaha tha.", 0.0), ("Toh woh chala gaya.", 0.1)],
                1
            ),
            None
        );
        assert_eq!(
            verdict(
                &[
                    ("Maine usse kaha tha.", 0.0),
                    ("Jaise main kal gaya tha.", 0.1)
                ],
                1
            ),
            None
        );
        // "Aur" after an "Aur"-less sentence with a pause is a fresh thought.
        assert_eq!(
            verdict(
                &[("Yeh kaam aasaan hai.", 0.0), ("Aur woh mushkil hai.", 1.0)],
                1
            ),
            None
        );
    }
}
