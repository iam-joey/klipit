//! The numbers behind the moments of a clip that can be tuned without rebuilding the engine. They ship with the engine as
//! built-in defaults; a file called `clip-moment-settings.json` in the Clipkit home folder replaces them as a whole.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::paths;

const FILE: &str = "clip-moment-settings.json";
const BUILT_IN: &str = include_str!("settings.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub expression: Expression,
    pub sound: Sound,
    pub emphasis: Emphasis,
    pub dead_air: DeadAir,
    pub alone: Alone,
}

impl Settings {
    pub fn load(home: &Path) -> Result<Self> {
        paths::setting(home, FILE, BUILT_IN)
    }
}

/// Faces. Every `(from, full)` pair is how far from the face's usual, in units of its usual variation, a signal must be
/// to count at all and to count fully.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    /// A person seen in fewer looks than this in a shot is not read: there is no telling what is usual for the face.
    pub least_looks: usize,
    /// The numbers of the looks are smoothed over this many looks either side, against single looks that Vision gets wrong.
    pub smooth: usize,
    /// The least variation counted as usual for each number, so that a face that hardly moves does not turn a flicker into an event.
    pub spread: Spread,
    /// Two faces in different shots are the same person when their middles are within `same_apart` face heights of each
    /// other and their heights differ by less than the share `same_size`: a fixed camera holds the person still.
    pub same_apart: f64,
    pub same_size: f64,
    /// How much narrowed eyes add to a smile, per unit of how much narrower than usual they are.
    pub squint: f32,
    /// How much a mouth more open than usual takes away from a smile, per unit of how much more open it is.
    pub talking: f32,
    /// How the expression networks' coefficients (0 to 1) turn into how strongly an expression shows.
    pub blend: BlendLevels,
    pub smile: (f32, f32),
    pub surprise: (f32, f32),
    pub brows: (f32, f32),
    pub head: (f32, f32),
    /// How much the turn of the head and its movement across the picture (in face heights) count in how much it moves.
    pub turn_weight: f32,
    pub shift_weight: f32,
    /// A stretch starts when a signal reaches `enter` (0 to 1) and lasts while it stays at `leave` or above.
    pub enter: f32,
    pub leave: f32,
    pub shortest: f64,
    pub join: f64,
}

/// What coefficient counts at all and what counts fully, for each expression. The brows count by how far they are above what
/// is usual for the person (the coefficients of some faces sit high). Surprise is the brows up with the eyes wide or the jaw
/// open (the lower of the two); a laughing face is a smile with the jaw open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlendLevels {
    /// A smile with the jaw open more than `jaw_free` is shouting or talking, not smiling: the jaw coefficient over that takes
    /// `jaw_penalty` times as much from the smile.
    pub jaw_free: f32,
    pub jaw_penalty: f32,
    /// A laughing face has the jaw open: `jaw_laughs` times the jaw coefficient is held against the smile (the lower counts).
    pub jaw_laughs: f32,
    pub smile: (f32, f32),
    pub laughing: (f32, f32),
    pub surprise: (f32, f32),
    pub brows: (f32, f32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spread {
    pub open: f32,
    pub wide: f32,
    pub lift: f32,
    pub brow: f32,
    pub eyes: f32,
    pub head: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub loud: Loud,
    pub laugh: Laugh,
    pub with_face: WithFace,
}

/// How bursts of laughter and a laughing face (the expression networks' smile with the jaw open or the cheeks pushed up) are
/// put together. Bursts that are not sure enough alone count when a face laughs too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WithFace {
    /// The fewest bursts, the least they must stand out (dB) and the most words may be under them, for bursts that need a face.
    pub bursts: usize,
    pub prominence: f32,
    pub most_spoken: f32,
    /// The strength of a laugh that has both is `base` plus `sound` times the sound's strength plus `face` times the face's.
    pub base: f32,
    pub sound: f32,
    pub face: f32,
    /// A laugh that is sure from the sound alone counts at least this strongly in that sum.
    pub sure_as: f32,
}

/// Much louder than the talk usually is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loud {
    /// The loudness is smoothed over this many frames either side.
    pub smooth_frames: usize,
    /// How many dB above the usual loudness of the talk it must be to count, and to count fully.
    pub from_db: f32,
    pub full_db: f32,
    /// It lasts while it stays this many dB lower than `from_db`.
    pub hold_db: f32,
    pub shortest: f64,
    pub join: f64,
}

/// Laughter: bursts of sound a little apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Laugh {
    /// A burst must stand out of the quiet within this many seconds either side of it.
    pub valley: f64,
    /// The least and the most seconds between two bursts of one laugh.
    pub apart: (f64, f64),
    /// A burst quieter than the talk by more than this many dB is not one.
    pub quietest_below_talk: f32,
    /// How many dB a burst stands out of the quiet around it to count, and to count fully.
    pub prominence: f32,
    pub prominence_full: f32,
    /// How many bursts make a laugh, and a sure one.
    pub bursts: usize,
    pub bursts_full: usize,
    /// How much the gaps between bursts may differ, as a share of their average.
    pub uneven: f64,
    /// A laugh is counted to last this many seconds after its last burst.
    pub tail: f64,
    /// Laughter is not words: a run of bursts that words cover more than this share of is speech, not a laugh...
    pub most_spoken: f32,
    /// ...and how much of a laugh's strength the words under it take away.
    pub worded: f32,
}

impl Laugh {
    /// The rules for finding bursts that are only a laugh if a face laughs too: less strict than the rest.
    pub fn with_a_face(&self, looser: &WithFace) -> Laugh {
        Laugh {
            bursts: looser.bursts,
            prominence: looser.prominence,
            most_spoken: looser.most_spoken,
            ..self.clone()
        }
    }
}

/// Stressed words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emphasis {
    /// A word's loudness is compared with this many words either side.
    pub around: usize,
    /// How many dB louder than those it must be to count, and to count fully.
    pub louder: (f32, f32),
    /// How many seconds of pause after the word count, and count fully.
    pub pause: (f32, f32),
    pub weights: EmphasisWeights,
    /// A word is stressed when its signals add up to this.
    pub least: f32,
    /// A word with fewer letters than this is stressed only as an exclamation or a punchline.
    pub shortest_word: usize,
    /// Stressed words this many seconds apart or less are one phrase.
    pub join: f64,
}

/// How much each signal adds to a word's score. A signal is between 0 and 1, so a weight is the most it can add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmphasisWeights {
    pub loud: f32,
    pub pause: f32,
    pub exclamation: f32,
    pub punchline: f32,
    pub keyword: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeadAir {
    /// A gap between two words of this many seconds or more is dead air; one of `longest` counts fully.
    pub shortest: f64,
    pub longest: f64,
    /// A gap is quiet when its average is within this many dB of the noise in the clip.
    pub quiet_within: f32,
    /// A gap that is not quiet counts this much of what a quiet one does.
    pub noisy: f32,
    /// How strong a filler is.
    pub filler: f32,
}

/// Whether the only person in a shot is the one talking, from how much their mouth moves (in the units the layouts' scan gives).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alone {
    /// The mouth movement that counts at all, and that counts fully.
    pub from: f32,
    pub full: f32,
    /// A shot with a smaller strength than this has nobody talking in it.
    pub least: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_built_in_settings_are_valid() {
        let settings = Settings::load(&scratch("clip-moment-settings-none")).unwrap();
        assert!(settings.expression.smile.0 < settings.expression.smile.1);
        assert!(settings.expression.leave < settings.expression.enter);
        assert!(settings.sound.laugh.apart.0 < settings.sound.laugh.apart.1);
    }

    #[test]
    fn a_file_in_the_home_folder_replaces_the_built_in_one_and_a_broken_one_is_refused() {
        let home = scratch("clip-moment-settings-own");
        std::fs::write(home.join(FILE), r#"{"expression": {}}"#).unwrap();
        assert!(Settings::load(&home).is_err());
    }
}
