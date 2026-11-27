//! The numbers that bound a gaming clip, as data (`limits.json`), so that they are changed there and not in the code.
//!
//! A clip is `shortest` to `normal_longest` seconds long. It may run to `longest` when its setup or its aftermath needs the time (the
//! stand-alone pass says which); it is never padded. `shortest_kept` is the least a shaped clip may be left at. `context` is how far
//! before and after a pick the stand-alone pass looks, and the menus hold at most `menu_starts` starts and `menu_ends` ends.
//! `clips_per_request` is how many clips one request to the model carries (each comes with its pictures).

use std::sync::OnceLock;

use serde::Deserialize;

const DATA: &str = include_str!("limits.json");

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Limits {
    pub shortest: f64,
    pub normal_longest: f64,
    pub longest: f64,
    pub shortest_kept: f64,
    pub context: f64,
    pub menu_starts: usize,
    pub menu_ends: usize,
    pub clips_per_request: usize,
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

/// The longest a clip is shaped to when nothing needs more.
pub fn normal_longest() -> f64 {
    Limits::built_in().normal_longest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_file_holds_sane_limits_and_the_pickers_range_follows_it() {
        let limits = Limits::built_in();
        assert!(limits.shortest_kept <= limits.shortest && limits.shortest < limits.normal_longest && limits.normal_longest < limits.longest);
        assert!(limits.menu_starts >= 4 && limits.menu_ends >= 4 && limits.clips_per_request >= 1);
        // The range the picker is asked for (a const, because the picker's own range is) is the data file's.
        assert_eq!(super::super::shape::LONGEST, limits.normal_longest);
    }
}
