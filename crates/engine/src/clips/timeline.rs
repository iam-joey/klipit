//! The clip's own clock: what is left after the cuts, against the source video's.

use super::{ClipFile, Span};

/// Slack at the edge of a kept part, in seconds: a moment this close outside it still counts as inside.
const EDGE: f64 = 0.05;

/// The least that must be left of a stretch that a cut ran into for it to stay, in seconds.
pub const SHORTEST_KEPT: f64 = 0.3;

/// A clip's clock against the source video's.
pub struct Timeline<'a> {
    kept: &'a [Span],
}

impl<'a> Timeline<'a> {
    pub fn new(clip: &'a ClipFile) -> Self {
        Self { kept: &clip.kept }
    }

    /// Seconds into the clip for a moment of the source video; `None` when the moment was cut out.
    pub fn clip_time(&self, source: f64) -> Option<f64> {
        let mut offset = 0.0;
        for span in self.kept {
            if span.start - EDGE <= source && source <= span.end + EDGE {
                return Some((source - span.start).max(0.0) + offset);
            }
            offset += span.seconds();
        }
        None
    }

    /// Where the stretch `start` to `end` of the source video is on the clip's clock, as far as it is kept: an end inside a cut
    /// is where the picture before the cut ends, and a start inside a cut is where the picture after it starts. A stretch that
    /// a cut ran into and left less than [`SHORTEST_KEPT`] of is `None`, as is one that was cut out altogether.
    pub fn clip_span(&self, start: f64, end: f64) -> Option<(f64, f64)> {
        let mut offset = 0.0;
        let mut found: Option<((f64, f64), (f64, f64))> = None;
        for span in self.kept {
            let (from, to) = (start.max(span.start), end.min(span.end));
            if from < to {
                let (a, b) = (offset + from - span.start, offset + to - span.start);
                found = Some(found.map_or(((a, from), (b, to)), |(first, _)| (first, (b, to))));
            }
            offset += span.seconds();
        }
        let ((from, kept_from), (to, kept_to)) = found?;
        let cut_into = kept_from > start + EDGE || kept_to < end - EDGE;
        (!cut_into || to - from >= SHORTEST_KEPT).then_some((from, to))
    }

    /// The moment of the source video that plays `seconds` into the clip.
    pub fn source_time(&self, seconds: f64) -> f64 {
        let mut left = seconds;
        for span in self.kept {
            if left < span.seconds() {
                return span.start + left.max(0.0);
            }
            left -= span.seconds();
        }
        self.kept.last().map_or(0.0, |span| span.end)
    }

    /// Where the kept part `index` ends on the clip's clock.
    pub fn part_end(&self, index: usize) -> f64 {
        self.kept[..=index].iter().map(Span::seconds).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::*;

    #[test]
    fn the_clock_of_the_clip_skips_what_was_cut() {
        let clip = made();
        let timeline = Timeline::new(&clip);
        // The kept parts are 9.88-10.42, 10.88-12.62 and 14.88-16.12.
        assert_eq!(timeline.clip_time(9.88), Some(0.0));
        assert!((timeline.clip_time(11.0).unwrap() - 0.66).abs() < 1e-9);
        assert_eq!(timeline.clip_time(13.5), None);
        assert!((timeline.clip_time(15.0).unwrap() - 2.40).abs() < 1e-9);
        assert!(
            (timeline.source_time(0.66) - 11.0).abs() < 1e-9
                && (timeline.source_time(2.40) - 15.0).abs() < 1e-9
        );
        assert_eq!(timeline.source_time(99.0), 16.12);
    }

    #[test]
    fn a_stretch_that_a_cut_runs_into_is_clamped_to_what_is_kept_when_enough_is_left() {
        let clip = made();
        let timeline = Timeline::new(&clip);
        let span = |start, end| timeline.clip_span(start, end);
        let close = |got: Option<(f64, f64)>, want: (f64, f64)| {
            let got = got.unwrap();
            assert!(
                (got.0 - want.0).abs() < 1e-9 && (got.1 - want.1).abs() < 1e-9,
                "{got:?} is not {want:?}"
            );
        };
        // Kept 9.88-10.42, 10.88-12.62 and 14.88-16.12: 0.54, 1.74 and 1.24 seconds, so 0, 0.54 and 2.28 on the clip's clock.
        // One inside a kept part is where it says, and one over a cut runs across it.
        close(span(11.0, 12.0), (0.66, 1.66));
        close(span(10.0, 11.0), (0.12, 0.66));
        // An end inside the cut ends where the picture before it ends (12.62), when a meaningful part is left (1.62 seconds here).
        close(span(11.0, 13.5), (0.66, 2.28));
        // A start inside the cut starts where the picture after it starts (14.88).
        close(span(13.0, 15.5), (2.28, 2.9));
        // Over the whole of a cut and out the other side.
        close(span(12.0, 15.2), (1.66, 2.6));
        // Only a hair is left of one that a cut took the end of: it is cut out. So is one that was cut out altogether.
        assert_eq!(span(12.5, 14.0), None);
        assert_eq!(span(13.0, 14.5), None);
        // A short effect that no cut touched is not too short, and one that ends a hair past the clip's end is not clamped.
        close(span(11.0, 11.2), (0.66, 0.86));
        close(span(15.8, 16.13), (3.2, 3.52));
    }
}
