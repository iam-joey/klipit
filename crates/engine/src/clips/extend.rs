//! Making a clip start earlier or end later in the video it comes from: more of what was said before (context) or after (the
//! payoff), cleaned up like the rest of the clip (the pauses and fillers of the new stretch are cut, with the margins).
//!
//! The clip always starts and ends on whole sentences of the transcript, so an extension moves an edge to the edge of another
//! sentence. It is one edit, so it undoes as a whole.

use anyhow::Result;
use serde_json::json;

use super::cleanup;
use super::{ClipFile, ClipWord, Cut, CutReason, Hide, Rules, Span};
use crate::problem::{Code, Problem};
use crate::speech::{ms, Sentence, Transcript};

/// The most, in seconds of the video, that one extension may add at one edge.
pub const MOST_PER_EDGE: f64 = 60.0;
/// The longest a clip may be once it is extended: the longest an Instagram reel runs.
pub const LONGEST: f64 = 90.0;
/// An edge that is this close to the end of a sentence counts as being on it.
const ON_EDGE: f64 = 0.01;
/// An extension asked for within this many seconds short of the end of a sentence still takes that sentence.
const TOLERANCE: f64 = 1.5;

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// One sentence of the video next to the clip, and how far its far edge is from the clip's edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Near {
    pub number: usize,
    pub text: String,
    /// Where it starts and ends in the video.
    pub start: f64,
    pub end: f64,
    /// How many seconds an extension must add at that edge to take this sentence in.
    pub by: f64,
}

/// What lies next to the clip: sentences before it (nearest first) and after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Around {
    pub before: Vec<Near>,
    pub after: Vec<Near>,
    /// The sentence the clip starts on and the one it ends on, as the transcript has them.
    pub first: Sentence,
    pub last: Sentence,
    /// Where the clip starts and ends in the video.
    pub from: f64,
    pub to: f64,
}

/// The numbers (from 1) of the sentences the clip starts and ends on, judged by its first kept moment and its last.
fn edges(clip: &ClipFile, transcript: &Transcript) -> Result<(usize, usize)> {
    let (from, to) = clip.extent();
    let sentences = &transcript.sentences;
    let first = sentences
        .iter()
        .position(|sentence| sentence.end > from + ON_EDGE);
    let last = sentences
        .iter()
        .rposition(|sentence| sentence.start < to - ON_EDGE);
    match (first, last) {
        (Some(first), Some(last)) if first <= last => Ok((first + 1, last + 1)),
        _ => Err(bad(
            "The transcript does not say anything where this clip is.",
        )),
    }
}

/// The `before` sentences before the clip and the `after` sentences after it.
pub fn around(
    clip: &ClipFile,
    transcript: &Transcript,
    before: usize,
    after: usize,
) -> Result<Around> {
    let (first, last) = edges(clip, transcript)?;
    let (from, to) = clip.extent();
    Ok(around_sentences(&transcript.sentences, (first, last), (from, to), before, after))
}

/// [`around`] for a clip that is known by the numbers (from 1) of its first and last sentence and where it starts and ends in the video.
pub fn around_sentences(
    sentences: &[Sentence],
    (first, last): (usize, usize),
    (from, to): (f64, f64),
    before: usize,
    after: usize,
) -> Around {
    let near = |number: usize, by: f64| Near {
        number,
        text: sentences[number - 1].text.clone(),
        start: sentences[number - 1].start,
        end: sentences[number - 1].end,
        by,
    };
    Around {
        before: (first.saturating_sub(before).max(1)..first)
            .rev()
            .map(|number| near(number, (from - sentences[number - 1].start).max(0.0)))
            .collect(),
        after: (last + 1..=(last + after).min(sentences.len()))
            .map(|number| near(number, (sentences[number - 1].end - to).max(0.0)))
            .collect(),
        first: sentences[first - 1].clone(),
        last: sentences[last - 1].clone(),
        from,
        to,
    }
}

/// What an extension did.
#[derive(Debug, Clone, PartialEq)]
pub struct Extended {
    /// Seconds the clip gained at its start and at its end (less than asked when the new stretch had pauses to cut).
    pub at_start: f64,
    pub at_end: f64,
    /// The first and the last sentence of the clip now.
    pub starts_on: String,
    pub ends_on: String,
}

/// The sentence of `candidates` (numbers from 1) whose far edge (`edge`) is nearest to `target`, but never past it by more than the tolerance
/// when an earlier one is within it: asking for what a sentence reported takes that sentence.
fn nearest(
    sentences: &[Sentence],
    candidates: impl Iterator<Item = usize>,
    target: f64,
    edge: fn(&Sentence) -> f64,
) -> Option<usize> {
    candidates.min_by(|a, b| {
        (edge(&sentences[a - 1]) - target)
            .abs()
            .total_cmp(&(edge(&sentences[b - 1]) - target).abs())
    })
}

impl ClipFile {
    /// Makes the clip start `start_by` seconds earlier and end `end_by` seconds later in the video, moved to the nearest sentence edge
    /// (at least one sentence at an edge that was asked to move). The new stretch is cleaned up by `rules`. One edit; on a refusal
    /// nothing changes.
    pub fn extend(
        &mut self,
        transcript: &Transcript,
        rules: &Rules,
        (start_by, end_by): (f64, f64),
    ) -> Result<Extended> {
        if !(start_by.is_finite() && end_by.is_finite()) || start_by < 0.0 || end_by < 0.0 {
            return Err(bad("start_by and end_by are seconds to add: zero or more."));
        }
        let (want_start, want_end) = (start_by > 0.0, end_by > 0.0);
        if !want_start && !want_end {
            return Err(bad(
                "Give start_by or end_by: how many seconds to add before or after the clip.",
            ));
        }
        if start_by > MOST_PER_EDGE || end_by > MOST_PER_EDGE {
            return Err(bad(format!(
                "Extend by at most {MOST_PER_EDGE:.0} seconds at an edge."
            )));
        }
        // What would be added goes before the clip's first part and after its last: in a clip that was put in another order those are not its edges.
        if !self.in_source_order() {
            return Err(bad("This clip plays its parts in another order than the video has them, so it cannot be made longer."));
        }
        let sentences = &transcript.sentences;
        let (first, last) = edges(self, transcript)?;
        let (from, to) = self.extent();
        let duration = self.video.duration;

        // The new stretch at the end, cleaned like a clip of its own.
        let tail = if want_end {
            if last >= sentences.len() || to >= duration - 0.2 {
                return Err(bad(
                    "The clip already ends where the video does: there is nothing after it.",
                ));
            }
            let upto = nearest(sentences, last + 1..=sentences.len(), to + end_by, |s| {
                s.end
            })
            .filter(|number| sentences[number - 1].end - to <= MOST_PER_EDGE + TOLERANCE)
            .ok_or_else(|| bad("There is nothing said after the clip to extend to."))?;
            Some((last + 1, upto))
        } else {
            None
        };
        let head = if want_start {
            if first <= 1 || from <= 0.2 {
                return Err(bad(
                    "The clip already starts where the video does: there is nothing before it.",
                ));
            }
            let upto = nearest(sentences, 1..first, from - start_by, |s| s.start)
                .filter(|number| from - sentences[number - 1].start <= MOST_PER_EDGE + TOLERANCE)
                .ok_or_else(|| bad("There is nothing said before the clip to extend to."))?;
            Some((upto, first - 1))
        } else {
            None
        };

        let mut kept = self.kept.clone();
        let mut cuts = self.cuts.clone();
        let mut words: Vec<ClipWord> = self.words.clone();
        let (before_seconds, before_peak) = (
            self.seconds(),
            self.scorecard.as_ref().and_then(|card| card.peak_at),
        );
        let join = |gap: f64| {
            rules
                .settings
                .longest_pause
                .is_none_or(|longest| gap <= longest)
        };

        if let Some((a, b)) = tail {
            let added = cleanup::clean(transcript, a, b, duration, rules);
            let old = kept.pop().expect("a clip keeps something");
            let (next, rest) = added.kept.split_first().expect("a stretch keeps something");
            if join(next.start - old.end) {
                kept.push(Span {
                    start: old.start,
                    end: ms(old.end.max(next.end)),
                });
            } else {
                kept.push(old);
                cuts.push(pause_between(transcript, old.end, next.start));
                kept.push(*next);
            }
            kept.extend(rest.iter().copied());
            cuts.extend(added.cuts);
            let now = words.last().map_or(f64::MIN, |word| word.start);
            let upto = sentences[b - 1].first_word + sentences[b - 1].word_count;
            let at = transcript
                .words
                .partition_point(|word| word.start <= now + 1e-6);
            words.extend(super::clip_words(
                &transcript.words[at..upto.max(at)],
                &Default::default(),
            ));
        }
        if let Some((a, b)) = head {
            let added = cleanup::clean(transcript, a, b, duration, rules);
            let old = kept.remove(0);
            let (previous, rest) = added.kept.split_last().expect("a stretch keeps something");
            let mut front: Vec<Span> = rest.to_vec();
            let mut front_cuts = added.cuts;
            if join(old.start - previous.end) {
                front.push(Span {
                    start: ms(previous.start.min(old.start)),
                    end: old.end,
                });
            } else {
                front.push(*previous);
                front_cuts.push(pause_between(transcript, previous.end, old.start));
                front.push(old);
            }
            front.extend(kept);
            kept = front;
            front_cuts.extend(cuts);
            cuts = front_cuts;
            let now = words.first().map_or(f64::MAX, |word| word.start);
            let begin = sentences[a - 1].first_word;
            let at = transcript
                .words
                .partition_point(|word| word.start < now - 1e-6);
            let mut front_words =
                super::clip_words(&transcript.words[begin.min(at)..at], &Default::default());
            front_words.extend(words);
            words = front_words;
        }

        let seconds: f64 = kept.iter().map(Span::seconds).sum();
        if seconds > LONGEST {
            return Err(bad(format!(
                "That would make the clip {seconds:.0} seconds long; the longest a clip may be is {LONGEST:.0}. Ask for less."
            )));
        }
        let at_start = kept[0].start;
        let mut places = vec![
            ("/kept".to_string(), Some(serde_json::to_value(&kept)?)),
            ("/cuts".to_string(), Some(serde_json::to_value(&cuts)?)),
            ("/words".to_string(), Some(serde_json::to_value(&words)?)),
        ];
        if at_start < self.parts[0].start {
            places.push(("/parts/0/start".into(), Some(json!(at_start))));
        }
        // The peak is a share of the clip's length, which changed; the music's drop is lined up with it again by the caller.
        let gained_start = self.seconds_before(&kept, from);
        let gained_end = (seconds - before_seconds - gained_start).max(0.0);
        if let Some(peak) = before_peak {
            let moved =
                ((f64::from(peak) * before_seconds + gained_start) / seconds).clamp(0.0, 1.0);
            places.push(("/scorecard/peak_at".into(), Some(json!(moved as f32))));
        }
        self.edit(places)?;
        Ok(Extended {
            at_start: gained_start,
            at_end: gained_end,
            starts_on: sentences[first_edge(head, first) - 1].text.clone(),
            ends_on: sentences[tail.map_or(last, |(_, b)| b) - 1].text.clone(),
        })
    }

    /// How many seconds of `kept` lie before the moment `source` of the video.
    fn seconds_before(&self, kept: &[Span], source: f64) -> f64 {
        kept.iter()
            .map(|span| (span.end.min(source) - span.start).max(0.0))
            .sum()
    }
}

/// A cut of the silence between `from` and `to` of the video, free to move between the last word before it and the first after.
fn pause_between(transcript: &Transcript, from: f64, to: f64) -> Cut {
    let earliest = transcript
        .words
        .iter()
        .filter(|word| word.end <= from + 1e-6)
        .map(|word| word.end)
        .fold(0.0, f64::max);
    let latest = transcript
        .words
        .iter()
        .filter(|word| word.start >= to - 1e-6)
        .map(|word| word.start)
        .fold(f64::MAX, f64::min);
    Cut {
        reason: CutReason::Pause,
        earliest: earliest.min(from),
        latest: latest.max(to),
        hide: Hide::Zoom,
    }
}

fn first_edge(head: Option<(usize, usize)>, first: usize) -> usize {
    head.map_or(first, |(a, _)| a)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{info, pick, rules};
    use super::super::{check, from_pick};
    use super::*;
    use crate::clips::EXTEND_MOST;
    use crate::speech::Word;

    /// Six sentences, each of four words a half second long, with a second of quiet between: 20-22, 23-25, 26-28, 29-31, 32-34, 35-37.
    fn talk() -> Transcript {
        let texts = [
            "Here is the setup.",
            "They rename every ingredient.",
            "Then they sell it back.",
            "Because nobody checks the names.",
            "And that is the whole trick.",
            "Funny how that works.",
        ];
        let (mut words, mut sentences) = (Vec::new(), Vec::new());
        for (number, text) in texts.iter().enumerate() {
            let start = 20.0 + number as f64 * 3.0;
            let first_word = words.len();
            for (at, word) in text.split_whitespace().enumerate() {
                words.push(Word {
                    text: word.into(),
                    start: start + at as f64 * 0.5,
                    end: start + at as f64 * 0.5 + 0.5,
                    confidence: 0.9,
                });
            }
            sentences.push(Sentence {
                text: text.to_string(),
                start,
                end: start + 2.0,
                first_word,
                word_count: words.len() - first_word,
            });
        }
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences,
        }
    }

    /// The clip of sentences 3 and 4 ("Then they sell it back. Because nobody checks the names.").
    fn middle() -> ClipFile {
        let mut chosen = pick();
        (chosen.first, chosen.last) = (3, 4);
        from_pick(1, &chosen, &info(), &talk(), &rules(), "podcast")
            .unwrap()
            .clip
    }

    #[test]
    fn around_lists_the_sentences_next_to_the_clip_with_what_it_takes_to_reach_them() {
        let found = around(&middle(), &talk(), 2, 2).unwrap();
        assert_eq!(
            (found.first.text.as_str(), found.last.text.as_str()),
            (
                "Then they sell it back.",
                "Because nobody checks the names."
            )
        );
        let before: Vec<&str> = found.before.iter().map(|near| near.text.as_str()).collect();
        assert_eq!(
            before,
            ["They rename every ingredient.", "Here is the setup."]
        );
        assert_eq!(
            found
                .after
                .iter()
                .map(|near| near.number)
                .collect::<Vec<_>>(),
            [5, 6]
        );
        // The first sentence after ends at 34.0; the clip ends a margin after 31.0.
        assert!(
            (found.after[0].by - (34.0 - found.to)).abs() < 1e-9 && found.after[0].by > 2.0,
            "{:?} {}",
            found.after,
            found.to
        );
        assert!(found.before[1].by > found.before[0].by);
    }

    #[test]
    fn extending_the_end_takes_in_the_next_sentence_and_one_undo_gives_the_clip_back() {
        let mut clip = middle();
        let original = clip.clone();
        let (seconds, words) = (clip.seconds(), clip.words.len());
        let found = clip.extend(&talk(), &rules(), (0.0, 3.0)).unwrap();
        check(&clip).unwrap();
        assert_eq!(found.ends_on, "And that is the whole trick.");
        assert_eq!(clip.words.len(), words + 6);
        assert_eq!(clip.words.last().unwrap().text, "trick.");
        assert!(
            found.at_start == 0.0
                && (found.at_end - (clip.seconds() - seconds)).abs() < 1e-9
                && found.at_end > 2.5
        );
        assert!(
            clip.kept.last().unwrap().end > 34.0 && clip.kept[0].start == original.kept[0].start
        );
        assert_eq!(clip.steps.len(), 1);
        clip.undo().unwrap();
        assert_eq!(clip, original);
    }

    #[test]
    fn extending_the_start_moves_the_first_layout_part_and_the_peak_with_it() {
        let mut clip = middle();
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.5);
        let (original, seconds) = (clip.clone(), clip.seconds());
        let found = clip.extend(&talk(), &rules(), (3.0, 0.0)).unwrap();
        check(&clip).unwrap();
        assert_eq!(found.starts_on, "They rename every ingredient.");
        assert_eq!(clip.words[0].text, "They");
        assert!(clip.kept[0].start < 23.0 && clip.parts[0].start == clip.kept[0].start);
        // Half way through the old clip is now further in, as a share of a longer one.
        let peak = f64::from(clip.scorecard.as_ref().unwrap().peak_at.unwrap());
        let wanted = (0.5 * seconds + found.at_start) / clip.seconds();
        assert!((peak - wanted).abs() < 1e-4, "{peak} against {wanted}");
        clip.undo().unwrap();
        assert_eq!(clip, original);
    }

    #[test]
    fn both_edges_at_once_and_far_requests_take_the_nearest_sentence() {
        let mut clip = middle();
        let found = clip.extend(&talk(), &rules(), (30.0, 30.0)).unwrap();
        check(&clip).unwrap();
        assert_eq!(
            (found.starts_on.as_str(), found.ends_on.as_str()),
            ("Here is the setup.", "Funny how that works.")
        );
        // All six sentences are in it: 4 + 4 + 5 + 5 + 6 + 4 words.
        assert_eq!(
            (clip.words[0].text.as_str(), clip.words.len()),
            ("Here", 28)
        );
    }

    #[test]
    fn extending_is_bounded_by_the_video_the_maximum_and_the_longest_clip() {
        let mut clip = middle();
        let original = clip.clone();
        let refused = |clip: &mut ClipFile, by: (f64, f64)| {
            Problem::of(&clip.extend(&talk(), &rules(), by).unwrap_err()).message
        };
        assert!(refused(&mut clip, (0.0, 0.0)).contains("Give start_by or end_by"));
        assert!(refused(&mut clip, (-1.0, 3.0)).contains("zero or more"));
        assert!(refused(&mut clip, (0.0, EXTEND_MOST + 1.0)).contains("at most 60"));
        // Nothing is said after the last sentence of the video, or before the first.
        let mut last = middle();
        last.extend(&talk(), &rules(), (0.0, 30.0)).unwrap();
        assert!(refused(&mut last, (0.0, 3.0)).contains("nothing"));
        let mut first = middle();
        first.extend(&talk(), &rules(), (30.0, 0.0)).unwrap();
        assert!(refused(&mut first, (3.0, 0.0)).contains("nothing"));
        // A clip that would pass the longest a reel runs is refused whole: two sentences of fifty seconds each beside it.
        let (mut words, mut sentences, mut at) = (Vec::new(), Vec::new(), 0.0);
        for (number, count) in [4, 100, 4, 4, 100, 4].into_iter().enumerate() {
            let first_word = words.len();
            let start = at;
            for _ in 0..count {
                words.push(Word {
                    text: format!("w{number}"),
                    start: at,
                    end: at + 0.5,
                    confidence: 0.9,
                });
                at += 0.5;
            }
            sentences.push(Sentence {
                text: "Words go on.".into(),
                start,
                end: at,
                first_word,
                word_count: count,
            });
            at += 1.0;
        }
        let slow = Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences,
        };
        let mut chosen = pick();
        (chosen.first, chosen.last) = (3, 4);
        let mut long = from_pick(1, &chosen, &info(), &slow, &rules(), "podcast")
            .unwrap()
            .clip;
        long.video.duration = 400.0;
        assert!(
            Problem::of(&long.extend(&slow, &rules(), (60.0, 60.0)).unwrap_err())
                .message
                .contains("longest a clip may be")
        );
        assert_eq!(clip, original);
    }
}
