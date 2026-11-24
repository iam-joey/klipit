//! Cutting a long video into the parts the model reads one request at a time.

use std::ops::RangeInclusive;

use crate::speech::Sentence;

/// A video up to this long goes to the model in one request.
const ONE_REQUEST: f64 = 15.0 * 60.0;
/// A longer one is read in windows of this length...
const WINDOW: f64 = 12.0 * 60.0;
/// ...each starting this much before the previous one ends, so that a clip
/// cut by one window's edge is whole in the next.
const OVERLAP: f64 = 2.0 * 60.0;

/// The part of the video one request reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// Its sentences, as numbers counted from 1 over the whole transcript.
    pub numbers: RangeInclusive<usize>,
    pub from: f64,
    pub until: f64,
}

/// The windows that cover the sentences that lie between `from` and `to` seconds.
pub fn plan(sentences: &[Sentence], from: f64, to: f64) -> Vec<Window> {
    // A sentence a second past the end is still the end: the transcript and the video's length are measured apart.
    let first = sentences.partition_point(|sentence| sentence.start < from);
    let after = sentences.partition_point(|sentence| sentence.end <= to + 1.0);
    if first >= after {
        return Vec::new();
    }
    let (begin, end) = (sentences[first].start, sentences[after - 1].end);
    let window = |start: f64, until: f64| {
        let low =
            first + sentences[first..after].partition_point(|sentence| sentence.start < start);
        let high =
            first + sentences[first..after].partition_point(|sentence| sentence.start < until);
        (low < high).then(|| Window {
            numbers: low + 1..=high,
            from: sentences[low].start,
            until: sentences[high - 1].end,
        })
    };
    if end - begin <= ONE_REQUEST {
        return window(begin, end + 1.0).into_iter().collect();
    }
    let mut windows = Vec::new();
    let mut start = begin;
    loop {
        windows.extend(window(start, start + WINDOW));
        if start + WINDOW >= end {
            return windows;
        }
        start += WINDOW - OVERLAP;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sentence every five seconds, each four seconds long.
    fn talk(minutes: f64) -> Vec<Sentence> {
        (0..(minutes * 12.0) as usize)
            .map(|at| Sentence {
                text: format!("Sentence {}.", at + 1),
                start: at as f64 * 5.0,
                end: at as f64 * 5.0 + 4.0,
                first_word: 0,
                word_count: 1,
            })
            .collect()
    }

    #[test]
    fn up_to_fifteen_minutes_is_one_window() {
        let sentences = talk(15.0);
        let windows = plan(&sentences, 0.0, 900.0);
        assert_eq!(
            windows,
            [Window {
                numbers: 1..=180,
                from: 0.0,
                until: 899.0
            }]
        );
    }

    #[test]
    fn a_longer_video_is_read_in_twelve_minute_windows_that_overlap_by_two() {
        let sentences = talk(30.0);
        let windows = plan(&sentences, 0.0, 1800.0);
        let spans: Vec<(f64, f64)> = windows
            .iter()
            .map(|window| (window.from, window.until))
            .collect();
        assert_eq!(spans, [(0.0, 719.0), (600.0, 1319.0), (1200.0, 1799.0)]);
        // Every sentence is in some window, and the neighbours share two minutes.
        let covered: std::collections::BTreeSet<usize> = windows
            .iter()
            .flat_map(|window| window.numbers.clone())
            .collect();
        assert_eq!(covered.len(), sentences.len());
        assert_eq!(
            (windows[0].numbers.end() - windows[1].numbers.start()) + 1,
            24
        );
    }

    #[test]
    fn only_the_chosen_part_of_the_video_is_read() {
        let sentences = talk(60.0);
        let windows = plan(&sentences, 600.0, 1200.0);
        assert_eq!(windows.len(), 1);
        assert_eq!((windows[0].from, windows[0].until), (600.0, 1199.0));
        assert_eq!(windows[0].numbers, 121..=240);
        assert!(plan(&sentences, 5000.0, 6000.0).is_empty());
    }
}
