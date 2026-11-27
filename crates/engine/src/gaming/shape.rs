//! The shape of a gaming clip: 10 to 30 seconds, the payoff at about 12 s, and the clip ending right after the reaction.
//!
//! The reels that did best in the study of 304 gaming reels were 24 s long against 30 for the rest, reached the payoff at about 12 s
//! (18 s for the rest) and held the last beat for a second or two (7 s of tail for the best, 10 for the rest). The model finds the
//! moment and the sentences around it; this finds the payoff inside them from the signals, takes off the tail after the reaction, and
//! keeps the setup short.

use super::windows::Signals;
use crate::picks::{Adjustment, Pick};
use crate::speech::{Sentence, Transcript, Word};

/// The clip is at least this long and at most this.
pub const SHORTEST: f64 = 10.0;
pub const LONGEST: f64 = 30.0;
/// The payoff comes this many seconds into the clip, or earlier.
pub const PAYOFF_BY: f64 = 12.5;
/// Seconds kept after the payoff's peak: at least this, and at most this.
pub const TAIL: (f64, f64) = (1.5, 3.5);
/// The most seconds a kept part is stretched to reach the times of a pick.
const STRETCH: f64 = 7.0;
/// The reaction is over when the signal has been under this share of the peak for two seconds (the signals are smoothed over a few
/// seconds, so half of the peak is already the reaction dying away).
const OVER: f32 = 0.5;
/// A payoff needs at least this much signal.
const LEAST: f32 = 0.2;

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

/// Where a clip's payoff is, from the signals, in seconds of the stream, and how strong it is.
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

/// Where the reaction that peaks at `peak` is over, in seconds of the stream.
pub fn reaction_end(strengths: &[f32], peak: usize) -> f64 {
    let height = strengths[peak];
    let mut quiet = 0;
    let mut last_loud = peak;
    for second in peak + 1..strengths.len().min(peak + 12) {
        if strengths[second] < OVER * height {
            quiet += 1;
            if quiet >= 2 {
                break;
            }
        } else {
            quiet = 0;
            last_loud = second;
        }
    }
    last_loud as f64 + 1.0
}

/// The sentence start nearest to `target` inside `[low, high]`, else the word start nearest to it, else `target`.
fn start_near(target: f64, low: f64, high: f64, sentences: &[Sentence], words: &[Word]) -> f64 {
    let nearest = |times: Vec<f64>| {
        times
            .into_iter()
            .filter(|t| *t >= low && *t <= high)
            .min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()))
    };
    nearest(sentences.iter().map(|s| s.start).collect())
        .or_else(|| nearest(words.iter().map(|w| w.start).collect()))
        .unwrap_or(target)
}

/// The end of the word that holds `target`, or of the nearest word end at or after it when it falls in a gap; a sentence that
/// would run on a long time after it is cut at the last word end before it instead.
fn end_near(target: f64, words: &[Word]) -> f64 {
    let after = words
        .iter()
        .map(|w| w.end)
        .filter(|end| *end >= target - 0.1)
        .min_by(f64::total_cmp);
    let before = words
        .iter()
        .map(|w| w.end)
        .filter(|end| *end <= target)
        .max_by(f64::total_cmp);
    match (before, after) {
        (_, Some(after)) if after - target <= 1.6 => after + 0.2,
        (Some(before), _) if target - before <= 3.0 => before + 0.2,
        _ => target,
    }
}

/// The new start and end of a clip that was picked as `start` to `end`, and where its payoff is, when the signals show one.
pub fn shaped(
    strengths: &[f32],
    transcript: &Transcript,
    start: f64,
    end: f64,
    duration: f64,
) -> (f64, f64, Option<f64>) {
    let sentences = &transcript.sentences;
    let words = &transcript.words;
    let Some((at, _)) = payoff(strengths, start, end) else {
        // No payoff that the signals can show: keep the length in bounds and leave the rest.
        return (
            bounded_start(start, end, sentences, words),
            end.min(start + LONGEST),
            None,
        );
    };
    let reaction = reaction_end(strengths, at as usize);
    let target = reaction.clamp(at + TAIL.0, at + TAIL.1);
    let new_end = end_near(target, words).min(end.max(target)).min(duration);
    // The setup is kept to what the payoff needs: a start that is more than PAYOFF_BY before it is moved forward to the nearest sentence.
    let mut new_start = start;
    if at - new_start > PAYOFF_BY {
        new_start = start_near(
            at - PAYOFF_BY,
            at - PAYOFF_BY - 2.5,
            at - 3.0,
            sentences,
            words,
        )
        .max(start);
    }
    // Long enough to be a clip: more setup, from the sentence starts before it.
    if new_end - new_start < SHORTEST {
        let want = new_end - SHORTEST;
        // More setup, from a sentence start before the clip, else a word start, else the time itself: a payoff in the first seconds of
        // a pick has little before it, and the stream has more.
        let earlier = start_near(want, want - 5.0, new_start - 0.5, sentences, words);
        new_start = if earlier < new_start {
            earlier
        } else {
            want.min(new_start)
        };
    }
    // And not longer than the longest.
    if new_end - new_start > LONGEST {
        new_start = start_near(
            new_end - LONGEST,
            new_end - LONGEST,
            new_end - LONGEST + 5.0,
            sentences,
            words,
        )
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
    for pick in picks {
        let (start, end) = (pick.start, pick.end);
        let (new_start, new_end, at) = shaped(&strengths, transcript, start, end, duration);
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
                "gaming shape: payoff at {:.0} s of {:.0}; the tail after the reaction is {:.1} s (it was {:.0} s), the clip {:.0} s long (it was {:.0})",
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
mod tests {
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
        let (start, end, at) = shaped(&s, &transcript, 8.0, 64.0, 100.0);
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
        let (start, end, _) = shaped(&s, &transcript, 16.0, 40.0, 100.0);
        assert!(
            start <= 16.0,
            "the start is not moved later when the clip is short"
        );
        assert!(
            end <= 30.0 && end - start >= SHORTEST - 0.01,
            "{start} {end}"
        );
        // A payoff in the first seconds of a pick still gets a clip of the least length, with the setup taken from before the pick.
        let (start, end, _) = shaped(
            &strengths(100, &[(52, 1.0)]),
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
            .contains("payoff at"));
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
        let (start, end, at) = shaped(&vec![0.0; 100], &transcript, 0.0, 50.0, 100.0);
        assert_eq!(at, None);
        assert!(end - start <= LONGEST + 0.01);
    }
}
