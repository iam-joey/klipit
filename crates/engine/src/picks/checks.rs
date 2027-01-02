//! What the code checks after the model has answered. The model chooses, but
//! it can name a sentence that is not there, run a clip too long, start on a
//! half-thought or pick an advertisement, and none of that reaches a person.

use super::chapters::Chapters;
use super::endings;
use super::settings::{Lean, Opening, Weights};
use super::tags::{best_words_in, joke_in, keywords_in, punchlines_in, story_in, BestWords, Joke, Punchline, Story};
use super::{Adjustment, Candidate, Category, HookType, LengthKind, Pick, Scores, Settled};
use crate::model::untrusted;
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
    /// Cut off in the middle of a point (its set-up or what explains it was left out) and no end nearby finishes it.
    #[serde(default)]
    pub ending: usize,
    /// A gaming clip whose model could not name the joke (its line, or a reason it is funny), or named a reaction that is not strong.
    #[serde(default)]
    pub no_joke: usize,
    /// A clip of under 25 seconds that does not end on its punch, and that no longer clip could be made of.
    #[serde(default)]
    pub unfinished_short: usize,
    /// A model found that the thought is not finished where the clip ends, and no end that is allowed finishes it.
    #[serde(default)]
    pub unfinished_end: usize,
    /// A gaming clip whose total score is under the least a clip is kept at (filler: see `gaming::limits::weakest_kept`).
    #[serde(default)]
    pub weak: usize,
    /// A gaming clip whose frames the model found to show nudity or sexual content (Instagram takes such a reel down), and why, one line each:
    /// the clip's title, the kind and what was seen.
    #[serde(default)]
    pub unsafe_content: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsafe_reasons: Vec<String>,
}

impl Dropped {
    pub fn total(&self) -> usize {
        self.invalid
            + self.sponsor
            + self.length
            + self.category
            + self.overlap
            + self.cold_open
            + self.ending
            + self.no_joke
            + self.unfinished_short
            + self.unfinished_end
            + self.weak
            + self.unsafe_content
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
    /// The title in a few words, or empty: one that is not a short line of words is not kept.
    pub short_title: String,
    pub reason: String,
    pub hook_type: Option<HookType>,
    pub length_kind: Option<LengthKind>,
    pub share_reason: String,
    pub mood: Option<Mood>,
    pub punchlines: Vec<Punchline>,
    /// The words the model named as the clip's best moment, when they are said in the clip.
    pub best_moment: Option<BestWords>,
    /// Why a gaming clip is funny, checked against its words.
    pub joke: Option<Joke>,
    /// A gaming clip as the story the picker told, with its times.
    pub story: Option<Story>,
    pub keywords: Vec<String>,
    pub risky: bool,
    /// The chapter (counted from 1) the clip starts in; `None` for a video without chapters.
    pub chapter: Option<usize>,
    /// Points added to or taken from the total by [`lean`]; zero until it has run.
    /// Still ends on a question or in the middle of a thought, after the check tried to mend it.
    pub dangling_end: bool,
    /// Opens on a lead-in ("so", "yeah") that the cut cannot take off, or ends on a reply with no payoff ("yeah", "exactly").
    pub opens_on_filler: bool,
    pub ends_on_reply: bool,
    /// How well the clip fits what the person asked for, 0 to 10; `None` when they asked for nothing in particular.
    pub on_topic: Option<u8>,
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
#[cfg(test)]
pub fn refine(
    clips: &[Candidate],
    numbers: std::ops::RangeInclusive<usize>,
    sentences: &[Sentence],
    words: &[Word],
    settled: &Settled,
    opening: Option<&Opening>,
    dropped: &mut Dropped,
) -> Vec<Draft> {
    refine_with(clips, numbers, sentences, words, &[], settled, opening, &Chapters::default(), dropped)
}

/// [`refine`] with who says each sentence (`talkers`, by sentence number minus one; empty when the voices were not told apart): a
/// clip then does not end on a short line of a voice that is not the clip's own, the host cutting in.
#[allow(clippy::too_many_arguments)]
pub fn refine_with(
    clips: &[Candidate],
    numbers: std::ops::RangeInclusive<usize>,
    sentences: &[Sentence],
    words: &[Word],
    talkers: &[Option<u32>],
    settled: &Settled,
    opening: Option<&Opening>,
    chapters: &Chapters,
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
            // A change of chapter is a change of topic: a clip that spills a little over it is cut back to its own chapter.
            let (inside, chapter_note) = stay_in_chapter(chapters, sentences, (clip.first, clip.last), shortest);
            let trimmed;
            let clip = if inside == (clip.first, clip.last) {
                clip
            } else {
                trimmed = Candidate { first: inside.0, last: inside.1, ..clip.clone() };
                &trimmed
            };
            // What the clip may be moved over: its own chapter (all of the window when the video has none).
            let numbers = fenced(&numbers, chapters, sentences, (clip.first, clip.last));
            // A clip that starts on the answer to a question opens on the question; the other checks are
            // for a podcast, where the clip has to stand on its own.
            let setup = context.filter(|_| punctuated).and_then(|rules| {
                setup_start(rules, &numbers, sentences, clip.first, clip.last, longest)
            });
            // Without punctuation a sentence is a phrase, and one that carries on from the one before ("and...") is put
            // back with what it carries on, not dropped for a later one.
            let back = context.filter(|_| !punctuated).and_then(|rules| {
                earlier_start(rules, &numbers, sentences, (clip.first, clip.last), (shortest, longest))
            });
            // And a start is not moved later at the cost of the length that does best.
            let taste = LengthKind::Long.target().0;
            let least_left = if punctuated || context.is_none() || longest <= taste { shortest } else { shortest.max(taste) };
            let (first, penalty, start_note) = match (opening, setup.or(back)) {
                (_, Some(before)) => {
                    let note = if punctuated && asks_something(&sentences[before - 1].text) {
                        ASKED_NOTE.to_string()
                    } else {
                        format!(
                            "the start was moved back {} sentence{} to include what it {}",
                            clip.first - before,
                            plural(clip.first - before),
                            if punctuated { "answers" } else { "carries on from" }
                        )
                    };
                    (before, 0, Some(note))
                }
                (Some(rules), None) => better_start(
                    rules,
                    sentences,
                    clip.first,
                    clip.last,
                    least_left,
                    (clip.length_kind == Some(LengthKind::Short)).then(|| ShortStart {
                        floor: LengthKind::Short.target().0,
                        has_hook: matches!(
                            clip.hook_type,
                            Some(HookType::Question | HookType::Quote | HookType::Command)
                        ),
                        words,
                    }),
                ),
                (None, None) => (clip.first, 0, None),
            };
            // A short or a long clip of the kinds that were asked for may run past its length to finish its point.
            let stretch = clip
                .length_kind
                .filter(|kind| settled.lengths.contains(kind))
                .map(|kind| longest + kind.stretch());
            let end = match context {
                Some(rules) => better_end(
                    rules,
                    sentences,
                    talkers,
                    &numbers,
                    (first, clip.last),
                    (shortest, longest, stretch),
                    punctuated,
                ),
                None => End::kept(clip.last),
            };
            let stop = context
                .filter(|rules| rules.ends_at_pauses && !punctuated && !end.dangling && !end.broken)
                .and_then(|rules| end_at_a_stop(rules, sentences, talkers, &numbers, (first, end.last), longest));
            let end = match stop {
                Some(last) => {
                    let why = "the end was moved on to where the speaker stops";
                    let note = Some(end.note.map_or_else(|| why.to_string(), |note| format!("{note}; {why}")));
                    End { note, ..End::kept(last) }
                }
                None => end,
            };
            if end.broken {
                dropped.ending += 1;
                continue;
            }
            let (last, end_note, dangling_end) = (end.last, end.note, end.dangling);
            let most = match stretch {
                Some(stretched) if end.stretched => stretched,
                _ => longest,
            };
            // A gaming moment the model told a little too long is not thrown away with its payoff: its setup gives way until it fits.
            let fitted = (settled.content_type == "gaming").then(|| start_that_fits(first, last, clip.story.as_ref().map(|story| story.payoff), sentences, most)).flatten();
            let fit_note = fitted.map(|later| format!("the model's clip was {:.0} s long: it starts {} sentence{} later to fit {most:.0} s", sentences[last - 1].end - sentences[first - 1].start, later - first, plural(later - first)));
            let first = fitted.unwrap_or(first);
            let note = [chapter_note, start_note, end_note, fit_note].into_iter().flatten().reduce(|all, next| format!("{all}; {next}"));
            let length = sentences[last - 1].end - sentences[first - 1].start;
            if length < shortest || length > most {
                dropped.length += 1;
                continue;
            }
            let (starts, ends) = (&sentences[first - 1], &sentences[last - 1]);
            let said = words
                .get(starts.first_word..ends.first_word + ends.word_count)
                .unwrap_or_default();
            // A gaming clip is picked for being funny, so the model must name the joke: its line has to be said in the clip, and it has to
            // say why it is funny. A clip with none that it can name is dropped.
            let joke = joke_in(clip.joke.as_ref(), said, if settled.content_type == "gaming" { crate::gaming::limits::reaction_laugh() } else { super::tags::REACTION_LAUGH });
            if settled.content_type == "gaming" && joke.is_none() {
                dropped.no_joke += 1;
                continue;
            }
            let moved = first != clip.first;
            let (opens_on_filler, ends_on_reply) = context.map_or((false, false), |rules| {
                (
                    cannot_cut_lead_in(rules, words, starts),
                    is_reply(rules, &ends.text),
                )
            });
            drafts.push(Draft {
                first,
                last,
                category: clip.category,
                scores: clip.scores,
                title: plain(&clip.title),
                short_title: short_title(&clip.short_title),
                reason: plain(&clip.reason),
                // The model named the type of the sentence it chose; a start that was moved is named again from its words.
                hook_type: match opening.filter(|_| moved) {
                    Some(rules) => strong_hook(rules, &starts.text).or(Some(HookType::Other)),
                    None => clip.hook_type,
                },
                length_kind: clip
                    .length_kind
                    .filter(|kind| settled.lengths.contains(kind)),
                share_reason: plain(&clip.share_reason),
                mood: clip.mood,
                punchlines: punchlines_in(&clip.punchlines, said),
                best_moment: best_words_in(clip.best_moment.as_deref(), said),
                joke,
                story: story_in(clip.story.as_ref(), first, last, sentences),
                keywords: keywords_in(&clip.keywords, first, last, sentences),
                risky: clip.risky,
                chapter: chapters.of_sentence(starts),
                dangling_end,
                opens_on_filler,
                ends_on_reply,
                on_topic: clip.on_topic,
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

/// The most seconds of a clip that may lie across a change of chapter to be cut off: more on both sides is a thought that runs across.
const MOST_SPILL: f64 = 12.0;

/// The sentences a clip that is on `(first, last)` may be moved over: those of its chapters, when it has any; `numbers` otherwise.
fn fenced(
    numbers: &std::ops::RangeInclusive<usize>,
    chapters: &Chapters,
    sentences: &[Sentence],
    (first, last): (usize, usize),
) -> std::ops::RangeInclusive<usize> {
    match (chapters.fence(sentences, first), chapters.fence(sentences, last)) {
        (Some((low, _)), Some((_, high))) => (*numbers.start()).max(low)..=(*numbers.end()).min(high),
        _ => numbers.clone(),
    }
}

/// Where a clip on sentences `(first, last)` stays inside its chapter: when it runs over the change into the next chapter by a few
/// seconds it ends before it (or starts after it, when the few seconds are at its start) as long as the rest is long enough; a clip
/// with a lot on both sides is one thought running across, and is left. The note says what was done.
fn stay_in_chapter(chapters: &Chapters, sentences: &[Sentence], (first, last): (usize, usize), shortest: f64) -> ((usize, usize), Option<String>) {
    let (Some(at), Some(later)) = (chapters.of_sentence(&sentences[first - 1]), chapters.of_sentence(&sentences[last - 1])) else {
        return ((first, last), None);
    };
    let Some(change) = (at < later).then(|| chapters.start_of(at + 1)).flatten() else { return ((first, last), None) };
    let (before, after) = (change - sentences[first - 1].start, sentences[last - 1].end - change);
    if before.min(after) > MOST_SPILL {
        return ((first, last), None);
    }
    let name = chapters.title(if after <= before { at } else { at + 1 }).unwrap_or_default();
    if after <= before {
        let end = (first..=last).rev().find(|number| sentences[number - 1].start < change).unwrap_or(first);
        if sentences[end - 1].end - sentences[first - 1].start >= shortest {
            return ((first, end), Some(format!("the end was moved {} sentence{} earlier to stay inside the chapter \"{name}\"", last - end, plural(last - end))));
        }
    } else {
        let start = (first..=last).find(|number| sentences[number - 1].start >= change).unwrap_or(last);
        if sentences[last - 1].end - sentences[start - 1].start >= shortest {
            return ((start, last), Some(format!("the start was moved {} sentence{} later to start inside the chapter \"{name}\"", start - first, plural(start - first))));
        }
    }
    ((first, last), None)
}

/// What the note says when a clip's start was moved back to the question it answers.
pub const ASKED_NOTE: &str =
    "the start was moved back one sentence to open on the question it answers";

/// Whether the transcript has its punctuation: most sentences end on a full stop, a question mark or an exclamation mark.
/// A transcript without it (some captions) says nothing about where a thought ends.
pub(super) fn punctuated(sentences: &[Sentence]) -> bool {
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
    let first = first_word(words[0]);
    if rules.never_start_with.contains(&first) {
        return Some(format!("starts with \"{first}\""));
    }
    depends_on_before(rules, &words, &first)
}

/// The first word of a sentence as it is looked up in the word lists: "it's" and "he'll" count as "it" and "he".
fn first_word(word: &str) -> String {
    word.chars()
        .take_while(|letter| *letter != '\'' && *letter != '’')
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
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
        starts_with_phrase(&rest, phrase)
            .then(|| format!("starts with \"{phrase}\", which depends on what was said before"))
    })
}

/// Whether the spoken `words` begin with the words of `phrase`.
fn starts_with_phrase(words: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split_whitespace().collect();
    words.len() >= wanted.len() && words.iter().zip(&wanted).all(|(said, want)| said == want)
}

/// The words of `text` as they are compared with the word lists, those with nothing left in them dropped.
fn spoken_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(spoken)
        .filter(|word| !word.is_empty())
        .collect()
}

/// What kind of strong opening `text` is, if it is one: a question, a saying or quote, or a short command. Those are the
/// openers that did best in hit podcast reels. Anything else ("I was driving home", a number, a plain claim) is not.
fn strong_hook(rules: &Opening, text: &str) -> Option<HookType> {
    let written: Vec<&str> = text.split_whitespace().collect();
    let said: Vec<String> = written.iter().map(|word| spoken(word)).collect();
    let plain = said.join(" ");
    if asks_something(text) {
        // "You know what I mean?" and "Does that make sense?" ask nothing a viewer wants answered.
        return (!rules.empty_questions.contains(&plain)).then_some(HookType::Question);
    }
    if rules
        .quote_markers
        .iter()
        .any(|marker| plain.contains(marker.as_str()))
    {
        return Some(HookType::Quote);
    }
    let rest = &said[super::skip_lead_in(&rules.lead_in, &written)..];
    (written.len() <= COMMAND_WORDS
        && rules
            .command_starts
            .iter()
            .any(|start| starts_with_phrase(rest, start)))
    .then_some(HookType::Command)
}

/// The most words a command may have: a longer sentence that starts like one is an explanation.
const COMMAND_WORDS: usize = 14;

/// Whether a strong opening can start a clip without the sentence before it: a question that points at something ("Why is it?")
/// cannot, unless it is long enough to say what it is about.
fn stands_alone(rules: &Opening, text: &str) -> bool {
    let words = spoken_words(text);
    words.len() >= 5
        || (words.len() >= 3 && !words.iter().any(|word| rules.needs_a_name.contains(word)))
}

/// Whether the sentence is only a reply to what was just said ("Yeah.", "Exactly, right.", "Wow."): a clip that ends on one has
/// run past its payoff.
fn is_reply(rules: &Opening, text: &str) -> bool {
    // Most sentences are far longer than a reply: they are told apart by their first few words, before anything is normalised.
    if text.split_whitespace().nth(REPLY_WORDS + 1).is_some() {
        return false;
    }
    let words = spoken_words(text);
    !words.is_empty()
        && words.len() <= REPLY_WORDS
        && words.iter().all(|word| rules.reply_words.contains(word))
}

/// The most words a reply may have.
const REPLY_WORDS: usize = 4;

/// Whether the sentence opens on a lead-in ("so", "yeah") that the cut cannot take off.
fn cannot_cut_lead_in(rules: &Opening, words: &[Word], sentence: &Sentence) -> bool {
    let opening: Vec<&Word> = words
        .get(sentence.first_word..sentence.first_word + sentence.word_count)
        .unwrap_or_default()
        .iter()
        .collect();
    let texts: Vec<&str> = opening.iter().map(|word| word.text.as_str()).collect();
    super::skip_lead_in(&rules.lead_in, &texts) > 0
        && super::lead_in_to_cut(&rules.lead_in, &opening) == 0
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
pub(super) const NEAR: f64 = 4.0;
/// The length, in seconds, that a clip is kept within when its end is moved, as long as the end can be mended that way.
const PREFERRED_LONGEST: f64 = 45.0;
/// How many sentences a start is moved back, an end moved either way, or a start moved later to leave a lead-in behind.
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

/// Words that carry on from what was just said. A clip does not open on one, and without punctuation the thought they carry
/// on is a phrase or two back.
const CARRIES_ON: &[&str] = &["and", "but", "aur", "lekin", "magar"];

/// Where a clip on sentences `(first, last)` of a transcript without punctuation should start when `first` leans on what
/// came before: the nearest earlier one that can open a clip, with no real silence on the way and the clip still within
/// `longest` seconds. It goes back at most half of `shortest` seconds, so that two clips that were apart never come to
/// share so much that one is dropped as a repeat of the other.
fn earlier_start(
    rules: &Opening,
    numbers: &std::ops::RangeInclusive<usize>,
    sentences: &[Sentence],
    (first, last): (usize, usize),
    (shortest, longest): (f64, f64),
) -> Option<usize> {
    let text = &sentences[first - 1].text;
    opening_fault(rules, text)?;
    let words: Vec<&str> = text.split_whitespace().collect();
    let opens = first_word(words.first()?);
    if !CARRIES_ON.contains(&opens.as_str()) && depends_on_before(rules, &words, &opens).is_none() {
        return None;
    }
    for number in (1..first).rev() {
        let (earlier, next) = (&sentences[number - 1], &sentences[number]);
        if !numbers.contains(&number)
            || next.start - earlier.end > NEAR
            || sentences[first - 1].start - earlier.start > shortest / 2.0
            || sentences[last - 1].end - earlier.start > longest
        {
            break;
        }
        if opening_fault(rules, &earlier.text).is_none() {
            return Some(number);
        }
    }
    None
}

/// Words a phrase turns to the next thing with.
const TURNS: &[&str] = &["so", "now", "okay", "ok", "next", "ab", "toh", "acha", "accha", "achha"];

/// Where a clip on sentences `(first, last)` of a transcript without punctuation should end instead, when the speaker runs
/// straight on from `last`: a little later, where they stop for a moment or someone else speaks, and never past the start
/// of the next thing. `None` when the end stays.
fn end_at_a_stop(
    rules: &Opening,
    sentences: &[Sentence],
    talkers: &[Option<u32>],
    numbers: &std::ops::RangeInclusive<usize>,
    (first, last): (usize, usize),
    longest: f64,
) -> Option<usize> {
    let stops = |number| thought_ends_after(sentences, talkers, number, *numbers.end());
    if stops(last) {
        return None;
    }
    (last + 1..=last + MOST_LATER)
        .take_while(|&number| {
            numbers.contains(&number)
                && sentences[number - 1].start - sentences[number - 2].end <= NEAR
                && sentences[number - 1].end - sentences[first - 1].start <= longest
                && !sentences[number - 1].text.split_whitespace().next().is_some_and(|word| TURNS.contains(&first_word(word).as_str()))
        })
        .find(|&number| stops(number) && end_fault(rules, sentences, (talkers, first), number, false).is_none())
}

/// What is wrong with ending a clip on `text`, if anything: it ends on a question, or on a thought that is not finished.
fn ending_fault(rules: &Opening, text: &str, punctuated: bool) -> Option<String> {
    let text = text.trim_end_matches(['"', '”', '’', ')', ' ']);
    if is_reply(rules, text) {
        return Some("ends on a reply with no payoff".into());
    }
    if punctuated {
        if asks_something(text) {
            return Some("ends on a question".into());
        }
        // "Goa,." is a person cut off by the other voice: the full stop is the transcript's, not the speaker's.
        if text.ends_with("...") || text.ends_with('…') || text.ends_with(",.") || !text.ends_with(['.', '!', '?']) {
            return Some("stops in the middle of a thought".into());
        }
    }
    let last = text
        .split_whitespace()
        .last()
        .map(spoken)
        .unwrap_or_default();
    // Some words end a fragment ("Insaan ki.") but are a natural last word of a whole sentence: "...abhi paanch saal mein.", "...woh bahar se aaye the.".
    let in_a_fragment = text.split_whitespace().count() <= FRAGMENT_WORDS && rules.dangling_fragment.contains(&last);
    (rules.dangling_end.contains(&last) || in_a_fragment).then(|| format!("ends on \"{last}\""))
}

/// The most words of a sentence that is a fragment: a last word that is only natural at the end of a whole sentence shows it is cut off.
const FRAGMENT_WORDS: usize = 4;

/// Words a host calls a guest by ("sir"), at the end of a short line.
const ADDRESS: &[&str] = &["sir", "sahab", "sahib", "madam", "maam", "ma'am"];
/// What a host's line starts with when it steers the talk back or on ("back to the story", "chalo agla sawal").
const STEERING: &[&str] = &["back to", "coming back to", "going back to", "chalo", "moving on", "next question", "agla sawal", "let's move on", "let me ask you"];
/// The most words of such a line.
const HOST_LINE_WORDS: usize = 7;
/// A line that is not the clip's voice: at most this many words, and the other voice at most this share of the clip's time.
const CUT_IN_WORDS: usize = 8;
const CUT_IN_SHARE: f64 = 0.3;

/// Whether `text` is a short line that a host says to a guest: it ends on "sir", or steers the talk ("back to the storyline").
/// Such a line ends a clip on the host, whatever the guest said before.
fn is_host_line(text: &str) -> bool {
    if text.split_whitespace().nth(HOST_LINE_WORDS).is_some() {
        return false;
    }
    let words = spoken_words(text);
    let plain = words.join(" ");
    words.len() >= 2
        && (words.last().is_some_and(|last| ADDRESS.contains(&last.as_str()))
            || STEERING.iter().any(|start| plain == *start || plain.starts_with(&format!("{start} "))))
}

/// What is wrong with ending on `text`, sentence `number`, when it is the host's: a line to the guest or to steer the talk, or a short line
/// of another voice than the clip's own.
fn host_fault(text: &str, sentences: &[Sentence], talkers: &[Option<u32>], first: usize, number: usize) -> Option<String> {
    let text = text.trim_end_matches(['"', '”', '’', ')', ' ']);
    if is_host_line(text) {
        return Some("ends on a line the host says to the guest, not the point".into());
    }
    cut_in(sentences, talkers, first, number)
}

/// The voice that talks most of the clip's time before sentence `number` (the clip starts on sentence `first`), with the share of that
/// time each voice has. `None` when the voices are not known.
fn voices_before(sentences: &[Sentence], talkers: &[Option<u32>], first: usize, number: usize) -> Option<(u32, Vec<(u32, f64)>)> {
    if number <= first || talkers.len() < sentences.len() {
        return None;
    }
    let mut time: Vec<(u32, f64)> = Vec::new();
    for at in first..number {
        let Some(talker) = talkers[at - 1] else { continue };
        let seconds = sentences[at - 1].end - sentences[at - 1].start;
        match time.iter_mut().find(|(who, _)| *who == talker) {
            Some((_, total)) => *total += seconds,
            None => time.push((talker, seconds)),
        }
    }
    let (main, _) = time.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((main, time))
}

/// Whether sentence `number`, the end of a clip that starts on sentence `first`, is a short line of another voice than the clip's own
/// (the voice that talks most of the clip's time): the host cutting in, or a listener's word. `None` when the voices are not known.
fn cut_in(sentences: &[Sentence], talkers: &[Option<u32>], first: usize, number: usize) -> Option<String> {
    let (main, time) = voices_before(sentences, talkers, first, number)?;
    let last = (*talkers.get(number - 1)?)?;
    if sentences[number - 1].text.split_whitespace().count() > CUT_IN_WORDS {
        return None;
    }
    let all: f64 = time.iter().map(|(_, seconds)| seconds).sum();
    let others: f64 = time.iter().filter(|(who, _)| *who == last).map(|(_, seconds)| seconds).sum();
    (last != main && all > 0.0 && others / all <= CUT_IN_SHARE).then(|| "ends on a short line of the other voice cutting in".into())
}

/// A question of at least this many words is the speaker making a point, not a prompt ("Kya?", "Why is that?").
const RHETORICAL_WORDS: usize = 6;

/// When sentence `last` is a question the clip's own voice asks, and it says something (a rhetorical question is how a point is made,
/// in Hindi most of all): whether that voice goes straight on to answer it. A question nobody answers (a listener's "Mhmm", the host,
/// a new topic after a pause) is a finished end; moving the end back before it would drop the point. `None` when it is not such a question
/// or the voices are not known.
fn own_question_answered(sentences: &[Sentence], talkers: &[Option<u32>], first: usize, last: usize) -> Option<bool> {
    let text = &sentences[last - 1].text;
    if !asks_something(text) || text.split_whitespace().count() < RHETORICAL_WORDS {
        return None;
    }
    let (main, _) = voices_before(sentences, talkers, first, last)?;
    (talkers[last - 1] == Some(main)).then(|| {
        sentences.get(last).is_some_and(|next| {
            talkers[last] == Some(main) && next.start - sentences[last - 1].end <= NEAR && next.text.split_whitespace().count() > REPLY_WORDS
        })
    })
}

/// How badly a clip that ends on a sentence is unfinished, and so what is done when no finished end is near.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// It ends on a question, a reply or a half sentence: it is marked and scored down.
    Text,
    /// It ends on a line of the host (to the guest, or cutting in): it goes back before it, and stays when there is no sentence to go back to.
    Host,
    /// It is cut off in the middle of a point: it is thrown out.
    Midway,
    /// The speaker is still going: the end is moved on when a finished one is near, and left as it is otherwise.
    Flowing,
}

/// What is wrong with ending a clip on sentence `number`, if anything: the sentence itself, or what is said right after it.
pub(super) fn end_fault(
    rules: &Opening,
    sentences: &[Sentence],
    (talkers, first): (&[Option<u32>], usize),
    number: usize,
    punctuated: bool,
) -> Option<(Kind, String)> {
    ending_fault(rules, &sentences[number - 1].text, punctuated)
        .map(|why| (Kind::Text, why))
        .or_else(|| host_fault(&sentences[number - 1].text, sentences, talkers, first, number).map(|why| (Kind::Host, why)))
        .or_else(|| {
            endings::unfinished(sentences, number).map(|(cut, why)| {
                let kind = match cut {
                    endings::Cut::Midway => Kind::Midway,
                    endings::Cut::Flowing => Kind::Flowing,
                };
                (kind, why)
            })
        })
}

/// Where a clip ends, and what was done to get it there.
struct End {
    last: usize,
    note: Option<String>,
    /// Still ends on a question or half a thought after the check tried to mend it.
    dangling: bool,
    /// Cut off in the middle of a point and nothing near it finishes it: the clip is not worth making.
    broken: bool,
    /// It was moved later past the clip's length, which the kinds of clip allow to finish a point.
    stretched: bool,
}

impl End {
    fn kept(last: usize) -> Self {
        Self {
            last,
            note: None,
            dangling: false,
            broken: false,
            stretched: false,
        }
    }
}

/// The most sentences an end is moved later: one more than a start or an end moved back, since a reply ("Right?") may stand between
/// the clip and the sentence that finishes it.
const MOST_LATER: usize = MOST_MOVED + 1;

/// Where a clip that ends on sentence `last` should end: on when that finishes it (a question gets its answer, a "because" its
/// reason), else one or two back, else where it is. `stretch` is the longest it may run to finish its point, when the kind of clip
/// allows it. A clip that is cut off in the middle of a point and cannot be ended anywhere better is `broken`.
fn better_end(
    rules: &Opening,
    sentences: &[Sentence],
    talkers: &[Option<u32>],
    numbers: &std::ops::RangeInclusive<usize>,
    (first, last): (usize, usize),
    (shortest, longest, stretch): (f64, f64, Option<f64>),
    punctuated: bool,
) -> End {
    let Some((kind, fault)) = end_fault(rules, sentences, (talkers, first), last, punctuated) else {
        return End::kept(last);
    };
    let start = sentences[first - 1].start;
    // The speaker's own rhetorical question that nobody answers is where the point lands: the end stays.
    let own_question = (kind == Kind::Text && rules.ends_on_own_question)
        .then(|| own_question_answered(sentences, talkers, first, last))
        .flatten();
    if own_question == Some(false) {
        return End::kept(last);
    }
    // A sentence that finishes it. When the clip is only cut off in the speaker's flow, only a clean end will do; when it stops on a
    // question, a reply or in the middle of a point, an end that the speaker merely runs on from is good enough.
    let mended = |number: usize| match end_fault(rules, sentences, (talkers, first), number, punctuated) {
        None => true,
        Some((found, _)) => found == Kind::Flowing && kind != Kind::Flowing,
    };
    // A reply with no payoff is never finished by more talk: the clip goes back to the line before it.
    let dead_end = is_reply(rules, &sentences[last - 1].text);
    // On to the sentence that completes the thought, if it is near and the clip stays within `limit` seconds.
    let later = |limit: f64| {
        if dead_end {
            return None;
        }
        for number in last + 1..=last + MOST_LATER {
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
    let moved = |(last, note): (usize, String), stretched: bool| End {
        last,
        note: Some(note),
        dangling: false,
        broken: false,
        stretched,
    };
    // Back to a sentence that is finished, one or two before, as long as the clip stays long enough.
    let earlier = || {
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
                return Some((number, note));
            }
        }
        None
    };
    // What the host said ends nothing the guest was saying: more talk does not finish it, only going back before it does.
    if kind == Kind::Host {
        return earlier().map_or(End::kept(last), |found| moved(found, false));
    }
    // A clip does best at 45 seconds or less, so a way to finish it within that is taken first.
    if let Some(found) = later(PREFERRED_LONGEST.min(longest)) {
        return moved(found, false);
    }
    // The answer to the speaker's own question does not fit in that: the question is where the clip ends.
    if own_question.is_some() {
        return End::kept(last);
    }
    if kind == Kind::Flowing {
        // The speaker only goes on: a finished end within the length is better, and none is no reason to touch the clip.
        return later(longest).map_or(End::kept(last), |found| moved(found, false));
    }
    if kind == Kind::Text {
        // A clip that stopped on a question or a reply goes back before it reaches for more length.
        if let Some(found) = earlier() {
            return moved(found, false);
        }
        if let Some(found) = later(longest) {
            return moved(found, false);
        }
    } else {
        // A clip cut off in the middle of a point keeps the point: it runs on to finish it, even past its length,
        // before it falls back to an earlier sentence that was a point of its own.
        if let Some(found) = later(longest) {
            return moved(found, false);
        }
    }
    if let Some(found) = stretch.and_then(later) {
        return moved(found, true);
    }
    if kind == Kind::Midway {
        if let Some(found) = earlier() {
            return moved(found, false);
        }
        return End {
            note: Some(format!("the clip {fault} and could not be mended")),
            broken: true,
            ..End::kept(last)
        };
    }
    End {
        note: Some(format!("the clip {fault} and could not be mended")),
        dangling: !dead_end,
        ..End::kept(last)
    }
}

pub(super) fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// The longest, in seconds, that the first sentence of a short clip may take: the hook is heard in the first two seconds,
/// so a sentence that rambles on for longer is a poor way to start it.
const SHORT_OPENING_SECONDS: f64 = 5.0;

/// What a short clip asks of its start that a long one does not.
struct ShortStart<'a> {
    /// The least a clip may have left when its start is moved later to open on a hook, in seconds.
    floor: f64,
    /// The model already said the clip opens on a question, a quote or a command.
    has_hook: bool,
    /// The words of the transcript, for telling whether a lead-in can be cut off.
    words: &'a [Word],
}

/// The first sentence that stands alone, looking a few sentences ahead as long as the clip stays long enough, or the
/// same start with a penalty when there is none. A short clip must open on its strongest line: a plain first sentence gives
/// way to a question, a quote or a command a few sentences in, when that stands alone and leaves the clip long enough,
/// and a sentence that takes more than `SHORT_OPENING_SECONDS` to get to the point does not stand alone.
/// Returns the sentence number to start on, the penalty, and a note.
fn better_start(
    rules: &Opening,
    sentences: &[Sentence],
    first: usize,
    last: usize,
    shortest: f64,
    short: Option<ShortStart>,
) -> (usize, u8, Option<String>) {
    let fault_of = |number: usize| {
        let sentence = &sentences[number - 1];
        opening_fault(rules, &sentence.text).or_else(|| {
            let seconds = sentence.end - sentence.start;
            (short.is_some() && seconds > SHORT_OPENING_SECONDS)
                .then(|| format!("takes {seconds:.0} s to get to the point"))
        })
    };
    let fault = fault_of(first);
    let end = sentences[last - 1].end;
    let moved = |number: usize, why: String| {
        let by = number - first;
        format!(
            "the start was moved {by} sentence{} later {why}",
            if by == 1 { "" } else { "s" }
        )
    };
    let first_is_hook = fault.is_none()
        && short.as_ref().is_some_and(|short| {
            short.has_hook || strong_hook(rules, &sentences[first - 1].text).is_some()
        });
    if let Some(short) = short.as_ref().filter(|_| !first_is_hook) {
        // A short that does not open on a hook takes the first line further in that is one and can start the clip on its own.
        let found = (first + 1..=(first + rules.look_ahead).min(last.saturating_sub(1))).find_map(
            |number| {
                let text = &sentences[number - 1].text;
                (end - sentences[number - 1].start >= short.floor
                    && fault_of(number).is_none()
                    && stands_alone(rules, text))
                .then(|| strong_hook(rules, text))
                .flatten()
                .map(|hook| (number, hook))
            },
        );
        if let Some((number, hook)) = found {
            return (
                number,
                0,
                Some(moved(number, format!("to open on {}", hook.phrase()))),
            );
        }
    }
    // A lead-in that the cut cannot take off ("So" said straight into the next word) is left behind for the next line that stands alone.
    if let (None, Some(short)) = (&fault, &short) {
        if cannot_cut_lead_in(rules, short.words, &sentences[first - 1]) {
            let clean =
                (first + 1..=(first + MOST_MOVED).min(last.saturating_sub(1))).find(|&number| {
                    let next = &sentences[number - 1];
                    end - next.start >= short.floor
                        && fault_of(number).is_none()
                        && stands_alone(rules, &next.text)
                        && !cannot_cut_lead_in(rules, short.words, next)
                });
            if let Some(number) = clean {
                let why = "to leave out a lead-in that could not be cut off".into();
                return (number, 0, Some(moved(number, why)));
            }
        }
    }
    let Some(fault) = fault else {
        return (first, 0, None);
    };
    for number in first + 1..=(first + rules.look_ahead).min(last) {
        if end - sentences[number - 1].start < shortest {
            break;
        }
        if fault_of(number).is_none() {
            return (
                number,
                0,
                Some(moved(number, format!("because it {fault}"))),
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
            give(
                rules.late_peak,
                "The liveliest moment comes only at the very end".into(),
            );
        }
        if let Some((hook, points)) = draft.hook_type.and_then(|hook| {
            rules
                .hook_type
                .get(hook.name())
                .map(|points| (hook, *points))
        }) {
            give(
                points,
                format!(
                    "Opens with {}, which {} in hit podcast reels",
                    hook.phrase(),
                    if points > 0.0 {
                        "did well"
                    } else {
                        "did worse"
                    }
                ),
            );
        }
        if draft.length_kind == Some(LengthKind::Short) {
            let hook = draft.counted().hook;
            let points = (f32::from(hook) - 5.0) * rules.short_hook;
            let fit = if points > 0.0 { "a strong" } else { "a weak" };
            give(points, format!("A short lives on its first line, and this one has {fit} one (hook {hook} of 10)"));
        }
        if draft.opens_on_filler {
            give(
                rules.filler_start,
                "Opens on a lead-in (\"so\", \"yeah\") that could not be cut off".into(),
            );
        }
        if draft.dangling_end {
            give(
                rules.dangling_end,
                "Ends on a question or in the middle of a thought".into(),
            );
        }
        if draft.ends_on_reply {
            give(
                rules.filler_end,
                "Ends on a reply with no payoff (\"yeah\", \"exactly\")".into(),
            );
        }
        if let Some(topic) = draft.on_topic {
            let points = (f32::from(topic) - 5.0) * rules.topic;
            let fit = if points > 0.0 {
                "About"
            } else {
                "Not much about"
            };
            give(points, format!("{fit} what was asked for ({topic} of 10)"));
        }
        let (sweet, kind) = match draft.length_kind {
            Some(LengthKind::Short) => (rules.short_sweet_from..=rules.short_sweet_to, "short"),
            _ => (rules.sweet_from..=rules.sweet_to, "long"),
        };
        if sweet.contains(&length) {
            give(
                rules.sweet_bonus,
                format!("Its length is the one that did best for a {kind} clip"),
            );
        }
        draft.nudge =
            (adjustments.iter().map(|found| found.points).sum::<f32>() * 100.0).round() / 100.0;
        draft.adjustments = adjustments;
    }
}

/// How many seconds over the longest a gaming clip the model named may be and still be kept, with a later start.
const GAMING_SPARE: f64 = 30.0;

/// The first sentence for a gaming clip of sentences `first` to `last` that the model made longer than `most` seconds (by no more than
/// [`GAMING_SPARE`]): the earliest sentence from which it fits, when that is not after the sentence its payoff lands in (`payoff`; the
/// clip's last sentence when the model did not say). `None` when the clip fits as it is, is far too long, or cannot keep its payoff.
fn start_that_fits(first: usize, last: usize, payoff: Option<usize>, sentences: &[Sentence], most: f64) -> Option<usize> {
    let end = sentences[last - 1].end;
    let length = end - sentences[first - 1].start;
    if length <= most || length > most + GAMING_SPARE {
        return None;
    }
    let latest = payoff.filter(|number| (first..=last).contains(number)).unwrap_or(last);
    (first + 1..=latest).find(|number| end - sentences[number - 1].start <= most)
}

/// The model's words as they are shown: one line, with none of the characters that are not seen but change how text reads
/// (controls, and the ones that turn its direction).
fn plain(given: &str) -> String {
    given.split_whitespace().map(untrusted::visible).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The most letters and words a short title may have: it is one small line above the picture.
pub const SHORT_TITLE_LETTERS: usize = 40;
const SHORT_TITLE_WORDS: usize = 6;

/// The short title as it is kept: trimmed, and dropped (empty) when it is not one short line of words, so that the headline falls back to the full title.
fn short_title(given: &str) -> String {
    let text = given.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = text.chars().count() <= SHORT_TITLE_LETTERS && text.split(' ').count() <= SHORT_TITLE_WORDS && !text.chars().any(char::is_control);
    if fits { text } else { String::new() }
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
            short_title: draft.short_title,
            reason: draft.reason,
            hook_type: draft.hook_type,
            length_kind: draft.length_kind,
            share_reason: draft.share_reason,
            mood: draft.mood,
            nudge: draft.nudge,
            adjustments: draft.adjustments,
            early_energy: draft.early_energy,
            peak_at: draft.peak_at,
            striking_at: None,
            mature: Vec::new(),
            punchlines: draft.punchlines,
            best_moment: draft.best_moment,
            joke: draft.joke,
            story: draft.story,
            keywords: draft.keywords,
            risky: draft.risky,
            chapter: draft.chapter,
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

/// Whether sentence `number` is said by the voice that talks most of the clip that starts on sentence `first` (true when the voices are not known).
pub(super) fn same_voice(sentences: &[Sentence], talkers: &[Option<u32>], first: usize, number: usize) -> bool {
    voices_before(sentences, talkers, first, number).is_none_or(|(main, _)| talkers[number - 1].is_none_or(|who| who == main))
}

/// Whether the thought is over after sentence `number`, not merely paused: the speaker stops for a moment, the next sentence is a question
/// or said by someone else, or the chapter ends there. A clip is grown only to such an end.
pub(super) fn thought_ends_after(sentences: &[Sentence], talkers: &[Option<u32>], number: usize, chapter_end: usize) -> bool {
    let Some(next) = sentences.get(number) else { return true };
    number >= chapter_end
        || next.start - sentences[number - 1].end >= THOUGHT_PAUSE
        || asks(&next.text)
        || (talkers.len() >= sentences.len() && talkers[number].is_some() && talkers[number] != talkers[number - 1])
}

/// A pause this long, in seconds, after a sentence ends a thought.
const THOUGHT_PAUSE: f64 = 0.4;

/// A clip shorter than this many seconds is kept only when it is a complete thought that ends on its punch or high point.
const SHORT_KEEP: f64 = 25.0;
/// A punchline lands at the end of a clip when it ends within this many seconds of the clip's end (a "Right?" may follow it).
const PUNCH_TAIL: f64 = 8.0;
/// The most sentences a clip is grown by.
const MOST_GROWN: usize = 12;

/// Holds the clips of under [`SHORT_KEEP`] seconds to the taste that a short works only when it is a complete thought on its punch:
/// one whose end is finished and which has a punchline, reveal or bust marked in its last [`PUNCH_TAIL`] seconds is kept; any other
/// is grown, sentence by sentence, to the first finished end that makes it a long clip (30 seconds or more, within what a long clip
/// may be and its chapter), and is thrown out when there is none. Does nothing unless both kinds of clip are looked for in a podcast,
/// since a person who asked for shorts only, or for a length, gets what they asked for.
#[allow(clippy::too_many_arguments)]
pub fn shorts_that_land(
    drafts: Vec<Draft>,
    sentences: &[Sentence],
    talkers: &[Option<u32>],
    settled: &Settled,
    opening: Option<&Opening>,
    chapters: &Chapters,
    dropped: &mut Dropped,
) -> Vec<Draft> {
    let (Some(rules), true) = (opening.filter(|_| settled.content_type == "podcast"), settled.lengths.contains(&LengthKind::Long)) else {
        return drafts;
    };
    let punctuated = punctuated(sentences);
    let (shortest, longest) = LengthKind::Long.allowed();
    drafts
        .into_iter()
        .filter_map(|mut draft| {
            let start = sentences[draft.first - 1].start;
            if sentences[draft.last - 1].end - start >= SHORT_KEEP {
                return Some(draft);
            }
            let ends = sentences[draft.last - 1].end;
            if !draft.dangling_end && !draft.ends_on_reply && draft.punchlines.iter().any(|punch| punch.end >= ends - PUNCH_TAIL) {
                return Some(draft);
            }
            // Grow it to the first finished end that makes a long clip, without leaving its chapter or a pause of more than `NEAR` seconds.
            let fence = chapters.fence(sentences, draft.last).map_or(sentences.len(), |(_, last)| last);
            let grown = (draft.last + 1..=(draft.last + MOST_GROWN).min(fence).min(sentences.len()))
                .take_while(|number| {
                    sentences[number - 1].start - sentences[number - 2].end <= NEAR
                        && sentences[number - 1].end - start <= longest
                        && same_voice(sentences, talkers, draft.first, *number)
                })
                .find(|number| {
                    sentences[number - 1].end - start >= shortest
                        && end_fault(rules, sentences, (talkers, draft.first), *number, punctuated).is_none()
                        && thought_ends_after(sentences, talkers, *number, fence)
                });
            match grown {
                Some(number) => {
                    let note = format!("the clip was grown {} sentences to {:.0} seconds to finish its thought", number - draft.last, sentences[number - 1].end - start);
                    draft.note = Some(draft.note.map_or(note.clone(), |said| format!("{said}; {note}")));
                    draft.last = number;
                    draft.length_kind = Some(LengthKind::Long);
                    draft.dangling_end = false;
                    draft.ends_on_reply = false;
                    Some(draft)
                }
                None => {
                    dropped.unfinished_short += 1;
                    None
                }
            }
        })
        .collect()
}

/// What choosing a clip from a chapter that already has one of the best costs, in points of its total: of two clips whose totals are
/// within this, the one from a chapter that has none yet is chosen, so that the best clips cover the video's topics.
const SAME_CHAPTER_COST: f32 = 0.3;

/// The picks with the best ones first, and how many those are: as many as the options ask for, and when both kinds of clip were
/// looked for, the best of each kind as many as its share of the count. The rest follow, best first. In a video with chapters the
/// best are spread over them (see [`SAME_CHAPTER_COST`]).
pub fn best_first(picks: Vec<Pick>, settled: &Settled) -> (Vec<Pick>, usize) {
    if picks.iter().any(|pick| pick.chapter.is_some()) {
        return spread_over_chapters(picks, settled);
    }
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

/// [`best_first`] for a video with chapters: the same number of the best of each kind, each chosen as the one with the highest total
/// less [`SAME_CHAPTER_COST`] for every clip already chosen from its chapter. `picks` are best first, and stay in that order within the
/// chosen and within the rest.
fn spread_over_chapters(picks: Vec<Pick>, settled: &Settled) -> (Vec<Pick>, usize) {
    // The places to fill: one for each kind looked for (a clip of no kind has none), or all together.
    let kinds = settled.lengths.len() >= 2;
    let mut room: Vec<usize> = if kinds { LengthKind::ALL.iter().map(|kind| settled.quota(*kind)).collect() } else { vec![settled.count] };
    let slot = |pick: &Pick| if kinds { pick.length_kind.map(|kind| kind as usize) } else { Some(0) };
    let mut chosen: Vec<usize> = Vec::new();
    let mut crowded: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    loop {
        let next = picks
            .iter()
            .enumerate()
            .filter(|(at, pick)| !chosen.contains(at) && slot(pick).is_some_and(|slot| room[slot] > 0))
            .map(|(at, pick)| {
                let held = pick.chapter.and_then(|chapter| crowded.get(&chapter)).copied().unwrap_or(0);
                (at, pick.total - SAME_CHAPTER_COST * held as f32)
            })
            .reduce(|best, found| if found.1 > best.1 { found } else { best });
        let Some((at, _)) = next else { break };
        room[slot(&picks[at]).unwrap_or(0)] -= 1;
        if let Some(chapter) = picks[at].chapter {
            *crowded.entry(chapter).or_default() += 1;
        }
        chosen.push(at);
    }
    chosen.sort_unstable();
    let count = chosen.len();
    let (best, rest): (Vec<_>, Vec<_>) = picks.into_iter().enumerate().partition(|(at, _)| chosen.binary_search(at).is_ok());
    (best.into_iter().chain(rest).map(|(_, pick)| pick).collect(), count)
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
            dangling_fragment: Vec::new(),
            ends_on_own_question: false,
            ends_at_pauses: false,
            quote_markers: ["people say", "famously said"].map(String::from).to_vec(),
            command_starts: ["stop", "don't", "you need to"].map(String::from).to_vec(),
            empty_questions: ["you know what i mean"].map(String::from).to_vec(),
            reply_words: ["yeah", "right", "exactly", "wow", "so", "i", "know"]
                .map(String::from)
                .to_vec(),
        }
    }

    /// What a short clip asks of its start, with no hook named by the model.
    fn short() -> Option<ShortStart<'static>> {
        Some(ShortStart {
            floor: 15.0,
            has_hook: false,
            words: &[],
        })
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

    #[test]
    fn a_gaming_clip_the_model_made_a_little_too_long_starts_later_to_fit_and_a_podcast_clip_is_thrown_out_as_before() {
        // Twenty sentences of five seconds. The model names sentences 2 to 16 (75 s) with the payoff in sentence 10: over the 60 s a clip may be.
        let sentences = said(&["x."; 20]);
        let story = |payoff: usize| Some(crate::picks::Story { setup: "He warns them.".into(), payoff, outcome: "Five stars.".into(), ..Default::default() });
        let long = Candidate { story: story(10), ..clip(2, 16) };
        let mut dropped = Dropped::default();
        let drafts = refine(std::slice::from_ref(&long), 1..=20, &sentences, &[], &settled(10.0, 60.0), None, &mut dropped);
        // It starts three sentences later (sentence 5, at 20 s), ends where it did, and says so; its story starts there too.
        assert_eq!((drafts[0].first, drafts[0].last, dropped.length), (5, 16, 0));
        assert!(drafts[0].note.as_deref().unwrap().contains("was 75 s long: it starts 3 sentences later to fit 60 s"), "{:?}", drafts[0].note);
        assert_eq!(drafts[0].story.as_ref().map(|story| (story.from, story.until)), Some((20.0, 80.0)));
        // A payoff in the part that would have to go, or a clip far too long, cannot be mended: thrown out for its length.
        for bad in [Candidate { story: story(3), ..clip(2, 16) }, Candidate { story: story(18), ..clip(1, 20) }] {
            let mut dropped = Dropped::default();
            assert!(refine(&[bad], 1..=20, &sentences, &[], &settled(10.0, 60.0), None, &mut dropped).is_empty());
            assert_eq!(dropped.length, 1);
        }
        // A podcast clip that is too long is thrown out, as it always was.
        let mut dropped = Dropped::default();
        let podcast = Settled { content_type: "podcast".into(), ..settled(10.0, 60.0) };
        assert!(refine(&[Candidate { joke: None, story: None, ..clip(2, 16) }], 1..=20, &sentences, &[], &podcast, None, &mut dropped).is_empty());
        assert_eq!(dropped.length, 1);
        // A gaming clip that fits is not touched.
        assert_eq!(start_that_fits(2, 12, Some(10), &sentences, 60.0), None);
    }

    #[test]
    fn a_gaming_clip_whose_joke_the_model_could_not_name_is_dropped_and_a_podcast_clip_needs_none() {
        let sentences = said(&["x."; 20]);
        let nameless = [Candidate { joke: None, ..clip(2, 8) }, Candidate { joke: Some(Joke { kind: crate::picks::JokeKind::None, ..clip(2, 8).joke.unwrap() }), ..clip(10, 16) }];
        let mut dropped = Dropped::default();
        assert!(refine(&nameless, 1..=20, &sentences, &[], &settled(10.0, 60.0), None, &mut dropped).is_empty());
        assert_eq!((dropped.no_joke, dropped.length), (2, 0));
        // With its joke named it is kept; and a podcast clip is not asked for one.
        let mut dropped = Dropped::default();
        assert_eq!(refine(&[clip(2, 8)], 1..=20, &sentences, &[], &settled(10.0, 60.0), None, &mut dropped).len(), 1);
        let podcast = Settled { content_type: "podcast".into(), ..settled(10.0, 60.0) };
        assert_eq!(refine(&nameless[..1], 1..=20, &sentences, &[], &podcast, None, &mut dropped).len(), 1);
        assert_eq!(dropped.no_joke, 0);
    }

    #[test]
    fn a_gaming_reaction_rated_five_is_kept_and_a_podcast_is_held_to_the_number_it_had() {
        let sentences = said(&["x."; 20]);
        let reaction = |laugh: u8| Candidate { joke: Some(Joke { kind: crate::picks::JokeKind::Reaction, laugh, ..clip(2, 8).joke.unwrap() }), ..clip(2, 8) };
        let mut dropped = Dropped::default();
        assert_eq!(refine(&[reaction(5)], 1..=20, &sentences, &[], &settled(10.0, 60.0), None, &mut dropped).len(), 1);
        assert!(refine(&[reaction(4)], 1..=20, &sentences, &[], &settled(10.0, 60.0), None, &mut dropped).is_empty());
        assert_eq!(dropped.no_joke, 1);
        // A podcast clip is not dropped for its joke at all, and the joke it keeps is the reaction rated 7 or more as before.
        let podcast = Settled { content_type: "podcast".into(), ..settled(10.0, 60.0) };
        let kept = refine(&[reaction(5)], 1..=20, &sentences, &[], &podcast, None, &mut dropped);
        assert_eq!((kept.len(), kept[0].joke.is_none(), dropped.no_joke), (1, true, 1));
    }

    fn clip(first: usize, last: usize) -> Candidate {
        Candidate {
            first,
            last,
            category: Category::Funny,
            scores: scores(7),
            title: "A title".into(),
            short_title: String::new(),
            reason: "Because.".into(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            on_topic: None,
            mood: None,
            punchlines: Vec::new(),
            best_moment: None,
            joke: Some(Joke { kind: crate::picks::JokeKind::Joke, line: "x".into(), why: "it is funny".into(), laugh: 6, on_screen: String::new(), start: 0.0, end: 0.0 }),
            story: None,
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
            short_title: String::new(),
            reason: String::new(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            best_moment: None,
            joke: None,
            story: None,
            keywords: Vec::new(),
            risky: false,
            chapter: None,
            dangling_end: false,
            opens_on_filler: false,
            ends_on_reply: false,
            on_topic: None,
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
                cold_open: 0,
                ending: 0,
                no_joke: 0,
                unfinished_short: 0,
                unfinished_end: 0,
                weak: 0,
                unsafe_content: 0,
                unsafe_reasons: Vec::new()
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
            short_title: String::new(),
            reason: String::new(),
            hook_type,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            best_moment: None,
            joke: None,
            story: None,
            keywords: Vec::new(),
            risky: false,
            chapter: None,
            dangling_end: false,
            opens_on_filler: false,
            ends_on_reply: false,
            on_topic: None,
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
            filler_start: -0.4,
            filler_end: -0.6,
            short_hook: 0.25,
            topic: 0.3,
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
        let quote: Vec<(f32, &str)> = drafts[0]
            .adjustments
            .iter()
            .map(|found| (found.points, found.reason.as_str()))
            .collect();
        assert_eq!(
            quote,
            [
                (
                    0.4,
                    "Opens with a quote, which did well in hit podcast reels"
                ),
                (0.2, "Its length is the one that did best for a long clip")
            ]
        );
        assert_eq!(
            drafts[1]
                .adjustments
                .iter()
                .map(|found| found.points)
                .collect::<Vec<_>>(),
            [-0.3, 0.2]
        );
        // A clip nothing moved has none, and the sum of what is kept is the nudge.
        assert!(drafts[3].adjustments.is_empty());
        assert!(drafts.iter().all(|draft| (draft
            .adjustments
            .iter()
            .map(|found| found.points)
            .sum::<f32>()
            - draft.nudge)
            .abs()
            < 0.001));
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

    /// Phrases of five seconds each with no punctuation, as [`said`] makes them.
    const PHRASES: [&str; 10] = [
        "guys you have seen me study for years", "and those years were very long", "and i have nothing left for it",
        "i have no will to study", "these days it is really hard", "i will study before the exams", "that is the plan for now",
        "the goals were small ones", "meet a few new people", "travel to a new country",
    ];

    #[test]
    fn a_phrase_that_carries_on_is_put_back_with_its_opening_and_not_dropped_for_a_later_line() {
        let sentences = said(&PHRASES);
        for first in [2, 3] {
            let drafts = mended(clip(first, 7), &sentences, &podcast(20.0, 60.0));
            assert_eq!((drafts[0].first, drafts[0].last, drafts[0].penalty), (1, 7, 0));
            assert!(drafts[0].note.as_deref().unwrap().contains("moved back"), "{:?}", drafts[0].note);
        }
        // With no room to go back, it goes forward as before.
        let drafts = mended(clip(2, 7), &sentences, &podcast(20.0, 30.0));
        assert_eq!(drafts[0].first, 4);
    }

    /// Phrases of five seconds with a second of silence before the last, which is long: a pause and then the point.
    fn with_payoff(lead: &[&str], payoff: &str) -> Vec<Sentence> {
        let mut sentences = said(&[lead, &[payoff, "and that was the end of it"]].concat());
        sentences[lead.len()..].iter_mut().for_each(|sentence| {
            sentence.start += 1.0;
            sentence.end += 1.0;
        });
        sentences[lead.len()].word_count = 30;
        sentences
    }

    #[test]
    fn a_long_last_phrase_after_a_pause_is_the_payoff_and_is_never_cut_off() {
        let english = Opening { ends_at_pauses: true, ..rules() };
        let lead = ["here is how it went for me", "the first year was the hardest", "nobody wanted to hear it", "we almost closed the shop", "then a stranger walked in", "he looked at the shelves"];
        for (before, payoff) in [
            ("so tell me what did you learn", "what i learned is that you keep the door open and you keep talking to people even when they leave without buying anything at all from you"),
            ("my teacher said only one thing", "he told me that the work you do when nobody is watching you is the only work that will ever really belong to you in the end"),
            ("mujhse sirf ek baat kahi", "beta jo kaam tum akele mein karte ho wahi tumhara asli kaam hai baaki sab toh duniya ko dikhane ke liye hota hai yaad rakhna"),
            ("there are three things you need", "a room with a window a friend who tells you the truth and enough money to fail twice without losing the roof over your head"),
        ] {
            let sentences = with_payoff(&[&lead[..], &[before]].concat(), payoff);
            for opening in [&english, &hinglish_rules()] {
                let drafts = refine_with(&[clip(1, 8)], 1..=sentences.len(), &sentences, &[], &[], &podcast(10.0, 60.0), Some(opening), &Chapters::default(), &mut Dropped::default());
                assert!(drafts.len() == 1 && drafts[0].last >= 8, "{before}: {:?}", drafts.first().map(|draft| draft.last));
            }
        }
        // A long clip keeps its length and its end.
        let many: Vec<&str> = lead.iter().cycle().take(15).copied().collect();
        let sentences = with_payoff(&many, "and that is why i still open the shop every single morning before anyone else on the street has even woken up to do it");
        let drafts = refine_with(&[clip(1, 16)], 1..=sentences.len(), &sentences, &[], &[], &podcast(60.0, 90.0), Some(&english), &Chapters::default(), &mut Dropped::default());
        assert!(drafts.len() == 1 && drafts[0].first == 1 && drafts[0].last >= 16);
    }

    #[test]
    fn an_end_is_never_moved_on_into_the_next_thing() {
        let english = Opening { ends_at_pauses: true, ..rules() };
        for turn in ["so", "now", "okay", "Okay", "next", "ab", "toh", "acha"] {
            let mut texts = PHRASES;
            let opens = format!("{turn} the other matter we had");
            texts[7] = &opens;
            let mut sentences = said(&texts);
            // The speaker stops after the ninth phrase, past the one that turns to the next thing.
            sentences[9].start += 1.0;
            sentences[9].end += 1.0;
            let drafts = refine_with(&[clip(1, 7)], 1..=sentences.len(), &sentences, &[], &[], &podcast(10.0, 60.0), Some(&english), &Chapters::default(), &mut Dropped::default());
            assert_eq!(drafts[0].last, 7, "{turn}");
        }
    }

    #[test]
    fn a_start_goes_back_only_so_far_that_two_clips_that_were_apart_are_both_kept() {
        // Every phrase after the first carries on, so the nearest one that can open a clip is the first.
        let texts = ["this is where it all began", "and one thing led to another", "and another after that", "and so it went on", "and on", "and further still", "and to the next town", "and then home again", "and back once more", "and that was it"];
        let sentences = said(&texts);
        // Phrases 5 to 10 are 30 s: going back to the first would be 20 s, more than half of the shortest.
        let settled = podcast(20.0, 60.0);
        let drafts: Vec<Draft> = [clip(1, 4), clip(5, 10)].into_iter().flat_map(|clip| mended(clip, &sentences, &settled)).collect();
        assert!(drafts[1].first >= 3, "{}", drafts[1].first);
        assert_eq!(merge_overlaps(drafts, &sentences, &weights(), &mut Dropped::default()).len(), 2);
    }

    #[test]
    fn a_gaming_clip_starts_where_it_did() {
        let sentences = said(&PHRASES);
        let gaming = refine(&[clip(2, 7)], 1..=10, &sentences, &[], &settled(10.0, 60.0), Some(&rules()), &mut Dropped::default());
        // Moved later past its "and"s as before, never back, and with no regard for the length a podcast clip does best at.
        assert_eq!(gaming[0].first, 4);
    }

    #[test]
    fn a_contraction_that_points_back_is_put_back_too() {
        let mut texts = PHRASES;
        texts[1] = "it's the best part of it";
        assert_eq!(mended(clip(2, 7), &said(&texts), &podcast(20.0, 60.0))[0].first, 1);
    }

    #[test]
    fn a_start_without_punctuation_is_not_moved_later_at_the_cost_of_the_length_that_does_best() {
        let sentences = said(&PHRASES[1..]);
        // Nothing comes before the first phrase, and the first two carry on. 40 s can lose ten and stay at 30; 35 s cannot.
        assert_eq!(mended(clip(1, 8), &sentences, &podcast(10.0, 60.0))[0].first, 3);
        let kept = mended(clip(1, 7), &sentences, &podcast(10.0, 60.0));
        assert_eq!((kept[0].first, kept[0].penalty), (1, rules().hook_penalty));
    }

    #[test]
    fn without_punctuation_an_english_clip_ends_where_the_speaker_stops_or_another_takes_over() {
        let mut sentences = said(&PHRASES);
        let english = Opening { ends_at_pauses: true, ..rules() };
        let ends = |sentences: &[Sentence], talkers: &[Option<u32>], opening: &Opening, longest| {
            refine_with(&[clip(1, 7)], 1..=sentences.len(), sentences, &[], talkers, &podcast(10.0, longest), Some(opening), &Chapters::default(), &mut Dropped::default())[0].last
        };
        // The ninth phrase is followed by a second of silence.
        sentences[9].start += 1.0;
        sentences[9].end += 1.0;
        assert_eq!(ends(&sentences, &[], &english, 60.0), 9);
        assert_eq!(ends(&sentences, &[], &rules(), 60.0), 7, "a language that tells its phrases by their words keeps its end");
        assert_eq!(ends(&sentences, &[], &english, 40.0), 7, "not past the longest a clip may be");
        // Another voice after the eighth is a stop too.
        let talkers: Vec<Option<u32>> = (0..10).map(|at| Some(u32::from(at >= 8))).collect();
        assert_eq!(ends(&sentences, &talkers, &english, 60.0), 8);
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
        // A start that was moved is named again from its own words, not by what the model said of the one it chose.
        assert_eq!(
            (drafts[0].first, drafts[0].hook_type),
            (1, Some(HookType::Other))
        );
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
        // Three clips are one short and two longs: the best lean to the long clips.
        let settled = Settled {
            count: 3,
            ..kinds()
        };
        let (ordered, chosen) = best_first(picks.clone(), &settled);
        assert_eq!(chosen, 3);
        assert_eq!(
            ordered.iter().map(|pick| pick.first).collect::<Vec<_>>(),
            [1, 2, 4, 3, 5, 6]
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
        let (first, penalty, note) = better_start(&rules(), &sentences, 1, 6, 10.0, short());
        assert_eq!((first, penalty), (2, 0));
        assert!(note.unwrap().contains("takes 12 s to get to the point"));
        // A long clip, or no limit, leaves it; and with nothing quicker the hook score is lowered instead.
        assert_eq!(
            better_start(&rules(), &sentences, 1, 6, 10.0, None),
            (1, 0, None)
        );
        let (first, penalty, _) = better_start(&rules(), &sentences, 1, 6, 28.0, short());
        assert_eq!((first, penalty), (1, 3));
    }

    #[test]
    fn a_question_a_saying_or_a_short_command_is_a_strong_opening_and_a_plain_statement_is_not() {
        let kind = |text| strong_hook(&rules(), text);
        assert_eq!(kind("Is love enough?"), Some(HookType::Question));
        assert_eq!(
            kind("There's a reason why people say pressure is a privilege."),
            Some(HookType::Quote)
        );
        assert_eq!(
            kind("Stop comparing yourself to other people."),
            Some(HookType::Command)
        );
        assert_eq!(
            kind("So, don't fall in love too fast."),
            Some(HookType::Command)
        );
        assert_eq!(
            kind("You need to be your partner's biggest fan."),
            Some(HookType::Command)
        );
        // A tag question checks a point; a statement, a story and a long explanation that starts like a command do not open strongly.
        assert_eq!(kind("That is the whole thing, right?"), None);
        assert_eq!(kind("You know what I mean?"), None);
        assert_eq!(kind("I was driving home when it happened."), None);
        assert_eq!(kind("Your real investor is your consumer."), None);
        assert_eq!(kind("Stop and think about how many of the people you know have ever really asked themselves that."), None);
        // A question that points at something unsaid cannot start a clip, however strong; a longer one says what it is about.
        assert!(!stands_alone(&rules(), "Why is it?"));
        assert!(stands_alone(&rules(), "Is love enough?"));
        assert!(stands_alone(
            &rules(),
            "Do you know why that happens to everyone?"
        ));
    }

    #[test]
    fn a_short_reply_is_no_payoff_to_end_on_but_a_sentence_with_something_to_say_is() {
        for reply in [
            "Yeah.",
            "Right.",
            "Exactly.",
            "Wow.",
            "Yeah, exactly.",
            "So, yeah, right.",
        ] {
            assert!(is_reply(&rules(), reply), "{reply}");
        }
        assert!(!is_reply(&rules(), "Yeah, that is how Kai won the game."));
        assert!(!is_reply(&rules(), "You are losing your credibility."));
        assert!(!is_reply(&rules(), ""));
    }

    #[test]
    fn a_short_that_opens_on_a_plain_line_starts_on_the_question_a_few_sentences_in() {
        // Seconds are five a sentence. The question is the third sentence, and what is left of the clip is 20 seconds.
        let sentences = said(&[
            "Kai opened a small shop in town.",
            "The shop did well for years.",
            "What would you do with ten million dollars?",
            "Kai gave it all away to strangers.",
            "Kai slept better than ever.",
        ]);
        let (first, penalty, note) = better_start(&rules(), &sentences, 1, 5, 10.0, short());
        assert_eq!((first, penalty), (3, 0));
        assert_eq!(
            note.as_deref(),
            Some("the start was moved 2 sentences later to open on a question")
        );
        // A first sentence that is already a hook stays, and so does one the model named a hook.
        let mut hooked = sentences.clone();
        hooked[0].text = "Stop opening small shops.".into();
        assert_eq!(
            better_start(&rules(), &hooked, 1, 5, 10.0, short()),
            (1, 0, None)
        );
        let named = Some(ShortStart {
            floor: 15.0,
            has_hook: true,
            words: &[],
        });
        assert_eq!(
            better_start(&rules(), &sentences, 1, 5, 10.0, named),
            (1, 0, None)
        );
        // A long clip is not moved, nor is a short that would be left under 15 seconds, nor one that would start on a pointing question.
        assert_eq!(
            better_start(&rules(), &sentences, 1, 5, 10.0, None),
            (1, 0, None)
        );
        assert_eq!(
            better_start(&rules(), &sentences, 1, 4, 10.0, short()),
            (1, 0, None)
        );
        let mut pointing = sentences.clone();
        pointing[2].text = "Why is it?".into();
        assert_eq!(
            better_start(&rules(), &pointing, 1, 5, 10.0, short()),
            (1, 0, None)
        );
    }

    #[test]
    fn the_hook_a_short_opens_on_is_named_again_when_its_start_moved() {
        let sentences = said(&[
            "Kai opened a small shop in town.",
            "The shop did well for years.",
            "What would you do with ten million dollars?",
            "Kai gave it all away to strangers.",
            "Kai slept better than ever.",
            "Kai kept the shop.",
        ]);
        let mut clip = clip(1, 6);
        clip.length_kind = Some(LengthKind::Short);
        clip.hook_type = Some(HookType::BoldClaim);
        let settled = Settled {
            lengths: LengthKind::ALL.to_vec(),
            ..podcast(10.0, 60.0)
        };
        let moved = mended(clip.clone(), &sentences, &settled);
        assert_eq!(
            (moved[0].first, moved[0].hook_type),
            (3, Some(HookType::Question))
        );
        // Left where it was, what the model said stands.
        clip.first = 3;
        let kept = mended(clip, &sentences, &settled);
        assert_eq!(
            (kept[0].first, kept[0].hook_type),
            (3, Some(HookType::BoldClaim))
        );
    }

    #[test]
    fn a_clip_that_ends_on_a_reply_goes_back_to_the_payoff_and_is_marked_when_it_cannot() {
        let sentences = said(&[
            "Kai made a plan.",
            "The plan was to give everything away.",
            "That is how Kai got rich.",
            "Yeah.",
            "Right.",
            "Kai kept going and going.",
        ]);
        // Two replies after the payoff: the clip goes back past both of them, and is not stretched on to more talk.
        let drafts = mended(clip(1, 5), &sentences, &podcast(10.0, 60.0));
        assert_eq!(drafts[0].last, 3);
        assert!(!drafts[0].ends_on_reply && !drafts[0].dangling_end);
        assert!(drafts[0]
            .note
            .as_deref()
            .unwrap()
            .contains("ends on a reply with no payoff"));
        // When going back would leave the clip too short, it stays and is marked, so the score loses points for it.
        let drafts = mended(clip(1, 5), &sentences, &podcast(20.0, 60.0));
        assert_eq!(
            (
                drafts[0].last,
                drafts[0].ends_on_reply,
                drafts[0].dangling_end
            ),
            (5, true, false)
        );
        // A reply in the middle is no fault.
        let drafts = mended(clip(1, 3), &sentences, &podcast(10.0, 60.0));
        assert!(!drafts[0].ends_on_reply && drafts[0].note.is_none());
    }

    /// The built-in opening rules for Hinglish, as the engine uses them.
    fn hinglish_rules() -> Opening {
        crate::picks::settings::opening(&crate::process::scratch(&format!("checks-hinglish-{:?}", std::thread::current().id())), "hi").unwrap().expect("a list for Hindi")
    }

    fn mended_hinglish(clip: Candidate, sentences: &[Sentence], talkers: &[Option<u32>], settled: &Settled) -> Vec<Draft> {
        refine_with(&[clip], 1..=sentences.len(), sentences, &[], talkers, settled, Some(&hinglish_rules()), &Chapters::default(), &mut Dropped::default())
    }

    #[test]
    fn a_hinglish_clip_does_not_end_on_a_listeners_hmm_or_a_got_it() {
        for backchannel in ["Mhmm.", "Mhmm, got it.", "Hmmm.", "Achha achha.", "Haan ji."] {
            let sentences = said(&["Yeh poora system ek jaal hai.", "Jo bhi isme fasta hai woh nikal nahi pata.", "Aur isliye log darte hain.", backchannel, "Phir aage kya hua."]);
            let drafts = mended_hinglish(clip(1, 4), &sentences, &[], &podcast(10.0, 60.0));
            assert_eq!(drafts[0].last, 3, "{backchannel}");
            assert!(drafts[0].note.as_deref().unwrap().contains("reply"), "{backchannel}");
        }
    }

    #[test]
    fn a_hinglish_clip_does_not_end_on_the_host_steering_the_talk_or_calling_the_guest_sir() {
        for host in ["Back to storyline sir.", "Chalo agla sawal.", "Coming back to Nvidia.", "Yes sir."] {
            let sentences = said(&["Yeh poora system ek jaal hai.", "Jo bhi isme fasta hai woh nikal nahi pata.", "Aur isliye log darte hain.", host, "Yeh AI ki baatein ho rahi hain."]);
            let drafts = mended_hinglish(clip(1, 4), &sentences, &[], &podcast(10.0, 60.0));
            assert_eq!(drafts[0].last, 3, "{host}");
        }
        // A long sentence that only ends on "sir" is the guest's own words.
        let sentences = said(&["Yeh poora system ek jaal hai.", "Jo bhi isme fasta hai woh nikal nahi pata.", "Maine apne kutte ko theek kar liya usne kaha sir.", "Woh baat alag hai."]);
        assert_eq!(mended_hinglish(clip(1, 3), &sentences, &[], &podcast(10.0, 60.0))[0].last, 3);
    }

    #[test]
    fn a_hinglish_sentence_that_stops_on_a_small_word_or_in_the_middle_of_a_phrase_is_mended() {
        for unfinished in [
            "Hamari yeh baat tab tak nahi samajh aayegi jab tak jo.",
            "Isme sabse badi dikkat jo hai woh jise.",
            "Hum us din ek aise insaan se mile jinke.",
        ] {
            let sentences = said(&["Aap ekdum taza dikhna padega.", "Yeh poora system ek jaal hai.", unfinished, "Chaitanya matlab?"]);
            let drafts = mended_hinglish(clip(1, 3), &sentences, &[], &podcast(10.0, 60.0));
            assert_eq!(drafts[0].last, 2, "{unfinished}: {:?}", drafts[0].note);
        }
        // "US" the country, "yeh" and "woh" can finish a sentence.
        for finished in ["Wahan sabse zyada log US.", "Atom bomb se bhi zabardast cheez hai yeh.", "Bhai main sunkar ekdum hansta hoon woh."] {
            let sentences = said(&["Aap ekdum taza dikhna padega.", "Yeh poora system ek jaal hai.", finished, "Chaitanya matlab?"]);
            assert_eq!(mended_hinglish(clip(1, 3), &sentences, &[], &podcast(10.0, 60.0))[0].last, 3, "{finished}");
        }
    }

    #[test]
    fn a_whole_hindi_sentence_may_end_on_a_postposition_or_the_word_for_were_but_a_fragment_may_not() {
        // "mein", "ko", "the" (were), "bade bade" and "se" are natural last words of a Hindi sentence.
        for finished in [
            "Matlab jis duniya ko hum jaante hain woh sab badlega abhi paanch saal mein.",
            "Woh quickly na sirf detect karega balki engage kar dega interceptor ko.",
            "Humne boundary bana di toh hum kehte woh bahar se aaye the.",
            "Toh aapko ekdam taza dikhna padega kyunki Gurudev baithe hain wahan bahut saare bade bade.",
            "Yeh sab usne mujhse seekha tha jo mujhe sabse pyara hai us insaan se.",
        ] {
            let sentences = said(&["Aap ekdum taza dikhna padega.", "Yeh poora system ek jaal hai.", finished, "Chaitanya matlab?"]);
            let drafts = mended_hinglish(clip(1, 3), &sentences, &[], &podcast(10.0, 60.0));
            assert_eq!(drafts[0].last, 3, "{finished}: {:?}", drafts[0].note);
        }
        // The same words on a fragment: the speaker was cut off.
        for fragment in ["Insaan ki.", "Woh bahar se.", "Hamare yahan mein."] {
            let sentences = said(&["Aap ekdum taza dikhna padega.", "Yeh poora system ek jaal hai.", fragment, "Chaitanya matlab?"]);
            let drafts = mended_hinglish(clip(1, 3), &sentences, &[], &podcast(10.0, 60.0));
            assert_eq!(drafts[0].last, 2, "{fragment}: {:?}", drafts[0].note);
        }
    }

    #[test]
    fn a_sentence_the_transcript_closed_with_a_comma_and_a_full_stop_is_a_person_cut_off() {
        let sentences = said(&["That's what all of Delhi does today, runs away to Goa.", "I mean, I keep telling people in Goa,.", "You've got the sea air.", "Next topic."]);
        let drafts = mended(clip(1, 2), &sentences, &podcast(5.0, 60.0));
        assert_eq!(drafts[0].last, 3, "{:?}", drafts[0].note);
    }

    #[test]
    fn a_hindi_speakers_own_question_that_nobody_answers_is_where_the_clip_ends() {
        let rhetorical = "Do you really think woh apne parents se share karega?";
        let sentences = said(&["Ek bachcha jo mental problems face kar raha hai, usko ab ek aisa companion mil gaya hai.", "Woh uski har haan mein haan karta hai.", rhetorical, "Mhmm mhmm.", "Aur phir aage yeh hota hai."]);
        let (guest, host) = (Some(1), Some(0));
        let kept = |talkers: &[Option<u32>], rules: &Opening| {
            refine_with(&[clip(1, 3)], 1..=5, &sentences, &[], talkers, &podcast(5.0, 60.0), Some(rules), &Chapters::default(), &mut Dropped::default())
        };
        // The guest asks it and the host only says "mhmm": the question is the point, and the end stays on it.
        let drafts = kept(&[guest, guest, guest, host, guest], &hinglish_rules());
        assert_eq!((drafts[0].last, drafts[0].dangling_end, drafts[0].note.as_deref()), (3, false, None));
        // Without the voices, or in a language whose rules do not say so, a question is moved back before it as ever.
        assert_ne!(kept(&[], &hinglish_rules())[0].last, 3);
        assert_ne!(kept(&[guest, guest, guest, host, guest], &Opening { ends_on_own_question: false, ..hinglish_rules() })[0].last, 3);
        // A short prompt ("Kya?") says nothing, and a question the voice goes on to answer is run on to its answer.
        let sentences = said(&["Yeh poora system ek jaal hai.", "Jo bhi isme fasta hai woh nikal nahi pata.", "Kya hota hai phir isme jab koi fas jata hai?", "Uska poora paisa jata hai aur izzat bhi jati hai."]);
        let drafts = refine_with(&[clip(1, 3)], 1..=4, &sentences, &[], &[guest; 4], &podcast(5.0, 60.0), Some(&hinglish_rules()), &Chapters::default(), &mut Dropped::default());
        assert_eq!(drafts[0].last, 4, "{:?}", drafts[0].note);
    }

    #[test]
    fn a_clip_does_not_end_on_a_short_line_of_another_voice_than_its_own_when_the_voices_are_known() {
        let sentences = said(&["Yeh poora system ek jaal hai.", "Jo bhi isme fasta hai woh nikal nahi pata.", "Aur isliye log darte hain.", "Aisa hi hota hai."]);
        let guest = Some(1);
        let host = Some(0);
        // The host's four words at the end: the clip goes back before them.
        let drafts = mended_hinglish(clip(1, 4), &sentences, &[guest, guest, guest, host], &podcast(10.0, 60.0));
        assert_eq!(drafts[0].last, 3);
        assert!(drafts[0].note.as_deref().unwrap().contains("other voice"), "{:?}", drafts[0].note);
        // The same line by the clip's own voice is no fault, and neither is it when the voices are not known.
        assert_eq!(mended_hinglish(clip(1, 4), &sentences, &[guest; 4], &podcast(10.0, 60.0))[0].last, 4);
        assert_eq!(mended_hinglish(clip(1, 4), &sentences, &[], &podcast(10.0, 60.0))[0].last, 4);
        // A voice that talks a good part of the clip is part of it: a back and forth is not cut in on.
        assert_eq!(mended_hinglish(clip(1, 4), &sentences, &[guest, host, host, host], &podcast(10.0, 60.0))[0].last, 4);
    }

    #[test]
    fn a_lead_in_the_cut_cannot_take_off_is_marked_so_that_the_clip_loses_points() {
        let word = |text: &str, start: f64, end: f64| Word {
            text: text.into(),
            start,
            end,
            confidence: 1.0,
        };
        // "So" runs straight into the next word, so it stays; "Yeah," is followed by a pause, so it goes.
        let words = vec![
            word("So", 0.0, 0.2),
            word("let's", 0.2, 0.5),
            word("go", 0.5, 0.9),
            word("Yeah,", 5.0, 5.3),
            word("what", 5.6, 5.9),
            word("now?", 5.9, 6.2),
        ];
        let mut sentences = said(&["So let's go.", "Yeah, what now?"]);
        sentences[0].word_count = 3;
        sentences[1].first_word = 3;
        sentences[1].word_count = 3;
        let drafts = refine(
            &[clip(1, 2)],
            1..=2,
            &sentences,
            &words,
            &podcast(5.0, 60.0),
            Some(&rules()),
            &mut Dropped::default(),
        );
        assert!(drafts[0].opens_on_filler);
        let drafts = refine(
            &[clip(2, 2)],
            1..=2,
            &sentences,
            &words,
            &podcast(2.0, 60.0),
            Some(&Opening {
                lead_in: vec!["yeah".into()],
                ..rules()
            }),
            &mut Dropped::default(),
        );
        assert!(!drafts[0].opens_on_filler);
    }

    #[test]
    fn a_filler_open_a_reply_end_and_the_topic_each_move_the_total_with_a_reason() {
        let sentences = per_second(60);
        let rules = Lean {
            early_energy: 0.0,
            late_peak: 0.0,
            sweet_bonus: 0.0,
            ..lean_rules()
        };
        let mut weak = draft_of(None, 40);
        weak.opens_on_filler = true;
        weak.ends_on_reply = true;
        let mut on = draft_of(None, 40);
        on.on_topic = Some(9);
        let mut off = draft_of(None, 40);
        off.on_topic = Some(1);
        let mut middling = draft_of(None, 40);
        middling.on_topic = Some(5);
        let mut drafts = [weak, on, off, middling, draft_of(None, 40)];
        lean(&mut drafts, &[], &sentences, &rules);
        let nudges: Vec<f32> = drafts.iter().map(|draft| draft.nudge).collect();
        assert_eq!(nudges, [-1.0, 1.2, -1.2, 0.0, 0.0]);
        assert_eq!(
            drafts[1].adjustments[0].reason,
            "About what was asked for (9 of 10)"
        );
        assert_eq!(
            drafts[2].adjustments[0].reason,
            "Not much about what was asked for (1 of 10)"
        );
        assert!(drafts[0]
            .adjustments
            .iter()
            .any(|found| found.reason.starts_with("Opens on a lead-in")));
        assert!(drafts[0]
            .adjustments
            .iter()
            .any(|found| found.reason.starts_with("Ends on a reply")));
        // The topic moves a clip past a close neighbour: the same scores rank the one on the topic first.
        let ranked = rank(drafts.to_vec(), &sentences, &weights());
        assert_eq!(ranked[0].adjustments[0].points, 1.2);
    }

    #[test]
    fn a_short_leaves_behind_a_lead_in_the_cut_cannot_take_off_when_the_next_line_stands_alone() {
        // Sentences of five seconds, each said with no pause between its words, so no lead-in can be cut.
        let texts = [
            "So the shop did well for years.",
            "Kai gave ten million dollars to strangers.",
            "Kai slept better than ever.",
            "Kai kept the shop open.",
            "Kai never regretted it.",
        ];
        let mut words = Vec::new();
        let mut sentences = said(&texts);
        for (at, sentence) in sentences.iter_mut().enumerate() {
            sentence.first_word = words.len();
            for (n, text) in sentence.text.split(' ').enumerate() {
                let start = at as f64 * 5.0 + n as f64 * 0.3;
                words.push(Word {
                    text: text.into(),
                    start,
                    end: start + 0.3,
                    confidence: 1.0,
                });
            }
            sentence.word_count = words.len() - sentence.first_word;
        }
        let start = |words: &[Word]| {
            let short = ShortStart {
                floor: 15.0,
                has_hook: false,
                words,
            };
            better_start(&rules(), &sentences, 1, 5, 10.0, Some(short))
        };
        let (first, penalty, note) = start(&words);
        assert_eq!((first, penalty), (2, 0));
        assert!(note
            .unwrap()
            .contains("to leave out a lead-in that could not be cut off"));
        // With a pause after the "So" the cut takes it off, and the start stays.
        for word in words.iter_mut().skip(1).take(5) {
            word.start += 0.4;
            word.end += 0.4;
        }
        assert_eq!(start(&words), (1, 0, None));
    }

    #[test]
    fn a_clip_that_stops_before_its_explanation_runs_on_to_it() {
        let sentences = said(&[
            "Kai ran away.",
            "Kai hid.",
            "Kai got far.",
            "Because he was afraid.",
            "Kai went home.",
        ]);
        let drafts = mended(clip(1, 3), &sentences, &podcast(5.0, 60.0));
        assert_eq!(drafts[0].last, 4);
        assert!(drafts[0]
            .note
            .as_deref()
            .unwrap()
            .contains("followed by a sentence that goes on with \"because\""));
    }

    #[test]
    fn a_clip_that_is_cut_before_the_speakers_own_tag_goes_past_it_to_a_finished_sentence() {
        let sentences = said(&["Kai said it.", "Right?", "Then Kai left."]);
        let drafts = mended(clip(1, 1), &sentences, &podcast(1.0, 60.0));
        assert_eq!(drafts[0].last, 3);
        assert!(drafts[0].note.as_deref().unwrap().contains("own \"Right?\""));
        assert!(!drafts[0].dangling_end);
    }

    #[test]
    fn a_short_runs_up_to_five_seconds_past_its_length_to_finish_its_point_and_a_set_range_does_not() {
        // Six sentences make 30 seconds; "Because ..." makes 35.
        let texts = [
            "Kai ran away.",
            "Kai kept going.",
            "Kai got far.",
            "Kai hid well.",
            "Kai slept.",
            "Kai woke up late.",
            "Because he was afraid.",
            "Kai went home.",
        ];
        let sentences = said(&texts);
        let short = Settled {
            lengths: vec![LengthKind::Short],
            ..podcast(10.0, 30.0)
        };
        let candidate = Candidate {
            length_kind: Some(LengthKind::Short),
            ..clip(1, 6)
        };
        let drafts = mended(candidate, &sentences, &short);
        assert_eq!(drafts[0].last, 7);
        assert!(drafts[0].note.as_deref().unwrap().contains("later"));
        // Three sentences more would pass the stretch: the clip falls back to a sentence that finished before.
        let drafts = mended(clip(1, 6), &sentences, &podcast(10.0, 30.0));
        assert_eq!(drafts[0].last, 5);
        assert!(drafts[0].note.as_deref().unwrap().contains("earlier"));
    }

    #[test]
    fn a_clip_cut_off_in_the_middle_of_a_point_with_no_end_that_finishes_it_is_thrown_out() {
        let sentences = said(&["Kai ran away.", "Kai hid.", "Because he was afraid."]);
        let mut dropped = Dropped::default();
        let drafts = refine(
            &[clip(1, 2)],
            1..=3,
            &sentences,
            &[],
            &podcast(10.0, 10.0),
            Some(&rules()),
            &mut dropped,
        );
        assert!(drafts.is_empty());
        assert_eq!((dropped.ending, dropped.total()), (1, 1));
        // The same clip in a game is left as the model chose it.
        let drafts = mended(clip(1, 2), &sentences, &settled(10.0, 10.0));
        assert_eq!(drafts[0].last, 2);
    }

    #[test]
    fn the_clip_that_stopped_on_understand_it_before_the_tag_and_the_conclusion_now_ends_on_the_conclusion() {
        // Sentences 277 to 288 of a real podcast, with their real times: the clip that ended on "...you'll understand it." at 741.8
        // and left "Right?" (said in the same breath) and "So they do it really well." out.
        let lines = [
            ("And then they will sell it back to you.", 729.7, 731.0),
            ("Yeah.", 731.0, 731.2),
            ("Like, Ashwakandha is a thing.", 731.2, 732.6),
            ("Now today, Shilajit is a big thing in US.", 732.6, 735.2),
            ("Yes.", 735.2, 735.4),
            ("Like, it's...", 735.4, 736.6),
            ("So you would just read new ingredients.", 736.6, 738.6),
            ("You go to US, they'll give some fancy name, and you'll understand it.", 738.6, 741.8),
            ("Right?", 741.8, 741.9),
            ("So they do it really well.", 743.0, 744.7),
            ("Mhmm.", 744.7, 745.1),
            ("And now a lot of Indian entrepreneurs Mhmm.", 745.1, 748.5),
        ];
        let sentences: Vec<Sentence> = lines
            .iter()
            .map(|&(text, start, end)| Sentence {
                text: text.into(),
                start,
                end,
                first_word: 0,
                word_count: 1,
            })
            .collect();
        let short = Settled {
            lengths: vec![LengthKind::Short],
            ..podcast(10.0, 30.0)
        };
        let candidate = Candidate {
            length_kind: Some(LengthKind::Short),
            ..clip(1, 8)
        };
        let drafts = mended(candidate, &sentences, &short);
        assert_eq!(sentences[drafts[0].last - 1].text, "So they do it really well.");
        assert!(!drafts[0].dangling_end);
    }

    /// Two chapters, [0, 100) "Tigers" and [100, 200) "Lions", and a sentence every five seconds with its own five seconds.
    fn two_chapters() -> Chapters {
        let at = |start: f64, end: f64, title: &str| crate::intake::Chapter { start, end, title: title.into() };
        Chapters::new(&[at(0.0, 100.0, "Tigers"), at(100.0, 200.0, "Lions")])
    }

    fn podcast_talk(count: usize) -> Vec<Sentence> {
        said(&(0..count).map(|at| ["Tigers hunt alone at night.", "Lions hunt together in the day."][at / 20 % 2]).collect::<Vec<_>>())
    }

    fn refined_in(chapters: &Chapters, sentences: &[Sentence], clip: Candidate, shortest: f64) -> Vec<Draft> {
        let mut dropped = Dropped::default();
        let drafts = refine_with(&[clip], 1..=sentences.len(), sentences, &[], &[], &podcast(shortest, 60.0), Some(&rules()), chapters, &mut dropped);
        assert!(!drafts.is_empty(), "{dropped:?}");
        drafts
    }

    #[test]
    fn a_clip_that_spills_a_few_seconds_over_a_chapter_change_is_cut_back_to_its_chapter() {
        let sentences = podcast_talk(40);
        let chapters = two_chapters();
        // Sentence n runs from 5(n-1) to 5n, so the change is at sentence 21. 14-22 has 35 s in Tigers and 8 s in Lions.
        let drafts = refined_in(&chapters, &sentences, clip(14, 22), 10.0);
        assert_eq!((drafts[0].first, drafts[0].last, drafts[0].chapter), (14, 20, Some(1)));
        assert!(drafts[0].note.as_deref().unwrap().contains("to stay inside the chapter \"Tigers\""), "{:?}", drafts[0].note);
        // The few seconds at the start of a clip lie in the chapter before: it starts after the change.
        let drafts = refined_in(&chapters, &sentences, clip(19, 30), 10.0);
        assert_eq!((drafts[0].first, drafts[0].last, drafts[0].chapter), (21, 30, Some(2)));
        assert!(drafts[0].note.as_deref().unwrap().contains("to start inside the chapter \"Lions\""), "{:?}", drafts[0].note);
    }

    #[test]
    fn a_clip_with_a_lot_on_both_sides_of_a_chapter_change_is_one_thought_running_across_and_stays() {
        let sentences = podcast_talk(40);
        let drafts = refined_in(&two_chapters(), &sentences, clip(16, 26), 10.0);
        assert_eq!((drafts[0].first, drafts[0].last, drafts[0].chapter), (16, 26, Some(1)));
        // A clip that would be too short without the part across is left too.
        let drafts = refined_in(&two_chapters(), &sentences, clip(19, 22), 20.0);
        assert_eq!((drafts[0].first, drafts[0].last), (19, 22));
    }

    #[test]
    fn the_end_is_never_moved_on_into_the_next_chapter() {
        // "They rename it." is followed, past the chapter change, by the "Because" that explains it.
        let mut texts = vec!["Tigers hunt alone at night."; 20];
        texts[19] = "They rename it.";
        texts.extend(["Because they can sell it back.", "Lions hunt together in the day.", "Lions sleep a lot."]);
        let sentences = said(&texts);
        let found = |chapters: &Chapters| refined_in(chapters, &sentences, clip(10, 20), 10.0);
        // Without chapters the clip runs on to the reason. With them, the reason is in another chapter: the clip ends where it did or earlier.
        assert_eq!(found(&Chapters::default())[0].last, 21);
        assert!(found(&two_chapters())[0].last <= 20);
    }

    fn pick_of(total: f32, chapter: Option<usize>, kind: Option<LengthKind>) -> Pick {
        let draft = Draft { chapter, length_kind: kind, ..draft_of(None, 3) };
        let sentences = per_second(10);
        Pick { total, ..rank(vec![draft], &sentences, &weights()).remove(0) }
    }

    #[test]
    fn the_best_clips_are_spread_over_the_chapters_when_their_totals_are_close() {
        let picks = vec![
            pick_of(7.0, Some(1), None),
            pick_of(6.9, Some(1), None),
            pick_of(6.8, Some(2), None),
            pick_of(5.0, Some(3), None),
        ];
        let one = |count: usize| Settled { count, ..settled(10.0, 60.0) };
        // The second best is from the chapter that already has the best, within 0.3 of the third, which is from another: the third is taken.
        let (ordered, chosen) = best_first(picks.clone(), &one(2));
        assert_eq!(chosen, 2);
        assert_eq!(ordered.iter().map(|pick| pick.total).collect::<Vec<_>>(), [7.0, 6.8, 6.9, 5.0]);
        // A clearly better clip of the same chapter is still taken, and a clip far down is never lifted.
        let mut far = picks.clone();
        far[2].total = 5.5;
        assert_eq!(best_first(far, &one(2)).0.iter().take(2).map(|pick| pick.total).collect::<Vec<_>>(), [7.0, 6.9]);
        // Without chapters the order and the count are as they were.
        let plain: Vec<Pick> = picks.iter().cloned().map(|pick| Pick { chapter: None, ..pick }).collect();
        let (ordered, chosen) = best_first(plain.clone(), &one(2));
        assert_eq!((chosen, ordered), (2, plain));
    }

    #[test]
    fn each_kind_keeps_its_share_when_the_best_are_spread_over_chapters() {
        let kinds = Settled { count: 4, ..kinds() };
        let picks = vec![
            pick_of(7.0, Some(1), Some(LengthKind::Long)),
            pick_of(6.9, Some(1), Some(LengthKind::Long)),
            pick_of(6.5, Some(2), Some(LengthKind::Short)),
            pick_of(6.4, Some(2), Some(LengthKind::Short)),
            pick_of(6.3, Some(3), Some(LengthKind::Long)),
        ];
        let (ordered, chosen) = best_first(picks, &kinds);
        assert_eq!(chosen, 4);
        let longs = ordered.iter().take(chosen).filter(|pick| pick.length_kind == Some(LengthKind::Long)).count();
        assert_eq!(longs, kinds.quota(LengthKind::Long));
    }

    /// A sentence every five seconds, with a pause of a second after the sixth, where a thought ends.
    fn story() -> Vec<Sentence> {
        (1..=14)
            .map(|at| {
                let start = 5.0 * (at - 1) as f64 + if at > 6 { 1.0 } else { 0.0 };
                Sentence { text: "Tigers hunt alone at night.".into(), start, end: start + 5.0, first_word: 0, word_count: 1 }
            })
            .collect()
    }

    fn short_of(last: usize, punch_at: Option<f64>) -> Draft {
        let punch = |at: f64| Punchline { kind: crate::picks::TagKind::Punchline, words: "x".into(), start: at - 1.0, end: at };
        Draft { length_kind: Some(LengthKind::Short), punchlines: punch_at.map(punch).into_iter().collect(), ..draft_of(None, last) }
    }

    fn kept_shorts(drafts: Vec<Draft>, sentences: &[Sentence], settled: &Settled, chapters: &Chapters) -> (Vec<Draft>, Dropped) {
        let mut dropped = Dropped::default();
        (shorts_that_land(drafts, sentences, &[], settled, Some(&rules()), chapters, &mut dropped), dropped)
    }

    #[test]
    fn a_clip_under_25_seconds_is_kept_when_it_ends_on_its_punch_and_grown_to_finish_its_thought_when_it_does_not() {
        let sentences = story();
        let settled = Settled { count: 6, ..kinds() };
        // 1-4 is 20 s. A punchline in its last seconds: kept as it is.
        let (kept, _) = kept_shorts(vec![short_of(4, Some(18.0))], &sentences, &settled, &Chapters::default());
        assert_eq!((kept[0].last, kept[0].length_kind, kept[0].note.as_deref()), (4, Some(LengthKind::Short), None));
        // A punchline early in it is not where it ends: it is grown to the first sentence that makes it 30 s, as a long clip.
        let (kept, _) = kept_shorts(vec![short_of(4, Some(6.0))], &sentences, &settled, &Chapters::default());
        assert_eq!((kept[0].last, kept[0].length_kind), (6, Some(LengthKind::Long)));
        assert!(kept[0].note.as_deref().unwrap().contains("grown 2 sentences to 30 seconds"), "{:?}", kept[0].note);
        // The same with no punchline marked at all, and a clip of 25 s or more is let be.
        assert_eq!(kept_shorts(vec![short_of(4, None)], &sentences, &settled, &Chapters::default()).0[0].last, 6);
        assert_eq!(kept_shorts(vec![short_of(5, None)], &sentences, &settled, &Chapters::default()).0[0].last, 5);
    }

    #[test]
    fn a_short_that_cannot_be_grown_to_a_finished_end_is_dropped_and_a_person_who_asked_for_shorts_keeps_them() {
        // The only sentences after it are a question and a pause: nothing finished within a long clip's length.
        let mut texts = vec!["Tigers hunt alone at night."; 4];
        texts.extend(["Why would they do that?"; 3]);
        let sentences = said(&texts);
        let settled = Settled { count: 6, ..kinds() };
        let (kept, dropped) = kept_shorts(vec![short_of(4, None)], &sentences, &settled, &Chapters::default());
        assert!(kept.is_empty());
        assert_eq!(dropped.unfinished_short, 1);
        // Shorts only, or a range of the person's own, are not held to it.
        let shorts_only = Settled { lengths: vec![LengthKind::Short], ..settled.clone() };
        assert_eq!(kept_shorts(vec![short_of(4, None)], &sentences, &shorts_only, &Chapters::default()).0.len(), 1);
        assert_eq!(kept_shorts(vec![short_of(4, None)], &sentences, &Settled { lengths: Vec::new(), ..settled }, &Chapters::default()).0.len(), 1);
    }

    #[test]
    fn a_short_is_grown_only_to_where_the_thought_ends_with_a_pause_a_new_question_or_another_voice() {
        // Fourteen statements with no pause between them: nothing ends a thought, so the short that is not on its punch goes.
        let running = said(&["Tigers hunt alone at night."; 14]);
        let settled = Settled { count: 6, ..kinds() };
        let (kept, dropped) = kept_shorts(vec![short_of(4, None)], &running, &settled, &Chapters::default());
        assert!(kept.is_empty() && dropped.unfinished_short == 1);
        // The same with the other voice taking over after the sixth: it is grown to there, and never across into the other voice.
        let (guest, host) = (Some(1), Some(0));
        let talkers = [guest, guest, guest, guest, guest, guest, host, host, host, host, host, host, host, host];
        let mut dropped = Dropped::default();
        let kept = shorts_that_land(vec![short_of(4, None)], &running, &talkers, &settled, Some(&rules()), &Chapters::default(), &mut dropped);
        assert_eq!(kept[0].last, 6);
        let talkers = [guest, guest, guest, guest, host, host, host, host, host, host, host, host, host, host];
        let kept = shorts_that_land(vec![short_of(4, None)], &running, &talkers, &settled, Some(&rules()), &Chapters::default(), &mut dropped);
        assert!(kept.is_empty());
    }

    #[test]
    fn a_short_is_not_grown_into_the_next_chapter() {
        let sentences = story();
        let at = |start: f64, end: f64, title: &str| crate::intake::Chapter { start, end, title: title.into() };
        let chapters = Chapters::new(&[at(0.0, 25.0, "Tigers"), at(25.0, 100.0, "Lions")]);
        let settled = Settled { count: 6, ..kinds() };
        // 1-4 is 20 s and its chapter ends at 25 s: it cannot reach 30 s inside it.
        let (kept, dropped) = kept_shorts(vec![short_of(4, None)], &sentences, &settled, &chapters);
        assert!(kept.is_empty() && dropped.unfinished_short == 1);
    }

    #[test]
    fn a_title_keeps_its_words_and_loses_what_cannot_be_seen() {
        assert_eq!(plain("  Why\u{202E} he\nleft\u{7}  "), "Why he left");
    }

    #[test]
    fn a_short_title_is_kept_when_it_is_one_short_line_of_words_and_dropped_when_it_is_not() {
        assert_eq!(short_title("  Peak male   activity "), "Peak male activity");
        assert_eq!(short_title("Day drinking > night drinking"), "Day drinking > night drinking");
        assert_eq!(short_title(""), "");
        assert_eq!(short_title("one two three four five six seven"), "", "too many words");
        assert_eq!(short_title(&"x".repeat(41)), "", "too long for one small line");
    }
}
