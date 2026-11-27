//! The shape of a gaming clip: 10 to 30 seconds, the payoff 8 to 13 seconds in, and the clip ending a beat after the reaction peaks.
//!
//! The reels that did best in the study of 304 gaming reels were 24 s long against 30 for the rest, reached the payoff at about 12 s
//! (18 s for the rest) and held the last beat for a second or two (7 s of tail for the best, 10 for the rest). The model finds the
//! moment and the sentences around it; this finds the payoff inside them from the signals, ends the clip 1 to 2 s after the reaction's
//! peak (on the end of a word, never in the middle of one) and gives the payoff the setup it needs when the lines before it belong to it.

use super::windows::Signals;
use crate::picks::{Adjustment, Pick};
use crate::speech::{Sentence, Transcript, Word};

/// The clip is at least this long and at most this.
pub const SHORTEST: f64 = 10.0;
pub const LONGEST: f64 = 30.0;
/// The payoff comes this many seconds into the clip, or earlier; and when the moment has the lines for it, not much earlier than the
/// least.
pub const PAYOFF_BY: f64 = 12.5;
pub const PAYOFF_AT_LEAST: f64 = 8.0;
/// Seconds kept after the reaction's peak: the clip ends this long after it, at least and at most (a word that is being said at the end
/// is finished, up to [`FINISH_WORD`] more).
pub const TAIL: (f64, f64) = (1.0, 2.0);
pub const FINISH_WORD: f64 = 0.5;
/// The most seconds a kept part is stretched to reach the times of a pick.
const STRETCH: f64 = 7.0;
/// The reaction is over when the live signal has been under this share of the peak.
const OVER: f32 = 0.45;
/// A payoff needs at least this much signal.
const LEAST: f32 = 0.2;
/// Lines before the payoff belong to it when each follows the one before with a gap shorter than this.
const CONTINUOUS: f64 = 2.5;

/// Words spoken in each second of the stream (the seconds a word starts in), over a window of 2 seconds, as words a second.
pub fn speech_rates(words: &[Word], seconds: usize) -> Vec<f32> {
    let mut starts = vec![0.0f32; seconds + 2];
    for word in words {
        if let Some(slot) = starts.get_mut(word.start as usize) {
            *slot += 1.0;
        }
    }
    (0..seconds)
        .map(|at| (starts[at] + starts[at + 1]) / 2.0)
        .collect()
}

/// The usual pace of speech where there is speech: the middle of the seconds that have words.
pub fn usual_rate(rates: &[f32]) -> f32 {
    let mut talking: Vec<f32> = rates.iter().copied().filter(|rate| *rate > 0.0).collect();
    talking.sort_by(f32::total_cmp);
    talking.get(talking.len() / 2).copied().unwrap_or(0.0)
}

/// Where a clip's payoff is, from the signals, in seconds of the stream, and how strong it is: the first of the strongest seconds.
pub fn payoff(strengths: &[f32], start: f64, end: f64) -> Option<(f64, f32)> {
    let (from, to) = ((start + 1.5).ceil() as usize, (end - 0.5).floor() as usize);
    if from >= to || to >= strengths.len() {
        return None;
    }
    // The first of the strongest seconds: a reaction builds, and its start is the payoff.
    let best = (from..=to).fold((from, 0.0f32), |best, second| {
        if strengths[second] > best.1 + 1e-6 {
            (second, strengths[second])
        } else {
            best
        }
    });
    (best.1 >= LEAST).then_some((best.0 as f64, best.1))
}

/// The second the reaction peaks at: the strongest second of what is happening live (the sound and the face) near the payoff the signals
/// found, or the payoff itself when nothing live is strong there (a chat that reacted to a silent cutscene).
pub fn peak(live: &[f32], at: f64) -> usize {
    let (from, to) = ((at - 2.0).max(0.0) as usize, ((at + 5.0) as usize).min(live.len().saturating_sub(1)));
    let top = (from..=to).fold((at as usize, 0.0f32), |best, second| {
        if live[second] > best.1 + 1e-6 {
            (second, live[second])
        } else {
            best
        }
    });
    if top.1 >= LEAST {
        top.0
    } else {
        at as usize
    }
}

/// Where the reaction that peaks at `peak` is over: the first second after it with the live signal down under [`OVER`] of the peak (the
/// reaction ran to the start of that second).
pub fn reaction_end(live: &[f32], peak: usize) -> f64 {
    let height = live[peak];
    for second in peak + 1..live.len().min(peak + 12) {
        if live[second] < OVER * height {
            return second as f64;
        }
    }
    (peak + 12).min(live.len()) as f64
}

/// The sentence start nearest to `target` inside `[low, high]`, else the word start after a pause nearest to it, else any word start,
/// else `target`.
fn start_near(target: f64, low: f64, high: f64, sentences: &[Sentence], words: &[Word]) -> f64 {
    let nearest = |times: Vec<f64>| {
        times
            .into_iter()
            .filter(|t| *t >= low && *t <= high)
            .min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()))
    };
    let after_pause: Vec<f64> = words
        .iter()
        .enumerate()
        .filter(|(at, word)| *at == 0 || word.start - words[*at - 1].end >= 0.35)
        .map(|(_, word)| word.start)
        .collect();
    nearest(sentences.iter().map(|s| s.start).collect())
        .or_else(|| nearest(after_pause))
        .or_else(|| nearest(words.iter().map(|w| w.start).collect()))
        .unwrap_or(target)
}

/// Where a clip that is to end at `target` ends: after the word being said then (when it ends within [`FINISH_WORD`]), else after the
/// last word that ends before it (not earlier than `least`), else at `target` itself. A little breath, 0.15 s, after the word.
pub fn end_at(target: f64, least: f64, words: &[Word]) -> f64 {
    let holding = words
        .iter()
        .find(|word| word.start < target && word.end > target);
    if let Some(word) = holding {
        if word.end - target <= FINISH_WORD {
            return word.end + 0.15;
        }
        // Cut before the word instead, at the end of the last word that finished: not mid-word.
        let before = words
            .iter()
            .map(|w| w.end)
            .filter(|end| *end <= word.start + 0.01)
            .max_by(f64::total_cmp);
        return match before {
            Some(end) if end >= least => end + 0.15,
            _ => word.end + 0.15,
        };
    }
    target
}

/// The start of the setup that goes with a payoff at `payoff`: back over the lines before it while they follow each other without a gap
/// (they are one stretch of talk with it), until the payoff is [`PAYOFF_AT_LEAST`] seconds in, never more than [`PAYOFF_BY`]. `start` is
/// where the clip starts now; the result is that or earlier.
pub fn setup_start(payoff: f64, start: f64, sentences: &[Sentence]) -> f64 {
    if payoff - start >= PAYOFF_AT_LEAST {
        return start;
    }
    let (mut at, mut next) = (start, start);
    // The sentences that begin before the clip does, nearest first.
    let mut before: Vec<&Sentence> = sentences.iter().filter(|s| s.start < start - 0.05).collect();
    before.sort_by(|a, b| b.start.total_cmp(&a.start));
    for sentence in before {
        if payoff - at >= PAYOFF_AT_LEAST
            || payoff - sentence.start > PAYOFF_BY
            || next - sentence.end > CONTINUOUS
        {
            break;
        }
        at = sentence.start;
        next = sentence.start;
    }
    at
}

/// The new start and end of a clip that was picked as `start` to `end`, and where its payoff (the reaction's peak) is, when the signals
/// show one.
pub fn shaped(
    strengths: &[f32],
    live: &[f32],
    transcript: &Transcript,
    start: f64,
    end: f64,
    duration: f64,
) -> (f64, f64, Option<f64>) {
    let sentences = &transcript.sentences;
    let words = &transcript.words;
    let Some((first, _)) = payoff(strengths, start, end) else {
        // No payoff that the signals can show: keep the length in bounds and leave the rest.
        return (
            bounded_start(start, end, sentences, words),
            end.min(start + LONGEST),
            None,
        );
    };
    let top = if live.len() == strengths.len() { peak(live, first) } else { first as usize };
    let at = top as f64;
    let reaction = if live.len() == strengths.len() && live[top] >= LEAST {
        reaction_end(live, top)
    } else {
        at + TAIL.1
    };
    // The clip ends a beat after the reaction's peak: at least TAIL.0, at most TAIL.1, near where the reaction died away.
    let target = (reaction + 0.3).clamp(at + TAIL.0, at + TAIL.1);
    let new_end = end_at(target, at + TAIL.0 - 0.3, words)
        .min(end.max(target + FINISH_WORD + 0.2))
        .min(duration);
    // The setup: kept to what the payoff needs. A start that is more than PAYOFF_BY before it moves forward to the nearest sentence; one
    // that is less than PAYOFF_AT_LEAST gets the lines before it, when they belong to it.
    let mut new_start = start;
    if at - new_start > PAYOFF_BY {
        new_start = start_near(at - PAYOFF_BY + 2.0, at - PAYOFF_BY - 0.5, at - 3.0, sentences, words).max(start);
    } else {
        new_start = setup_start(at, start, sentences);
    }
    // Long enough to be a clip: more setup, from the sentence starts before it.
    if new_end - new_start < SHORTEST {
        let want = new_end - SHORTEST;
        let earlier = start_near(want, want - 5.0, want.min(new_start - 0.5), sentences, words);
        new_start = if earlier < new_start { earlier } else { want.min(new_start) };
    }
    // And not longer than the longest.
    if new_end - new_start > LONGEST {
        new_start = start_near(new_end - LONGEST, new_end - LONGEST, new_end - LONGEST + 5.0, sentences, words)
            .max(new_end - LONGEST);
    }
    (new_start.max(0.0), new_end, Some(at))
}

fn bounded_start(start: f64, end: f64, sentences: &[Sentence], words: &[Word]) -> f64 {
    if end - start > LONGEST {
        start_near(
            end - LONGEST,
            end - LONGEST,
            end - LONGEST + 5.0,
            sentences,
            words,
        )
        .max(end - LONGEST)
    } else {
        start
    }
}

/// Cuts the kept parts of a cleaned clip to `from` to `to` (a clip file is made from whole sentences, and a sentence can run on for
/// many seconds past the reaction). Parts that fall outside go, and the cuts between parts that stay.
pub fn trim_kept(cleaned: &mut crate::clips::cleanup::Cleaned, from: f64, to: f64) {
    use crate::clips::Span;
    let mut kept: Vec<Span> = Vec::new();
    let mut cuts = Vec::new();
    let mut last: Option<usize> = None;
    for (index, span) in cleaned.kept.iter().enumerate() {
        let (start, end) = (span.start.max(from), span.end.min(to));
        if end - start < 0.05 {
            continue;
        }
        if let Some(before) = last {
            cuts.extend(cleaned.cuts.get(before).cloned());
        }
        kept.push(Span { start, end });
        last = Some(index);
    }
    if kept.is_empty() {
        return;
    }
    // A clip that starts before its first spoken word (a cutscene, a silent walk up to the moment) or ends after the last one (the
    // reaction is a laugh with no words) keeps that picture: the kept part is stretched to the times, by no more than a few seconds.
    let last = kept.len() - 1;
    if from < kept[0].start && kept[0].start - from <= STRETCH {
        kept[0].start = from;
    }
    if to > kept[last].end && to - kept[last].end <= STRETCH {
        kept[last].end = to;
    }
    cleaned.before = Span {
        start: cleaned.before.start.max(from),
        end: cleaned.before.end.min(to).max(from + 0.05),
    };
    cleaned.kept = kept;
    cleaned.cuts = cuts;
}

/// Takes out of `picks` any that overlap an earlier (better) one by more than a third of the shorter, since the same reaction picked
/// twice is one clip.
pub fn without_repeats(picks: &mut Vec<Pick>) {
    let mut kept: Vec<(f64, f64)> = Vec::new();
    picks.retain(|pick| {
        let length = pick.end - pick.start;
        let repeat = kept.iter().any(|(start, end)| {
            let overlap = (pick.end.min(*end) - pick.start.max(*start)).max(0.0);
            overlap > 1.0 && overlap > length.min(end - start) / 3.0
        });
        if !repeat {
            kept.push((pick.start, pick.end));
        }
        !repeat
    });
}

/// Shapes every pick of a gaming video by the signals: the clip's payoff, the tail after it and the length. `Pick::first` and `last` are
/// moved to the sentences the new times start and end in, and the change is told in the pick's adjustments, with no points.
pub fn apply(picks: &mut [Pick], transcript: &Transcript, signals: &Signals, duration: f64) {
    let strengths = signals.strengths();
    let live = signals.live();
    for pick in picks {
        let (start, end) = (pick.start, pick.end);
        let (new_start, new_end, at) = shaped(&strengths, &live, transcript, start, end, duration);
        if (new_start - start).abs() < 0.05 && (new_end - end).abs() < 0.05 && at.is_none() {
            continue;
        }
        pick.start = new_start;
        pick.end = new_end;
        let sentences = &transcript.sentences;
        if let Some(first) = sentences.iter().position(|s| s.end > new_start + 0.05) {
            pick.first = first + 1;
        }
        if let Some(last) = sentences.iter().rposition(|s| s.start < new_end - 0.05) {
            pick.last = (last + 1).max(pick.first);
        }
        pick.peak_at =
            at.map(|at| (((at - new_start) / (new_end - new_start)).clamp(0.0, 1.0)) as f32);
        let note = match at {
            Some(at) => format!(
                "gaming shape: the reaction peaks at {:.0} s of {:.0}; the clip ends {:.1} s after the peak (it was {:.0} s), the clip {:.0} s long (it was {:.0})",
                at - new_start,
                new_end - new_start,
                new_end - at,
                end - at,
                new_end - new_start,
                end - start
            ),
            None => format!("gaming shape: no payoff in the signals; kept to {:.0} s (it was {:.0})", new_end - new_start, end - start),
        };
        pick.adjustments.push(Adjustment {
            points: 0.0,
            reason: note,
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn word(text: &str, start: f64, end: f64) -> Word {
        Word {
            text: text.into(),
            start,
            end,
            confidence: 0.9,
        }
    }

    /// A word a second from 0 to `seconds`, and a sentence of eight words each.
    fn talk(seconds: usize) -> Transcript {
        let words: Vec<Word> = (0..seconds)
            .map(|i| word("w", i as f64, i as f64 + 0.8))
            .collect();
        let sentences = (0..seconds / 8)
            .map(|i| Sentence {
                text: "w ".repeat(8),
                start: (i * 8) as f64,
                end: (i * 8 + 8) as f64 - 0.2,
                first_word: i * 8,
                word_count: 8,
            })
            .collect();
        Transcript {
            language: "en".into(),
            model: "x".into(),
            words,
            sentences,
        }
    }

    pub(crate) fn a_pick_scored(start: f64, end: f64, total: f32) -> Pick {
        Pick { total, ..a_pick(start, end, 1, 1) }
    }

    fn a_pick(start: f64, end: f64, first: usize, last: usize) -> Pick {
        use crate::picks::{Category, Scores};
        Pick {
            first,
            last,
            start,
            end,
            category: Category::Funny,
            scores: Scores {
                hook: 5,
                moment: 5,
                stands_alone: 5,
                energy: 5,
                share: 5,
            },
            total: 5.0,
            title: "Speed screams".into(),
            reason: "He screams.".into(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            nudge: 0.0,
            adjustments: Vec::new(),
            early_energy: None,
            peak_at: None,
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
            opening_note: None,
        }
    }

    fn strengths(len: usize, peaks: &[(usize, f32)]) -> Vec<f32> {
        let mut out = vec![0.0; len];
        for (at, value) in peaks {
            out[*at] = *value;
        }
        out
    }

    #[test]
    fn the_payoff_is_the_first_of_the_strongest_seconds_and_a_weak_signal_is_no_payoff() {
        assert_eq!(
            payoff(
                &strengths(100, &[(40, 0.9), (41, 0.9), (60, 0.5)]),
                30.0,
                70.0
            ),
            Some((40.0, 0.9))
        );
        assert_eq!(payoff(&strengths(100, &[(40, 0.1)]), 30.0, 70.0), None);
        // Not in the first second and a half, which is the clip's own opening.
        assert_eq!(payoff(&strengths(100, &[(30, 0.9)]), 30.0, 70.0), None);
    }

    #[test]
    fn the_reaction_is_over_when_the_signal_has_been_down_for_two_seconds() {
        let s = strengths(
            100,
            &[
                (40, 1.0),
                (41, 0.8),
                (42, 0.5),
                (43, 0.1),
                (44, 0.1),
                (47, 0.9),
            ],
        );
        assert_eq!(reaction_end(&s, 40), 43.0);
    }

    #[test]
    fn a_long_clip_is_cut_after_the_payoff_and_starts_a_few_sentences_before_it() {
        // A 56 s pick with the payoff at 40 s: the tail is cut to the reaction, the setup to about 12 s.
        let transcript = talk(100);
        let s = strengths(100, &[(40, 1.0), (41, 0.9), (42, 0.5)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 8.0, 64.0, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(end >= 41.5 && end <= 44.5, "{end}");
        assert!(
            40.0 - start <= PAYOFF_BY + 0.01 && 40.0 - start >= 5.0,
            "{start}"
        );
        assert!(end - start >= SHORTEST && end - start <= LONGEST);
        // The start is a sentence start.
        assert!(
            transcript
                .sentences
                .iter()
                .any(|s| (s.start - start).abs() < 1e-9),
            "{start}"
        );
    }

    #[test]
    fn a_clip_with_the_payoff_early_keeps_its_start_and_is_made_long_enough() {
        let transcript = talk(100);
        let s = strengths(100, &[(23, 1.0)]);
        let (start, end, _) = shaped(&s, &s, &transcript, 16.0, 40.0, 100.0);
        assert!(
            start <= 16.0,
            "the start is not moved later when the clip is short"
        );
        assert!(
            end <= 30.0 && end - start >= SHORTEST - 0.01,
            "{start} {end}"
        );
        // A payoff in the first seconds of a pick still gets a clip of the least length, with the setup taken from before the pick.
        let one = strengths(100, &[(52, 1.0)]);
        let (start, end, _) = shaped(
            &one,
            &one,
            &transcript,
            50.0,
            60.0,
            100.0,
        );
        assert!(
            end - start >= SHORTEST - 0.01 && start < 50.0,
            "{start} {end}"
        );
    }

    #[test]
    fn the_clip_ends_one_to_two_seconds_after_the_peak_and_never_in_the_middle_of_a_word() {
        let transcript = talk(100);
        // A scream that peaks at 40 and dies away over four seconds.
        let s = strengths(100, &[(40, 1.0), (41, 0.9), (42, 0.8), (43, 0.7), (44, 0.2)]);
        let (_, end, at) = shaped(&s, &s, &transcript, 28.0, 52.0, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(end - 40.0 >= 1.0 && end - 40.0 <= 2.0 + FINISH_WORD + 0.2, "{end}");
        assert!(
            !transcript.words.iter().any(|w| w.start + 0.01 < end && w.end - 0.01 > end),
            "{end} is inside a word"
        );
        // The same reaction with the words pushed so that a word runs over the end: the clip ends after the word, or before it.
        let mut late = transcript.clone();
        for word in &mut late.words {
            word.start += 0.5;
            word.end += 0.5;
        }
        let (_, end, _) = shaped(&s, &s, &late, 28.0, 52.0, 100.0);
        assert!(
            !late.words.iter().any(|w| w.start + 0.01 < end && w.end - 0.01 > end),
            "{end} is inside a word"
        );
        assert!(end - 40.0 <= 2.0 + FINISH_WORD + 0.2 && end - 40.0 >= 0.8, "{end}");
    }

    #[test]
    fn a_payoff_with_no_setup_gets_the_lines_before_it_when_they_run_on_from_them() {
        let transcript = talk(100);
        // The pick starts at 38 and the peak is at 40: the sentences before it (32 to 39.8, 24 to 31.8) are the same stretch of talk.
        let s = strengths(100, &[(40, 1.0), (41, 0.9)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 38.0, 48.0, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(start <= 32.0 && 40.0 - start >= PAYOFF_AT_LEAST, "{start}");
        assert!(end - start <= LONGEST);
        // Lines that are far before it (a gap of seconds) are another moment: not added, and only the clip's least length is made up.
        let gappy = Transcript {
            language: "en".into(),
            model: "x".into(),
            words: vec![word("a", 20.0, 20.5), word("b", 38.0, 38.8), word("c", 40.0, 40.8), word("d", 41.0, 41.8)],
            sentences: vec![
                Sentence { text: "a".into(), start: 20.0, end: 20.5, first_word: 0, word_count: 1 },
                Sentence { text: "b c d".into(), start: 38.0, end: 41.8, first_word: 1, word_count: 3 },
            ],
        };
        assert_eq!(setup_start(40.0, 38.0, &gappy.sentences), 38.0);
    }

    #[test]
    fn the_speech_rate_is_words_a_second_over_two_seconds_and_the_usual_is_only_where_there_is_speech(
    ) {
        let words: Vec<Word> = (0..40)
            .map(|i| word("w", 10.0 + i as f64 * 0.25, 10.2 + i as f64 * 0.25))
            .collect();
        let rates = speech_rates(&words, 30);
        // Four words a second for ten seconds, nothing before it.
        assert_eq!(rates[5], 0.0);
        assert!((rates[12] - 4.0).abs() < 1e-6, "{}", rates[12]);
        assert!((usual_rate(&rates) - 4.0).abs() < 0.6);
        assert_eq!(usual_rate(&[0.0, 0.0]), 0.0);
    }

    #[test]
    fn apply_moves_the_pick_and_says_so_without_points() {
        use crate::gaming::audio;
        let transcript = talk(100);
        let n = 100;
        let mut audio = audio::Track {
            level: vec![-30.0; n],
            jump: vec![0.0; n],
            loud: vec![0.0; n],
            scream: vec![0.0; n],
            laugh: vec![0.0; n],
            burst: vec![0.0; n],
        };
        audio.scream[40] = 1.0;
        audio.loud[40] = 1.0;
        let signals = Signals {
            version: 1,
            seconds: n,
            audio,
            chat: None,
            visual: None,
            lag: None,
        };
        let mut picks = vec![a_pick(8.0, 64.0, 2, 8)];
        apply(&mut picks, &transcript, &signals, 100.0);
        let pick = &picks[0];
        assert!(
            pick.end - pick.start <= LONGEST && pick.end < 50.0,
            "{} {}",
            pick.start,
            pick.end
        );
        assert!(pick.peak_at.unwrap() > 0.4 && pick.peak_at.unwrap() < 0.9);
        assert_eq!(pick.adjustments.last().unwrap().points, 0.0);
        assert!(pick
            .adjustments
            .last()
            .unwrap()
            .reason
            .contains("peaks at"));
        assert!(pick.first >= 2 && pick.last >= pick.first);
    }

    #[test]
    fn the_same_reaction_picked_twice_is_one_clip_and_the_better_one_stays() {
        let mut picks = vec![
            a_pick(5472.0, 5489.0, 1, 3),
            a_pick(5475.0, 5489.0, 2, 3),
            a_pick(7000.0, 7015.0, 9, 10),
            a_pick(5488.0, 5500.0, 3, 4),
        ];
        without_repeats(&mut picks);
        assert_eq!(
            picks.iter().map(|p| p.start as u32).collect::<Vec<_>>(),
            [5472, 7000, 5488]
        );
    }

    #[test]
    fn a_cleaned_clip_is_cut_to_the_times_and_the_cuts_between_parts_that_go_go_too() {
        use crate::clips::cleanup::Cleaned;
        use crate::clips::{Cut, CutReason, Hide, Span};
        let cut = |at: f64| Cut {
            reason: CutReason::Pause,
            earliest: at,
            latest: at + 0.5,
            hide: Hide::Zoom,
        };
        let mut cleaned = Cleaned {
            before: Span {
                start: 10.0,
                end: 60.0,
            },
            kept: vec![
                Span {
                    start: 10.0,
                    end: 20.0,
                },
                Span {
                    start: 21.0,
                    end: 40.0,
                },
                Span {
                    start: 41.0,
                    end: 60.0,
                },
            ],
            cuts: vec![cut(20.0), cut(40.0)],
        };
        trim_kept(&mut cleaned, 15.0, 35.0);
        assert_eq!(
            cleaned.kept,
            [
                Span {
                    start: 15.0,
                    end: 20.0
                },
                Span {
                    start: 21.0,
                    end: 35.0
                }
            ]
        );
        // Times beyond what was kept (a silent lead-in, a reaction with no words) are given back, a few seconds at most.
        let mut longer = Cleaned {
            before: Span {
                start: 20.0,
                end: 30.0,
            },
            kept: vec![Span {
                start: 20.0,
                end: 30.0,
            }],
            cuts: vec![],
        };
        trim_kept(&mut longer, 16.0, 33.0);
        assert_eq!(
            longer.kept,
            [Span {
                start: 16.0,
                end: 30.0 + 3.0
            }]
        );
        let mut too_far = Cleaned {
            before: Span {
                start: 40.0,
                end: 50.0,
            },
            kept: vec![Span {
                start: 40.0,
                end: 50.0,
            }],
            cuts: vec![],
        };
        trim_kept(&mut too_far, 20.0, 60.0);
        assert_eq!(
            too_far.kept,
            [Span {
                start: 40.0,
                end: 50.0
            }]
        );
        assert_eq!(cleaned.cuts.len(), 1);
        assert_eq!((cleaned.before.start, cleaned.before.end), (15.0, 35.0));
        // Nothing of the clip inside the times: left alone.
        let mut same = cleaned.clone();
        trim_kept(&mut same, 100.0, 120.0);
        assert_eq!(same, cleaned);
    }

    #[test]
    fn a_pick_with_no_signal_is_only_kept_inside_the_longest() {
        let transcript = talk(100);
        let (start, end, at) = shaped(&vec![0.0; 100], &vec![0.0; 100], &transcript, 0.0, 50.0, 100.0);
        assert_eq!(at, None);
        assert!(end - start <= LONGEST + 0.01);
    }
}
