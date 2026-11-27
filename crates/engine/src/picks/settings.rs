//! The files that can be tuned without rebuilding the engine: what the model
//! is told about each kind of video, how the five scores add up to a total,
//! and what makes a clip's first sentence a poor way to start.
//!
//! Each ships with the engine as a built-in default. A file of the same name
//! in the Clipkit home folder replaces the built-in one as a whole.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::Scores;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::speech::Word;

const WEIGHTS_FILE: &str = "pick-weights.json";
const LEAN_FILE: &str = "pick-lean.json";
const OPENING_FILE: &str = "pick-opening.json";
const BUILT_IN_WEIGHTS: &str = include_str!("weights.json");
const BUILT_IN_LEAN: &str = include_str!("lean.json");
const BUILT_IN_OPENING: &str = include_str!("opening.json");

/// The kinds of video there is a prompt for, and the built-in prompt of each.
/// A kind's prompt can be replaced by a file named `pick-prompt-<kind>.md` in the home folder.
const PROMPTS: [(&str, &str); 2] = [
    ("podcast", include_str!("prompts/podcast.md")),
    ("gaming", include_str!("prompts/gaming.md")),
];

/// The kinds of video a pick can be made for.
pub fn content_types() -> Vec<&'static str> {
    PROMPTS.iter().map(|(name, _)| *name).collect()
}

/// A content type as written by a person, checked against the known ones.
pub fn content_type(name: &str) -> Result<&'static str> {
    let name = name.trim().to_lowercase();
    PROMPTS
        .iter()
        .map(|(known, _)| *known)
        .find(|known| *known == name)
        .ok_or_else(|| {
            Problem::new(
                Code::BadInput,
                format!("There is no content type called \"{name}\"."),
            )
            .fix(format!("Use one of: {}.", content_types().join(", ")))
            .into()
        })
}

/// What the model is told about this kind of video: the prompt file in `home`
/// if there is one, else the built-in one.
pub fn prompt(home: &Path, content_type: &str) -> Result<String> {
    let built_in = PROMPTS
        .iter()
        .find(|(name, _)| *name == content_type)
        .map(|(_, text)| *text)
        .expect("the content type was checked");
    paths::setting_text(home, &format!("pick-prompt-{content_type}.md"), built_in)
}

/// How much each of the five scores counts towards the total. Only their
/// proportions matter: the total is their weighted average, out of 10.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    pub hook: f32,
    pub moment: f32,
    pub stands_alone: f32,
    pub energy: f32,
    pub share: f32,
}

impl Weights {
    fn sum(&self) -> f32 {
        self.hook + self.moment + self.stands_alone + self.energy + self.share
    }

    /// The total out of 10, to one decimal. The model never adds anything up.
    pub fn total(&self, scores: &Scores) -> f32 {
        let sum = self.hook * f32::from(scores.hook)
            + self.moment * f32::from(scores.moment)
            + self.stands_alone * f32::from(scores.stands_alone)
            + self.energy * f32::from(scores.energy)
            + self.share * f32::from(scores.share);
        (sum / self.sum() * 10.0).round() / 10.0
    }
}

pub fn weights(home: &Path, content_type: &str) -> Result<Weights> {
    let mut all: BTreeMap<String, Weights> = paths::setting(home, WEIGHTS_FILE, BUILT_IN_WEIGHTS)?;
    all.remove(content_type)
        .filter(|weights| weights.sum() > 0.0)
        .ok_or_else(|| {
            Problem::new(
                Code::BadInput,
                format!("The file {WEIGHTS_FILE} has no weights for \"{content_type}\"."),
            )
            .fix("Add them, or delete the file to use the built-in settings.")
            .into()
        })
}

/// What the code leans on after the model has scored, in points of the total (out of 10), from a study of what
/// the most-viewed short clips have in common. Each part is small: it moves a clip past a close neighbour, not
/// past a much better one. Anything left out counts for nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Lean {
    /// Points for how the clip opens, by the name of the hook type.
    pub hook_type: BTreeMap<String, f32>,
    /// Points between the candidate whose first seconds are the flattest and the liveliest; each side gets half.
    pub early_energy: f32,
    /// Points (negative to take) when the liveliest second falls late in the clip: at or past `late_from`, a share of its length.
    pub late_peak: f32,
    pub late_from: f32,
    /// Points (negative to take) when a clip still ends on a question or in the middle of a sentence after the check tried to mend it.
    pub dangling_end: f32,
    /// Points (negative to take) for a clip that opens on a lead-in ("so", "yeah") that could not be cut off, and for one that ends on a reply with no payoff ("yeah", "exactly").
    pub filler_start: f32,
    pub filler_end: f32,
    /// Extra points for a short clip, per point of its hook score above or below 5: a short lives on its first line.
    pub short_hook: f32,
    /// Points for a clip's fit with what the person asked for, per point of the model's 0 to 10 score above or below 5.
    pub topic: f32,
    /// Points for a clip between `sweet_from` and `sweet_to` seconds long (a short clip: between `short_sweet_from` and `short_sweet_to`).
    pub sweet_from: f64,
    pub sweet_to: f64,
    pub short_sweet_from: f64,
    pub short_sweet_to: f64,
    pub sweet_bonus: f32,
}

/// The lean for `content_type`: none at all for a kind the file does not mention.
pub fn lean(home: &Path, content_type: &str) -> Result<Lean> {
    let mut all: BTreeMap<String, Lean> = paths::setting(home, LEAN_FILE, BUILT_IN_LEAN)?;
    Ok(all.remove(content_type).unwrap_or_default())
}

/// What makes a first sentence a poor start, for one language. Words are lower case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    /// A clip that starts with one of these has lost the sentence before it.
    pub never_start_with: Vec<String>,
    /// A clip that starts with one of these points at someone who is not named in it.
    pub needs_a_name: Vec<String>,
    /// A shorter first sentence is a fragment.
    pub fewest_words: usize,
    /// How many sentences later the start may be moved to find one that stands alone.
    pub look_ahead: usize,
    /// What the hook score loses when no better start is found, out of 10.
    pub hook_penalty: u8,
    /// Words that only lead into the thought ("so", "well", "okay"): a clip does not need them, and the
    /// start is judged by what follows. An entry ending in a comma counts only when the word is written with one.
    #[serde(default)]
    pub lead_in: Vec<String>,
    /// Phrases (after any lead-in) that answer or continue something said before the clip: "then", "that's why".
    #[serde(default)]
    pub needs_setup: Vec<String>,
    /// A clip that ends on one of these has stopped in the middle of a sentence.
    #[serde(default)]
    pub dangling_end: Vec<String>,
    /// Words that only show a *fragment* is cut off (a sentence of a few words): in a Hindi sentence a postposition, an
    /// auxiliary or an adjective ("mein", "the", "bade") is a natural last word, so on a full sentence they say nothing.
    #[serde(default)]
    pub dangling_fragment: Vec<String>,
    /// Whether the speaker's own rhetorical question that nobody answers is a good place to end a clip (Hindi talk makes its points
    /// that way) and is left there instead of being moved back before it.
    #[serde(default)]
    pub ends_on_own_question: bool,
    /// Phrases that mark a sentence as a saying or a quote ("people say", "famously said"): a clip that opens on one opens on a quote.
    #[serde(default)]
    pub quote_markers: Vec<String>,
    /// What a short command starts with ("stop", "don't", "you need to"): a clip that opens on one opens on a command.
    #[serde(default)]
    pub command_starts: Vec<String>,
    /// Questions that ask nothing a viewer wants answered ("you know what I mean?"): not a hook.
    #[serde(default)]
    pub empty_questions: Vec<String>,
    /// Words of a reply that is no payoff ("yeah", "exactly", "wow"): a short sentence made only of them is a dead end for a clip.
    #[serde(default)]
    pub reply_words: Vec<String>,
    /// The longest, in seconds, that a clip of the long kind normally is.
    #[serde(default = "normal_longest")]
    pub normal_longest: f64,
    /// The longest a clip may go to, in seconds, when that is the only way to make it understandable on its own (a clear start, a thought
    /// that is closed, a title that is delivered). It is never a target: the shortest clip that stands alone is the one made.
    #[serde(default = "context_longest")]
    pub context_longest: f64,
}

fn normal_longest() -> f64 {
    60.0
}

fn context_longest() -> f64 {
    90.0
}

/// How many of the leading `words` (as written, with punctuation) are lead-in: at most three.
pub fn skip_lead_in(lead_in: &[String], words: &[&str]) -> usize {
    let is_lead_in = |word: &str| {
        let plain: String = word
            .chars()
            .filter(|letter| letter.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        lead_in.iter().any(|entry| {
            entry.trim_end_matches(',') == plain
                && (!entry.ends_with(',') || word.trim_end().ends_with(','))
        })
    };
    words
        .iter()
        .take(3)
        .take_while(|word| is_lead_in(word))
        .count()
}

/// A lead-in ("so", "well") is cut from the start only when this many seconds of silence separate it from the next word.
/// Said straight into the next word, the two run together in the sound: a cut between them clips the start of the word or leaves
/// the tail of the lead-in, and the clip opens on a fragment ("head to head against...") that the sentence start would have carried.
const LEAD_IN_GAP: f64 = 0.15;

/// How many of the words that open a sentence are lead-in that can be cut off: none unless at least two words are left and the
/// silence after the lead-in is long enough to cut in.
pub fn lead_in_to_cut(lead_in: &[String], opening: &[&Word]) -> usize {
    let texts: Vec<&str> = opening.iter().map(|word| word.text.as_str()).collect();
    let lead = skip_lead_in(lead_in, &texts);
    if lead > 0
        && opening.len() - lead >= 2
        && opening[lead].start - opening[lead - 1].end >= LEAD_IN_GAP
    {
        lead
    } else {
        0
    }
}

/// The lead-in words for `language`; none when there are no opening rules for it.
pub fn lead_in(home: &Path, language: &str) -> Result<Vec<String>> {
    Ok(opening(home, language)?
        .map(|rules| rules.lead_in)
        .unwrap_or_default())
}

/// The opening rules for `language`, or `None` when there are none for it.
pub fn opening(home: &Path, language: &str) -> Result<Option<Opening>> {
    let mut all: BTreeMap<String, Opening> = paths::setting(home, OPENING_FILE, BUILT_IN_OPENING)?;
    Ok(all.remove(language))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_built_in_files_are_valid() {
        let home = scratch("pick-settings-built-in");
        for name in content_types() {
            assert!(
                prompt(&home, name).unwrap().contains("sponsor_or_intro"),
                "{name}"
            );
            assert!(weights(&home, name).unwrap().hook > 0.0);
        }
        assert_eq!(
            opening(&home, "en").unwrap().unwrap().never_start_with,
            ["but", "and", "um", "uh", "hi", "hello", "welcome"]
        );
        // The study's leanings are for podcasts; gaming has only the weight of what the person asked for.
        let lean_podcast = lean(&home, "podcast").unwrap();
        assert!(lean_podcast.hook_type["quote"] > lean_podcast.hook_type["story"]);
        assert!(lean_podcast.early_energy > 0.0 && lean_podcast.late_peak < 0.0);
        assert_eq!(
            lean(&home, "gaming").unwrap(),
            Lean {
                topic: lean_podcast.topic,
                ..Lean::default()
            }
        );
        assert!(
            lean_podcast.filler_start < 0.0
                && lean_podcast.filler_end < 0.0
                && lean_podcast.topic > 0.0
        );
        assert_eq!(opening(&home, "es").unwrap(), None);
    }

    #[test]
    fn hinglish_has_its_own_opening_rules_in_roman_letters() {
        let home = scratch("pick-settings-hindi");
        let rules = opening(&home, "hi").unwrap().expect("a list for Hindi");
        let english = opening(&home, "en").unwrap().unwrap();
        assert_eq!((rules.fewest_words, rules.look_ahead), (english.fewest_words, english.look_ahead));
        // The weak openers and lead-in words of Hinglish, as they are typed.
        for word in ["matlab", "toh", "aur", "haan", "na", "yaar", "basically", "actually", "like", "umm"] {
            assert!(rules.lead_in.contains(&word.to_string()), "{word}");
        }
        assert!(rules.never_start_with.contains(&"aur".to_string()) && rules.never_start_with.contains(&"namaste".to_string()));
        assert!(rules.dangling_end.contains(&"ki".to_string()) && rules.dangling_end.contains(&"lekin".to_string()));
        assert!(rules.reply_words.contains(&"haan".to_string()) && rules.reply_words.contains(&"bilkul".to_string()));
        // Every entry is lower case and in Latin letters: the transcript is romanised before it is read.
        let lists = [&rules.never_start_with, &rules.needs_a_name, &rules.lead_in, &rules.needs_setup, &rules.dangling_end, &rules.quote_markers, &rules.command_starts, &rules.empty_questions, &rules.reply_words];
        for entry in lists.into_iter().flatten() {
            assert!(entry.chars().all(|letter| letter.is_ascii() && !letter.is_ascii_uppercase()), "{entry}");
        }
        // A Hinglish lead-in is skipped at the start of a sentence, a comma entry only with its comma.
        assert_eq!(skip_lead_in(&rules.lead_in, &["Matlab,", "toh", "yeh", "baat", "sunno"]), 2);
        assert_eq!(skip_lead_in(&rules.lead_in, &["Right", "so"]), 0);
        assert_eq!(skip_lead_in(&rules.lead_in, &["Right,", "so"]), 2);
    }

    #[test]
    fn the_total_is_a_weighted_average_out_of_ten() {
        let weights = Weights {
            hook: 1.0,
            moment: 1.0,
            stands_alone: 1.0,
            energy: 1.0,
            share: 1.0,
        };
        assert_eq!(
            weights.total(&Scores {
                hook: 9,
                moment: 7,
                stands_alone: 9,
                energy: 8,
                share: 9
            }),
            8.4
        );
        let lopsided = Weights {
            hook: 3.0,
            moment: 0.0,
            stands_alone: 0.0,
            energy: 1.0,
            share: 0.0,
        };
        assert_eq!(
            lopsided.total(&Scores {
                hook: 8,
                moment: 0,
                stands_alone: 0,
                energy: 4,
                share: 0
            }),
            7.0
        );
    }

    #[test]
    fn a_file_in_the_home_folder_replaces_the_built_in_one() {
        let home = scratch("pick-settings-override");
        std::fs::write(home.join("pick-prompt-gaming.md"), "My own words.").unwrap();
        std::fs::write(
            home.join(WEIGHTS_FILE),
            r#"{"gaming": {"hook": 1, "moment": 0, "stands_alone": 0, "energy": 0, "share": 0}}"#,
        )
        .unwrap();
        assert_eq!(prompt(&home, "gaming").unwrap(), "My own words.");
        assert_ne!(prompt(&home, "podcast").unwrap(), "My own words.");
        assert_eq!(
            weights(&home, "gaming").unwrap().total(&Scores {
                hook: 6,
                moment: 10,
                stands_alone: 10,
                energy: 10,
                share: 10
            }),
            6.0
        );
        // A replacement that leaves a kind out is a plain problem, not a quiet fall back.
        let problem = Problem::of(&weights(&home, "podcast").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(
            problem.message.contains(WEIGHTS_FILE),
            "{}",
            problem.message
        );
    }

    #[test]
    fn a_lean_file_in_the_home_folder_replaces_the_built_in_one_and_a_misspelt_part_is_refused() {
        let home = scratch("pick-settings-lean");
        std::fs::write(home.join(LEAN_FILE), r#"{"gaming": {"early_energy": 1.0}}"#).unwrap();
        assert_eq!(lean(&home, "gaming").unwrap().early_energy, 1.0);
        // A kind the file leaves out leans on nothing, rather than failing.
        assert_eq!(lean(&home, "podcast").unwrap(), Lean::default());
        std::fs::write(home.join(LEAN_FILE), r#"{"podcast": {"early_enery": 1.0}}"#).unwrap();
        assert!(lean(&home, "podcast").is_err());
    }

    #[test]
    fn lead_in_words_are_found_at_the_start_and_a_comma_entry_needs_its_comma() {
        let home = scratch("pick-settings-lead-in");
        let words = lead_in(&home, "en").unwrap();
        assert!(words.contains(&"well".to_string()) && lead_in(&home, "es").unwrap().is_empty());
        assert_eq!(
            skip_lead_in(&words, &["Well,", "so", "what", "is", "this?"]),
            2
        );
        assert_eq!(
            skip_lead_in(&words, &["Okay.", "And", "so", "well", "what"]),
            3
        );
        assert_eq!(skip_lead_in(&words, &["Now,", "what?"]), 1);
        assert_eq!(skip_lead_in(&words, &["Now", "is", "the", "time."]), 0);
        assert_eq!(skip_lead_in(&words, &["Sofa", "well"]), 0);
        assert_eq!(skip_lead_in(&[], &["Well,"]), 0);
    }

    #[test]
    fn an_unknown_content_type_is_refused_with_the_known_ones() {
        assert_eq!(content_type(" Gaming ").unwrap(), "gaming");
        let problem = Problem::of(&content_type("cooking").unwrap_err());
        assert_eq!(
            (problem.code, problem.fix.as_deref()),
            (Code::BadInput, Some("Use one of: podcast, gaming."))
        );
    }

    #[test]
    fn a_lead_in_is_cut_only_with_a_pause_after_it_and_two_words_left() {
        let word = |text: &str, start: f64, end: f64| Word {
            text: text.into(),
            start,
            end,
            confidence: 1.0,
        };
        let lead_in: Vec<String> = ["so", "well"].map(String::from).to_vec();
        let cut = |words: &[Word]| lead_in_to_cut(&lead_in, &words.iter().collect::<Vec<_>>());
        // A pause of 0.3 s: cut. Said straight into the next word, or nothing left but one word: kept.
        assert_eq!(
            cut(&[
                word("So", 0.0, 0.2),
                word("go", 0.5, 0.7),
                word("now", 0.7, 0.9)
            ]),
            1
        );
        assert_eq!(
            cut(&[
                word("So", 0.0, 0.2),
                word("go", 0.25, 0.5),
                word("now", 0.5, 0.9)
            ]),
            0
        );
        assert_eq!(cut(&[word("So", 0.0, 0.2), word("go", 0.5, 0.7)]), 0);
        assert_eq!(
            cut(&[
                word("Kai", 0.0, 0.2),
                word("go", 0.5, 0.7),
                word("now", 0.7, 0.9)
            ]),
            0
        );
    }
}
