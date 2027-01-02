//! Making the cut: where a clip starts and ends, and what is taken out of the middle.
//!
//! A clip begins and ends on whole sentences, with a little silence on each
//! side so that no word is clipped. Inside, a silence longer than the
//! setting is cut (when the kind of video has one: a game's silences are
//! often the play), and so is every filler ("um", "uh"), with the silence
//! around it. Everything works from the word times in the transcript.

use super::{Cut, CutReason, Hide, Rules, Span};
use crate::speech::{ms, Sentence, Transcript, Word};

/// A cut shorter than this many seconds is not worth making.
const SHORTEST_CUT: f64 = 0.05;

#[derive(Debug, Clone, PartialEq)]
pub struct Cleaned {
    /// The clip from the start of its first sentence to the end of its last,
    /// with the margins and before anything is taken out of the middle.
    pub before: Span,
    /// What stays, in order.
    pub kept: Vec<Span>,
    /// What was taken out between the parts that stay: `cuts[i]` sits between `kept[i]` and `kept[i + 1]`.
    pub cuts: Vec<Cut>,
}

impl Cleaned {
    pub fn kept_seconds(&self) -> f64 {
        self.kept.iter().map(Span::seconds).sum()
    }
}

/// The sentences (numbered from 1) whose start and end are nearest to `start`
/// and `end`: a stretch of video made by hand, moved to whole sentences. Only
/// sentences that overlap the stretch count, so a stretch where nothing is
/// said (or the transcript has a hole) gives `None` rather than a far away sentence.
pub fn nearest_sentences(transcript: &Transcript, start: f64, end: f64) -> Option<(usize, usize)> {
    let inside: Vec<(usize, &Sentence)> = transcript
        .sentences
        .iter()
        .enumerate()
        .filter(|(_, sentence)| sentence.end > start && sentence.start < end)
        .collect();
    let nearest = |time: f64, edge: fn(&Sentence) -> f64| {
        inside
            .iter()
            .min_by(|(_, one), (_, other)| {
                (edge(one) - time)
                    .abs()
                    .total_cmp(&(edge(other) - time).abs())
            })
            .map(|(index, _)| index + 1)
    };
    let (first, last) = (
        nearest(start, |sentence| sentence.start)?,
        nearest(end, |sentence| sentence.end)?,
    );
    Some((first, last.max(first)))
}

/// Cuts the clip made of sentences `first` to `last` (numbered from 1, both
/// inside the transcript) out of a video `duration` seconds long.
pub fn clean(
    transcript: &Transcript,
    first: usize,
    last: usize,
    duration: f64,
    rules: &Rules,
) -> Cleaned {
    let words = &transcript.words;
    let (margin, longest_pause) = (rules.settings.margin, rules.settings.longest_pause);
    let from = transcript.sentences[first - 1].first_word;
    let after =
        transcript.sentences[last - 1].first_word + transcript.sentences[last - 1].word_count;
    // A clip that opens or closes on "um" starts at the first real word and ends at the last.
    let mut spoken: Vec<usize> = (from..after)
        .filter(|&index| !rules.is_filler(&words[index].text))
        .collect();
    // So does one that opens on "so", "well" or "okay": the thought starts on the word after, as long as
    // at least two words of the sentence are left.
    let first_ends =
        transcript.sentences[first - 1].first_word + transcript.sentences[first - 1].word_count;
    let opening: Vec<&Word> = spoken
        .iter()
        .take_while(|&&index| index < first_ends)
        .map(|&index| &words[index])
        .collect();
    spoken.drain(..crate::picks::lead_in_to_cut(&rules.lead_in, &opening));
    // A word timed after the video has ended is in none of its frames.
    spoken.retain(|&index| words[index].start < duration);
    let (head, tail) = match (spoken.first(), spoken.last()) {
        (Some(&head), Some(&tail)) => (head, tail),
        _ => (from, after - 1),
    };

    // The silence kept before a word is the margin, or half of what lies between
    // it and the word before when that is less, so that the neighbour is not clipped.
    let start_before = |index: usize| match index.checked_sub(1).map(|before| &words[before]) {
        Some(before) => words[index]
            .start
            .min((words[index].start - margin).max((before.end + words[index].start) / 2.0)),
        None => words[index].start - margin,
    };
    let end_after = |index: usize| match words.get(index + 1) {
        Some(next) => words[index]
            .end
            .max((words[index].end + margin).min((words[index].end + next.start) / 2.0)),
        None => words[index].end + margin,
    };
    // Whole milliseconds, like the word times they come from, so the files hold no 273.15999999999997. The video's own length
    // need not be whole: rounding must not carry an end past it, which would leave a clip that cannot be opened.
    let last_ms = (duration * 1000.0).floor() / 1000.0;
    let (start, end) = (
        ms(start_before(head).max(0.0).min(last_ms)),
        ms(end_after(tail).min(last_ms)),
    );
    let before = Span {
        start: ms(start_before(from).max(0.0).min(last_ms)),
        end: ms(end_after(after - 1).min(last_ms)),
    };

    let mut kept = Vec::new();
    let mut cuts = Vec::new();
    let mut open = start;
    for pair in spoken.windows(2) {
        let (spoken_before, spoken_after) = (&words[pair[0]], &words[pair[1]]);
        let fillers = &words[pair[0] + 1..pair[1]];
        if fillers.is_empty()
            && !longest_pause
                .is_some_and(|longest| spoken_after.start - spoken_before.end > longest)
        {
            continue;
        }
        // Take out the silence but leave the margin on both sides, and
        // never leave part of a filler behind just to keep the margin.
        let (mut cut_from, mut cut_to) = (spoken_before.end + margin, spoken_after.start - margin);
        if let (Some(first_filler), Some(last_filler)) = (fillers.first(), fillers.last()) {
            cut_from = cut_from.min(first_filler.start).max(spoken_before.end);
            cut_to = cut_to.max(last_filler.end).min(spoken_after.start);
        }
        let (cut_from, cut_to) = (ms(cut_from), ms(cut_to));
        if cut_to - cut_from < SHORTEST_CUT || cut_from <= open {
            continue;
        }
        kept.push(Span {
            start: open,
            end: cut_from,
        });
        cuts.push(Cut {
            reason: if fillers.is_empty() {
                CutReason::Pause
            } else {
                CutReason::Filler
            },
            earliest: spoken_before.end,
            latest: spoken_after.start,
            hide: Hide::Zoom,
        });
        open = cut_to;
    }
    kept.push(Span { start: open, end });
    Cleaned { before, kept, cuts }
}

#[cfg(test)]
mod tests {
    use super::super::tests::rules;
    use super::*;
    use crate::speech::Word;

    /// Sentences of words given as (text, start, end); each inner list is one sentence.
    fn talk(sentences: &[&[(&str, f64, f64)]]) -> Transcript {
        let mut words = Vec::new();
        let mut made = Vec::new();
        for sentence in sentences {
            let first_word = words.len();
            words.extend(sentence.iter().map(|&(text, start, end)| Word {
                text: text.into(),
                start,
                end,
                confidence: 1.0,
            }));
            made.push(Sentence {
                text: sentence
                    .iter()
                    .map(|word| word.0)
                    .collect::<Vec<_>>()
                    .join(" "),
                start: sentence[0].1,
                end: sentence[sentence.len() - 1].2,
                first_word,
                word_count: sentence.len(),
            });
        }
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences: made,
        }
    }

    fn spans(cleaned: &Cleaned) -> Vec<(f64, f64)> {
        cleaned
            .kept
            .iter()
            .map(|span| (ms(span.start), ms(span.end)))
            .collect()
    }

    #[test]
    fn a_clip_starts_and_ends_a_margin_outside_its_sentences() {
        let transcript = talk(&[
            &[("Before.", 1.0, 1.5)],
            &[("Hello", 5.0, 5.4), ("there.", 5.5, 6.0)],
            &[("After.", 9.0, 9.5)],
        ]);
        let cleaned = clean(&transcript, 2, 2, 100.0, &rules());
        assert_eq!(spans(&cleaned), [(4.88, 6.12)]);
        assert!(
            (cleaned.before.start - 4.88).abs() < 1e-9 && (cleaned.before.end - 6.12).abs() < 1e-9
        );
        assert!(cleaned.cuts.is_empty());
    }

    #[test]
    fn the_margin_never_runs_into_the_next_sentence_or_off_the_video() {
        // A tenth of a second between sentences: each side gets half of it.
        let transcript = talk(&[
            &[("One.", 0.05, 1.0)],
            &[("Two.", 1.1, 2.0)],
            &[("Three.", 2.05, 3.0)],
        ]);
        let cleaned = clean(&transcript, 2, 2, 3.02, &rules());
        assert_eq!(spans(&cleaned), [(1.05, 2.025)]);
        let whole = clean(&transcript, 1, 3, 3.02, &rules());
        assert_eq!(spans(&whole), [(0.0, 3.02)]);
        // A length that is not whole milliseconds: the end is not rounded up past it.
        let odd = clean(&transcript, 1, 3, 3.0199, &rules());
        assert_eq!((odd.kept[0].end, odd.before.end), (3.019, 3.019));
    }

    #[test]
    fn words_timed_past_the_end_of_the_video_do_not_carry_the_clip_there() {
        let transcript = talk(&[&[("So", 8.0, 8.4), ("then", 11.5, 11.9)], &[("Late.", 12.5, 13.0)]]);
        let cleaned = clean(&transcript, 1, 1, 10.0, &rules());
        assert_eq!(spans(&cleaned), [(7.88, 8.52)]);
        assert!(cleaned.cuts.is_empty());
        // A stretch that is all past the end has nothing in it, and still starts inside the video.
        let late = clean(&transcript, 2, 2, 10.0, &rules());
        assert_eq!((late.kept[0].start, late.kept[0].end, late.before.start), (10.0, 10.0, 10.0));
    }

    #[test]
    fn a_long_silence_is_cut_but_a_margin_is_left_on_both_sides() {
        let transcript = talk(&[
            &[("So", 10.0, 10.2), ("then", 10.3, 10.6)],
            &[("it", 12.0, 12.2), ("fell.", 12.3, 12.8)],
        ]);
        let cleaned = clean(&transcript, 1, 2, 100.0, &rules());
        assert_eq!(spans(&cleaned), [(9.88, 10.72), (11.88, 12.92)]);
        assert_eq!(cleaned.cuts.len(), 1);
        let cut = &cleaned.cuts[0];
        // Phase 6 may move the cut anywhere between the end of "then" and the start of "it".
        assert_eq!(
            (cut.reason, cut.earliest, cut.latest, cut.hide),
            (CutReason::Pause, 10.6, 12.0, Hide::Zoom)
        );
        assert!((cleaned.kept_seconds() - (0.84 + 1.04)).abs() < 1e-9);
    }

    #[test]
    fn a_pause_exactly_as_long_as_the_setting_stays() {
        let transcript = talk(&[&[("So", 0.0, 0.5), ("then", 1.7, 2.0)]]);
        assert_eq!(clean(&transcript, 1, 1, 100.0, &rules()).kept.len(), 1);
        let transcript = talk(&[&[("So", 0.0, 0.5), ("then", 1.75, 2.0)]]);
        assert_eq!(clean(&transcript, 1, 1, 100.0, &rules()).kept.len(), 2);
    }

    #[test]
    fn with_no_longest_pause_silences_stay_but_fillers_are_still_cut() {
        let mut rules = rules();
        rules.settings.longest_pause = None;
        let transcript = talk(&[&[("So", 10.0, 10.2), ("then", 20.0, 20.3)]]);
        assert_eq!(
            spans(&clean(&transcript, 1, 1, 100.0, &rules)),
            [(9.88, 20.42)]
        );
        let transcript = talk(&[&[
            ("So", 10.0, 10.2),
            ("um,", 10.6, 10.9),
            ("then", 20.0, 20.3),
        ]]);
        let cleaned = clean(&transcript, 1, 1, 100.0, &rules);
        assert_eq!(
            cleaned
                .cuts
                .iter()
                .map(|cut| cut.reason)
                .collect::<Vec<_>>(),
            [CutReason::Filler]
        );
    }

    #[test]
    fn a_filler_is_cut_with_the_silence_around_it() {
        let transcript = talk(&[&[
            ("So", 10.0, 10.2),
            ("um,", 10.6, 10.9),
            ("then", 11.3, 11.6),
        ]]);
        let cleaned = clean(&transcript, 1, 1, 100.0, &rules());
        assert_eq!(spans(&cleaned), [(9.88, 10.32), (11.18, 11.72)]);
        assert_eq!(cleaned.cuts[0].reason, CutReason::Filler);
    }

    #[test]
    fn a_filler_that_touches_its_neighbours_is_cut_on_its_own_edges() {
        let transcript = talk(&[&[
            ("So", 10.0, 10.2),
            ("uh", 10.22, 10.5),
            ("then", 10.52, 10.9),
        ]]);
        let cleaned = clean(&transcript, 1, 1, 100.0, &rules());
        assert_eq!(spans(&cleaned), [(9.88, 10.22), (10.5, 11.02)]);
    }

    #[test]
    fn a_clip_that_opens_or_closes_on_a_filler_starts_and_ends_on_real_words() {
        let transcript = talk(&[&[
            ("Um,", 5.0, 5.3),
            ("so", 5.6, 5.9),
            ("yes.", 6.0, 6.4),
            ("Uh", 6.9, 7.2),
        ]]);
        let cleaned = clean(&transcript, 1, 1, 100.0, &rules());
        assert_eq!(spans(&cleaned), [(5.48, 6.52)]);
        // "Before" counts the filler, since it is part of the sentences.
        assert!(
            (cleaned.before.start - 4.88).abs() < 1e-9 && (cleaned.before.end - 7.32).abs() < 1e-9
        );
        assert!(cleaned.cuts.is_empty());
    }

    #[test]
    fn a_language_with_no_filler_list_only_loses_its_pauses() {
        let transcript = talk(&[&[("So", 10.0, 10.2), ("um", 10.3, 10.5), ("then", 10.6, 10.9)]]);
        let mut rules = rules();
        rules.fillers = None;
        assert_eq!(clean(&transcript, 1, 1, 100.0, &rules).kept.len(), 1);
    }

    #[test]
    fn a_hand_made_stretch_moves_to_the_nearest_sentence_edges() {
        let transcript = talk(&[
            &[("One.", 0.0, 4.0)],
            &[("Two.", 5.0, 9.0)],
            &[("Three.", 10.0, 14.0)],
        ]);
        assert_eq!(nearest_sentences(&transcript, 4.7, 13.0), Some((2, 3)));
        assert_eq!(nearest_sentences(&transcript, 5.1, 5.2), Some((2, 2)));
        // Nothing is said there: no sentence is made up.
        assert_eq!(nearest_sentences(&transcript, 20.0, 30.0), None);
    }
    #[test]
    fn a_podcast_clip_starts_on_the_word_after_its_lead_in() {
        let transcript = talk(&[&[
            ("Well,", 5.0, 5.3),
            ("so", 5.35, 5.6),
            ("what", 5.8, 6.0),
            ("is", 6.05, 6.2),
            ("this?", 6.25, 6.7),
        ]]);
        let cleaned = clean(&transcript, 1, 1, 100.0, &rules());
        // The cut is tight: half the gap before "what", never into the lead-in's end, and nothing of "well" or "so" is kept.
        assert_eq!(spans(&cleaned)[0].0, 5.7);
        // "Before" still counts them, since they are part of the sentence.
        assert!((cleaned.before.start - 4.88).abs() < 1e-9);
        // A person who asked for nothing to be cut, or a game, keeps them.
        let mut kept = rules();
        kept.lead_in.clear();
        assert_eq!(spans(&clean(&transcript, 1, 1, 100.0, &kept))[0].0, 4.88);
        let gaming = super::super::settings::Rules::load(
            &std::env::temp_dir().join("clipkit-test-no-settings-here"),
            "en",
            "gaming",
        )
        .unwrap();
        assert!(gaming.lead_in.is_empty());
        // When too little would be left, or the next word is a real one, the sentence is left whole.
        let short = talk(&[
            &[("Okay,", 5.0, 5.3), ("yes.", 5.4, 5.8)],
            &[
                ("Now", 6.0, 6.2),
                ("is", 6.3, 6.4),
                ("the", 6.5, 6.6),
                ("time.", 6.7, 7.0),
            ],
        ]);
        assert_eq!(spans(&clean(&short, 1, 1, 100.0, &rules()))[0].0, 4.88);
        assert_eq!(spans(&clean(&short, 2, 2, 100.0, &rules()))[0].0, 5.9);
    }

    #[test]
    fn a_lead_in_said_straight_into_the_next_word_is_kept_so_that_no_word_is_clipped() {
        // "So head to head...": "so" ends where "head" starts, so there is no silence to cut in.
        let run_together = talk(&[
            &[("Walking.", 1.0, 2.0)],
            &[
                ("So", 2.4, 2.7),
                ("head", 2.7, 3.0),
                ("to", 3.0, 3.2),
                ("head", 3.2, 3.5),
            ],
        ]);
        let cleaned = clean(&run_together, 2, 2, 100.0, &rules());
        // The clip starts where the sentence does, with the margin (or half the gap to the sentence before).
        assert!(spans(&cleaned)[0].0 <= 2.4 - 0.06);
        // With a pause after "so" the lead-in goes, and the cut keeps clear of the word.
        let paused = talk(&[&[
            ("So", 2.4, 2.7),
            ("head", 3.0, 3.3),
            ("to", 3.3, 3.5),
            ("head", 3.5, 3.8),
        ]]);
        let start = spans(&clean(&paused, 1, 1, 100.0, &rules()))[0].0;
        assert!(start >= 2.7 && start <= 3.0 - 0.1, "{start}");
    }
}
