//! Where the sounds go: the placement rules, as a data file.
//!
//! The rules name a kind of sound, never a particular one, so they work with any library.
//! `sound-rules.json` in `CLIPKIT_HOME` replaces the built-in file as a whole.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::Deserialize;

use super::library::Kind;
use crate::paths;
use crate::picks::TagKind;

const BUILT_IN: &str = include_str!("rules.json");
pub const FILE: &str = "sound-rules.json";

/// Where in a punchline's words the sound lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// As the first word starts.
    Start,
    /// As the last word starts: on the word that lands the joke.
    LastWord,
    /// As the last word ends.
    End,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub sound: Kind,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JumpCut {
    pub sound: Kind,
    /// The sound starts this many seconds before the cut, so it plays over it.
    pub lead: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Highlight {
    pub sound: Kind,
    /// A sound on every this-many-th highlighted word: 3 is the third, sixth, ninth.
    pub every: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Punchline {
    /// The sound for each kind of punchline the model marks.
    pub sound: BTreeMap<String, Kind>,
    pub edge: Edge,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Riser {
    pub sound: Kind,
    /// Only these kinds of punchline get one.
    pub before: Vec<String>,
    /// Only a clip whose "moment" score on the scorecard is at least this: the big payoffs.
    pub moment_score_at_least: u8,
    /// Only the first such punchline of a clip.
    pub first_only: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Two sounds start at least this many seconds apart; of two that are closer, the more important stays.
    pub min_gap: f64,
    pub opening: Opening,
    pub jump_cut: JumpCut,
    pub highlight: Highlight,
    pub punchline: Punchline,
    pub riser: Riser,
}

impl Rules {
    /// The rules that ship with the engine.
    pub fn built_in() -> Self {
        serde_json::from_str(BUILT_IN).expect("the built-in sound rules are valid")
    }

    pub fn load(home: &Path) -> Result<Self> {
        paths::setting(home, FILE, BUILT_IN)
    }

    /// The kind of sound for a punchline of this kind, if the rules have one.
    pub fn sound_for(&self, kind: TagKind) -> Option<Kind> {
        self.punchline.sound.get(kind.name()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_rules_read_and_name_a_sound_for_every_kind_of_punchline() {
        let rules = Rules::built_in();
        for kind in TagKind::ALL {
            assert!(rules.sound_for(kind).is_some(), "{kind:?}");
        }
        assert!(rules
            .riser
            .before
            .iter()
            .all(|kind| TagKind::ALL.iter().any(|known| known.name() == kind)));
        assert_eq!((rules.min_gap, rules.highlight.every), (0.6, 3));
    }
}
