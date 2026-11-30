//! Best moment first: a clip that opens with two or three seconds of its best moment, cuts, and then plays from its own beginning, whole.
//!
//! The clip file names the moment (`best_moment`, a stretch of the source video inside the clip) and its style carries the switch
//! (`recipe.best_first`). The kept parts are not touched: everything that edits, plans or scores a clip works on the clip's own clock and never
//! hears of this. What draws the video asks [`ClipFile::lead`], the one rule for whether the moment is shown first: the copy that plays
//! before the clip is "the lead". The caption drawing has the same rule (`leadOf` in `packages/captions/src/played.ts`), and both are held to
//! one list of cases (`packages/captions/test/fixtures/lead.json`), so that the words and the picture can never disagree about it.
//!
//! (A show's own cold open is "the teaser" in `picks/cold_open.rs`; this is another thing.)

use serde::{Deserialize, Serialize};

use super::{ClipFile, ClipWord, Span, Timeline};
use crate::picks::JokeKind;

/// Slack at the edge of a kept part, in seconds: a best moment that reaches this far outside it still counts as inside (and is played up to the edge).
const EDGE: f64 = 0.05;

/// The numbers of best moment first (`settings.json`, under `best_first`). All are seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Numbers {
    /// What a moment is fitted to: at least this long and at most this long, before the little room left at each end.
    pub shortest: f64,
    pub longest: f64,
    /// A moment that begins this soon after the clip's start is not shown first: the viewer is about to see it anyway.
    pub skip_within: f64,
    /// A clip shorter than this is not opened with its best moment: the moment would be too much of it.
    pub shortest_clip: f64,
    /// The most room left before the first word of the moment and after its last, so that no word is clipped (never more than half the silence there).
    pub lead_in: f64,
    pub lead_out: f64,
    /// A moment shorter or longer than these is not shown first (one a person set by hand, or one a later cut ran into).
    pub plays_from: f64,
    pub plays_to: f64,
    /// A moment with no words is cut round its payoff second: this long before it and this long after.
    pub before_payoff: f64,
    pub after_payoff: f64,
    /// A gaming moment holds its payoff second: it starts no later than this long after the second (the second is where the pictures put the payoff, to a tenth)
    /// and ends at least `holds_after` after it (the whole second and a tenth more), so that the crash, the fall or the shout is shown and not only the words
    /// before it.
    pub starts_by: f64,
    pub holds_after: f64,
    /// A word after a gap this long starts a new clause, as one after a comma or a full stop does.
    pub pause: f64,
    /// A gap this long between two words is silence: a moment that is too short does not take in the word across it, and is made longer by time instead.
    pub silence: f64,
}

/// Who chose a clip's best moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MomentBy {
    /// The model that picked the clip named the words.
    Model,
    /// The rules, from what picking said of the clip (its punchlines, its joke, where it peaks).
    Rules,
    /// A person.
    Manual,
}

/// The two to three seconds of a clip that are shown before it when its style says so. Seconds of the source video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BestMoment {
    pub start: f64,
    pub end: f64,
    pub by: MomentBy,
}

/// Why a clip does not open with its best moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoLead {
    /// Its style does not say so.
    Off,
    /// It has no best moment.
    NoMoment,
    /// The clip is too short for it.
    ShortClip,
    /// The moment is no longer inside one kept part: a cut ran through it, or took it out.
    Cut,
    /// The moment is too short or too long to be shown first.
    Length,
    /// The moment begins in the clip's first seconds.
    AtStart,
}

impl ClipFile {
    /// The stretch of the source video that plays before the clip, when the clip opens with its best moment; `None` when it plays from its beginning
    /// as it always did. The one rule for "does it play": everything that draws the video, its words or its sound asks this and nothing else.
    pub fn lead(&self) -> Option<Span> {
        self.lead_or_why().ok()
    }

    /// [`ClipFile::lead`], or why there is none.
    pub fn lead_or_why(&self) -> Result<Span, NoLead> {
        if let Some(framed) = self.lead_framed {
            return Ok(framed);
        }
        let numbers = super::settings::best_first();
        if !self.recipe.as_ref().is_some_and(|recipe| recipe.best_first) {
            return Err(NoLead::Off);
        }
        let Some(moment) = &self.best_moment else {
            return Err(NoLead::NoMoment);
        };
        if self.seconds() < numbers.shortest_clip {
            return Err(NoLead::ShortClip);
        }
        // Seconds of the clip before the kept part looked at.
        let mut before = 0.0;
        for part in &self.kept {
            if part.start - EDGE <= moment.start && moment.end <= part.end + EDGE {
                let span = Span { start: moment.start.max(part.start), end: moment.end.min(part.end) };
                if span.seconds() < numbers.plays_from || span.seconds() > numbers.plays_to {
                    return Err(NoLead::Length);
                }
                if before + span.start - part.start < numbers.skip_within {
                    return Err(NoLead::AtStart);
                }
                return Ok(span);
            }
            before += part.seconds();
        }
        Err(NoLead::Cut)
    }

    /// How long the lead is, in seconds: 0 for a clip that plays from its beginning.
    pub fn lead_seconds(&self) -> f64 {
        self.lead().map_or(0.0, |lead| lead.seconds())
    }

    /// How long the finished video is, without a card after it: the lead, then the clip.
    pub fn video_seconds(&self) -> f64 {
        self.lead_seconds() + self.seconds()
    }
}

/// The best moment of `clip`, fitted to two to three seconds on word edges inside one kept part; `None` for a clip with nothing to tell it by.
///
/// `named` is the model's own choice (the words it named for this, as a stretch of the source video), when picking asked for one. Without it, or when it
/// was cut out of the clip, the rules choose from what picking said: for a gaming clip the sentence its payoff lands in (`payoff`, from the picker's
/// story) and else its joke line, or where it peaks when the joke is something seen and not said; for a podcast clip the punchline nearest its peak,
/// else its last punchline, else the seconds round its peak.
///
/// Whether the moment is then shown first is not asked here (a moment in the clip's first seconds is still chosen): that is [`ClipFile::lead`].
pub fn choose(clip: &ClipFile, named: Option<Span>, payoff: Option<Span>) -> Option<BestMoment> {
    let numbers = super::settings::best_first();
    let moment = |span: Span, by| BestMoment { start: span.start, end: span.end, by };
    if let Some(span) = named.and_then(|named| fit_said(clip, named, numbers)).filter(|span| span.seconds() >= numbers.plays_from) {
        return Some(moment(span, MomentBy::Model));
    }
    // A gaming moment is a payoff that is often a picture and not a sentence (a crash, a fall): whatever the rules find, it has to hold the payoff second itself and
    // a little after it, and when no sentence does, the seconds round the payoff are the moment.
    let held = payoff_second(clip);
    by_rules(clip, payoff)
        .into_iter()
        .find_map(|found| {
            let span = match found {
                Found::Said(span) => fit_said(clip, span, numbers),
                Found::Second(at) => fit_second(clip, at, numbers, true),
            };
            span.filter(|span| held.is_none_or(|at| holds_payoff(clip, *span, at, numbers)))
        })
        .or_else(|| held.and_then(|at| fit_second(clip, at, numbers, false)))
        // A moment too short to be shown first (a kept part that is only a second long, words close on both sides) is no moment at all.
        .filter(|span| span.seconds() >= numbers.plays_from)
        .map(|span| moment(span, MomentBy::Rules))
}

/// The second of the source video that a gaming clip's best moment is built round: the most striking second the model that looked at its frames named (a crash, an
/// explosion, a shout), when it named one that lies in a kept part, else the clip's payoff (where the stand-alone pass that sees the pictures put it: `peak_at`, a share
/// of the clip). A joke's own second is often a line said over a quiet picture, which is why the striking second comes first. For any other clip, whose `peak_at` is only
/// where the sound is liveliest, there is none here (see [`payoff_second`]).
fn moment_second(clip: &ClipFile) -> Option<f64> {
    let card = clip.scorecard.as_ref()?;
    let striking = card.striking_at.filter(|_| card.joke.is_some()).filter(|at| clip.kept.iter().any(|part| part.start - EDGE <= *at && *at <= part.end + EDGE));
    striking.or_else(|| card.peak_at.map(|share| Timeline::new(clip).source_time(f64::from(share).clamp(0.0, 1.0) * clip.seconds())))
}

/// [`moment_second`] for a gaming clip (one whose scorecard has a joke); `None` for any other clip and for a gaming clip with none.
fn payoff_second(clip: &ClipFile) -> Option<f64> {
    clip.scorecard.as_ref()?.joke.as_ref()?;
    moment_second(clip)
}

/// Whether `span` shows the payoff second `at` and what comes just after it: it starts a little before the second and ends after it, as far as the kept part goes.
fn holds_payoff(clip: &ClipFile, span: Span, at: f64, numbers: &Numbers) -> bool {
    let Some(part) = clip.kept.iter().find(|part| part.start - EDGE <= at && at <= part.end + EDGE) else {
        return true;
    };
    span.start <= (at + numbers.starts_by).max(part.start) + 1e-6 && span.end >= (at + numbers.holds_after).min(part.end) - 1e-6
}

/// Where the rules look for the moment: words that were said, or the second something happens at.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Found {
    Said(Span),
    Second(f64),
}

/// A joke that is seen, not said: the moment is where the clip peaks, not where its line is.
fn is_seen(kind: JokeKind) -> bool {
    matches!(kind, JokeKind::Fail | JokeKind::Absurd | JokeKind::Rage | JokeKind::Reaction)
}

/// Where the best moment may be by what picking said of the clip, the likeliest first.
fn by_rules(clip: &ClipFile, payoff: Option<Span>) -> Vec<Found> {
    let payoff = payoff.map(Found::Said);
    let Some(card) = &clip.scorecard else {
        return payoff.into_iter().collect();
    };
    let peak = moment_second(clip);
    let at_peak = peak.map(Found::Second);
    if let Some(joke) = &card.joke {
        // (A line that was not found in the words has no times.)
        let line = (joke.end > joke.start).then_some(Found::Said(Span { start: joke.start, end: joke.end }));
        let said = payoff.into_iter().chain(line);
        return if is_seen(joke.kind) { at_peak.into_iter().chain(said).collect() } else { said.chain(at_peak).collect() };
    }
    let mut tags: Vec<Span> = card.punchlines.iter().map(|tag| Span { start: tag.start, end: tag.end }).collect();
    match peak {
        Some(peak) => tags.sort_by(|a, b| ((a.start + a.end) / 2.0 - peak).abs().total_cmp(&((b.start + b.end) / 2.0 - peak).abs())),
        // With no peak, the last punchline: it is the payoff the clip ends on.
        None => tags.reverse(),
    }
    payoff.into_iter().chain(tags.into_iter().map(Found::Said)).chain(at_peak).collect()
}

/// The words that are said inside the kept part `part`, in order.
fn words_in<'a>(clip: &'a ClipFile, part: &Span) -> Vec<&'a ClipWord> {
    clip.words.iter().filter(|word| word.start >= part.start - EDGE && word.end <= part.end + EDGE).collect()
}

/// Whether the word `index` of `words` begins a clause: the first word, one after a comma, a full stop or the like, or one after a pause.
fn starts_clause(words: &[&ClipWord], index: usize, numbers: &Numbers) -> bool {
    let Some(before) = index.checked_sub(1).map(|before| words[before]) else {
        return true;
    };
    let ends = before.text.trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ')']).ends_with([',', '.', '!', '?', ';', ':', '\u{2026}', '\u{2014}', '\u{0964}']);
    ends || words[index].start - before.end >= numbers.pause
}

/// `span` with a little room before the word it starts on and after the word it ends on, so that no word is clipped: never more than half the
/// silence there, and never outside `part`. An end that is not a word's (one put there by time) is left where it is.
fn with_room(span: Span, words: &[&ClipWord], part: &Span, numbers: &Numbers) -> Span {
    let before = words.iter().filter(|word| word.end <= span.start).map(|word| word.end).fold(part.start, f64::max);
    let after = words.iter().filter(|word| word.start >= span.end).map(|word| word.start).fold(part.end, f64::min);
    let on_word = (words.iter().any(|word| word.start == span.start), words.iter().any(|word| word.end == span.end));
    Span {
        start: if on_word.0 { span.start - numbers.lead_in.min((span.start - before) / 2.0).max(0.0) } else { span.start },
        end: if on_word.1 { span.end + numbers.lead_out.min((after - span.end) / 2.0).max(0.0) } else { span.end },
    }
}

/// The stretch `said` (words of the clip, on the source video's clock) as a best moment. A stretch that runs across a cut keeps the side it ends
/// on, which is where it lands.
fn fit_said(clip: &ClipFile, said: Span, numbers: &Numbers) -> Option<Span> {
    let part = clip.kept.iter().rev().find(|part| part.start < said.end && said.start < part.end)?;
    let (from, to) = (said.start.max(part.start), said.end.min(part.end));
    let words = words_in(clip, part);
    let inside = |word: &&ClipWord| word.end > from && word.start < to;
    match (words.iter().position(inside), words.iter().rposition(inside)) {
        (Some(first), Some(last)) => Some(fit_words(&words, first, last, part, numbers)),
        // Nothing is said in it: it is cut by time, round its middle.
        _ => fit_second(clip, (from + to) / 2.0, numbers, true),
    }
}

/// The words `first` to `last` of `words` (those of the kept part `part`) as a best moment of two to three seconds:
///
/// * already that long, they are taken as they are;
/// * longer, their end is kept (where the line lands) and they start at the first word that begins in the last three seconds: one that begins a
///   clause, when that leaves two seconds;
/// * shorter, they grow back to the start of their clause, then forwards word by word, then backwards, until they are two seconds: never across a
///   silence, where they grow by time instead (what follows a line in a game is the game).
fn fit_words(words: &[&ClipWord], first: usize, last: usize, part: &Span, numbers: &Numbers) -> Span {
    let (mut first, mut last) = (first, last);
    let seconds = |first: usize, last: usize| words[last].end - words[first].start;
    let near = |a: usize, b: usize| words[b].start - words[a].end < numbers.silence;
    if seconds(first, last) > numbers.longest {
        let fits: Vec<usize> = (first..=last).filter(|&from| seconds(from, last) <= numbers.longest).collect();
        let clause = fits.iter().copied().find(|&from| seconds(from, last) >= numbers.shortest && starts_clause(words, from, numbers));
        first = clause.or(fits.first().copied()).unwrap_or(last);
    }
    if seconds(first, last) < numbers.shortest {
        while first > 0 && !starts_clause(words, first, numbers) && seconds(first - 1, last) <= numbers.longest {
            first -= 1;
        }
        while seconds(first, last) < numbers.shortest && last + 1 < words.len() && near(last, last + 1) && seconds(first, last + 1) <= numbers.longest {
            last += 1;
        }
        while seconds(first, last) < numbers.shortest && first > 0 && near(first - 1, first) && seconds(first - 1, last) <= numbers.longest {
            first -= 1;
        }
    }
    let (mut start, mut end) = (words[first].start.max(part.start), words[last].end.min(part.end));
    if end - start < numbers.shortest {
        // By time, into the silence after the last word and then before the first, as far as the next word on each side.
        let until = words.get(last + 1).map_or(part.end, |next| next.start.min(part.end)).max(end);
        end = (start + numbers.shortest).min(until);
        let since = first.checked_sub(1).map_or(part.start, |before| words[before].end.max(part.start)).min(start);
        start = (end - numbers.shortest).max(since);
    }
    with_room(Span { start, end }, words, part, numbers)
}

/// The moment round the second `at` of the source video, for a payoff that is seen and not said: a little before it to a little after, inside
/// the kept part that holds it. The words said wholly inside those seconds are fitted as words are (`by_words`); with none, or when the seconds
/// themselves are what is wanted, they are the moment, moved off any word they would cut.
fn fit_second(clip: &ClipFile, at: f64, numbers: &Numbers, by_words: bool) -> Option<Span> {
    let part = clip.kept.iter().find(|part| part.start - EDGE <= at && at <= part.end + EDGE)?;
    let length = numbers.before_payoff + numbers.after_payoff;
    let start = (at - numbers.before_payoff).min(part.end - length).max(part.start);
    let end = (start + length).min(part.end);
    let words = words_in(clip, part);
    let whole = |word: &&ClipWord| word.start >= start && word.end <= end;
    if let (true, Some(first), Some(last)) = (by_words, words.iter().position(whole), words.iter().rposition(whole)) {
        return Some(fit_words(&words, first, last, part, numbers));
    }
    let cut_end = words.iter().find(|word| word.start < end && end < word.end);
    let cut_start = words.iter().find(|word| word.start < start && start < word.end);
    // A word the end would cut is left out, and one the start would cut too...
    let (left_start, left_end) = (cut_start.map_or(start, |word| word.end), cut_end.map_or(end, |word| word.start));
    if left_end - left_start >= numbers.shortest {
        return Some(Span { start: left_start, end: left_end });
    }
    // ...unless too little is left of the moment: then the word is taken in whole (a shout over the payoff is not cut in two), so long as the moment is no
    // longer than it may be.
    let (took_start, took_end) = (cut_start.map_or(start, |word| word.start).max(part.start), cut_end.map_or(end, |word| word.end).min(part.end));
    [(left_start, took_end), (took_start, left_end), (took_start, took_end)]
        .into_iter()
        .find(|(from, to)| to - from >= numbers.shortest && to - from <= numbers.longest)
        .map(|(start, end)| Span { start, end })
        .or_else(|| (left_end > left_start).then_some(Span { start: left_start, end: left_end }))
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::super::{Cut, CutReason, Hide, Recipe};
    use super::*;
    use crate::picks::{Joke, Punchline, TagKind};
    use serde_json::{json, Value};

    /// The cases the caption drawing's own rule is held to as well (`packages/captions/test/played.test.ts`).
    const CASES: &str = include_str!("../../../../packages/captions/test/fixtures/lead.json");

    fn numbers() -> &'static Numbers {
        super::super::settings::best_first()
    }

    fn word(text: &str, start: f64, end: f64) -> ClipWord {
        ClipWord { text: text.into(), start, end, confidence: 0.9, fix: None }
    }

    fn spans(kept: &[(f64, f64)]) -> Vec<Span> {
        kept.iter().map(|&(start, end)| Span { start, end }).collect()
    }

    /// A clip that keeps `kept` of a long video, with no words and nothing picking said of it.
    fn clip_of(kept: &[(f64, f64)]) -> ClipFile {
        let mut clip = made();
        clip.video.duration = 10_000.0;
        clip.kept = spans(kept);
        clip.cuts = kept.windows(2).map(|pair| Cut { reason: CutReason::Pause, earliest: pair[0].1, latest: pair[1].0, hide: Hide::Zoom }).collect();
        clip.words = Vec::new();
        clip.parts[0].start = kept[0].0;
        let card = clip.scorecard.as_mut().unwrap();
        (card.punchlines, card.peak_at, card.joke) = (Vec::new(), None, None);
        clip
    }

    fn recipe(best_first: bool) -> Recipe {
        serde_json::from_value(json!({"name": "studio", "best_first": best_first})).unwrap()
    }

    /// A 30 second clip whose style opens with the best moment `start` to `end`.
    fn with_moment(start: f64, end: f64) -> ClipFile {
        let mut clip = clip_of(&[(100.0, 130.0)]);
        clip.recipe = Some(recipe(true));
        clip.best_moment = Some(BestMoment { start, end, by: MomentBy::Rules });
        clip
    }

    fn tag(start: f64, end: f64) -> Punchline {
        Punchline { kind: TagKind::Punchline, words: "x".into(), start, end }
    }

    fn joke(kind: JokeKind, start: f64, end: f64) -> Joke {
        Joke { kind, line: "x".into(), why: "x".into(), laugh: 5, on_screen: String::new(), start, end }
    }

    fn close(found: Option<BestMoment>, start: f64, end: f64) {
        let found = found.expect("a moment is chosen");
        assert!((found.start - start).abs() < 1e-6 && (found.end - end).abs() < 1e-6, "{found:?} is not {start} to {end}");
    }

    #[test]
    fn a_clip_opens_with_its_best_moment_when_its_style_says_so_and_the_moment_is_past_its_first_seconds() {
        let clip = with_moment(120.0, 122.5);
        assert_eq!(clip.lead(), Some(Span { start: 120.0, end: 122.5 }));
        assert_eq!((clip.lead_seconds(), clip.seconds(), clip.video_seconds()), (2.5, 30.0, 32.5));
        // A podcast's best moment may be its last line.
        assert_eq!(with_moment(127.5, 130.0).lead(), Some(Span { start: 127.5, end: 130.0 }));
    }

    #[test]
    fn a_clip_whose_style_does_not_say_so_plays_from_its_beginning() {
        let mut off = with_moment(120.0, 122.5);
        off.recipe = Some(recipe(false));
        assert_eq!(off.lead_or_why(), Err(NoLead::Off));
        off.recipe = None;
        assert_eq!(off.lead_or_why(), Err(NoLead::Off));
        assert_eq!((off.lead(), off.lead_seconds(), off.video_seconds()), (None, 0.0, 30.0));
    }

    #[test]
    fn a_clip_with_no_best_moment_plays_from_its_beginning() {
        let mut clip = with_moment(120.0, 122.5);
        clip.best_moment = None;
        assert_eq!(clip.lead_or_why(), Err(NoLead::NoMoment));
    }

    #[test]
    fn a_clip_under_twelve_seconds_plays_from_its_beginning() {
        let mut clip = with_moment(107.0, 109.5);
        clip.kept = spans(&[(100.0, 111.9)]);
        assert_eq!(clip.lead_or_why(), Err(NoLead::ShortClip));
        clip.kept = spans(&[(100.0, 112.0)]);
        assert_eq!(clip.lead(), Some(Span { start: 107.0, end: 109.5 }));
    }

    #[test]
    fn a_moment_that_a_later_cut_ran_through_or_took_out_is_not_shown_first_and_the_file_is_not_broken() {
        let mut clip = with_moment(120.0, 122.5);
        (clip.kept, clip.cuts) = { let cut = clip_of(&[(100.0, 121.0), (122.0, 135.0)]); (cut.kept, cut.cuts) };
        assert_eq!(clip.lead_or_why(), Err(NoLead::Cut));
        (clip.kept, clip.cuts) = { let cut = clip_of(&[(100.0, 119.0), (123.0, 140.0)]); (cut.kept, cut.cuts) };
        assert_eq!(clip.lead_or_why(), Err(NoLead::Cut));
        assert_eq!(super::super::check::broken(&clip), None);
        // A hair outside the kept part still counts, and is played up to the part's edge.
        (clip.kept, clip.cuts) = { let cut = clip_of(&[(100.0, 110.0), (120.04, 140.0)]); (cut.kept, cut.cuts) };
        assert_eq!(clip.lead(), Some(Span { start: 120.04, end: 122.5 }));
    }

    #[test]
    fn a_moment_that_is_too_short_or_too_long_is_not_shown_first() {
        assert_eq!(with_moment(120.0, 121.25).lead_or_why(), Err(NoLead::Length));
        assert_eq!(with_moment(120.0, 124.5).lead_or_why(), Err(NoLead::Length));
        assert!(with_moment(120.0, 121.5).lead().is_some() && with_moment(120.0, 124.0).lead().is_some());
    }

    #[test]
    fn a_moment_that_begins_in_the_first_five_seconds_of_the_clip_is_not_shown_first() {
        assert_eq!(with_moment(104.75, 107.0).lead_or_why(), Err(NoLead::AtStart));
        assert!(with_moment(105.0, 107.5).lead().is_some());
        // The seconds are the clip's own: what was cut before the moment does not count.
        let mut clip = with_moment(111.5, 114.0);
        (clip.kept, clip.cuts) = { let cut = clip_of(&[(100.0, 103.0), (110.0, 140.0)]); (cut.kept, cut.cuts) };
        assert_eq!(clip.lead_or_why(), Err(NoLead::AtStart));
        clip.best_moment = Some(BestMoment { start: 112.5, end: 115.0, by: MomentBy::Manual });
        assert!(clip.lead().is_some());
    }

    #[test]
    fn the_rule_gives_what_the_shared_cases_say_and_the_numbers_are_the_ones_the_caption_drawing_has() {
        let file: Value = serde_json::from_str(CASES).unwrap();
        let ours = numbers();
        assert_eq!(file["numbers"], json!({"skip_within": ours.skip_within, "shortest_clip": ours.shortest_clip, "plays_from": ours.plays_from, "plays_to": ours.plays_to, "edge": EDGE}));
        let cases = file["cases"].as_array().unwrap();
        // Every reason is among them.
        for why in ["off", "no_moment", "short_clip", "cut", "length", "at_start"] {
            assert!(cases.iter().any(|case| case["why"] == why), "no case for {why}");
        }
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let kept: Vec<(f64, f64)> = serde_json::from_value(case["clip"]["kept"].clone()).unwrap();
            let mut clip = clip_of(&kept);
            clip.recipe = serde_json::from_value(case["clip"]["recipe"].clone()).unwrap();
            clip.best_moment = serde_json::from_value(case["clip"]["best_moment"].clone()).unwrap();
            let wanted: Option<(f64, f64)> = serde_json::from_value(case["lead"].clone()).unwrap();
            match (clip.lead_or_why(), wanted) {
                (Ok(lead), Some((start, end))) => assert!((lead.start - start).abs() < 1e-9 && (lead.end - end).abs() < 1e-9, "{name}: {lead:?}"),
                (Err(why), None) => assert_eq!(json!(why), case["why"], "{name}"),
                (found, wanted) => panic!("{name}: {found:?}, not {wanted:?}"),
            }
        }
    }

    /// What is said round the payoff of the gaming proof clip "Kai shoots at cops": "The" was heard 4.6 seconds before the rest of its line.
    fn kai() -> ClipFile {
        let mut clip = clip_of(&[(523.08, 552.53)]);
        clip.words = [
            ("Here", 537.445, 537.765), ("we", 537.765, 537.925), ("go.", 537.925, 538.405), ("Come", 539.685, 539.925), ("on.", 539.925, 540.245),
            ("Come", 540.245, 540.325), ("on.", 540.325, 540.485), ("Oh,", 541.285, 541.765), ("shit.", 541.765, 542.485), ("The", 542.485, 542.965),
            ("car's", 547.605, 547.925), ("over", 547.925, 548.085), ("myself.", 548.085, 548.485), ("Get", 549.14, 549.86), ("out.", 550.18, 550.82),
            ("Shit.", 550.9, 552.18),
        ]
        .into_iter()
        .map(|(text, start, end)| word(text, start, end))
        .collect();
        clip
    }

    #[test]
    fn a_six_second_line_with_a_hole_in_it_is_cut_to_where_it_lands_and_grows_by_time_into_the_silence_round_it() {
        let mut clip = kai();
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Joke, 542.485, 548.485));
        // "car's over myself." is under a second: the word before it is across the hole and the word after it across a silence, so the moment is
        // made two seconds by time: up to where "Get" begins, and back into the hole.
        let found = choose(&clip, None, None);
        close(found, 547.14, 549.14);
        assert_eq!(found.unwrap().by, MomentBy::Rules);
        // The same line named by the model is fitted the same way, and says who chose it.
        let named = choose(&clip, Some(Span { start: 542.485, end: 548.485 }), None);
        close(named, 547.14, 549.14);
        assert_eq!(named.unwrap().by, MomentBy::Model);
    }

    #[test]
    fn a_joke_that_is_seen_is_cut_round_the_second_the_clip_peaks_at_and_the_picker_s_payoff_sentence_is_taken_before_a_joke_line() {
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 542.485, 548.485));
        // 548.0 of the video.
        card.peak_at = Some((24.92 / 29.45) as f32);
        // The seconds round the peak hold the end of the line whole and cut into "Get": the line is the moment, as above.
        close(choose(&clip, None, None), 547.14, 549.14);
        // A joke in the words: the sentence the payoff lands in is taken before the joke line.
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Roast, 549.14, 550.82));
        // (The pictures put the payoff at "Oh, shit.", 541.5 of the video.)
        card.peak_at = Some((18.42 / 29.45) as f32);
        let payoff = Some(Span { start: 541.285, end: 542.485 });
        // "Oh, shit." is 1.2 s and begins a clause; "The" follows at once and is taken in, the rest of that line is across the hole, so the two seconds
        // are filled by time. A little room before "Oh,", which a silence comes before.
        close(choose(&clip, None, payoff), 541.285 - 0.05, 543.285);
        // Without the story it is the joke line, "Get out.", when that is where the pictures put the payoff (549.6): with "Shit." it would be over three
        // seconds, so it grows by time, to where "Shit." begins and back toward the line before it.
        clip.scorecard.as_mut().unwrap().peak_at = Some((26.52 / 29.45) as f32);
        close(choose(&clip, None, None), 548.9, 550.9);
    }

    #[test]
    fn the_most_striking_second_the_model_saw_is_the_moment_before_the_joke_s_own_quiet_line_and_one_outside_the_clip_is_ignored() {
        // A joke in the words ("Get out." at 549.1, said over a quiet picture; the payoff sentence is the same line) and the model that looked at the frames names the
        // car going over, 548.0, as the most striking second: the clip opens with that, not with the line.
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Roast, 549.14, 550.82));
        card.peak_at = Some((26.52 / 29.45) as f32);
        let payoff = Some(Span { start: 549.14, end: 550.82 });
        close(choose(&clip, None, payoff), 548.9, 550.9);
        clip.scorecard.as_mut().unwrap().striking_at = Some(548.0);
        let found = choose(&clip, None, payoff).unwrap();
        assert!(found.start <= 548.0 + numbers().starts_by && found.end >= 548.0 + numbers().holds_after, "{found:?} does not hold 548.0");
        assert_eq!(found.by, MomentBy::Rules);
        // A seen joke too, and the striking second wins over where the pictures put the payoff.
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Fail, 549.14, 550.82));
        clip.scorecard.as_mut().unwrap().peak_at = Some((18.42 / 29.45) as f32);
        let found = choose(&clip, None, None).unwrap();
        assert!(found.start <= 548.0 + numbers().starts_by && found.end >= 548.0 + numbers().holds_after, "{found:?}");
        // A second that is not inside the clip (a cut took it out) is not used: the payoff is, as before.
        clip.scorecard.as_mut().unwrap().striking_at = Some(100.0);
        close(choose(&clip, None, Some(Span { start: 541.285, end: 542.485 })), 541.285 - 0.05, 543.285);
        // A podcast clip (no joke on its card) is built as it was whatever the card says.
        let mut talk = kai();
        talk.scorecard.as_mut().unwrap().joke = None;
        talk.scorecard.as_mut().unwrap().punchlines = Vec::new();
        let before = choose(&talk, None, None);
        talk.scorecard.as_mut().unwrap().striking_at = Some(548.0);
        assert_eq!(payoff_second(&talk), None);
        assert_eq!(choose(&talk, None, None), before);
    }

    #[test]
    fn a_gaming_moment_holds_the_payoff_second_and_a_little_after_it_not_only_the_words_said_before() {
        // The pictures put the payoff at the car (548.0 of the video); the words said before it ("Oh, shit.", the joke line) are not the moment.
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Roast, 541.285, 542.485));
        card.peak_at = Some((24.92 / 29.45) as f32);
        let found = choose(&clip, None, Some(Span { start: 541.285, end: 542.485 })).unwrap();
        assert!(found.start <= 548.0 + numbers().starts_by && found.end >= 548.0 + numbers().holds_after, "{found:?} does not hold 548.0");
        close(Some(found), 547.14, 549.14);
        // With the picture's payoff in the words said (the same joke line, no later payoff), it is the line, as before.
        clip.scorecard.as_mut().unwrap().peak_at = Some((18.4 / 29.45) as f32);
        close(choose(&clip, None, Some(Span { start: 541.285, end: 542.485 })), 541.285 - 0.05, 543.285);
    }

    #[test]
    fn a_moment_inside_a_kept_part_too_short_to_show_first_is_no_moment() {
        // The payoff is in a kept part of 0.8 s (a gaming clip cut into pieces by its short pauses): nothing of 1.5 s or more can be taken from it.
        let mut clip = clip_of(&[(100.0, 112.0), (112.06, 112.86), (112.9, 130.0)]);
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        card.peak_at = Some((12.4 / 29.9) as f32);
        assert_eq!(choose(&clip, None, None), None);
    }

    #[test]
    fn a_payoff_between_two_words_takes_a_word_in_whole_rather_than_leave_a_moment_too_short_to_show() {
        // The payoff is at 550.0, between "Get" (ends 549.86) and "out." and the long shout "Shit." (550.9 to 552.18): leaving out the words the seconds round the
        // payoff cut would leave a second, which is too short to open on, so the shout is taken in whole (and "Get" left out, which would make it over three seconds).
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        card.peak_at = Some((26.92 / 29.45) as f32);
        let found = choose(&clip, None, None);
        close(found, 549.86, 552.18);
        clip.recipe = Some(recipe(true));
        clip.best_moment = found;
        assert!(clip.lead().is_some(), "the moment is long enough to be shown first");
    }

    #[test]
    fn a_payoff_that_is_a_picture_with_nothing_said_is_the_seconds_round_it_and_stays_inside_the_clip() {
        let mut clip = clip_of(&[(100.0, 130.0)]);
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        // A crash 15 s in: a little before it to well after it, 0.8 s before and 1.7 s after.
        card.peak_at = Some(0.5);
        close(choose(&clip, None, None), 114.2, 116.7);
        // One in the last second of the clip: the moment ends where the clip does, and still holds it.
        clip.scorecard.as_mut().unwrap().peak_at = Some((29.5 / 30.0) as f32);
        let found = choose(&clip, None, None).unwrap();
        close(Some(found), 127.5, 130.0);
        assert!(found.end >= 129.5 + 0.5);
        // The same peak on a podcast clip (no joke) is only where the sound is lively: it stays what it was.
        let mut talk = clip_of(&[(100.0, 130.0)]);
        talk.scorecard.as_mut().unwrap().peak_at = Some(0.5);
        close(choose(&talk, None, None), 114.2, 116.7);
    }

    /// A talk of plain words, each 0.3 s with a tenth between them, from second 100: "w0 w1 w2, w3 ..." (a comma after every third).
    fn talk(count: usize) -> Vec<ClipWord> {
        (0..count).map(|index| word(&format!("w{index}{}", if index % 3 == 2 { "," } else { "" }), 100.0 + 0.4 * index as f64, 100.3 + 0.4 * index as f64)).collect()
    }

    #[test]
    fn a_three_word_tag_grows_back_to_the_start_of_its_clause_and_then_forwards_until_it_is_two_seconds() {
        let mut clip = clip_of(&[(99.0, 131.0)]);
        clip.words = talk(75);
        // Words 31 to 33 (112.4 to 113.5): "w31 w32, w33".
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(112.4, 113.5)];
        // Back to "w30", which begins the clause (112.0), then forwards to "w34" (113.9), then "w35," (114.3): 2.3 s, with half the gap as room at each end.
        close(choose(&clip, None, None), 112.0 - 0.05, 114.3 + 0.05);
        // A line that is two to three seconds is taken as it is.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(112.0, 114.7)];
        close(choose(&clip, None, None), 112.0 - 0.05, 114.7 + 0.05);
        // A long one keeps its end, and starts at a word that begins a clause in its last three seconds: "w27" (110.8) for one that ends with "w33" (113.5).
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(104.0, 113.5)];
        close(choose(&clip, None, None), 110.8 - 0.05, 113.5 + 0.05);
    }

    #[test]
    fn a_moment_across_a_removed_pause_keeps_the_side_it_ends_on() {
        let mut clip = clip_of(&[(99.0, 110.0), (114.0, 131.0)]);
        // The talk goes on after the pause that was cut: the words from 114.4 on are those of the second kept part.
        clip.words = talk(27).into_iter().chain(talk(40).into_iter().map(|mut word| { (word.start, word.end) = (word.start + 14.4, word.end + 14.4); word })).collect();
        // A line from 108.0 (before the pause) to 115.5 (after it): what is after the pause is "w0 w1 w2," (114.4 to 115.5), which grows forwards to two seconds.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(108.0, 115.5)];
        let found = choose(&clip, None, None).unwrap();
        close(Some(found), 114.4 - 0.05, 116.7 + 0.05);
        // It lies inside one kept part, so it can be shown first.
        clip.recipe = Some(recipe(true));
        clip.best_moment = Some(found);
        assert_eq!(clip.lead().map(|lead| lead.start), Some(found.start));
        // A line that was cut out altogether is no moment: the next thing picking said is used, and with none there is no moment.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(111.0, 113.0)];
        assert_eq!(choose(&clip, None, None), None);
        assert_eq!(choose(&clip, Some(Span { start: 111.0, end: 113.0 }), None), None);
    }

    #[test]
    fn a_moment_with_no_words_is_cut_by_time_round_the_payoff_second_and_moved_off_a_word_it_would_cut() {
        let mut clip = clip_of(&[(100.0, 130.0)]);
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.5);
        // The payoff is at 115: 0.8 s before it to 1.7 s after.
        close(choose(&clip, None, None), 114.2, 116.7);
        // A word that the end would cut is left out, and one that the start would cut too.
        clip.words = vec![word("No", 113.9, 114.5), word("way", 116.5, 117.0)];
        close(choose(&clip, None, None), 114.5, 116.5);
        // At the very end of the clip the seconds are moved back inside it.
        clip.words = Vec::new();
        clip.scorecard.as_mut().unwrap().peak_at = Some(1.0);
        close(choose(&clip, None, None), 127.5, 130.0);
        // A clip with nothing to tell the moment by has none.
        clip.scorecard.as_mut().unwrap().peak_at = None;
        assert_eq!(choose(&clip, None, None), None);
    }

    #[test]
    fn a_podcast_clip_takes_the_punchline_nearest_its_peak_else_its_last_one_else_the_seconds_round_the_peak() {
        let mut clip = clip_of(&[(99.0, 131.0)]);
        clip.words = talk(75);
        let card = clip.scorecard.as_mut().unwrap();
        card.punchlines = vec![tag(104.0, 106.3), tag(112.0, 114.3), tag(124.0, 126.3)];
        // The peak is at 99 + 0.5 * 32 = 115: the middle one is nearest.
        card.peak_at = Some(0.5);
        close(choose(&clip, None, None), 111.95, 114.35);
        // With no peak, the last.
        clip.scorecard.as_mut().unwrap().peak_at = None;
        close(choose(&clip, None, None), 123.95, 126.35);
        // With no punchline, the words said wholly within the seconds round the peak (115.125: 114.325 to 116.825): "w36 ... w41," (114.4 to 116.7).
        let card = clip.scorecard.as_mut().unwrap();
        (card.punchlines, card.peak_at) = (Vec::new(), Some(0.503_906_25));
        close(choose(&clip, None, None), 114.35, 116.75);
    }

    #[test]
    fn a_new_clip_has_its_best_moment_chosen_by_the_rules_whatever_its_style() {
        let clip = made();
        // The pick's punchline "wild" (12.0 to 12.5), grown to two seconds inside the kept part it is in.
        let moment = clip.best_moment.expect("the rules choose one");
        assert_eq!(moment.by, MomentBy::Rules);
        assert!(clip.kept.iter().any(|part| part.start <= moment.start && moment.end <= part.end), "{moment:?} in {:?}", clip.kept);
        assert!(moment.start <= 12.0 && moment.end >= 12.5);
        // It has no style yet, and is only a few seconds long: nothing is shown first.
        assert_eq!(clip.lead(), None);
    }

    #[test]
    fn a_clip_file_without_the_new_fields_loads_and_saves_byte_for_byte_and_the_fields_are_written_only_when_set() {
        let mut old = made();
        old.best_moment = None;
        old.recipe = Some(recipe(false));
        let written = serde_json::to_string_pretty(&old).unwrap();
        assert!(!written.contains("best_moment") && !written.contains("best_first"));
        let read: ClipFile = serde_json::from_str(&written).unwrap();
        assert_eq!(read, old);
        assert_eq!(serde_json::to_string_pretty(&read).unwrap(), written);
        // A clip file written before the feature (a made clip, with the moment taken out of it) reads, has no lead, and is written back as it was.
        let mut before = serde_json::to_value(made()).unwrap();
        before.as_object_mut().unwrap().remove("best_moment");
        let clip: ClipFile = serde_json::from_value(before.clone()).unwrap();
        assert_eq!((clip.best_moment, clip.lead()), (None, None));
        assert_eq!(serde_json::to_value(&clip).unwrap(), before);
        // With them set they are in the file, and read back.
        let mut new = with_moment(120.0, 122.5);
        new.best_moment.as_mut().unwrap().by = MomentBy::Model;
        let value = serde_json::to_value(&new).unwrap();
        assert_eq!(value["best_moment"], json!({"start": 120.0, "end": 122.5, "by": "model"}));
        assert_eq!(value["recipe"]["best_first"], json!(true));
        assert_eq!(serde_json::from_value::<ClipFile>(value).unwrap(), new);
    }

    #[test]
    fn a_best_moment_that_ends_before_it_starts_or_lies_outside_the_video_is_a_broken_file() {
        let broken = |start: f64, end: f64| {
            let mut clip = made();
            clip.best_moment = Some(BestMoment { start, end, by: MomentBy::Manual });
            super::super::check::broken(&clip)
        };
        assert_eq!(broken(11.0, 12.5), None);
        assert!(broken(12.5, 11.0).unwrap().contains("best moment"));
        assert!(broken(11.0, 11.0).unwrap().contains("best moment"));
        assert!(broken(-1.0, 1.5).unwrap().contains("outside the video"));
        assert!(broken(99.0, 101.0).unwrap().contains("outside the video"));
    }
}
