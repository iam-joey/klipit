//! What the model marks inside a clip while it picks it: the words worth
//! highlighting in the captions, and the punchlines where a sound effect can
//! land. Both come back in the same reply as the clip itself, as words copied
//! from the transcript. The code checks each of them against the sentences
//! the clip really holds, so a made-up word never reaches a clip file.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::speech::{Sentence, Word};

/// What kind of moment a punchline is. A sound is chosen from it later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagKind {
    /// The laugh, the shock or the payoff of a bit.
    Punchline,
    /// Something goes wrong: a fail, a loss, getting caught.
    Bust,
    /// A discovery, a "wait, really?" or a "yes!".
    Reveal,
}

impl TagKind {
    pub const ALL: [TagKind; 3] = [TagKind::Punchline, TagKind::Bust, TagKind::Reveal];

    /// The name used in files and in the model's reply: "bust".
    pub fn name(self) -> &'static str {
        match self {
            TagKind::Punchline => "punchline",
            TagKind::Bust => "bust",
            TagKind::Reveal => "reveal",
        }
    }
}

/// A punchline as the model marked it: the words where it lands, and what kind it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub kind: TagKind,
    pub words: String,
}

/// A punchline found in the clip's words: where a sound effect can land.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Punchline {
    pub kind: TagKind,
    /// The words, as the model copied them from the transcript.
    pub words: String,
    /// When the first of them starts and the last ends, in seconds of the source video.
    pub start: f64,
    pub end: f64,
}

/// The words the model named as a clip's best moment, found in the clip: the words that the five to seven seconds shown before the clip (when its style opens
/// with its best moment) are built round. Only the words and where they are said; [`crate::clips::best_first::choose`] fits them to five to seven seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BestWords {
    /// The words, as the model copied them from the transcript.
    pub words: String,
    /// When the first of them starts and the last ends, in seconds of the source video.
    pub start: f64,
    pub end: f64,
}

/// What kind of funny a gaming clip is: the model must name one, and the line that carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JokeKind {
    /// A joke or a quotable line.
    Joke,
    /// A roast, a put-down, banter that lands.
    Roast,
    /// Wordplay, a pun, a twist on a phrase (also in Hinglish).
    Wordplay,
    /// Sarcasm, deadpan.
    Sarcasm,
    /// A fail the viewer enjoys.
    Fail,
    /// An absurd thing happening in the game.
    Absurd,
    /// Rage that is funny.
    Rage,
    /// The chat is laughing at it.
    ChatLaugh,
    /// A strong reaction to a cutscene or a reveal, with no joke in it.
    Reaction,
    /// Nothing funny or striking: the clip is dropped.
    None,
}

impl JokeKind {
    pub const ALL: [JokeKind; 10] = [
        JokeKind::Joke,
        JokeKind::Roast,
        JokeKind::Wordplay,
        JokeKind::Sarcasm,
        JokeKind::Fail,
        JokeKind::Absurd,
        JokeKind::Rage,
        JokeKind::ChatLaugh,
        JokeKind::Reaction,
        JokeKind::None,
    ];

    pub fn name(self) -> &'static str {
        match self {
            JokeKind::Joke => "joke",
            JokeKind::Roast => "roast",
            JokeKind::Wordplay => "wordplay",
            JokeKind::Sarcasm => "sarcasm",
            JokeKind::Fail => "fail",
            JokeKind::Absurd => "absurd",
            JokeKind::Rage => "rage",
            JokeKind::ChatLaugh => "chat_laugh",
            JokeKind::Reaction => "reaction",
            JokeKind::None => "none",
        }
    }
}

/// Why a gaming clip is funny, as the model named it: the line that carries the joke (copied from the transcript) and why it is funny.
/// Checked against the clip's words; a clip whose model could not name one is dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Joke {
    pub kind: JokeKind,
    /// The exact words of the punchline: the line a viewer laughs at (a few words to one sentence).
    pub line: String,
    /// One short sentence on why it is funny.
    pub why: String,
    /// 0 to 10: how likely a viewer is to laugh, replay or send it.
    pub laugh: u8,
    /// What is on the screen at the beat, from the frames, when the model looked at them. Empty when it did not.
    #[serde(default)]
    pub on_screen: String,
    /// When the first word of `line` starts and the last ends, in seconds of the source video. 0 until it is checked against the words.
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub end: f64,
}

/// A gaming moment as the small story the picker told: what a stranger learns at its start, where the payoff lands, and how it ends.
/// The clip's first sentence is the setup's and its last the outcome's; the later steps are told this, so that neither is cut off.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Story {
    /// What a stranger learns at the start of the clip (what the streamer is trying to do, what he was asked, what he is about to react
    /// to), in one sentence.
    pub setup: String,
    /// The number of the sentence the payoff lands in, counted from 1 over the whole transcript.
    pub payoff: usize,
    /// How it ends (what happens, and the reaction), in one sentence.
    pub outcome: String,
    /// Seconds of the source video: where the setup's first sentence starts, where the payoff's sentence starts and ends, and where the
    /// outcome's last sentence ends. 0 until it is checked against the sentences.
    #[serde(default)]
    pub from: f64,
    #[serde(default)]
    pub payoff_from: f64,
    #[serde(default)]
    pub payoff_to: f64,
    #[serde(default)]
    pub until: f64,
}

/// `story` with its times, for the clip of sentences `first` to `last` (numbered from 1): `None` when the model told none, or put the
/// payoff outside the clip.
pub fn story_in(
    story: Option<&Story>,
    first: usize,
    last: usize,
    sentences: &[Sentence],
) -> Option<Story> {
    let story = story.filter(|story| (first..=last).contains(&story.payoff))?;
    let payoff = sentences.get(story.payoff - 1)?;
    Some(Story {
        setup: story.setup.trim().to_string(),
        payoff: story.payoff,
        outcome: story.outcome.trim().to_string(),
        from: sentences.get(first - 1)?.start,
        payoff_from: payoff.start,
        payoff_to: payoff.end,
        until: sentences.get(last - 1)?.end,
    })
}

/// The words the model chose to highlight in one sentence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineKeywords {
    /// Counted from 1 over the whole transcript, as in the request.
    pub sentence: usize,
    pub words: Vec<String>,
}

/// How many highlighted words a sentence may have, and how many punchlines a clip.
const KEYWORDS_PER_SENTENCE: usize = 2;
const MOST_PUNCHLINES: usize = 3;

/// A word as the captions compare it: lower case letters, digits and `%`, nothing else.
/// The caption library matches keywords with the same rule.
pub fn norm(text: &str) -> String {
    text.chars()
        .filter(|letter| letter.is_alphanumeric() || *letter == '%')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The words of `text` as [`norm`] writes them; a piece with no letter or digit in it is left out.
fn tokens<'a>(pieces: impl Iterator<Item = &'a str>) -> Vec<String> {
    pieces.map(norm).filter(|piece| !piece.is_empty()).collect()
}

/// Where `wanted` first appears in `words` as a run of consecutive words.
fn find_run(words: &[String], wanted: &[String]) -> Option<usize> {
    if wanted.is_empty() {
        return None;
    }
    words
        .windows(wanted.len())
        .position(|window| window == wanted)
}

/// The words of the clip made of sentences `first` to `last` (numbered from 1) to highlight, each as
/// it is said in its sentence, lower case, once. Only words that are in the sentence they were named for count.
pub fn keywords_in(
    lines: &[LineKeywords],
    first: usize,
    last: usize,
    sentences: &[Sentence],
) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for line in lines
        .iter()
        .filter(|line| (first..=last).contains(&line.sentence))
    {
        let Some(sentence) = sentences.get(line.sentence - 1) else {
            continue;
        };
        let said: Vec<(String, &str)> = sentence
            .text
            .split_whitespace()
            .map(|piece| (norm(piece), piece))
            .collect();
        // A phrase is taken as the words it is made of.
        for wanted in tokens(
            line.words
                .iter()
                .flat_map(|phrase| phrase.split_whitespace()),
        )
        .into_iter()
        .take(KEYWORDS_PER_SENTENCE)
        {
            let Some((_, piece)) = said.iter().find(|(piece, _)| *piece == wanted) else {
                continue;
            };
            if seen.insert(wanted) {
                found.push(
                    piece
                        .trim_matches(|letter: char| !letter.is_alphanumeric() && letter != '%')
                        .to_lowercase(),
                );
            }
        }
    }
    found
}

/// The punchlines among `tags` whose words really are said, one after another, in `words` (the words
/// of the clip), with the time they are said, at most three.
pub fn punchlines_in(tags: &[Tag], words: &[Word]) -> Vec<Punchline> {
    let (spoken, indexes): (Vec<String>, Vec<usize>) = words
        .iter()
        .enumerate()
        .map(|(index, word)| (norm(&word.text), index))
        .filter(|(piece, _)| !piece.is_empty())
        .unzip();
    let found = tags.iter().filter_map(|tag| {
        let wanted = tokens(tag.words.split_whitespace());
        let start = find_run(&spoken, &wanted)?;
        let (first, last) = (
            &words[indexes[start]],
            &words[indexes[start + wanted.len() - 1]],
        );
        Some(Punchline {
            kind: tag.kind,
            words: tag.words.trim().to_string(),
            start: first.start,
            end: last.end,
        })
    });
    found.take(MOST_PUNCHLINES).collect()
}

/// `joke` with the times of its line in `words` (the words of the clip), or `None` when the model named no joke, named none that is
/// funny, gave no reason, or the line is not said in the clip: such a clip is not shown to anyone as funny. A reaction needs to be rated `reaction_laugh`.
pub fn joke_in(joke: Option<&Joke>, words: &[Word], reaction_laugh: u8) -> Option<Joke> {
    let joke = joke?;
    if joke.kind == JokeKind::None
        || joke.why.trim().chars().count() < 6
        || (joke.kind == JokeKind::Reaction && joke.laugh < reaction_laugh)
    {
        return None;
    }
    // With no words to check the line against (a transcript that has none) it is taken as it is, untimed.
    if words.is_empty() {
        return Some(Joke {
            line: joke.line.trim().to_string(),
            why: joke.why.trim().to_string(),
            ..joke.clone()
        });
    }
    let tag = Tag {
        kind: TagKind::Punchline,
        words: joke.line.clone(),
    };
    let found = punchlines_in(&[tag], words).into_iter().next()?;
    Some(Joke {
        line: joke.line.trim().to_string(),
        why: joke.why.trim().to_string(),
        start: found.start,
        end: found.end,
        ..joke.clone()
    })
}

/// The fewest words a best moment may be: fewer are not told apart from the same words said elsewhere, and are not asked for (the prompt says 6 to 10).
const LEAST_BEST_WORDS: usize = 3;

/// The best moment `named` by the model, with the time it is said in `words` (the words of the clip), or `None` when none was named or its words are not
/// said, one after another, in the clip (a made-up line never reaches a clip file), or it is only a word or two.
pub fn best_words_in(named: Option<&str>, words: &[Word]) -> Option<BestWords> {
    let named = named?;
    if tokens(named.split_whitespace()).len() < LEAST_BEST_WORDS {
        return None;
    }
    let tag = Tag {
        kind: TagKind::Punchline,
        words: named.to_string(),
    };
    let found = punchlines_in(&[tag], words).into_iter().next()?;
    Some(BestWords {
        words: found.words,
        start: found.start,
        end: found.end,
    })
}

/// A reaction with no joke in it is kept only when the model rates it this high.
pub const REACTION_LAUGH: u8 = 7;

#[cfg(test)]
mod tests {
    use super::*;

    fn sentence(text: &str) -> Sentence {
        Sentence {
            text: text.into(),
            start: 0.0,
            end: 1.0,
            first_word: 0,
            word_count: 1,
        }
    }

    fn word(text: &str, start: f64) -> Word {
        Word {
            text: text.into(),
            start,
            end: start + 0.4,
            confidence: 0.9,
        }
    }

    fn a_joke(kind: JokeKind, line: &str, why: &str, laugh: u8) -> Joke {
        Joke {
            kind,
            line: line.into(),
            why: why.into(),
            laugh,
            on_screen: String::new(),
            start: 0.0,
            end: 0.0,
        }
    }

    #[test]
    fn a_joke_is_kept_with_the_times_of_its_line_only_when_it_is_named_has_a_reason_and_is_said_in_the_clip(
    ) {
        let words: Vec<Word> = ["Bro", "I", "didn't", "even", "click", "that!"]
            .iter()
            .enumerate()
            .map(|(i, text)| word(text, 10.0 + i as f64))
            .collect();
        // Named, with a reason, and said word for word (capitals and marks apart): kept, tidied, with the times of the line.
        let kept = joke_in(
            Some(&a_joke(
                JokeKind::Fail,
                " i didn't even click that ",
                " he fell out by accident ",
                8,
            )),
            &words,
            REACTION_LAUGH,
        )
        .unwrap();
        assert_eq!(
            (kept.line.as_str(), kept.why.as_str(), kept.start, kept.end),
            (
                "i didn't even click that",
                "he fell out by accident",
                11.0,
                15.4
            )
        );
        // No joke at all, the kind "none", or a reason of under six letters: not a funny clip.
        assert_eq!(joke_in(None, &words, REACTION_LAUGH), None);
        assert_eq!(
            joke_in(
                Some(&a_joke(
                    JokeKind::None,
                    "click that",
                    "he fell out by accident",
                    8
                )),
                &words,
                REACTION_LAUGH
            ),
            None
        );
        assert_eq!(
            joke_in(
                Some(&a_joke(JokeKind::Fail, "click that", "funny", 8)),
                &words,
                REACTION_LAUGH
            ),
            None
        );
        assert!(joke_in(
            Some(&a_joke(JokeKind::Fail, "click that", "funny!", 8)),
            &words,
            REACTION_LAUGH
        )
        .is_some());
        // A line that is not said in the clip.
        assert_eq!(
            joke_in(
                Some(&a_joke(
                    JokeKind::Fail,
                    "I clicked that",
                    "he fell out by accident",
                    8
                )),
                &words,
                REACTION_LAUGH
            ),
            None
        );
    }

    #[test]
    fn a_reaction_with_no_joke_in_it_has_to_be_strong_and_a_clip_with_no_words_keeps_its_joke_untimed(
    ) {
        let words = [word("no", 3.0), word("way", 3.5)];
        let reaction = |laugh: u8| {
            a_joke(
                JokeKind::Reaction,
                "no way",
                "he screams at the reveal",
                laugh,
            )
        };
        assert_eq!(
            joke_in(Some(&reaction(REACTION_LAUGH - 1)), &words, REACTION_LAUGH),
            None
        );
        assert!(joke_in(Some(&reaction(REACTION_LAUGH)), &words, REACTION_LAUGH).is_some());
        // A gaming video asks less of one (the limits file's number), and a podcast's own number is as it was.
        assert!(
            joke_in(Some(&reaction(5)), &words, 5).is_some()
                && joke_in(Some(&reaction(4)), &words, 5).is_none()
        );
        assert_eq!(crate::gaming::limits::reaction_laugh(), 5);
        // Another kind of joke is not held to that: the model's laugh score only ranks it.
        assert!(joke_in(
            Some(&a_joke(JokeKind::Roast, "no way", "he roasts the game", 3)),
            &words,
            REACTION_LAUGH
        )
        .is_some());
        // Nothing to check the line against: it is taken as it is, with no times.
        let untimed = joke_in(
            Some(&a_joke(
                JokeKind::Absurd,
                " the car flies ",
                "a car flies off",
                7,
            )),
            &[],
            REACTION_LAUGH,
        )
        .unwrap();
        assert_eq!(
            (untimed.line.as_str(), untimed.start, untimed.end),
            ("the car flies", 0.0, 0.0)
        );
    }

    #[test]
    fn a_story_gets_the_times_of_its_three_places_and_one_with_the_payoff_outside_the_clip_is_no_story(
    ) {
        let sentences: Vec<Sentence> = (0..10)
            .map(|i| Sentence {
                text: "x".into(),
                start: i as f64 * 5.0,
                end: i as f64 * 5.0 + 4.0,
                first_word: i,
                word_count: 1,
            })
            .collect();
        let told = Story {
            setup: " He wants to jump the river. ".into(),
            payoff: 6,
            outcome: "He lands in it.".into(),
            ..Story::default()
        };
        // The clip is sentences 3 to 8: it starts at 10 s, its payoff is the sentence of 25 to 29 s, and it is over at 39 s.
        let story = story_in(Some(&told), 3, 8, &sentences).unwrap();
        assert_eq!(
            (story.from, story.payoff_from, story.payoff_to, story.until),
            (10.0, 25.0, 29.0, 39.0)
        );
        assert_eq!(story.setup, "He wants to jump the river.");
        // A payoff the model put outside the clip, and no story at all.
        assert_eq!(
            story_in(
                Some(&Story {
                    payoff: 9,
                    ..told.clone()
                }),
                3,
                8,
                &sentences
            ),
            None
        );
        assert_eq!(
            story_in(Some(&Story { payoff: 0, ..told }), 3, 8, &sentences),
            None
        );
        assert_eq!(story_in(None, 3, 8, &sentences), None);
    }

    #[test]
    fn the_same_rule_as_the_captions_decides_what_a_word_is() {
        assert_eq!(norm("$10,000!"), "10000");
        assert_eq!(norm("Stick-up,"), "stickup");
        assert_eq!(norm("50%"), "50%");
        assert_eq!(norm("—"), "");
    }

    #[test]
    fn keywords_must_be_said_in_the_sentence_they_were_named_for_and_inside_the_clip() {
        let sentences = [
            sentence("A tiger!"),
            sentence("It cost $600,000, honestly."),
            sentence("The stick-up was wild."),
            sentence("Then it ended."),
        ];
        let lines = [
            LineKeywords {
                sentence: 1,
                words: vec!["tiger".into()],
            },
            LineKeywords {
                sentence: 2,
                words: vec!["$600,000".into(), "Honestly".into(), "extra".into()],
            },
            LineKeywords {
                sentence: 3,
                words: vec!["Stick-up wild".into(), "Tiger".into()],
            },
            LineKeywords {
                sentence: 4,
                words: vec!["ended".into()],
            },
        ];
        // Sentence 1 is before the clip and sentence 4 after it. Two words at most for each sentence (a phrase counts as its words).
        assert_eq!(
            keywords_in(&lines, 2, 3, &sentences),
            ["600,000", "honestly", "stick-up", "wild"]
        );
        // A word named for a sentence that does not hold it is not a keyword.
        assert_eq!(
            keywords_in(
                &[LineKeywords {
                    sentence: 2,
                    words: vec!["tiger".into()]
                }],
                1,
                4,
                &sentences
            ),
            Vec::<String>::new()
        );
        assert!(keywords_in(
            &[LineKeywords {
                sentence: 9,
                words: vec!["x".into()]
            }],
            1,
            4,
            &sentences
        )
        .is_empty());
    }

    #[test]
    fn a_punchline_stays_only_when_its_words_run_on_in_the_clip_and_is_given_its_time() {
        let words = [
            word("Then", 1.0),
            word("he", 1.5),
            word("said,", 1.9),
            word("no", 2.4),
            word("—", 2.6),
            word("way!", 2.9),
            word("Wow", 3.5),
            word("It", 4.0),
            word("was", 4.2),
            word("over.", 4.4),
        ];
        let tags = [
            Tag {
                kind: TagKind::Punchline,
                words: " No way ".into(),
            },
            Tag {
                kind: TagKind::Bust,
                words: "way no".into(),
            },
            Tag {
                kind: TagKind::Bust,
                words: "he said way".into(),
            },
            Tag {
                kind: TagKind::Reveal,
                words: "it was over".into(),
            },
            Tag {
                kind: TagKind::Reveal,
                words: "".into(),
            },
        ];
        let kept = punchlines_in(&tags, &words);
        assert_eq!(
            kept,
            [
                Punchline {
                    kind: TagKind::Punchline,
                    words: "No way".into(),
                    start: 2.4,
                    end: 2.9 + 0.4
                },
                Punchline {
                    kind: TagKind::Reveal,
                    words: "it was over".into(),
                    start: 4.0,
                    end: 4.4 + 0.4
                },
            ]
        );
        assert!(punchlines_in(&tags, &[]).is_empty());
    }

    #[test]
    fn a_best_moment_stays_only_when_its_words_run_on_in_the_clip_and_is_given_its_time() {
        let words = [
            word("Then", 1.0),
            word("he", 1.5),
            word("said,", 1.9),
            word("no", 2.4),
            word("way!", 2.9),
            word("Wow", 3.5),
            word("It", 4.0),
            word("was", 4.2),
            word("over.", 4.4),
        ];
        // As the model copied them (case, punctuation and spaces do not matter), timed from the first word's start to the last word's end.
        let found = best_words_in(Some(" He said no WAY "), &words).unwrap();
        assert_eq!(
            (found.words.as_str(), found.start, found.end),
            ("He said no WAY", 1.5, 2.9 + 0.4)
        );
        // A line that is not said, or not in a row, or only a word or two, or none at all, is no best moment.
        assert_eq!(best_words_in(Some("he said yes way"), &words), None);
        assert_eq!(best_words_in(Some("said way"), &words), None);
        assert_eq!(best_words_in(Some("wow it"), &words), None);
        assert_eq!(best_words_in(Some(""), &words), None);
        assert_eq!(best_words_in(None, &words), None);
        assert_eq!(best_words_in(Some("he said no way"), &[]), None);
    }
}
