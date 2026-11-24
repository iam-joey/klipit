//! What the code checks after the model has answered. The model chooses, but
//! it can name a sentence that is not there, run a clip too long, start on a
//! half-thought or pick an advertisement, and none of that reaches a person.

use super::settings::{Opening, Weights};
use super::tags::{keywords_in, punchlines_in, Punchline};
use super::{Candidate, Category, Pick, Scores, Settled};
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
    pub punchlines: Vec<Punchline>,
    pub keywords: Vec<String>,
    pub risky: bool,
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

    pub fn total(&self, weights: &Weights) -> f32 {
        weights.total(&self.counted())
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
                punchlines: punchlines_in(&clip.punchlines, said),
                keywords: keywords_in(&clip.keywords, first, clip.last, sentences),
                risky: clip.risky,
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
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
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
}
