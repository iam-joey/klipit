//! The numbers that bound a gaming clip, as data (`limits.json`), so that they are changed there and not in the code.
//!
//! A clip is as long as its moment needs, and a gaming clip leans long: it runs on while things keep happening, toward `longest` seconds
//! (past `normal_longest` the stand-alone pass only notes what keeps happening, which is never a reason to stop sooner), and never
//! longer; it is never padded, and dead air at its end is trimmed. A clip under `short_needs_punch` seconds stays
//! only when it is one beat that ends on its punch, and none is left under `shortest_kept`. `context` is how far before and after a pick
//! the stand-alone pass looks, and the menus hold at most `menu_starts` starts and `menu_ends` ends. `pictures_per_clip` is the most
//! pictures the pass is shown of one clip and the stretches round it, and `clips_per_request` is how many clips one request to the model
//! carries (the two together stay under the hundred pictures a request may hold). `most_clips` is the most clips one find gives, however
//! long the stream: every clip is looked at by the model with its pictures and cut again to stand alone, so the number bounds the
//! requests and the downloads of a find (at 18: about 9 requests to look at the frames, 27 to 44 for the stand-alone pass, and the 720p
//! picture of some 36 stretches of two minutes, about a gigabyte and a half). A find that was not told how many clips are wanted wants one for every
//! `seconds_per_clip` of the stream (a 26-minute stream: 14), the picker is asked for `asked_per_wanted` times that, and the clips that are not good
//! are dropped (a total under `weakest_kept`, a reaction the picker rates under `reaction_laugh`) rather than the count being kept low to leave them out.

use std::sync::OnceLock;

use serde::Deserialize;

const DATA: &str = include_str!("limits.json");

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Limits {
    pub shortest: f64,
    pub normal_longest: f64,
    pub longest: f64,
    pub shortest_kept: f64,
    pub short_needs_punch: f64,
    pub context: f64,
    pub menu_starts: usize,
    pub menu_ends: usize,
    pub pictures_per_clip: usize,
    pub clips_per_request: usize,
    pub most_clips: usize,
    pub seconds_per_clip: f64,
    pub asked_per_wanted: f64,
    pub weakest_kept: f32,
    pub reaction_laugh: u8,
    /// What the model's look at the frames can find that drops a clip (`nudity`, `sexual`, `gore`): Instagram takes such a reel down. What is not listed (gore
    /// by default) is kept, and marked in the clip's notes.
    pub unsafe_drops: Vec<String>,
}

impl Limits {
    /// The limits in the data file. Panics only if the file shipped with the program is broken, which a test checks.
    pub fn built_in() -> &'static Limits {
        static LIMITS: OnceLock<Limits> = OnceLock::new();
        LIMITS.get_or_init(|| serde_json::from_str(DATA).expect("gaming/limits.json is valid"))
    }
}

/// The shortest a clip is shaped to.
pub fn shortest() -> f64 {
    Limits::built_in().shortest
}

/// The most clips one find of a gaming video gives.
pub fn most_clips() -> usize {
    Limits::built_in().most_clips
}

/// How many seconds of a stream one clip is wanted for, when the person did not say how many clips: a stream gets a clip for each of these (up to
/// [`most_clips`]), and each is kept only if it is a good one (see [`weakest_kept`]).
pub fn seconds_per_clip() -> f64 {
    Limits::built_in().seconds_per_clip
}

/// How many times the clips wanted the picker is asked for: moments bunch up, and the checks and the model's own look at the pictures cut the pool back.
pub fn asked_per_wanted() -> f64 {
    Limits::built_in().asked_per_wanted
}

/// The least total score a clip has to be kept (the model's own 5 is an ordinary stretch of a stream, and a clip that averages under this is filler).
pub fn weakest_kept() -> f32 {
    Limits::built_in().weakest_kept
}

/// How strongly the picker has to rate a reaction (a clip whose joke is the streamer's reaction to something that happens) for it to be kept.
pub fn reaction_laugh() -> u8 {
    Limits::built_in().reaction_laugh
}

/// Whether a clip whose frames show `kind` (`nudity`, `sexual`, `gore`) is dropped.
pub fn drops_unsafe(kind: &str) -> bool {
    Limits::built_in().unsafe_drops.iter().any(|dropped| dropped == kind)
}

/// The longest a clip mostly is: one that runs past it says what needs the time.
pub fn normal_longest() -> f64 {
    Limits::built_in().normal_longest
}

/// The longest a clip may ever be.
pub fn longest() -> f64 {
    Limits::built_in().longest
}

/// The least a clip is left at, and only one that ends on its punch is left under [`short_needs_punch`].
pub fn shortest_kept() -> f64 {
    Limits::built_in().shortest_kept
}

/// A clip shorter than this stays only when it is one beat that ends on its punch.
pub fn short_needs_punch() -> f64 {
    Limits::built_in().short_needs_punch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_file_holds_sane_limits_and_the_pickers_range_follows_it() {
        let limits = Limits::built_in();
        assert!(limits.shortest_kept <= limits.shortest && limits.shortest <= limits.short_needs_punch && limits.short_needs_punch < limits.normal_longest && limits.normal_longest < limits.longest);
        assert!(limits.menu_starts >= 4 && limits.menu_ends >= 4 && limits.clips_per_request >= 1 && limits.most_clips >= 3);
        // The founder's lengths: quick moments and ones of up to a minute, never longer, and enough of the stream round a pick to reach its setup.
        assert_eq!((limits.shortest, limits.normal_longest, limits.longest, limits.shortest_kept), (20.0, 45.0, 60.0, 15.0));
        assert!(limits.context >= 45.0);
        // Nudity and sexual content are dropped, gore is kept and marked, whatever the file says of other words.
        assert!(drops_unsafe("nudity") && drops_unsafe("sexual") && !drops_unsafe("gore") && !drops_unsafe("none"));
        // A request holds a hundred pictures at most.
        assert!(limits.pictures_per_clip * limits.clips_per_request <= 100);
        // The range the picker is asked for (a const, because the picker's own range is) is the data file's.
        assert_eq!(super::super::shape::LONGEST, limits.longest);
    }
}
