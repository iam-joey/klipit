//! The 18+ parts of a gaming clip: the stretches of the source video where the frames show nudity or sexual content (what the model that looked at the frames
//! said, and which pictures it said it in). The clip keeps them, with the reason, and the render blurs the gameplay during them (see `export::plan`) unless the
//! person turned the blur off.
//!
//! A clip made before this was recorded has no ranges, and is treated as having none.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ClipFile, Span};

/// A range is this many seconds longer at each end than the pictures say, since the pictures are seconds apart.
pub const PAD: f64 = 0.5;
/// Two ranges closer than this are one.
pub const MERGE_GAP: f64 = 1.0;
/// Where a clip file says whether the 18+ parts are blurred (absent: they are, when there are any).
const BLUR_PLACE: &str = "/blur_mature";

/// One 18+ stretch, in seconds of the source video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mature {
    pub start: f64,
    pub end: f64,
    /// `nudity` or `sexual`.
    pub kind: String,
    /// One line: what is shown.
    pub reason: String,
}

impl Mature {
    /// The stretch as a [`Span`].
    pub fn span(&self) -> Span {
        Span {
            start: self.start,
            end: self.end,
        }
    }
}

/// The ranges of a clip from the pictures that were flagged: `shown_at` are the seconds of the clip (from its start, `start` in the source) the pictures were
/// taken at, in order, and `pictures` the 1-based numbers of those the model said show it. Each flagged picture stands for the stretch up to half way to its
/// neighbours (what is shown in one picture is on the screen round it), plus [`PAD`] on both sides, inside `start..end`; ranges that are close are one. A
/// picture number that is not one of the pictures is ignored; with none that is, the whole clip is the range (a clip the model calls 18+ without saying where
/// is blurred everywhere rather than shown).
pub fn ranges(
    kind: &str,
    reason: &str,
    pictures: &[u32],
    shown_at: &[f64],
    start: f64,
    end: f64,
) -> Vec<Mature> {
    let mut found: Vec<(f64, f64)> = Vec::new();
    for &number in pictures {
        let Some(index) = (number as usize)
            .checked_sub(1)
            .filter(|index| *index < shown_at.len())
        else {
            continue;
        };
        let at = shown_at[index];
        // (The first and the last picture have a neighbour on one side only: the other side is as far.)
        let before = index
            .checked_sub(1)
            .map(|previous| (at - shown_at[previous]) / 2.0);
        let after = shown_at.get(index + 1).map(|next| (next - at) / 2.0);
        let (before, after) = (
            before.or(after).unwrap_or(0.0),
            after.or(before).unwrap_or(0.0),
        );
        found.push((
            (at - before - PAD).max(0.0),
            (at + after + PAD).min(end - start),
        ));
    }
    if found.is_empty() {
        found.push((0.0, end - start));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (from, to) in found {
        match merged.last_mut() {
            Some(last) if from - last.1 < MERGE_GAP => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
        .into_iter()
        .filter(|(from, to)| to > from)
        .map(|(from, to)| Mature {
            start: start + from,
            end: start + to,
            kind: kind.to_string(),
            reason: reason.trim().to_string(),
        })
        .collect()
}

impl ClipFile {
    /// Whether the 18+ parts are blurred in the render: the clip has some, and its blur is not turned off.
    pub fn blurs_mature(&self) -> bool {
        !self.mature.is_empty() && self.blur_mature.unwrap_or(true)
    }

    /// The 18+ parts that the render blurs, as stretches of the source video: none when the blur is off or the clip has none.
    pub fn blurred_spans(&self) -> Vec<Span> {
        if self.blurs_mature() {
            self.mature.iter().map(Mature::span).collect()
        } else {
            Vec::new()
        }
    }

    /// Whether the source second `at` is blurred.
    pub fn is_blurred_at(&self, at: f64) -> bool {
        self.blurred_spans()
            .iter()
            .any(|span| at >= span.start && at <= span.end)
    }

    /// Turns the blur of the 18+ parts on or off, as one edit that can be undone. A clip with no 18+ parts is not touched. Says whether anything changed.
    pub fn set_blur_mature(&mut self, on: bool) -> Result<bool> {
        if self.mature.is_empty() || self.blurs_mature() == on {
            return Ok(false);
        }
        self.edit(vec![(BLUR_PLACE.into(), Some(Value::Bool(on)))])?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flagged_pictures_become_padded_ranges_inside_the_clip_and_close_ones_are_merged() {
        // Pictures at 0, 3, 6, 9, 12 s of a clip that is 100 to 113 s of the stream.
        let at = [0.0, 3.0, 6.0, 9.0, 12.0];
        let one = ranges("nudity", " bare ", &[3], &at, 100.0, 113.0);
        // Picture 3 (6 s): halfway to 3 s and to 9 s is 4.5 to 7.5, with 0.5 either side.
        assert_eq!(
            one,
            vec![Mature {
                start: 104.0,
                end: 108.0,
                kind: "nudity".into(),
                reason: "bare".into()
            }]
        );
        // The first picture cannot start before the clip, the last cannot end after it.
        let ends = ranges("sexual", "", &[1, 5], &at, 100.0, 112.5);
        assert_eq!(
            (ends[0].start, ends[0].end, ends[1].start, ends[1].end),
            (100.0, 102.0, 110.0, 112.5)
        );
        // Pictures next to each other join; ones far apart do not; the order they are named in does not matter.
        let joined = ranges("nudity", "x", &[4, 3], &at, 100.0, 113.0);
        assert_eq!(joined.len(), 1);
        assert_eq!((joined[0].start, joined[0].end), (104.0, 111.0));
        let apart = ranges(
            "nudity",
            "x",
            &[1, 5],
            &[0.0, 3.0, 6.0, 9.0, 30.0],
            100.0,
            140.0,
        );
        assert_eq!(apart.len(), 2);
        // A number that is not a picture is ignored; with no picture left the whole clip is the range.
        assert_eq!(
            ranges("nudity", "x", &[0, 9], &at, 100.0, 113.0)
                .iter()
                .map(|r| (r.start, r.end))
                .collect::<Vec<_>>(),
            vec![(100.0, 113.0)]
        );
        assert_eq!(ranges("nudity", "x", &[], &at, 100.0, 113.0).len(), 1);
    }
}
