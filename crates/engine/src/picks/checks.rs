//! What the code checks after the model has answered. The model chooses, but
//! it can name a sentence that is not there, run a clip too long, start on a
//! half-thought or pick an advertisement, and none of that reaches a person.

use super::settings::{Lean, Opening, Weights};
use super::tags::{keywords_in, punchlines_in, Punchline};
use super::{Candidate, Category, HookType, Pick, Scores, Settled};
use crate::speech::{Sentence, Word};

/// How many clips each check threw out, so a person can see what happened to them.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Dropped {
    /// Named sentences that are not in the part that was read, or in the wrong order.
    pub invalid: usize,
    /// A sponsor read, an intro or a sign-off.
    pub sponsor: usize,
    /// Shorter or longer than the length that was asked for.
    pub length: usize,
    /// In a category that was not asked for.
    pub category: usize,
    /// Overlapping a better clip by more than half.
    pub overlap: usize,
}

impl Dropped {
    pub fn total(&self) -> usize {
        self.invalid + self.sponsor + self.length + self.category + self.overlap
    }
}

/// A clip that has passed the checks, and what was done to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub first: usize,
    pub last: usize,
    pub category: Category,
    /// As the model scored it, before the hook is lowered for a poor opening.
    pub scores: Scores,
    pub title: String,
    pub reason: String,
    pub hook_type: Option<HookType>,
    pub share_reason: String,
    pub punchlines: Vec<Punchline>,
    pub keywords: Vec<String>,
    pub risky: bool,
    /// Points added to or taken from the total by [`lean`]; zero until it has run.
    pub nudge: f32,
    pub early_energy: Option<f32>,
    pub peak_at: Option<f32>,
    /// How much the hook score loses for a poor opening that could not be fixed.
    pub penalty: u8,
    /// What was wrong with the opening and what was done about it.
    pub note: Option<String>,
}

impl Draft {
    /// The scores as they count: the hook lowered for a poor opening.
    pub fn counted(&self) -> Scores {
        Scores {
            hook: self.scores.hook.saturating_sub(self.penalty),
            ..self.scores
        }
    }

    pub fn start(&self, sentences: &[Sentence]) -> f64 {
        sentences[self.first - 1].start
    }

    pub fn end(&self, sentences: &[Sentence]) -> f64 {
        sentences[self.last - 1].end
    }

    /// Out of 10: the weighted scores, and the nudge.
    pub fn total(&self, weights: &Weights) -> f32 {
        ((weights.total(&self.counted()) + self.nudge).clamp(0.0, 10.0) * 10.0).round() / 10.0
    }
}

/// The clips of one window that pass: named sentences that exist in that
/// window, not an advertisement, a good start, and the right length.
/// `numbers` are the window's sentences, and `words` all the words of the transcript.
pub fn refine(
    clips: &[Candidate],
    numbers: std::ops::RangeInclusive<usize>,
    sentences: &[Sentence],
    words: &[Word],
    settled: &Settled,
    opening: Option<&Opening>,
    dropped: &mut Dropped,
) -> Vec<Draft> {
    let mut drafts = Vec::new();
    for clip in clips {
        if !numbers.contains(&clip.first) || !numbers.contains(&clip.last) || clip.first > clip.last
        {
            dropped.invalid += 1;
        } else if clip.sponsor_or_intro {
            dropped.sponsor += 1;
        } else if !settled.categories.contains(&clip.category) {
            dropped.category += 1;
        } else {
            let (first, penalty, note) = match opening {
                Some(rules) => {
                    better_start(rules, sentences, clip.first, clip.last, settled.shortest)
                }
                None => (clip.first, 0, None),
            };
            let length = sentences[clip.last - 1].end - sentences[first - 1].start;
            if length < settled.shortest || length > settled.longest {
                dropped.length += 1;
                continue;
            }
            let (starts, ends) = (&sentences[first - 1], &sentences[clip.last - 1]);
            let said = words
                .get(starts.first_word..ends.first_word + ends.word_count)
                .unwrap_or_default();
            drafts.push(Draft {
                first,
                last: clip.last,
                category: clip.category,
                scores: clip.scores,
                title: clip.title.trim().to_string(),
                reason: clip.reason.trim().to_string(),
                hook_type: clip.hook_type,
                share_reason: clip.share_reason.trim().to_string(),
                punchlines: punchlines_in(&clip.punchlines, said),
                keywords: keywords_in(&clip.keywords, first, clip.last, sentences),
                risky: clip.risky,
                nudge: 0.0,
                early_energy: None,
                peak_at: None,
                penalty,
                note,
            });
        }
    }
    drafts
}

/// What is wrong with starting a clip on `text`, if anything.
fn opening_fault(rules: &Opening, text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .collect();
    if words.len() < rules.fewest_words {
        return Some(format!(
            "starts on a fragment of {} word{}",
            words.len(),
            if words.len() == 1 { "" } else { "s" }
        ));
    }
    // "it's" and "he'll" count as "it" and "he".
    let first: String = words[0]
        .chars()
        .take_while(|letter| *letter != '\'' && *letter != '’')
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if rules.never_start_with.contains(&first) {
        return Some(format!("starts with \"{first}\""));
    }
    if rules.needs_a_name.contains(&first) {
        return Some(format!("starts with \"{first}\" before anyone is named"));
    }
    None
}

/// The first sentence that stands alone, looking a few sentences ahead as long
/// as the clip stays long enough, or the same start with a penalty when there is none.
/// Returns the sentence number to start on, the penalty, and a note.
fn better_start(
    rules: &Opening,
    sentences: &[Sentence],
    first: usize,
    last: usize,
    shortest: f64,
) -> (usize, u8, Option<String>) {
    let Some(fault) = opening_fault(rules, &sentences[first - 1].text) else {
        return (first, 0, None);
    };
    let end = sentences[last - 1].end;
    for number in first + 1..=(first + rules.look_ahead).min(last) {
        if end - sentences[number - 1].start < shortest {
            break;
        }
        if opening_fault(rules, &sentences[number - 1].text).is_none() {
            return (
                number,
                0,
                Some(format!(
                    "the start was moved {} sentence{} later because it {fault}",
                    number - first,
                    if number - first == 1 { "" } else { "s" }
                )),
            );
        }
    }
    (
        first,
        rules.hook_penalty,
        Some(format!(
            "the opening {fault}, so the hook score was lowered by {}",
            rules.hook_penalty
        )),
    )
}

/// How many seconds two clips share.
fn shared(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
}

/// Of any two clips that overlap by more than half of the shorter one, only
/// the better one is kept.
pub fn merge_overlaps(
    drafts: Vec<Draft>,
    sentences: &[Sentence],
    weights: &Weights,
    dropped: &mut Dropped,
) -> Vec<Draft> {
    let mut best_first = drafts;
    best_first.sort_by(|a, b| {
        b.total(weights)
            .total_cmp(&a.total(weights))
            .then(a.first.cmp(&b.first))
    });
    let mut kept: Vec<Draft> = Vec::new();
    for draft in best_first {
        let span = (draft.start(sentences), draft.end(sentences));
        let repeats = kept.iter().any(|other| {
            let other_span = (other.start(sentences), other.end(sentences));
            shared(span, other_span) > 0.5 * (span.1 - span.0).min(other_span.1 - other_span.0)
        });
        if repeats {
            dropped.overlap += 1;
        } else {
            kept.push(draft);
        }
    }
    kept
}

/// How many seconds from the start of a clip count as its opening when looking at how lively it is.
const EARLY_SECONDS: f64 = 10.0;
/// The liveliest second must score at least this (an exclamation scores about 2) for a clip to have a peak.
const PEAK_AT_LEAST: f32 = 0.5;
/// The seconds averaged around a second when looking for the peak, so one loud word is not a peak.
const PEAK_SPAN: usize = 3;

/// The moment map's seconds from `start` to `end`.
fn seconds_between(seconds: &[f32], start: f64, end: f64) -> &[f32] {
    let from = (start.max(0.0) as usize).min(seconds.len());
    let to = (end.max(0.0).ceil() as usize).clamp(from, seconds.len());
    &seconds[from..to]
}

/// How lively the first seconds of a clip are: the average of its first `EARLY_SECONDS` in the moment map.
fn early_energy(seconds: &[f32], start: f64, end: f64) -> Option<f32> {
    let opening = seconds_between(seconds, start, end.min(start + EARLY_SECONDS));
    (!opening.is_empty()).then(|| opening.iter().sum::<f32>() / opening.len() as f32)
}

/// Where the liveliest stretch of a clip falls, from 0 (its start) to 1 (its end). `None` when the clip has no stretch that stands out.
fn peak_at(seconds: &[f32], start: f64, end: f64) -> Option<f32> {
    let clip = seconds_between(seconds, start, end);
    let span = PEAK_SPAN.min(clip.len());
    if span == 0 {
        return None;
    }
    let (at, best) = clip
        .windows(span)
        .map(|stretch| stretch.iter().sum::<f32>() / span as f32)
        .enumerate()
        .fold(
            (0, f32::MIN),
            |best, (at, mean)| if mean > best.1 { (at, mean) } else { best },
        );
    (best >= PEAK_AT_LEAST).then(|| ((at as f32 + span as f32 / 2.0) / clip.len() as f32).min(1.0))
}

/// Where `value` stands among `all`, from 0 (the lowest) to 1 (the highest); ties share the middle of their places.
/// 0.5 when there is nothing to compare it with.
fn standing(value: f32, all: &[f32]) -> f32 {
    if all.len() < 2 {
        return 0.5;
    }
    let below = all.iter().filter(|other| **other < value).count();
    let same = all.iter().filter(|other| **other == value).count();
    (below as f32 + (same as f32 - 1.0) / 2.0) / (all.len() - 1) as f32
}

/// Sets the nudge of every draft: what the study of the most-viewed clips leans on and the model cannot hear.
/// A clip whose first seconds are flat, next to the others, loses points and a lively one gains; a clip that peaks only at the
/// very end loses; a first sentence that quotes or asks gains and one that tells a story or opens on a bare number loses;
/// a clip of the length that did best gains. `seconds` is the moment map's score of each second of the video, which is
/// empty when there is none, and then the sound counts for nothing.
pub fn lean(drafts: &mut [Draft], seconds: &[f32], sentences: &[Sentence], rules: &Lean) {
    for draft in drafts.iter_mut() {
        let (start, end) = (draft.start(sentences), draft.end(sentences));
        draft.early_energy = early_energy(seconds, start, end);
        draft.peak_at = peak_at(seconds, start, end);
    }
    let early: Vec<f32> = drafts
        .iter()
        .filter_map(|draft| draft.early_energy)
        .collect();
    for draft in drafts.iter_mut() {
        let length = draft.end(sentences) - draft.start(sentences);
        let mut nudge = 0.0;
        if let Some(value) = draft.early_energy {
            nudge += (standing(value, &early) - 0.5) * rules.early_energy;
        }
        if draft.peak_at.is_some_and(|at| at >= rules.late_from) {
            nudge += rules.late_peak;
        }
        if let Some(points) = draft
            .hook_type
            .and_then(|hook| rules.hook_type.get(hook.name()))
        {
            nudge += points;
        }
        if (rules.sweet_from..=rules.sweet_to).contains(&length) {
            nudge += rules.sweet_bonus;
        }
        draft.nudge = (nudge * 100.0).round() / 100.0;
    }
}

/// The clips ranked best first by their total.
pub fn rank(drafts: Vec<Draft>, sentences: &[Sentence], weights: &Weights) -> Vec<Pick> {
    let mut picks: Vec<Pick> = drafts
        .into_iter()
        .map(|draft| Pick {
            first: draft.first,
            last: draft.last,
            start: draft.start(sentences),
            end: draft.end(sentences),
            category: draft.category,
            scores: draft.counted(),
            total: draft.total(weights),
            title: draft.title,
            reason: draft.reason,
            hook_type: draft.hook_type,
            share_reason: draft.share_reason,
            nudge: draft.nudge,
            early_energy: draft.early_energy,
            peak_at: draft.peak_at,
            punchlines: draft.punchlines,
            keywords: draft.keywords,
            risky: draft.risky,
            opening_note: draft.note,
        })
        .collect();
    picks.sort_by(|a, b| {
        b.total
            .total_cmp(&a.total)
            .then(b.scores.hook.cmp(&a.scores.hook))
            .then(a.first.cmp(&b.first))
    });
    picks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Opening {
        Opening {
            never_start_with: vec!["but".into(), "and".into()],
            needs_a_name: vec!["he".into(), "she".into(), "they".into(), "it".into()],
            fewest_words: 2,
            look_ahead: 4,
            hook_penalty: 3,
        }
    }

    fn weights() -> Weights {
        Weights {
            hook: 1.0,
            moment: 1.0,
            stands_alone: 1.0,
            energy: 1.0,
            share: 1.0,
        }
    }

    fn scores(all: u8) -> Scores {
        Scores {
            hook: all,
            moment: all,
            stands_alone: all,
            energy: all,
            share: all,
        }
    }

    /// Sentences of five seconds each, with the given words.
    fn said(texts: &[&str]) -> Vec<Sentence> {
        texts
            .iter()
            .enumerate()
            .map(|(at, text)| Sentence {
                text: text.to_string(),
                start: at as f64 * 5.0,
                end: at as f64 * 5.0 + 5.0,
                first_word: 0,
                word_count: 1,
            })
            .collect()
    }

    fn settled(shortest: f64, longest: f64) -> Settled {
        Settled {
            instruction: None,
            categories: Category::ALL.to_vec(),
            shortest,
            longest,
            count: 5,
            from: 0.0,
            to: 1000.0,
            content_type: "gaming".into(),
        }
    }

    fn clip(first: usize, last: usize) -> Candidate {
        Candidate {
            first,
            last,
            category: Category::Funny,
            scores: scores(7),
            title: "A title".into(),
            reason: "Because.".into(),
            hook_type: None,
            share_reason: String::new(),
            punchlines: Vec::new(),
            keywords: Vec::new(),
            sponsor_or_intro: false,
            risky: false,
        }
    }

    #[test]
    fn a_poor_opening_is_found_by_its_first_words() {
        let faults = [
            ("But then it fell down.", Some("starts with \"but\"")),
            ("And we went home.", Some("starts with \"and\"")),
            (
                "He said no way.",
                Some("starts with \"he\" before anyone is named"),
            ),
            (
                "It's crazy, bro.",
                Some("starts with \"it\" before anyone is named"),
            ),
            (
                "They’re coming.",
                Some("starts with \"they\" before anyone is named"),
            ),
            ("Yeah.", Some("starts on a fragment of 1 word")),
            ("...", Some("starts on a fragment of 0 words")),
            ("Kai said it was crazy.", None),
            ("Italy is a country.", None),
            ("Android phones are fine.", None),
        ];
        for (text, fault) in faults {
            assert_eq!(opening_fault(&rules(), text).as_deref(), fault, "{text}");
        }
    }

    #[test]
    fn a_poor_start_moves_to_the_first_sentence_that_stands_alone() {
        let sentences = said(&[
            "But then he ran.",
            "Yeah.",
            "Kai ran from the police.",
            "He was fast.",
            "It worked.",
            "Then he won.",
            "Kai won the game.",
            "Wow.",
        ]);
        let (first, penalty, note) = better_start(&rules(), &sentences, 1, 7, 20.0);
        assert_eq!((first, penalty), (3, 0));
        assert!(note.unwrap().contains("moved 2 sentences later"));
        // A good start is left alone.
        assert_eq!(better_start(&rules(), &sentences, 3, 7, 20.0), (3, 0, None));
    }

    #[test]
    fn a_poor_start_that_cannot_move_lowers_the_hook_instead() {
        let sentences = said(&[
            "But then he ran.",
            "Yeah.",
            "It was fast.",
            "He won.",
            "Kai won.",
        ]);
        // The only good start is the last sentence, which would leave the clip too short.
        let (first, penalty, note) = better_start(&rules(), &sentences, 1, 5, 20.0);
        assert_eq!((first, penalty), (1, 3));
        assert!(note.unwrap().contains("lowered by 3"));
        // The hook never goes below zero, and the total counts the lowered hook.
        let draft = Draft {
            first: 1,
            last: 5,
            category: Category::Funny,
            scores: Scores {
                hook: 2,
                ..scores(8)
            },
            title: String::new(),
            reason: String::new(),
            hook_type: None,
            share_reason: String::new(),
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
            nudge: 0.0,
            early_energy: None,
            peak_at: None,
            penalty: 3,
            note: None,
        };
        assert_eq!(draft.counted().hook, 0);
        assert_eq!(draft.total(&weights()), 6.4);
    }

    #[test]
    fn a_clip_is_kept_only_when_it_is_real_and_the_right_length() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
            "Kai got caught.",
            "Kai laughed a lot.",
            "Kai said no way.",
            "Kai gave up.",
        ]);
        let mut dropped = Dropped::default();
        let sponsor = Candidate {
            sponsor_or_intro: true,
            ..clip(1, 6)
        };
        let wrong_category = Candidate {
            category: Category::Fail,
            ..clip(1, 6)
        };
        let mut only_funny = settled(20.0, 40.0);
        only_funny.categories = vec![Category::Funny];
        let clips = [
            clip(1, 6), // 30 s: fine
            clip(1, 3), // 15 s: too short
            clip(1, 8), // 40 s: fine, as long as allowed
            clip(1, 9), // there is no sentence 9
            clip(5, 3), // backwards
            clip(0, 3), // there is no sentence 0
            clip(1, 5), // 25 s: fine
            sponsor,
            wrong_category,
        ];
        let kept = refine(
            &clips,
            1..=8,
            &sentences,
            &[],
            &only_funny,
            Some(&rules()),
            &mut dropped,
        );
        assert_eq!(
            kept.iter()
                .map(|draft| (draft.first, draft.last))
                .collect::<Vec<_>>(),
            [(1, 6), (1, 8), (1, 5)]
        );
        assert_eq!(
            dropped,
            Dropped {
                invalid: 3,
                sponsor: 1,
                length: 1,
                category: 1,
                overlap: 0
            }
        );
    }

    #[test]
    fn a_clip_must_be_inside_the_part_that_was_read() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
            "Kai got caught.",
            "Kai laughed a lot.",
            "Kai said no way.",
            "Kai gave up.",
        ]);
        let mut dropped = Dropped::default();
        let kept = refine(
            &[clip(2, 7)],
            4..=8,
            &sentences,
            &[],
            &settled(20.0, 60.0),
            None,
            &mut dropped,
        );
        assert_eq!((kept.len(), dropped.invalid), (0, 1));
    }

    #[test]
    fn a_start_moved_by_the_opening_rule_is_measured_again_for_length() {
        let sentences = said(&[
            "But he did.",
            "Kai did it.",
            "Kai did more.",
            "Kai did most.",
            "Kai did all.",
        ]);
        let mut dropped = Dropped::default();
        // 25 seconds from sentence 1; 20 from sentence 2, which is still long enough.
        let kept = refine(
            &[clip(1, 5)],
            1..=5,
            &sentences,
            &[],
            &settled(20.0, 60.0),
            Some(&rules()),
            &mut dropped,
        );
        assert_eq!((kept[0].first, kept[0].penalty), (2, 0));
        // Where the move would make it too short, the start stays and the hook pays.
        let kept = refine(
            &[clip(1, 5)],
            1..=5,
            &sentences,
            &[],
            &settled(25.0, 60.0),
            Some(&rules()),
            &mut dropped,
        );
        assert_eq!((kept[0].first, kept[0].penalty), (1, 3));
    }

    #[test]
    fn of_two_clips_that_overlap_by_more_than_half_the_better_is_kept() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
            "Kai got caught.",
            "Kai laughed a lot.",
            "Kai said no way.",
            "Kai gave up.",
            "Kai went home.",
            "Kai slept well.",
        ]);
        let mut dropped = Dropped::default();
        let mut better = clip(2, 7);
        better.scores = scores(9);
        // 1-6 shares 25 of its 30 seconds with 2-7. 7-10 shares 5 seconds with 2-7: not enough to count.
        let drafts = refine(
            &[clip(1, 6), better, clip(7, 10)],
            1..=10,
            &sentences,
            &[],
            &settled(20.0, 60.0),
            None,
            &mut dropped,
        );
        let kept = merge_overlaps(drafts, &sentences, &weights(), &mut dropped);
        assert_eq!(
            kept.iter()
                .map(|draft| (draft.first, draft.last))
                .collect::<Vec<_>>(),
            [(2, 7), (7, 10)]
        );
        assert_eq!(dropped.overlap, 1);
    }

    #[test]
    fn picks_are_ranked_by_total_with_times_from_the_sentences() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
            "Kai got caught.",
            "Kai laughed a lot.",
        ]);
        let mut dropped = Dropped::default();
        let mut low = clip(1, 4);
        low.scores = scores(5);
        let mut high = clip(3, 6);
        high.scores = scores(9);
        let drafts = refine(
            &[low, high],
            1..=6,
            &sentences,
            &[],
            &settled(5.0, 60.0),
            None,
            &mut dropped,
        );
        let picks = rank(drafts, &sentences, &weights());
        assert_eq!(
            picks
                .iter()
                .map(|pick| (pick.first, pick.start, pick.end, pick.total))
                .collect::<Vec<_>>(),
            [(3, 10.0, 30.0, 9.0), (1, 0.0, 20.0, 5.0)]
        );
    }
    #[test]
    fn what_the_model_says_about_the_opening_and_the_sharing_comes_through_trimmed() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
        ]);
        let clip = Candidate {
            hook_type: Some(HookType::Question),
            share_reason: "  For anyone who runs.  ".into(),
            ..clip(1, 4)
        };
        let drafts = refine(
            &[clip],
            1..=4,
            &sentences,
            &[],
            &settled(5.0, 60.0),
            None,
            &mut Dropped::default(),
        );
        let picks = rank(drafts, &sentences, &weights());
        assert_eq!(picks[0].hook_type, Some(HookType::Question));
        assert_eq!(picks[0].share_reason, "For anyone who runs.");
        assert_eq!((picks[0].nudge, picks[0].early_energy), (0.0, None));
    }

    /// A clip that starts at the first of sentences that last a second each, ends at `last`, and opens as given.
    fn draft_of(hook_type: Option<HookType>, last: usize) -> Draft {
        Draft {
            first: 1,
            last,
            category: Category::Funny,
            scores: scores(5),
            title: String::new(),
            reason: String::new(),
            hook_type,
            share_reason: String::new(),
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
            nudge: 0.0,
            early_energy: None,
            peak_at: None,
            penalty: 0,
            note: None,
        }
    }

    fn lean_rules() -> Lean {
        Lean {
            hook_type: [("quote".to_string(), 0.4), ("story".to_string(), -0.3)].into(),
            early_energy: 0.6,
            late_peak: -0.3,
            late_from: 0.85,
            sweet_from: 30.0,
            sweet_to: 45.0,
            sweet_bonus: 0.2,
        }
    }

    /// Sentences of one second each.
    fn per_second(count: usize) -> Vec<Sentence> {
        (0..count)
            .map(|at| Sentence {
                text: "Word.".into(),
                start: at as f64,
                end: at as f64 + 1.0,
                first_word: 0,
                word_count: 1,
            })
            .collect()
    }

    #[test]
    fn the_early_energy_is_the_average_of_the_first_ten_seconds_and_a_flat_start_ranks_below_a_lively_one(
    ) {
        let sentences = per_second(60);
        // Second 0 to 9 of the map are lively for a clip that starts at 0; flat for one that starts at 30.
        let mut map = vec![0.0; 60];
        map[..10].iter_mut().for_each(|second| *second = 1.0);
        assert_eq!(early_energy(&map, 0.0, 40.0), Some(1.0));
        assert_eq!(early_energy(&map, 30.0, 60.0), Some(0.0));
        // A clip shorter than ten seconds is averaged over what it has; no map, no number.
        assert_eq!(early_energy(&map, 5.0, 8.0), Some(1.0));
        assert_eq!(early_energy(&[], 0.0, 40.0), None);
        assert_eq!(early_energy(&map, 100.0, 140.0), None);

        let lively = draft_of(None, 40);
        let mut flat = draft_of(None, 60);
        flat.first = 31;
        let mut drafts = [lively.clone(), flat];
        let rules = Lean {
            sweet_bonus: 0.0,
            ..lean_rules()
        };
        lean(&mut drafts, &map, &sentences, &rules);
        assert_eq!((drafts[0].nudge, drafts[1].nudge), (0.3, -0.3));
        assert!(drafts[0].total(&weights()) > drafts[1].total(&weights()));
        // With no moment map there is nothing to say about the sound, and a clip with nothing to be compared with stays level.
        let mut no_map = [lively.clone(), draft_of(None, 60)];
        lean(&mut no_map, &[], &sentences, &rules);
        assert_eq!((no_map[0].nudge, no_map[1].nudge), (0.0, 0.0));
        let mut alone = [lively];
        lean(&mut alone, &map, &sentences, &rules);
        assert_eq!(alone[0].nudge, 0.0);
    }

    #[test]
    fn a_peak_only_in_the_last_part_of_a_clip_costs_points_and_an_early_one_does_not() {
        let sentences = per_second(40);
        let mut early_peak = vec![0.0; 40];
        early_peak[8] = 2.0;
        early_peak[9] = 2.0;
        early_peak[10] = 2.0;
        let mut late_peak = vec![0.0; 40];
        late_peak[36] = 2.0;
        late_peak[37] = 2.0;
        late_peak[38] = 2.0;
        assert!(peak_at(&early_peak, 0.0, 40.0).unwrap() < 0.3);
        assert!(peak_at(&late_peak, 0.0, 40.0).unwrap() > 0.85);
        // One loud second is not a peak, nor is a flat clip.
        let mut one = vec![0.0; 40];
        one[20] = 1.0;
        assert_eq!(peak_at(&one, 0.0, 40.0), None);
        assert_eq!(peak_at(&[0.0; 40], 0.0, 40.0), None);

        let rules = Lean {
            early_energy: 0.0,
            sweet_bonus: 0.0,
            ..lean_rules()
        };
        let mut drafts = [draft_of(None, 40)];
        lean(&mut drafts, &early_peak, &sentences, &rules);
        assert_eq!(drafts[0].nudge, 0.0);
        lean(&mut drafts, &late_peak, &sentences, &rules);
        assert_eq!((drafts[0].nudge, drafts[0].total(&weights())), (-0.3, 4.7));
    }

    #[test]
    fn the_opening_and_the_length_move_the_total_by_the_amounts_in_the_data_file() {
        let sentences = per_second(60);
        let rules = Lean {
            early_energy: 0.0,
            late_peak: 0.0,
            ..lean_rules()
        };
        // 40 seconds long is in the sweet spot, 20 is not; a quote gains and a story loses.
        let mut drafts = [
            draft_of(Some(HookType::Quote), 40),
            draft_of(Some(HookType::Story), 40),
            draft_of(Some(HookType::Question), 20),
            draft_of(None, 20),
        ];
        lean(&mut drafts, &[], &sentences, &rules);
        let nudges: Vec<f32> = drafts.iter().map(|draft| draft.nudge).collect();
        assert_eq!(nudges, [0.6, -0.1, 0.0, 0.0]);
        // A total stays between 0 and 10, and is counted with the nudge.
        let mut top = draft_of(Some(HookType::Quote), 40);
        top.scores = scores(10);
        top.nudge = 0.6;
        assert_eq!(top.total(&weights()), 10.0);
        // Nothing in the data file, nothing moves.
        let mut none = [draft_of(Some(HookType::Quote), 40)];
        lean(&mut none, &[], &sentences, &Lean::default());
        assert_eq!(none[0].nudge, 0.0);
    }

    #[test]
    fn standing_puts_ties_in_the_middle_of_their_places() {
        assert_eq!(standing(1.0, &[1.0]), 0.5);
        assert_eq!(standing(0.0, &[0.0, 0.0, 0.0]), 0.5);
        assert_eq!(standing(0.0, &[0.0, 1.0]), 0.0);
        assert_eq!(standing(1.0, &[0.0, 1.0]), 1.0);
        assert_eq!(standing(0.5, &[0.0, 0.5, 1.0]), 0.5);
    }
}
