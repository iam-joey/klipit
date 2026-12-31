//! The clip's own clock: what is left after the cuts, against the source video's.
//!
//! The kept parts play in the order the clip file lists them, which need not be their order in the video (a moment may have been moved); they never
//! overlap. So "first" and "last" in the list are where the clip starts and ends playing, and [`extent`] says what of the video it uses. The same rules
//! are in the captions library (`packages/captions/src/timeline.ts`).

use super::{ClipFile, Span};

/// Slack at the edge of a kept part, in seconds: a moment this close outside it still counts as inside.
const EDGE: f64 = 0.05;

/// The least that must be left of a stretch that a cut ran into for it to stay, in seconds.
pub const SHORTEST_KEPT: f64 = 0.3;

/// Whether the parts of `kept` play in the order they come in the video.
pub fn in_source_order(kept: &[Span]) -> bool {
    kept.windows(2).all(|pair| pair[0].start < pair[1].start)
}

/// The first and the last second of the video that `kept` uses, whatever order its parts play in. (0, 0) for none.
pub fn extent(kept: &[Span]) -> (f64, f64) {
    let from = kept.iter().map(|span| span.start).fold(f64::INFINITY, f64::min);
    let to = kept.iter().map(|span| span.end).fold(f64::NEG_INFINITY, f64::max);
    if kept.is_empty() { (0.0, 0.0) } else { (from, to) }
}

/// The first unbroken run on the clip's clock of a stretch of the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Where it is on the clip's clock.
    pub from: f64,
    pub to: f64,
    /// Whether both ends of the stretch are in it.
    pub whole: bool,
}

/// The first unbroken run of `start` to `end` of the source video over the parts of `kept`; `None` when the stretch was cut out. A stretch split over
/// parts that moved apart plays as several runs; only the first is given.
pub fn first_run(kept: &[Span], start: f64, end: f64) -> Option<Run> {
    let mut offset = 0.0;
    let mut found: Option<(f64, f64)> = None;
    let (mut has_start, mut has_end) = (false, false);
    for span in kept {
        let (from, to) = (start.max(span.start), end.min(span.end));
        if from < to {
            let at = offset + from - span.start;
            if found.is_some_and(|(_, ends)| at > ends + EDGE) {
                break;
            }
            found = Some((found.map_or(at, |(first, _)| first), at + to - from));
            has_start |= from <= start + EDGE;
            has_end |= to >= end - EDGE;
        }
        offset += span.seconds();
    }
    found.map(|(from, to)| Run { from, to, whole: has_start && has_end })
}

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
        // A part that holds the moment comes before one that only has it just outside its edge.
        let within = |edge: f64| {
            let mut offset = 0.0;
            for span in self.kept {
                if span.start - edge <= source && source <= span.end + edge {
                    return Some((source - span.start).max(0.0) + offset);
                }
                offset += span.seconds();
            }
            None
        };
        within(0.0).or_else(|| within(EDGE))
    }

    /// Where the stretch `start` to `end` of the source video is on the clip's clock, as far as it is kept: an end inside a cut
    /// is where the picture before the cut ends, and a start inside a cut is where the picture after it starts. A stretch that
    /// a cut ran into and left less than [`SHORTEST_KEPT`] of is `None`, as is one that was cut out altogether. Of a stretch whose
    /// parts play apart from each other it is the first run ([`first_run`]).
    pub fn clip_span(&self, start: f64, end: f64) -> Option<(f64, f64)> {
        let run = first_run(self.kept, start, end)?;
        (run.whole || run.to - run.from >= SHORTEST_KEPT).then_some((run.from, run.to))
    }

    /// The stretches of the source video that play from `from` to `to` on the clip's clock, one for each kept part they reach.
    pub fn source_pieces(&self, from: f64, to: f64) -> Vec<Span> {
        let mut offset = 0.0;
        let mut pieces = Vec::new();
        for span in self.kept {
            let (a, b) = (from.max(offset), to.min(offset + span.seconds()));
            if b - a > 1e-3 {
                pieces.push(Span { start: span.start + a - offset, end: span.start + b - offset });
            }
            offset += span.seconds();
        }
        pieces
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

    #[test]
    fn parts_that_play_out_of_the_videos_order_have_a_clock_of_their_own() {
        // 20 to 26 plays first, then 10 to 14.
        let kept = [Span { start: 20.0, end: 26.0 }, Span { start: 10.0, end: 14.0 }];
        let timeline = Timeline { kept: &kept };
        assert!(!in_source_order(&kept) && in_source_order(&[kept[1], kept[0]]));
        assert_eq!(extent(&kept), (10.0, 26.0));
        assert_eq!(timeline.clip_time(22.0), Some(2.0));
        assert_eq!(timeline.clip_time(12.0), Some(8.0));
        assert_eq!(timeline.clip_time(17.0), None);
        assert_eq!(timeline.source_time(7.0), 11.0);
        assert_eq!(timeline.clip_span(11.0, 13.0), Some((7.0, 9.0)));
        // Over the whole of what is used the two runs touch on the clip's clock, so it is one.
        assert_eq!(timeline.clip_span(10.0, 26.0), Some((0.0, 10.0)));
        // Across the gap in the video the halves are far apart on the clock: only the first is given.
        assert_eq!(timeline.clip_span(13.0, 22.0), Some((0.0, 2.0)));
        assert_eq!(timeline.source_pieces(4.0, 8.0), vec![Span { start: 24.0, end: 26.0 }, Span { start: 10.0, end: 12.0 }]);
    }

    #[test]
    fn a_part_that_holds_a_moment_beats_one_that_only_nearly_does() {
        // Two halves of one stretch, swapped: the end of the first in the video is where the second begins.
        let kept = [Span { start: 15.0, end: 20.0 }, Span { start: 10.0, end: 15.0 }];
        let timeline = Timeline { kept: &kept };
        assert_eq!(timeline.clip_time(14.98).map(|at| (at * 100.0).round()), Some(998.0));
        assert_eq!(timeline.clip_time(15.02).map(|at| (at * 100.0).round()), Some(2.0));
    }
}
