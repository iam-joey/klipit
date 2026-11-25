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
        // The study's leanings are for podcasts; gaming has none.
        let lean_podcast = lean(&home, "podcast").unwrap();
        assert!(lean_podcast.hook_type["quote"] > lean_podcast.hook_type["story"]);
        assert!(lean_podcast.early_energy > 0.0 && lean_podcast.late_peak < 0.0);
        assert_eq!(lean(&home, "gaming").unwrap(), Lean::default());
        assert_eq!(opening(&home, "hi").unwrap(), None);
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
        assert!(words.contains(&"well".to_string()) && lead_in(&home, "hi").unwrap().is_empty());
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
}
