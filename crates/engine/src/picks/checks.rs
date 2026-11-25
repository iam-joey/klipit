//! What the code checks after the model has answered. The model chooses, but
//! it can name a sentence that is not there, run a clip too long, start on a
//! half-thought or pick an advertisement, and none of that reaches a person.

use super::settings::{Lean, Opening, Weights};
use super::tags::{keywords_in, punchlines_in, Punchline};
use super::{Adjustment, Candidate, Category, HookType, LengthKind, Pick, Scores, Settled};
use crate::music::Mood;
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
    /// Starting in the show's own cold open (a teaser at the start, said again later).
    #[serde(default)]
    pub cold_open: usize,
}

impl Dropped {
    pub fn total(&self) -> usize {
        self.invalid + self.sponsor + self.length + self.category + self.overlap + self.cold_open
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
    pub length_kind: Option<LengthKind>,
    pub share_reason: String,
    pub mood: Option<Mood>,
    pub punchlines: Vec<Punchline>,
    pub keywords: Vec<String>,
    pub risky: bool,
    /// Points added to or taken from the total by [`lean`]; zero until it has run.
    /// Still ends on a question or in the middle of a thought, after the check tried to mend it.
    pub dangling_end: bool,
    pub nudge: f32,
    /// What the nudge is made of, as [`lean`] worked it out.
    pub adjustments: Vec<Adjustment>,
    pub early_energy: Option<f32>,
    pub peak_at: Option<f32>,
    /// How much the hook score loses for a poor opening that could not be fixed.
    pub penalty: u8,
    /// What was wrong with the start or the end and what was done about it.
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
/// window, not an advertisement, a good start and end, and the right length.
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
    let context = opening.filter(|_| settled.content_type == "podcast");
    let punctuated = punctuated(sentences);
    for clip in clips {
        let (shortest, longest) = settled.range(clip.length_kind);
        if !numbers.contains(&clip.first) || !numbers.contains(&clip.last) || clip.first > clip.last
        {
            dropped.invalid += 1;
        } else if clip.sponsor_or_intro {
            dropped.sponsor += 1;
        } else if !settled.categories.contains(&clip.category) {
            dropped.category += 1;
        } else {
            // A clip that starts on the answer to a question opens on the question; the other checks are
            // for a podcast, where the clip has to stand on its own.
            let setup = context.filter(|_| punctuated).and_then(|rules| {
                setup_start(rules, &numbers, sentences, clip.first, clip.last, longest)
            });
            let (first, penalty, start_note) = match (opening, setup) {
                (_, Some(before)) => {
                    let note = if asks_something(&sentences[before - 1].text) {
                        ASKED_NOTE.to_string()
                    } else {
                        format!(
                            "the start was moved back {} sentence{} to include what it answers",
                            clip.first - before,
                            plural(clip.first - before)
                        )
                    };
                    (before, 0, Some(note))
                }
                (Some(rules), None) => better_start(
                    rules,
                    sentences,
                    clip.first,
                    clip.last,
                    shortest,
                    (clip.length_kind == Some(LengthKind::Short)).then_some(SHORT_OPENING_SECONDS),
                ),
                (None, None) => (clip.first, 0, None),
            };
            let (last, end_note, dangling_end) = match context {
                Some(rules) => better_end(
                    rules,
                    sentences,
                    &numbers,
                    (first, clip.last),
                    (shortest, longest),
                    punctuated,
                ),
                None => (clip.last, None, false),
            };
            let note = match (start_note, end_note) {
                (Some(start), Some(end)) => Some(format!("{start}; {end}")),
                (one, other) => one.or(other),
            };
            let length = sentences[last - 1].end - sentences[first - 1].start;
            if length < shortest || length > longest {
                dropped.length += 1;
                continue;
            }
            let (starts, ends) = (&sentences[first - 1], &sentences[last - 1]);
            let said = words
                .get(starts.first_word..ends.first_word + ends.word_count)
                .unwrap_or_default();
            drafts.push(Draft {
                first,
                last,
                category: clip.category,
                scores: clip.scores,
                title: clip.title.trim().to_string(),
                reason: clip.reason.trim().to_string(),
                hook_type: if asks_something(&sentences[first - 1].text) && setup.is_some() {
                    Some(HookType::Question)
                } else {
                    clip.hook_type
                },
                length_kind: clip
                    .length_kind
                    .filter(|kind| settled.lengths.contains(kind)),
                share_reason: clip.share_reason.trim().to_string(),
                mood: clip.mood,
                punchlines: punchlines_in(&clip.punchlines, said),
                keywords: keywords_in(&clip.keywords, first, last, sentences),
                risky: clip.risky,
                dangling_end,
                nudge: 0.0,
                adjustments: Vec::new(),
                early_energy: None,
                peak_at: None,
                penalty,
                note,
            });
        }
    }
    drafts
}

/// What the note says when a clip's start was moved back to the question it answers.
pub const ASKED_NOTE: &str =
    "the start was moved back one sentence to open on the question it answers";

/// Whether the transcript has its punctuation: most sentences end on a full stop, a question mark or an exclamation mark.
/// A transcript without it (some captions) says nothing about where a thought ends.
fn punctuated(sentences: &[Sentence]) -> bool {
    let ended = sentences
        .iter()
        .filter(|sentence| {
            sentence
                .text
                .trim_end_matches(['"', '”', '’', ')'])
                .ends_with(['.', '?', '!'])
        })
        .count();
    ended * 5 >= sentences.len() * 4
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
    depends_on_before(rules, &words, &first)
}

/// Whether a sentence that starts with `words` (the first of them `first`, lower case) needs what was said before it:
/// it points at someone not named ("it", "that"), or what follows any lead-in answers or continues ("well, then brighten it up").
fn depends_on_before(rules: &Opening, words: &[&str], first: &str) -> Option<String> {
    if rules.needs_a_name.iter().any(|name| name == first) {
        return Some(format!("starts with \"{first}\" before anyone is named"));
    }
    let rest: Vec<String> = words[super::skip_lead_in(&rules.lead_in, words)..]
        .iter()
        .take(4)
        .map(|word| spoken(word))
        .collect();
    rules.needs_setup.iter().find_map(|phrase| {
        let wanted: Vec<&str> = phrase.split(' ').collect();
        (rest.len() >= wanted.len() && rest.iter().zip(&wanted).all(|(said, want)| said == want))
            .then(|| format!("starts with \"{phrase}\", which depends on what was said before"))
    })
}

/// A word as it is compared with the word lists: lower case, letters, digits and apostrophes.
fn spoken(word: &str) -> String {
    word.chars()
        .map(|letter| if letter == '’' { '\'' } else { letter })
        .filter(|letter| letter.is_alphanumeric() || *letter == '\'')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The fewest and most words of a question that is put in front of a clip to set it up, and its longest in seconds.
const SETUP_WORDS: (usize, usize) = (4, 25);
const SETUP_SECONDS: f64 = 12.0;
/// The most silence between a question and its answer for the two to be one exchange, and between a clip's end
/// and the sentence that completes it.
const NEAR: f64 = 4.0;
/// The length, in seconds, that a clip is kept within when its end is moved, as long as the end can be mended that way.
const PREFERRED_LONGEST: f64 = 45.0;
/// How many sentences a start is moved back or an end moved either way.
const MOST_MOVED: usize = 2;

/// Whether `text` asks something: it ends on a question mark.
fn asks(text: &str) -> bool {
    text.trim_end_matches(['"', '”', '’', ')', ' '])
        .ends_with('?')
}

/// Whether `text` asks something that is not a tag ("..., right?"): a short question after a comma checks the point
/// just made, and is no question to set a clip up on or to end it on.
fn asks_something(text: &str) -> bool {
    let text = text.trim_end_matches(['"', '”', '’', ')', ' ']);
    asks(text)
        && text
            .rsplit_once(',')
            .is_none_or(|(_, tag)| tag.split_whitespace().count() > 2)
}

/// Where a clip that starts on sentence `first` should start so that it does not lean on what came before: one or two
/// sentences back when it answers a question (so it opens on the question, which is a hook), or when it starts with
/// "then", "that's why" or "it" and the sentence before sets it up. The sentence added is short, comes right before,
/// is read in this part of the video, and the clip still fits in `longest` seconds. `None` when the start stays.
fn setup_start(
    rules: &Opening,
    numbers: &std::ops::RangeInclusive<usize>,
    sentences: &[Sentence],
    first: usize,
    last: usize,
    longest: f64,
) -> Option<usize> {
    let mut start = first;
    for _ in 0..MOST_MOVED {
        let Some(before) = start
            .checked_sub(1)
            .filter(|number| *number >= 1 && numbers.contains(number))
        else {
            break;
        };
        let (earlier, now) = (&sentences[before - 1], &sentences[start - 1]);
        let words: Vec<&str> = now.text.split_whitespace().collect();
        let asked = asks_something(&earlier.text) && !asks(&now.text);
        let leans = words
            .first()
            .is_some_and(|word| depends_on_before(rules, &words, &spoken(word)).is_some());
        let count = earlier.text.split_whitespace().count();
        if !(asked || leans)
            || !(SETUP_WORDS.0..=SETUP_WORDS.1).contains(&count)
            || earlier.end - earlier.start > SETUP_SECONDS
            || now.start - earlier.end > NEAR
            || sentences[last - 1].end - earlier.start > longest
        {
            break;
        }
        start = before;
        if asked {
            break;
        }
    }
    (start != first).then_some(start)
}

/// What is wrong with ending a clip on `text`, if anything: it ends on a question, or on a thought that is not finished.
fn ending_fault(rules: &Opening, text: &str, punctuated: bool) -> Option<String> {
    let text = text.trim_end_matches(['"', '”', '’', ')', ' ']);
    if punctuated {
        if asks_something(text) {
            return Some("ends on a question".into());
        }
        if text.ends_with("...") || text.ends_with('…') || !text.ends_with(['.', '!', '?']) {
            return Some("stops in the middle of a thought".into());
        }
    }
    let last = text
        .split_whitespace()
        .last()
        .map(spoken)
        .unwrap_or_default();
    rules
        .dangling_end
        .contains(&last)
        .then(|| format!("ends on \"{last}\""))
}

/// Where a clip that ends on sentence `last` should end: one more or two sentences on when that completes it (a
/// question gets its answer), else one or two back, else where it is. Returns the end, a note when it moved or
/// could not be mended, and whether it is still unfinished.
fn better_end(
    rules: &Opening,
    sentences: &[Sentence],
    numbers: &std::ops::RangeInclusive<usize>,
    (first, last): (usize, usize),
    (shortest, longest): (f64, f64),
    punctuated: bool,
) -> (usize, Option<String>, bool) {
    let Some(fault) = ending_fault(rules, &sentences[last - 1].text, punctuated) else {
        return (last, None, false);
    };
    let start = sentences[first - 1].start;
    let mended =
        |number: usize| ending_fault(rules, &sentences[number - 1].text, punctuated).is_none();
    // On to the sentence that completes the thought, if it is near and the clip stays within `limit` seconds.
    let later = |limit: f64| {
        for number in last + 1..=last + MOST_MOVED {
            if !numbers.contains(&number)
                || sentences[number - 1].start - sentences[number - 2].end > NEAR
                || sentences[number - 1].end - start > limit
            {
                break;
            }
            if mended(number) {
                return Some((
                    number,
                    format!(
                        "the end was moved {} sentence{} later because it {fault}",
                        number - last,
                        plural(number - last)
                    ),
                ));
            }
        }
        None
    };
    // A clip does best at 45 seconds or less, so a way to finish it within that is taken first, then going back, then a longer one.
    if let Some((end, note)) = later(PREFERRED_LONGEST.min(longest)) {
        return (end, Some(note), false);
    }
    for number in (last.saturating_sub(MOST_MOVED).max(first)..last).rev() {
        if sentences[number - 1].end - start < shortest {
            break;
        }
        if mended(number) {
            let note = format!(
                "the end was moved {} sentence{} earlier because it {fault}",
                last - number,
                plural(last - number)
            );
            return (number, Some(note), false);
        }
    }
    if let Some((end, note)) = later(longest) {
        return (end, Some(note), false);
    }
    (
        last,
        Some(format!("the clip {fault} and could not be mended")),
        true,
    )
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// The longest, in seconds, that the first sentence of a short clip may take: the hook is heard in the first two seconds,
/// so a sentence that rambles on for longer is a poor way to start it.
const SHORT_OPENING_SECONDS: f64 = 5.0;

/// The first sentence that stands alone, looking a few sentences ahead as long
/// as the clip stays long enough, or the same start with a penalty when there is none.
/// A sentence that takes more than `slowest` seconds does not stand alone either, when that is given.
/// Returns the sentence number to start on, the penalty, and a note.
fn better_start(
    rules: &Opening,
    sentences: &[Sentence],
    first: usize,
    last: usize,
    shortest: f64,
    slowest: Option<f64>,
) -> (usize, u8, Option<String>) {
    let fault_of = |number: usize| {
        let sentence = &sentences[number - 1];
        opening_fault(rules, &sentence.text).or_else(|| {
            let seconds = sentence.end - sentence.start;
            slowest
                .filter(|limit| seconds > *limit)
                .map(|_| format!("takes {seconds:.0} s to get to the point"))
        })
    };
    let Some(fault) = fault_of(first) else {
        return (first, 0, None);
    };
    let end = sentences[last - 1].end;
    for number in first + 1..=(first + rules.look_ahead).min(last) {
        if end - sentences[number - 1].start < shortest {
            break;
        }
        if fault_of(number).is_none() {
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

/// Of any two clips of the same kind that overlap by more than half of the shorter one, only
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
        // A short may be the best line of a long clip: only clips of the same kind repeat each other.
        let repeats = kept
            .iter()
            .filter(|other| other.length_kind == draft.length_kind)
            .any(|other| {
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
        let mut adjustments: Vec<Adjustment> = Vec::new();
        let mut give = |points: f32, reason: String| {
            let points = (points * 100.0).round() / 100.0;
            if points != 0.0 {
                adjustments.push(Adjustment { points, reason });
            }
        };
        if let Some(value) = draft.early_energy {
            let points = (standing(value, &early) - 0.5) * rules.early_energy;
            give(
                points,
                if points > 0.0 {
                    "Lively sound in the first seconds, more than the other clips".into()
                } else {
                    "Flat sound in the first seconds next to the other clips".into()
                },
            );
        }
        if draft.peak_at.is_some_and(|at| at >= rules.late_from) {
            give(rules.late_peak, "The liveliest moment comes only at the very end".into());
        }
        if let Some((hook, points)) = draft.hook_type.and_then(|hook| rules.hook_type.get(hook.name()).map(|points| (hook, *points))) {
            let opens = match hook {
                HookType::Question => "a question",
                HookType::Quote => "a quote",
                HookType::Command => "a command",
                HookType::BoldClaim => "a bold claim",
                HookType::OpenLoop => "a teaser",
                HookType::Story => "a story",
                HookType::Number => "a bare number",
                HookType::Other => "its first sentence",
            };
            give(points, format!("Opens with {opens}, which {} in hit podcast reels", if points > 0.0 { "did well" } else { "did worse" }));
        }
        if draft.dangling_end {
            give(rules.dangling_end, "Ends on a question or in the middle of a thought".into());
        }
        let (sweet, kind) = match draft.length_kind {
            Some(LengthKind::Short) => (rules.short_sweet_from..=rules.short_sweet_to, "short"),
            _ => (rules.sweet_from..=rules.sweet_to, "long"),
        };
        if sweet.contains(&length) {
            give(rules.sweet_bonus, format!("Its length is the one that did best for a {kind} clip"));
        }
        draft.nudge = (adjustments.iter().map(|found| found.points).sum::<f32>() * 100.0).round() / 100.0;
        draft.adjustments = adjustments;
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
            length_kind: draft.length_kind,
            share_reason: draft.share_reason,
            mood: draft.mood,
            nudge: draft.nudge,
            adjustments: draft.adjustments,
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

/// The picks with the best ones first, and how many those are: as many as the options ask for, and when both kinds of clip were
/// looked for, the best of each kind as many as its share of the count. The rest follow, best first.
pub fn best_first(picks: Vec<Pick>, settled: &Settled) -> (Vec<Pick>, usize) {
    if settled.lengths.len() < 2 {
        let best = settled.count.min(picks.len());
        return (picks, best);
    }
    let mut taken = [0; 2];
    let (mut best, rest): (Vec<Pick>, Vec<Pick>) = picks.into_iter().partition(|pick| {
        let Some(kind) = pick.length_kind else {
            return false;
        };
        let slot = &mut taken[kind as usize];
        *slot += 1;
        *slot <= settled.quota(kind)
    });
    let chosen = best.len();
    best.extend(rest);
    (best, chosen)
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
            lead_in: ["and", "but", "so", "well", "okay", "now,"]
                .map(String::from)
                .to_vec(),
            needs_setup: ["then", "that's why", "now the next"]
                .map(String::from)
                .to_vec(),
            dangling_end: ["and", "but", "because", "to", "the"]
                .map(String::from)
                .to_vec(),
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
            lengths: Vec::new(),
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
            length_kind: None,
            share_reason: String::new(),
            mood: None,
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
        let (first, penalty, note) = better_start(&rules(), &sentences, 1, 7, 20.0, None);
        assert_eq!((first, penalty), (3, 0));
        assert!(note.unwrap().contains("moved 2 sentences later"));
        // A good start is left alone.
        assert_eq!(
            better_start(&rules(), &sentences, 3, 7, 20.0, None),
            (3, 0, None)
        );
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
        let (first, penalty, note) = better_start(&rules(), &sentences, 1, 5, 20.0, None);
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
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
            dangling_end: false,
            nudge: 0.0,
            adjustments: Vec::new(),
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
                overlap: 0,
                cold_open: 0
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
            mood: Some(Mood::Hype),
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
        assert_eq!(picks[0].mood, Some(Mood::Hype));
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
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
            dangling_end: false,
            nudge: 0.0,
            adjustments: Vec::new(),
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
            dangling_end: -0.5,
            sweet_from: 30.0,
            sweet_to: 45.0,
            short_sweet_from: 15.0,
            short_sweet_to: 25.0,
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
        // Each thing that moved a total is kept with its points and a plain reason, so that the card can say how the score came about.
        let quote: Vec<(f32, &str)> = drafts[0].adjustments.iter().map(|found| (found.points, found.reason.as_str())).collect();
        assert_eq!(quote, [(0.4, "Opens with a quote, which did well in hit podcast reels"), (0.2, "Its length is the one that did best for a long clip")]);
        assert_eq!(drafts[1].adjustments.iter().map(|found| found.points).collect::<Vec<_>>(), [-0.3, 0.2]);
        // A clip nothing moved has none, and the sum of what is kept is the nudge.
        assert!(drafts[3].adjustments.is_empty());
        assert!(drafts.iter().all(|draft| (draft.adjustments.iter().map(|found| found.points).sum::<f32>() - draft.nudge).abs() < 0.001));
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
    fn podcast(shortest: f64, longest: f64) -> Settled {
        Settled {
            content_type: "podcast".into(),
            ..settled(shortest, longest)
        }
    }

    fn mended(clip: Candidate, sentences: &[Sentence], settled: &Settled) -> Vec<Draft> {
        refine(
            &[clip],
            1..=sentences.len(),
            sentences,
            &[],
            settled,
            Some(&rules()),
            &mut Dropped::default(),
        )
    }

    #[test]
    fn a_start_that_answers_or_continues_something_said_before_is_found_past_its_lead_in() {
        for (text, phrase) in [
            ("Well, then brighten it up.", "then"),
            ("So that's why it matters.", "that's why"),
            ("Now the next one is harder.", "now the next"),
            ("And then Kai left.", "and"),
        ] {
            let fault = opening_fault(&rules(), text).unwrap_or_default();
            assert!(fault.contains(phrase), "{text}: {fault}");
        }
        for text in [
            "So what do you want to drop in there?",
            "Now, what do you want?",
            "Kai said so, then left.",
        ] {
            assert_eq!(opening_fault(&rules(), text), None, "{text}");
        }
    }

    #[test]
    fn a_clip_that_starts_on_the_answer_is_moved_back_to_open_on_the_question_in_a_podcast() {
        let sentences = said(&[
            "Is the world getting darker?",
            "Well, then brighten it up.",
            "Kai tried it once.",
            "Kai tried it twice.",
            "Kai tried it again.",
            "Kai won the day.",
        ]);
        let drafts = mended(clip(2, 6), &sentences, &podcast(5.0, 60.0));
        assert_eq!((drafts[0].first, drafts[0].last), (1, 6));
        assert_eq!(drafts[0].hook_type, Some(HookType::Question));
        assert_eq!(drafts[0].note.as_deref(), Some(ASKED_NOTE));
        assert_eq!(drafts[0].penalty, 0);
        // Not when the clip would then be too long, and not in a game.
        let tight = mended(clip(2, 6), &sentences, &podcast(5.0, 25.0));
        assert_ne!(tight[0].first, 1);
        let game = mended(clip(2, 6), &sentences, &settled(5.0, 60.0));
        assert_ne!(game[0].first, 1);
    }

    #[test]
    fn a_question_that_is_far_before_long_or_not_in_the_part_read_is_not_added() {
        let mut sentences = said(&[
            "Is the world getting darker?",
            "Kai tried it once.",
            "Kai tried it twice.",
            "Kai tried it again.",
            "Kai won the day.",
        ]);
        // Ten seconds of other talk between the question and the answer.
        for sentence in &mut sentences[1..] {
            sentence.start += 10.0;
            sentence.end += 10.0;
        }
        assert_eq!(
            mended(clip(2, 5), &sentences, &podcast(5.0, 60.0))[0].first,
            2
        );
        // A clip that starts on a question of its own, or whose question is outside the window read.
        let sentences = said(&[
            "Why?",
            "Is it so?",
            "Kai tried it again.",
            "Kai won the day.",
        ]);
        assert_eq!(
            mended(clip(2, 4), &sentences, &podcast(5.0, 60.0))[0].first,
            2
        );
        let drafts = refine(
            &[clip(3, 4)],
            3..=4,
            &sentences,
            &[],
            &podcast(5.0, 60.0),
            Some(&rules()),
            &mut Dropped::default(),
        );
        assert_eq!(drafts[0].first, 3);
        // A transcript with no punctuation says nothing about questions.
        let bare = said(&[
            "is it so",
            "Kai tried it again",
            "Kai won the day",
            "Kai went home",
        ]);
        assert_eq!(mended(clip(2, 4), &bare, &podcast(5.0, 60.0))[0].first, 2);
    }

    #[test]
    fn a_clip_that_stops_on_a_question_is_given_its_answer_or_trimmed_back_or_marked() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "So what did Kai find?",
            "Kai found a door.",
            "Kai went home.",
        ]);
        // The answer is next: the clip goes on to it.
        let drafts = mended(clip(1, 4), &sentences, &podcast(5.0, 60.0));
        assert_eq!(drafts[0].last, 5);
        assert!(drafts[0]
            .note
            .as_deref()
            .unwrap()
            .contains("moved 1 sentence later because it ends on a question"));
        assert!(!drafts[0].dangling_end);
        // No room for it: the clip stops on the sentence before the question.
        let drafts = mended(clip(1, 4), &sentences, &podcast(5.0, 20.0));
        assert_eq!(drafts[0].last, 3);
        assert!(drafts[0].note.as_deref().unwrap().contains("earlier"));
        // No room either way (the clip would be too short): it stays, marked, and counts for less.
        let drafts = mended(clip(3, 4), &sentences, &podcast(10.0, 10.0));
        assert_eq!((drafts[0].last, drafts[0].dangling_end), (4, true));
        assert!(drafts[0]
            .note
            .as_deref()
            .unwrap()
            .contains("could not be mended"));
        let mut marked = drafts;
        lean(&mut marked, &[], &sentences, &lean_rules());
        assert_eq!(marked[0].nudge, -0.5);
        // In a game the ending is left as the model chose it.
        assert_eq!(
            mended(clip(1, 4), &sentences, &settled(5.0, 60.0))[0].last,
            4
        );
    }

    #[test]
    fn a_clip_that_stops_mid_thought_or_on_a_small_word_is_mended() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai kept going...",
            "Kai got far.",
            "Kai hid because the",
            "Kai got caught.",
        ]);
        assert_eq!(
            ending_fault(&rules(), "Is it...", true).as_deref(),
            Some("stops in the middle of a thought")
        );
        assert_eq!(
            ending_fault(&rules(), "We went to the", false).as_deref(),
            Some("ends on \"the\"")
        );
        assert_eq!(ending_fault(&rules(), "He said \"no.\"", true), None);
        assert_eq!(
            mended(clip(1, 2), &sentences, &podcast(5.0, 60.0))[0].last,
            3
        );
        assert_eq!(
            mended(clip(1, 4), &sentences, &podcast(5.0, 60.0))[0].last,
            5
        );
    }
    #[test]
    fn a_tag_question_is_not_a_question_to_end_or_start_on_and_an_ending_within_forty_five_seconds_is_preferred(
    ) {
        assert_eq!(
            ending_fault(&rules(), "That's the joy of change, right?", true),
            None
        );
        assert!(ending_fault(&rules(), "What did Kai find?", true).is_some());
        let mut texts = vec!["Kai ran away."; 8];
        texts.extend(["So what did Kai find?", "Kai found a door."]);
        let sentences = said(&texts);
        // 45 seconds ending on the question: the answer would make 50, so the clip is trimmed back to 40 instead.
        let drafts = mended(clip(1, 9), &sentences, &podcast(5.0, 60.0));
        assert_eq!(drafts[0].last, 8);
        // With no way to trim back that keeps it long enough, the longer end is taken.
        let drafts = mended(clip(1, 9), &sentences, &podcast(44.0, 60.0));
        assert_eq!(drafts[0].last, 10);
        // A question of a word or two ("Right?") is not put in front of a clip as its setup.
        let sentences = said(&["Right?", "Kai tried it again.", "Kai won the day."]);
        assert_eq!(
            mended(clip(2, 3), &sentences, &podcast(5.0, 60.0))[0].first,
            2
        );
    }
    #[test]
    fn a_clip_that_starts_on_a_reply_to_a_statement_goes_back_to_include_it() {
        let sentences = said(&[
            "We always complain the world is getting darker.",
            "Well, then brighten it up.",
            "You can do it in one chat.",
            "Kai tried it once.",
            "Kai won the day.",
        ]);
        let drafts = mended(clip(2, 5), &sentences, &podcast(5.0, 60.0));
        assert_eq!((drafts[0].first, drafts[0].hook_type), (1, None));
        assert_eq!(
            drafts[0].note.as_deref(),
            Some("the start was moved back 1 sentence to include what it answers")
        );
        // Two sentences back when the one before leans on another; no further than that.
        let chain = said(&[
            "Kai had a plan.",
            "That's why Kai ran.",
            "Then Kai left.",
            "Kai tried it once.",
            "Kai won the day.",
        ]);
        let drafts = mended(clip(3, 5), &chain, &podcast(5.0, 60.0));
        assert_eq!(drafts[0].first, 1);
        // A sentence that stands alone, or a setup that is long, is not added.
        assert_eq!(
            mended(clip(3, 5), &sentences, &podcast(5.0, 60.0))[0].first,
            3
        );
        let mut long = sentences.clone();
        long[0].text = "word ".repeat(30);
        assert_ne!(mended(clip(2, 5), &long, &podcast(5.0, 60.0))[0].first, 1);
    }

    /// Settings that look for short and long clips of a podcast.
    fn kinds() -> Settled {
        Settled {
            lengths: LengthKind::ALL.to_vec(),
            shortest: 10.0,
            longest: 60.0,
            content_type: "podcast".into(),
            ..settled(10.0, 60.0)
        }
    }

    #[test]
    fn a_short_and_a_long_clip_are_each_held_to_the_length_of_their_kind() {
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
        let of = |kind, first, last| Candidate {
            length_kind: Some(kind),
            ..clip(first, last)
        };
        let clips = [
            of(LengthKind::Short, 1, 4), // 20 s: a good short
            of(LengthKind::Short, 1, 6), // 30 s: as long as a short may be
            of(LengthKind::Short, 1, 7), // 35 s: too long for a short
            of(LengthKind::Short, 1, 1), // 5 s: too short
            of(LengthKind::Long, 1, 4),  // 20 s: too short for a long
            of(LengthKind::Long, 1, 8),  // 40 s: a good long
        ];
        let mut dropped = Dropped::default();
        let kept = refine(
            &clips,
            1..=10,
            &sentences,
            &[],
            &kinds(),
            None,
            &mut dropped,
        );
        assert_eq!(
            kept.iter()
                .map(|draft| (draft.length_kind.unwrap(), draft.first, draft.last))
                .collect::<Vec<_>>(),
            [
                (LengthKind::Short, 1, 4),
                (LengthKind::Short, 1, 6),
                (LengthKind::Long, 1, 8)
            ]
        );
        assert_eq!(dropped.length, 3);
        // A kind that was not looked for is not kept as one.
        let only_long = Settled {
            lengths: vec![LengthKind::Long],
            ..kinds()
        };
        let kept = refine(
            &clips[..1],
            1..=10,
            &sentences,
            &[],
            &only_long,
            None,
            &mut Dropped::default(),
        );
        assert_eq!(kept[0].length_kind, None);
    }

    #[test]
    fn a_short_inside_a_long_clip_is_not_a_repeat_of_it_but_two_shorts_can_be() {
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
        let of = |kind, first, last| Candidate {
            length_kind: Some(kind),
            ..clip(first, last)
        };
        let mut dropped = Dropped::default();
        let drafts = refine(
            &[
                of(LengthKind::Long, 1, 8),
                of(LengthKind::Short, 3, 6),
                of(LengthKind::Short, 4, 7),
            ],
            1..=8,
            &sentences,
            &[],
            &kinds(),
            None,
            &mut dropped,
        );
        let kept = merge_overlaps(drafts, &sentences, &weights(), &mut dropped);
        assert_eq!(kept.len(), 2);
        assert!(kept
            .iter()
            .any(|draft| draft.length_kind == Some(LengthKind::Long)));
        assert_eq!(dropped.overlap, 1);
    }

    #[test]
    fn the_best_clips_are_the_best_of_each_kind_in_their_share_of_the_count() {
        let sentences = per_second(60);
        let of = |kind, total: f32, first| {
            let mut draft = draft_of(None, first + 19);
            draft.first = first;
            draft.length_kind = Some(kind);
            draft.scores = scores(total as u8);
            draft
        };
        let drafts = vec![
            of(LengthKind::Long, 9.0, 1),
            of(LengthKind::Long, 8.0, 2),
            of(LengthKind::Long, 7.0, 3),
            of(LengthKind::Short, 6.0, 4),
            of(LengthKind::Short, 5.0, 5),
            of(LengthKind::Short, 4.0, 6),
        ];
        let picks = rank(drafts, &sentences, &weights());
        // Three clips are two shorts (the odd one goes to the shorts) and one long.
        let settled = Settled {
            count: 3,
            ..kinds()
        };
        let (ordered, chosen) = best_first(picks.clone(), &settled);
        assert_eq!(chosen, 3);
        assert_eq!(
            ordered.iter().map(|pick| pick.first).collect::<Vec<_>>(),
            [1, 4, 5, 2, 3, 6]
        );
        // With one kind, or none, it is the count of the best.
        let one = Settled {
            lengths: vec![LengthKind::Long],
            ..settled.clone()
        };
        let (same, chosen) = best_first(picks.clone(), &one);
        assert_eq!((same, chosen), (picks, 3));
    }

    #[test]
    fn a_short_clip_gets_the_length_bonus_at_its_own_length() {
        let sentences = per_second(60);
        let mut short = draft_of(None, 20);
        short.length_kind = Some(LengthKind::Short);
        let mut long = draft_of(None, 20);
        long.length_kind = Some(LengthKind::Long);
        let mut drafts = [short, long, draft_of(None, 40)];
        lean(&mut drafts, &[], &sentences, &lean_rules());
        // 20 s is in the short sweet spot, but not in the long one (and 40 s is).
        let nudges: Vec<f32> = drafts.iter().map(|draft| draft.nudge).collect();
        assert_eq!(nudges, [0.2, 0.0, 0.2]);
    }

    #[test]
    fn a_short_that_takes_long_to_get_to_the_point_starts_on_a_quicker_sentence() {
        // The first sentence runs 12 seconds, the second two: a short starts on the second.
        let mut sentences = said(&[
            "Kai said that when he was young and lived far away from town he did not think much of it.",
            "Money is not the point.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
            "Kai got caught.",
        ]);
        sentences[0].end = 12.0;
        for (at, sentence) in sentences.iter_mut().enumerate().skip(1) {
            sentence.start = 12.0 + (at - 1) as f64 * 5.0;
            sentence.end = sentence.start + 2.0;
        }
        let (first, penalty, note) = better_start(
            &rules(),
            &sentences,
            1,
            6,
            10.0,
            Some(SHORT_OPENING_SECONDS),
        );
        assert_eq!((first, penalty), (2, 0));
        assert!(note.unwrap().contains("takes 12 s to get to the point"));
        // A long clip, or no limit, leaves it; and with nothing quicker the hook score is lowered instead.
        assert_eq!(
            better_start(&rules(), &sentences, 1, 6, 10.0, None),
            (1, 0, None)
        );
        let (first, penalty, _) = better_start(
            &rules(),
            &sentences,
            1,
            6,
            28.0,
            Some(SHORT_OPENING_SECONDS),
        );
        assert_eq!((first, penalty), (1, 3));
    }
}
