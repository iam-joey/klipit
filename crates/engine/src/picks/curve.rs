//! The score a person sees. Clips are ranked by their raw total, which is the model's five scores averaged and nudged,
//! and that sits between about 3 and 7 even for a clip that is really good: "5 is ordinary" is what the model is told.
//! A raw total of 6 would read as a poor clip, so the card shows the total on a curve instead (`curve.json`, fitted on
//! real runs) and a one-word label. The curve only rises, so it never changes which clip is better, and it is fixed, so the
//! same raw total reads the same on every video.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::problem::{Code, Problem};

const CURVE_FILE: &str = "pick-curve.json";
const BUILT_IN_CURVE: &str = include_str!("curve.json");

/// Raw totals and what they read as, joined by straight lines between the anchors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    /// What the curve was fitted on, for whoever changes it.
    #[serde(default)]
    pub about: String,
    /// `[raw, shown]` pairs, both rising from one to the next. A raw total outside them reads as the nearest end.
    pub anchors: Vec<[f32; 2]>,
}

impl Curve {
    /// What a raw total reads as, out of 10, to one decimal.
    pub fn shown(&self, raw: f32) -> f32 {
        let (first, last) = (self.anchors[0], self.anchors[self.anchors.len() - 1]);
        let value = if raw <= first[0] {
            first[1]
        } else if raw >= last[0] {
            last[1]
        } else {
            let at = self.anchors.partition_point(|anchor| anchor[0] <= raw);
            let (low, high) = (self.anchors[at - 1], self.anchors[at]);
            low[1] + (high[1] - low[1]) * (raw - low[0]) / (high[0] - low[0])
        };
        (value.clamp(0.0, 10.0) * 10.0).round() / 10.0
    }

    fn check(&self) -> Option<&'static str> {
        if self.anchors.len() < 2 {
            return Some("needs at least two anchors");
        }
        let rising = self
            .anchors
            .windows(2)
            .all(|pair| pair[0][0] < pair[1][0] && pair[0][1] <= pair[1][1]);
        if !rising {
            return Some("needs anchors whose raw totals rise and whose scores never fall");
        }
        None
    }
}

/// The curve in `home` if it has one, else the built-in curve.
pub fn curve(home: &Path) -> Result<Curve> {
    let curve: Curve = paths::setting(home, CURVE_FILE, BUILT_IN_CURVE)?;
    match curve.check() {
        None => Ok(curve),
        Some(fault) => Err(
            Problem::new(Code::BadInput, format!("The file {CURVE_FILE} {fault}."))
                .fix("Fix it, or delete it to use the built-in curve.")
                .into(),
        ),
    }
}

/// A shown score in a word: under 5 is weak, 5 to 7 good, 7 to 8 strong, 8 and over a banger.
pub fn label(shown: f32) -> &'static str {
    if shown < 5.0 {
        "Weak"
    } else if shown < 7.0 {
        "Good"
    } else if shown < 8.0 {
        "Strong"
    } else {
        "Banger"
    }
}

/// What a card shows for a raw total: the score on the curve and its label. A curve file that cannot be read is no reason to
/// hide a clip, so the built-in curve stands in.
pub fn look(home: &Path, raw: f32) -> (f32, &'static str) {
    let curve = curve(home)
        .or_else(|_| serde_json::from_str(BUILT_IN_CURVE).map_err(anyhow::Error::from))
        .expect("the built-in curve is valid");
    let shown = curve.shown(raw);
    (shown, label(shown))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    fn built_in() -> Curve {
        curve(&scratch("pick-curve-built-in")).unwrap()
    }

    #[test]
    fn the_built_in_curve_reads_the_fitted_percentiles() {
        let curve = built_in();
        // Raw p10, p25, p50, p75, p90 and p98 of the runs it was fitted on.
        let read = |raw| curve.shown(raw);
        assert_eq!(read(3.6), 4.0);
        assert_eq!(read(4.2), 5.0);
        assert_eq!(read(4.9), 6.0);
        assert_eq!(read(5.6), 7.0);
        assert_eq!(read(6.2), 8.0);
        assert_eq!(read(7.1), 9.0);
        // Between the anchors it runs straight, and past the ends it stays at them.
        assert_eq!(read(5.25), 6.5);
        assert_eq!(
            (read(0.0), read(10.0), read(-1.0), read(12.0)),
            (0.0, 10.0, 0.0, 10.0)
        );
        assert!(read(3.0) <= 3.0 && read(8.0) < 10.0);
    }

    #[test]
    fn a_better_total_never_reads_lower() {
        let curve = built_in();
        let mut last = -1.0;
        for step in 0..=100 {
            let shown = curve.shown(step as f32 / 10.0);
            assert!(shown >= last, "{step}: {shown} after {last}");
            assert!((0.0..=10.0).contains(&shown));
            last = shown;
        }
    }

    #[test]
    fn the_runs_it_was_fitted_on_read_as_a_spread_of_labels() {
        let curve = built_in();
        // A median clip is "Good", a typical weak one "Weak", the best tenth "Banger".
        assert_eq!(label(curve.shown(4.9)), "Good");
        assert_eq!(label(curve.shown(3.4)), "Weak");
        assert_eq!(label(curve.shown(6.3)), "Banger");
        assert_eq!(label(curve.shown(5.9)), "Strong");
    }

    #[test]
    fn labels_change_at_5_7_and_8() {
        let words: Vec<_> = [0.0, 4.9, 5.0, 6.9, 7.0, 7.9, 8.0, 10.0].map(label).into();
        assert_eq!(
            words,
            ["Weak", "Weak", "Good", "Good", "Strong", "Strong", "Banger", "Banger"]
        );
    }

    #[test]
    fn a_curve_in_the_home_folder_replaces_the_built_in_one_and_a_bad_one_is_a_plain_problem() {
        let home = scratch("pick-curve-override");
        std::fs::write(home.join(CURVE_FILE), r#"{"anchors": [[0, 0], [10, 5]]}"#).unwrap();
        assert_eq!(curve(&home).unwrap().shown(10.0), 5.0);
        assert_eq!(look(&home, 10.0), (5.0, "Good"));
        std::fs::write(
            home.join(CURVE_FILE),
            r#"{"anchors": [[0, 5], [4, 6], [3, 8]]}"#,
        )
        .unwrap();
        let problem = Problem::of(&curve(&home).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.message.contains(CURVE_FILE), "{}", problem.message);
        // A card still gets a score from the built-in curve.
        assert_eq!(look(&home, 4.9), (6.0, "Good"));
    }
}
