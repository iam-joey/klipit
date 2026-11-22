//! The two files that can be tuned without rebuilding the engine: how much
//! each signal counts, and which words and phrases count as an exclamation.
//!
//! Each ships with the engine as a built-in default. A file of the same name
//! in the Clipkit home folder replaces the built-in one as a whole, so a
//! person edits a copy of the built-in file and drops it there.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::problem::{Code, Problem};

const WEIGHTS_FILE: &str = "moment-weights.json";
const WORDS_FILE: &str = "moment-words.json";
const BUILT_IN_WEIGHTS: &str = include_str!("weights.json");
const BUILT_IN_WORDS: &str = include_str!("words.json");

/// The list of phrases every content type of a language shares.
const SHARED: &str = "all";

/// How much each signal adds to a second's score. A signal is between 0 and
/// 1, so a weight is the most it can add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    /// Loud for this video as a whole.
    pub loudness: f32,
    /// Much louder than the quarter of an hour around it.
    pub jump: f32,
    /// A raised voice.
    pub voice: f32,
    /// Quiet, then suddenly loud.
    pub turn: f32,
    /// A word or phrase from the list.
    pub exclamation: f32,
    pub question: f32,
    /// Many short lines in quick succession.
    pub exchange: f32,
    /// A pause before a line.
    pub pause: f32,
}

/// Language, then content type, then the phrases.
type WordLists = BTreeMap<String, BTreeMap<String, Vec<String>>>;

/// The weights in use: the file in `home` if there is one, else the built-in ones.
pub fn weights(home: &Path) -> Result<Weights> {
    load(home, WEIGHTS_FILE, BUILT_IN_WEIGHTS)
}

/// The exclamations to look for in `language` for a content type: those every
/// type shares, and those of `content_type` when one is given. `None` when
/// there is no list for the language at all.
pub fn phrases(home: &Path, language: &str, content_type: Option<&str>) -> Result<Option<Vec<String>>> {
    let lists: WordLists = load(home, WORDS_FILE, BUILT_IN_WORDS)?;
    if let Some(wanted) = content_type {
        // A content type nobody has a list for is a typo, not a reason to quietly score without it.
        let known: BTreeSet<&str> = lists.values().flat_map(|types| types.keys().map(String::as_str)).filter(|name| *name != SHARED).collect();
        if !known.contains(wanted) {
            let names: Vec<&str> = known.into_iter().collect();
            return Err(Problem::new(Code::BadInput, format!("There is no word list for the content type \"{wanted}\".")).fix(format!("Use one of: {}.", names.join(", "))).into());
        }
    }
    let Some(types) = lists.get(language) else {
        return Ok(None);
    };
    let wanted = content_type.into_iter().chain([SHARED]);
    Ok(Some(wanted.filter_map(|name| types.get(name)).flatten().cloned().collect()))
}

/// The file called `name` in `home` when there is one, otherwise `built_in`.
fn load<T: DeserializeOwned>(home: &Path, name: &str, built_in: &str) -> Result<T> {
    let file = home.join(name);
    if !file.is_file() {
        return Ok(serde_json::from_str(built_in).expect("the built-in settings are valid"));
    }
    let unreadable = |reason: String| Problem::new(Code::BadInput, format!("The file {} could not be read.", file.display())).fix("Fix it, or delete it to use the built-in settings.").detail(reason);
    let text = std::fs::read_to_string(&file).map_err(|error| unreadable(error.to_string()))?;
    serde_json::from_str(&text).map_err(|error| unreadable(error.to_string()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_built_in_files_are_valid_and_cover_english() {
        let home = scratch("settings-built-in");
        assert!(weights(&home).unwrap().jump > 0.0);
        let podcast = phrases(&home, "en", Some("podcast")).unwrap().unwrap();
        let gaming = phrases(&home, "en", Some("gaming")).unwrap().unwrap();
        assert!(podcast.contains(&"oh my god".to_string()) && podcast.contains(&"that's crazy".to_string()));
        assert!(gaming.contains(&"oh my god".to_string()) && gaming.contains(&"let's go".to_string()));
        assert!(!podcast.contains(&"let's go".to_string()));
    }

    #[test]
    fn a_file_in_the_home_folder_replaces_the_built_in_one() {
        let home = scratch("settings-override");
        std::fs::write(home.join(WORDS_FILE), r#"{"en": {"all": ["yikes"], "gaming": ["pog"]}}"#).unwrap();
        assert_eq!(phrases(&home, "en", Some("gaming")).unwrap().unwrap(), ["pog", "yikes"]);
        assert_eq!(phrases(&home, "en", None).unwrap().unwrap(), ["yikes"]);
    }

    #[test]
    fn a_language_with_no_list_gets_none_and_an_unknown_content_type_is_refused() {
        let home = scratch("settings-language");
        assert_eq!(phrases(&home, "hi", None).unwrap(), None);
        let problem = Problem::of(&phrases(&home, "en", Some("cooking")).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert_eq!(problem.fix.as_deref(), Some("Use one of: gaming, podcast."));
    }

    #[test]
    fn a_broken_file_is_a_plain_problem_not_a_silent_fallback() {
        let home = scratch("settings-broken");
        std::fs::write(home.join(WEIGHTS_FILE), r#"{"jump": 1.0, "volume": 3}"#).unwrap();
        let problem = Problem::of(&weights(&home).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.message.contains(WEIGHTS_FILE), "{}", problem.message);
        assert!(problem.detail.is_some());
    }
}
