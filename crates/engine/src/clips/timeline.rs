//! The clip's own clock: what is left after the cuts, against the source video's.

use super::{ClipFile, Span};

/// Slack at the edge of a kept part, in seconds: a moment this close outside it still counts as inside.
const EDGE: f64 = 0.05;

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
}
