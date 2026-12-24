//! Best moment first: a clip that opens with five to seven seconds of its best moment, cuts, and then plays from its own beginning, whole.
//!
//! The clip file names the moment (`best_moment`, a stretch of the source video inside the clip) and its style carries the switch
//! (`recipe.best_first`). The kept parts are not touched: everything that edits, plans or scores a clip works on the clip's own clock and never
//! hears of this. What draws the video asks [`ClipFile::lead`], the one rule for whether the moment is shown first: the copy that plays
//! before the clip is "the lead". The caption drawing has the same rule (`leadOf` in `packages/captions/src/played.ts`), and both are held to
//! one list of cases (`packages/captions/test/fixtures/lead.json`), so that the words and the picture can never disagree about it.
//!
//! (A show's own cold open is "the teaser" in `picks/cold_open.rs`; this is another thing.)

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{ClipFile, ClipWord, Span, Timeline};
use crate::picks::JokeKind;

/// Slack at the edge of a kept part, in seconds: a best moment that reaches this far outside it still counts as inside (and is played up to the edge).
const EDGE: f64 = 0.05;

/// The numbers of best moment first (`settings.json`, under `best_first`). All are seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Numbers {
    /// What a moment is fitted to: at least this long and at most this long, before the little room left at each end. The shortest is a tenth of a second over the floor
    /// (`plays_from`), so that on whole frames, where each end moves by up to half a frame, a lead is never under five seconds.
    pub shortest: f64,
    pub longest: f64,
    /// A clip shorter than this is not opened with its best moment: the moment would be too much of it.
    pub shortest_clip: f64,
    /// The most room left before the first word of the moment and after its last, so that no word is clipped (never more than half the silence there).
    pub lead_in: f64,
    pub lead_out: f64,
    /// A moment shorter or longer than these is not shown first (one a person set by hand, or one a later cut ran into). `plays_from` is the floor, the same as `shortest`.
    pub plays_from: f64,
    pub plays_to: f64,
    /// A line that is too short grows back to the start of its clause when that is no further back than this many seconds, and forwards (into what follows it: the laugh, the
    /// reaction) for the rest.
    pub setup: f64,
    /// A moment with no words is cut round its payoff second: this long before it and this long after.
    pub before_payoff: f64,
    pub after_payoff: f64,
    /// A gaming moment holds its payoff second: it starts no later than this long after the second (the second is where the pictures put the payoff, to a tenth)
    /// and ends at least `holds_after` after it (the crash and the reaction to it), so that the crash, the fall or the shout is shown and not only the words
    /// before it.
    pub starts_by: f64,
    pub holds_after: f64,
    /// A word after a gap this long starts a new clause, as one after a comma or a full stop does.
    pub pause: f64,
    /// The most the finished video runs with its lead in front of the clip: the lead and the clip together (the gaming limit of a minute counts the hook). A clip that is
    /// longer with its lead has its beginning trimmed to fit (see [`ClipFile::hook_room_places`]), and one that cannot be made to fit plays without the lead.
    pub longest_total: f64,
    /// The least a clip is trimmed down to for the lead's sake.
    pub least_body: f64,
}

/// The room under the longest a video may be that a trimmed clip is aimed at, in seconds.
const ROOM: f64 = 0.2;

/// The start of the clause at or after `target` (seconds of the source video) that begins within `look` seconds of it: after a stop or a pause, a breath ahead of the first word,
/// else the first word at or after it (`look` of 0: `target` itself when it falls in a silence).
fn clause_start(words: &[super::ClipWord], target: f64, look: f64) -> f64 {
    const BREATH: f64 = 0.12;
    const PAUSE: f64 = 0.5;
    // The last try cuts exactly where it is asked to when nobody is speaking there (a long silence has no start of a clause to find, and the next word can be too far in).
    if look <= 0.0
        && !words
            .iter()
            .any(|word| word.start < target && word.end > target)
    {
        return target;
    }
    let mut chosen: Option<usize> = None;
    for (index, word) in words.iter().enumerate() {
        if word.start < target - 1e-6 {
            continue;
        }
        if chosen.is_some() && word.start > target + look {
            break;
        }
        chosen.get_or_insert(index);
        let opens = index == 0
            || words[index - 1]
                .text
                .trim_end()
                .ends_with(['.', '?', '!', '…'])
            || word.start - words[index - 1].end >= PAUSE;
        if opens {
            chosen = Some(index);
            break;
        }
    }
    let Some(index) = chosen else {
        return target;
    };
    let gap = if index == 0 {
        BREATH + 0.03
    } else {
        words[index].start - words[index - 1].end
    };
    (words[index].start - BREATH.min((gap - 0.03).max(0.0))).max(target)
}

/// How far past the cut a clause start is looked for: the nearest first (a clause start right after the excess), the plain next word when no clause starts that near.
const LOOK: [f64; 3] = [6.0, 2.5, 0.0];

/// The floor of a lead is compared with this much leeway: a moment made `shortest` long by adding seconds is, to the last bit, a hair under it.
const FLOOR: f64 = 1e-6;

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

/// The five to seven seconds of a clip that are shown before it when its style says so. Seconds of the source video.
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
    /// The kept part the moment is in is shorter than the shortest lead (five seconds), so a lead cannot be cut inside it.
    NoRoom,
    /// The moment is too short or too long to be shown first.
    Length,
    /// The moment begins in the clip's first seconds: less far in than the lead is long.
    AtStart,
    /// The clip and its lead together run past the longest a video may (`longest_total`), and trimming the clip's beginning cannot make room.
    TooLong,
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
        if !self.recipe.as_ref().is_some_and(|recipe| recipe.best_first) {
            return Err(NoLead::Off);
        }
        let numbers = super::settings::best_first();
        let span = self.lead_span()?;
        // The hook counts in the video's length: a clip that runs past the longest with it plays without it (the places that turn the hook on trim the clip first).
        if self.seconds() + span.seconds() > numbers.longest_total + FLOOR {
            return Err(NoLead::TooLong);
        }
        Ok(span)
    }

    /// The stretch the lead would be if the clip's style asked for it, whatever the style says and however long the clip then runs.
    fn lead_span(&self) -> Result<Span, NoLead> {
        let numbers = super::settings::best_first();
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
                if part.seconds() < numbers.plays_from - FLOOR {
                    return Err(NoLead::NoRoom);
                }
                let span = Span {
                    start: moment.start.max(part.start),
                    end: moment.end.min(part.end),
                };
                if span.seconds() < numbers.plays_from - FLOOR || span.seconds() > numbers.plays_to
                {
                    return Err(NoLead::Length);
                }
                // The viewer is about to see it anyway unless it begins at least as far in as the lead is long.
                if before + span.start - part.start < span.seconds() {
                    return Err(NoLead::AtStart);
                }
                return Ok(span);
            }
            before += part.seconds();
        }
        Err(NoLead::Cut)
    }

    /// The edit that makes room for the lead when the clip and its lead together would run past [`Numbers::longest_total`]: the clip's beginning is cut off (the setup
    /// goes first, so that the ending stays whole), up to the start of a clause, by as much as the excess and no more. The lead is the one the clip would play with `moment`
    /// (the clip's own best moment when none is given). Nothing (an empty list) when the clip fits already, has no lead to make room for, or cannot be trimmed to fit
    /// without losing its lead, going under [`Numbers::least_body`] or cutting the moment: such a clip plays without the lead ([`NoLead::TooLong`]).
    pub(crate) fn hook_room_places(
        &self,
        moment: Option<BestMoment>,
    ) -> Vec<(String, Option<serde_json::Value>)> {
        let numbers = super::settings::best_first();
        let mut with = self.clone();
        with.lead_framed = None;
        if let Some(moment) = moment {
            with.best_moment = Some(moment);
        }
        let Ok(lead) = with.lead_span() else {
            return Vec::new();
        };
        // A little under the limit: the picture's frames move each end by up to half a frame.
        let excess = self.seconds() + lead.seconds() - (numbers.longest_total - ROOM);
        if excess <= 0.0 {
            return Vec::new();
        }
        let first = with.kept[0].start;
        // The start is the next clause start within a few seconds of the cut, and a nearer one (down to the next word) when that would leave the moment too near the start
        // for a lead; each try cuts a little more, until the clip and its lead fit.
        for look in LOOK {
            let mut excess = excess;
            for _ in 0..4 {
                let target = Timeline::new(&with).source_time(excess);
                let new_start = clause_start(&with.words, target, look);
                let Ok(places) = with.cut_places(first, new_start, super::CutReason::Hand) else {
                    break;
                };
                let Some(kept) = places
                    .first()
                    .and_then(|place| place.1.clone())
                    .and_then(|value| serde_json::from_value::<Vec<Span>>(value).ok())
                else {
                    break;
                };
                let mut trimmed = with.clone();
                trimmed.kept = kept;
                let Ok(span) = trimmed.lead_span() else {
                    break;
                };
                let total = trimmed.seconds() + span.seconds();
                if trimmed.seconds() < numbers.least_body {
                    return Vec::new();
                }
                if total <= numbers.longest_total - ROOM / 2.0 {
                    return places;
                }
                excess += total - (numbers.longest_total - ROOM) + 0.1;
            }
        }
        Vec::new()
    }

    /// Trims a new clip's beginning (not as an edit: the clip is just being made) so that it fits with its lead under the longest a video may be. The gaming clips are
    /// made so, because their style opens with the best moment unless it is switched off.
    pub(crate) fn make_room_for_hook(&mut self) {
        for (path, value) in self.hook_room_places(None) {
            match (path.as_str(), value) {
                ("/kept", Some(value)) => {
                    self.kept = serde_json::from_value(value).unwrap_or_else(|_| self.kept.clone())
                }
                ("/cuts", Some(value)) => {
                    self.cuts = serde_json::from_value(value).unwrap_or_else(|_| self.cuts.clone())
                }
                _ => {}
            }
        }
        if let (Some(first), Some(part)) = (self.kept.first(), self.parts.first_mut()) {
            part.start = part.start.max(first.start);
        }
    }

    /// How long the lead is, in seconds: 0 for a clip that plays from its beginning.
    pub fn lead_seconds(&self) -> f64 {
        self.lead().map_or(0.0, |lead| lead.seconds())
    }

    /// How long the finished video is, without a card after it: the lead, then the clip.
    pub fn video_seconds(&self) -> f64 {
        self.lead_seconds() + self.seconds()
    }

    /// Switches "best moment first" on or off for the clip (the Results screen's "Hook at the start"), as one edit that can be undone. Turned on, a clip that
    /// has no best moment gets the one the rules choose in the same edit; a clip with no room for a lead simply plays without one ([`ClipFile::lead`]).
    /// Says whether anything changed.
    pub fn set_hook(&mut self, on: bool) -> Result<bool> {
        if self.recipe.as_ref().is_some_and(|recipe| recipe.best_first) == on {
            return Ok(false);
        }
        let mut recipe = match &self.recipe {
            Some(recipe) => recipe.clone(),
            None if on => serde_json::from_value(serde_json::json!({"name": "studio"}))
                .expect("a bare recipe reads"),
            None => return Ok(false),
        };
        recipe.best_first = on;
        let mut places = vec![("/recipe".to_string(), Some(serde_json::to_value(&recipe)?))];
        let mut moment = None;
        if on && self.best_moment.is_none() {
            moment = choose(self, None, None);
            if let Some(moment) = moment {
                places.push(("/best_moment".into(), Some(serde_json::to_value(moment)?)));
            }
        }
        // Turned on, the hook must not push the video past the longest it may be: the clip's beginning gives way, in the same edit.
        if on {
            places.extend(self.hook_room_places(moment));
        }
        self.edit(places)?;
        Ok(true)
    }
}

/// The best moment of `clip`, fitted to five to seven seconds on word edges inside one kept part; `None` for a clip with nothing to tell it by. When the kept part the moment is
/// in is under five seconds the moment is what fits (shorter than five), and [`ClipFile::lead_or_why`] says there is no room for it.
///
/// `named` is the model's own choice (the words it named for this, as a stretch of the source video), when picking asked for one. Without it, or when it
/// was cut out of the clip, the rules choose from what picking said: for a gaming clip the sentence its payoff lands in (`payoff`, from the picker's
/// story) and else its joke line, or where it peaks when the joke is something seen and not said; for a podcast clip the punchline nearest its peak,
/// else its last punchline, else the seconds round its peak.
///
/// Whether the moment is then shown first is not asked here (a moment in the clip's first seconds is still chosen): that is [`ClipFile::lead`].
pub fn choose(clip: &ClipFile, named: Option<Span>, payoff: Option<Span>) -> Option<BestMoment> {
    let numbers = super::settings::best_first();
    let moment = |span: Span, by| BestMoment {
        start: span.start,
        end: span.end,
        by,
    };
    let long_enough = |span: &Span| span.seconds() >= numbers.plays_from - FLOOR;
    if let Some(span) = named
        .and_then(|named| fit_said(clip, named, numbers))
        .filter(long_enough)
    {
        return Some(moment(span, MomentBy::Model));
    }
    // A gaming moment is a payoff that is often a picture and not a sentence (a crash, a fall): whatever the rules find, it has to hold the payoff second itself and
    // the reaction after it, and when no sentence does, the seconds round the payoff are the moment.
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
        // (A kept part under five seconds gives a moment under five: it is kept, so that the clip can say there is no room for a lead, but one with nothing in it is no moment.)
        .filter(|span| span.seconds() > 0.0)
        .map(|span| moment(span, MomentBy::Rules))
}

/// The second of the source video that a gaming clip's best moment is built round: the most striking second the model that looked at its frames named (a crash, an
/// explosion, a shout), when it named one that lies in a kept part, else the clip's payoff (where the stand-alone pass that sees the pictures put it: `peak_at`, a share
/// of the clip). A joke's own second is often a line said over a quiet picture, which is why the striking second comes first. For any other clip, whose `peak_at` is only
/// where the sound is liveliest, there is none here (see [`payoff_second`]).
fn moment_second(clip: &ClipFile) -> Option<f64> {
    let card = clip.scorecard.as_ref()?;
    let striking = card
        .striking_at
        .filter(|_| card.joke.is_some())
        .filter(|at| {
            clip.kept
                .iter()
                .any(|part| part.start - EDGE <= *at && *at <= part.end + EDGE)
        });
    striking.or_else(|| {
        card.peak_at.map(|share| {
            Timeline::new(clip).source_time(f64::from(share).clamp(0.0, 1.0) * clip.seconds())
        })
    })
}

/// [`moment_second`] for a gaming clip (one whose scorecard has a joke); `None` for any other clip and for a gaming clip with none.
fn payoff_second(clip: &ClipFile) -> Option<f64> {
    clip.scorecard.as_ref()?.joke.as_ref()?;
    moment_second(clip)
}

/// Whether `span` shows the payoff second `at` and what comes just after it: it starts a little before the second and ends after it, as far as the kept part goes.
fn holds_payoff(clip: &ClipFile, span: Span, at: f64, numbers: &Numbers) -> bool {
    let Some(part) = clip
        .kept
        .iter()
        .find(|part| part.start - EDGE <= at && at <= part.end + EDGE)
    else {
        return true;
    };
    span.start <= (at + numbers.starts_by).max(part.start) + 1e-6
        && span.end >= (at + numbers.holds_after).min(part.end) - 1e-6
}

/// Where the rules look for the moment: words that were said, or the second something happens at.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Found {
    Said(Span),
    Second(f64),
}

/// A joke that is seen, not said: the moment is where the clip peaks, not where its line is.
fn is_seen(kind: JokeKind) -> bool {
    matches!(
        kind,
        JokeKind::Fail | JokeKind::Absurd | JokeKind::Rage | JokeKind::Reaction
    )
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
        let line = (joke.end > joke.start).then_some(Found::Said(Span {
            start: joke.start,
            end: joke.end,
        }));
        let said = payoff.into_iter().chain(line);
        return if is_seen(joke.kind) {
            at_peak.into_iter().chain(said).collect()
        } else {
            said.chain(at_peak).collect()
        };
    }
    let mut tags: Vec<Span> = card
        .punchlines
        .iter()
        .map(|tag| Span {
            start: tag.start,
            end: tag.end,
        })
        .collect();
    match peak {
        Some(peak) => tags.sort_by(|a, b| {
            ((a.start + a.end) / 2.0 - peak)
                .abs()
                .total_cmp(&((b.start + b.end) / 2.0 - peak).abs())
        }),
        // With no peak, the last punchline: it is the payoff the clip ends on.
        None => tags.reverse(),
    }
    payoff
        .into_iter()
        .chain(tags.into_iter().map(Found::Said))
        .chain(at_peak)
        .collect()
}

/// The words that are said inside the kept part `part`, in order.
fn words_in<'a>(clip: &'a ClipFile, part: &Span) -> Vec<&'a ClipWord> {
    clip.words
        .iter()
        .filter(|word| word.start >= part.start - EDGE && word.end <= part.end + EDGE)
        .collect()
}

/// Whether the word `index` of `words` begins a clause: the first word, one after a comma, a full stop or the like, or one after a pause.
fn starts_clause(words: &[&ClipWord], index: usize, numbers: &Numbers) -> bool {
    let Some(before) = index.checked_sub(1).map(|before| words[before]) else {
        return true;
    };
    let ends = before
        .text
        .trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ')'])
        .ends_with([
            ',', '.', '!', '?', ';', ':', '\u{2026}', '\u{2014}', '\u{0964}',
        ]);
    ends || words[index].start - before.end >= numbers.pause
}

/// `span` with a little room before the word it starts on and after the word it ends on, so that no word is clipped: never more than half the
/// silence there, and never outside `part`. An end that is not a word's (one put there by time) is left where it is.
fn with_room(span: Span, words: &[&ClipWord], part: &Span, numbers: &Numbers) -> Span {
    let before = words
        .iter()
        .filter(|word| word.end <= span.start)
        .map(|word| word.end)
        .fold(part.start, f64::max);
    let after = words
        .iter()
        .filter(|word| word.start >= span.end)
        .map(|word| word.start)
        .fold(part.end, f64::min);
    let on_word = (
        words.iter().any(|word| word.start == span.start),
        words.iter().any(|word| word.end == span.end),
    );
    Span {
        start: if on_word.0 {
            span.start - numbers.lead_in.min((span.start - before) / 2.0).max(0.0)
        } else {
            span.start
        },
        end: if on_word.1 {
            span.end + numbers.lead_out.min((after - span.end) / 2.0).max(0.0)
        } else {
            span.end
        },
    }
}

/// The stretch `said` (words of the clip, on the source video's clock) as a best moment. A stretch that runs across a cut keeps the side it ends
/// on, which is where it lands.
fn fit_said(clip: &ClipFile, said: Span, numbers: &Numbers) -> Option<Span> {
    let part = clip
        .kept
        .iter()
        .rev()
        .find(|part| part.start < said.end && said.start < part.end)?;
    let (from, to) = (said.start.max(part.start), said.end.min(part.end));
    let words = words_in(clip, part);
    let inside = |word: &&ClipWord| word.end > from && word.start < to;
    match (
        words.iter().position(inside),
        words.iter().rposition(inside),
    ) {
        (Some(first), Some(last)) => Some(fit_words(&words, first, last, part, numbers)),
        // Nothing is said in it: it is cut by time, round its middle.
        _ => fit_second(clip, (from + to) / 2.0, numbers, true),
    }
}

/// The words `first` to `last` of `words` (those of the kept part `part`) as a best moment of five to seven seconds:
///
/// * already that long, they are taken as they are;
/// * longer, their end is kept (where the line lands) and they start at the first word that begins in the last seven seconds: one that begins a
///   clause, when that leaves five seconds;
/// * shorter, they grow back to the start of their clause (when that is no further than `setup` seconds back) and then forwards by time, into what follows
///   the line (the laugh, the reaction), up to the end of the kept part, and then backwards for what is still missing; an edge that would cut a word is
///   moved to the word's edge.
///
/// A kept part under five seconds gives what it holds.
fn fit_words(
    words: &[&ClipWord],
    first: usize,
    last: usize,
    part: &Span,
    numbers: &Numbers,
) -> Span {
    let (mut first, last) = (first, last);
    let seconds = |first: usize, last: usize| words[last].end - words[first].start;
    if seconds(first, last) > numbers.longest {
        let fits: Vec<usize> = (first..=last)
            .filter(|&from| seconds(from, last) <= numbers.longest)
            .collect();
        let clause = fits.iter().copied().find(|&from| {
            seconds(from, last) >= numbers.shortest && starts_clause(words, from, numbers)
        });
        first = clause.or(fits.first().copied()).unwrap_or(last);
    }
    let (mut start, mut end) = (
        words[first].start.max(part.start),
        words[last].end.min(part.end),
    );
    if end - start < numbers.shortest - FLOOR {
        while first > 0
            && !starts_clause(words, first, numbers)
            && start - words[first - 1].start <= numbers.setup
            && end - words[first - 1].start <= numbers.longest
        {
            first -= 1;
        }
        start = words[first].start.max(part.start);
        end = whole_words(
            words,
            end.max(start + numbers.shortest).min(part.end),
            start,
            true,
            part,
            numbers,
        );
        if end - start < numbers.shortest - FLOOR {
            start = whole_words(
                words,
                (end - numbers.shortest).max(part.start),
                end,
                false,
                part,
                numbers,
            );
        }
    }
    with_room(Span { start, end }, words, part, numbers)
}

/// The time `at`, as the end of a moment that starts at `other` (or as the start of one that ends at `other`, when `end` is false): moved off a word it would cut, to the
/// word's far edge when that keeps the moment within its limits, else to its near edge, else left where it is.
fn whole_words(
    words: &[&ClipWord],
    at: f64,
    other: f64,
    end: bool,
    part: &Span,
    numbers: &Numbers,
) -> f64 {
    let Some(word) = words.iter().find(|word| word.start < at && at < word.end) else {
        return at;
    };
    let candidates = if end {
        [word.end.min(part.end), word.start]
    } else {
        [word.start.max(part.start), word.end]
    };
    candidates
        .into_iter()
        .find(|&time| {
            let seconds = if end { time - other } else { other - time };
            seconds >= numbers.shortest - FLOOR && seconds <= numbers.longest
        })
        .unwrap_or(at)
}

/// The moment round the second `at` of the source video, for a payoff that is seen and not said: a little before it to the reaction after it, inside
/// the kept part that holds it. The words said wholly inside those seconds are fitted as words are (`by_words`); with none, or when the seconds
/// themselves are what is wanted, they are the moment, moved off any word they would cut.
fn fit_second(clip: &ClipFile, at: f64, numbers: &Numbers, by_words: bool) -> Option<Span> {
    let part = clip
        .kept
        .iter()
        .find(|part| part.start - EDGE <= at && at <= part.end + EDGE)?;
    let length = numbers.before_payoff + numbers.after_payoff;
    let start = (at - numbers.before_payoff)
        .min(part.end - length)
        .max(part.start);
    let end = (start + length).min(part.end);
    let words = words_in(clip, part);
    let whole = |word: &&ClipWord| word.start >= start && word.end <= end;
    if let (true, Some(first), Some(last)) = (
        by_words,
        words.iter().position(whole),
        words.iter().rposition(whole),
    ) {
        return Some(fit_words(&words, first, last, part, numbers));
    }
    let cut_end = words.iter().find(|word| word.start < end && end < word.end);
    let cut_start = words
        .iter()
        .find(|word| word.start < start && start < word.end);
    // A word the end would cut is left out, and one the start would cut too...
    let (left_start, left_end) = (
        cut_start.map_or(start, |word| word.end),
        cut_end.map_or(end, |word| word.start),
    );
    if left_end - left_start >= numbers.shortest - FLOOR {
        return Some(Span {
            start: left_start,
            end: left_end,
        });
    }
    // ...unless too little is left of the moment: then the word is taken in whole (a shout over the payoff is not cut in two), so long as the moment is no
    // longer than it may be.
    let (took_start, took_end) = (
        cut_start.map_or(start, |word| word.start).max(part.start),
        cut_end.map_or(end, |word| word.end).min(part.end),
    );
    [
        (left_start, took_end),
        (took_start, left_end),
        (took_start, took_end),
    ]
    .into_iter()
    .find(|(from, to)| to - from >= numbers.shortest - FLOOR && to - from <= numbers.longest)
    .map(|(start, end)| Span { start, end })
    // ...and when that is no use either, the seconds as they are (a word cut at the edge is better than a lead under five seconds; in a kept part under five seconds it is all there is).
    .or_else(|| (end > start).then_some(Span { start, end }))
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
        ClipWord {
            text: text.into(),
            start,
            end,
            confidence: 0.9,
            fix: None,
        }
    }

    fn spans(kept: &[(f64, f64)]) -> Vec<Span> {
        kept.iter()
            .map(|&(start, end)| Span { start, end })
            .collect()
    }

    /// A clip that keeps `kept` of a long video, with no words and nothing picking said of it.
    fn clip_of(kept: &[(f64, f64)]) -> ClipFile {
        let mut clip = made();
        clip.video.duration = 10_000.0;
        clip.kept = spans(kept);
        clip.cuts = kept
            .windows(2)
            .map(|pair| Cut {
                reason: CutReason::Pause,
                earliest: pair[0].1,
                latest: pair[1].0,
                hide: Hide::Zoom,
            })
            .collect();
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
        clip.best_moment = Some(BestMoment {
            start,
            end,
            by: MomentBy::Rules,
        });
        clip
    }

    fn tag(start: f64, end: f64) -> Punchline {
        Punchline {
            kind: TagKind::Punchline,
            words: "x".into(),
            start,
            end,
        }
    }

    fn joke(kind: JokeKind, start: f64, end: f64) -> Joke {
        Joke {
            kind,
            line: "x".into(),
            why: "x".into(),
            laugh: 5,
            on_screen: String::new(),
            start,
            end,
        }
    }

    fn close(found: Option<BestMoment>, start: f64, end: f64) {
        let found = found.expect("a moment is chosen");
        assert!(
            (found.start - start).abs() < 1e-6 && (found.end - end).abs() < 1e-6,
            "{found:?} is not {start} to {end}"
        );
    }

    #[test]
    fn a_clip_opens_with_its_best_moment_when_its_style_says_so_and_the_moment_is_past_its_first_seconds(
    ) {
        let clip = with_moment(118.0, 124.0);
        assert_eq!(
            clip.lead(),
            Some(Span {
                start: 118.0,
                end: 124.0
            })
        );
        assert_eq!(
            (clip.lead_seconds(), clip.seconds(), clip.video_seconds()),
            (6.0, 30.0, 36.0)
        );
        // A podcast's best moment may be its last line.
        assert_eq!(
            with_moment(124.0, 130.0).lead(),
            Some(Span {
                start: 124.0,
                end: 130.0
            })
        );
    }

    /// A clip of `kept`, with a word every half second (a stop after every fifth), as many as fill it, best moment `moment`.
    fn talking_clip(kept: (f64, f64), moment: (f64, f64)) -> ClipFile {
        let mut clip = clip_of(&[kept]);
        let count = ((kept.1 - kept.0) * 2.0) as usize;
        clip.words = (0..count)
            .map(|n| {
                word(
                    &format!("w{n}{}", if n % 5 == 4 { "." } else { "" }),
                    kept.0 + n as f64 * 0.5 + 0.05,
                    kept.0 + n as f64 * 0.5 + 0.4,
                )
            })
            .collect();
        clip.best_moment = Some(BestMoment {
            start: moment.0,
            end: moment.1,
            by: MomentBy::Rules,
        });
        clip
    }

    #[test]
    fn the_hook_counts_in_the_videos_length_and_a_clip_too_long_with_it_has_its_beginning_trimmed_in_the_same_edit(
    ) {
        // 58 s with a 6 s lead is 64 s: the setup gives way by at least 4 s, to the start of a clause, and the ending is untouched.
        let mut clip = talking_clip((100.0, 158.0), (140.0, 146.0));
        assert!(clip.set_hook(true).unwrap());
        assert_eq!(clip.steps.len(), 1, "one edit");
        assert!(
            clip.video_seconds() <= 60.0 && clip.video_seconds() > 59.0,
            "{}",
            clip.video_seconds()
        );
        assert!(clip.lead().is_some());
        assert_eq!(clip.kept.len(), 1);
        assert_eq!(clip.kept[0].end, 158.0);
        assert!(
            clip.kept[0].start >= 104.0 && clip.kept[0].start < 108.0,
            "{:?}",
            clip.kept
        );
        // The start is a breath before a word that begins a clause (after a stop).
        assert!(
            clip.words.iter().any(|word| word.start > clip.kept[0].start
                && word.start - clip.kept[0].start < 0.2
                && clip
                    .words
                    .iter()
                    .any(|before| before.text.ends_with('.') && before.end < clip.kept[0].start)),
            "{:?}",
            clip.kept
        );
        // Undoing the edit gives back the whole clip, and the hook with it.
        clip.undo().unwrap();
        assert_eq!(
            (clip.kept[0].start, clip.seconds(), clip.lead()),
            (100.0, 58.0, None)
        );
        // A clip that fits with its lead is not touched.
        let mut fits = talking_clip((100.0, 150.0), (140.0, 146.0));
        assert!(fits.set_hook(true).unwrap());
        assert_eq!((fits.kept[0].start, fits.video_seconds()), (100.0, 56.0));
    }

    #[test]
    fn the_start_is_the_next_clause_when_the_moment_has_room_for_it_and_the_next_word_when_it_has_not(
    ) {
        // 58.5 s, a lead of 6 s: 4.7 s must go. A stop falls at 109.4 s; the moment starts at 111 s (6.2 s in after a plain cut at 104.8 s, 1.6 s in after the stop).
        let mut clip = talking_clip((100.0, 158.5), (111.0, 117.0));
        for word in clip.words.iter_mut() {
            word.text = word.text.trim_end_matches('.').to_string();
        }
        let stop = clip
            .words
            .iter()
            .position(|word| word.start > 109.0)
            .unwrap();
        clip.words[stop - 1].text.push('.');
        assert!(clip.set_hook(true).unwrap());
        assert!(clip.lead().is_some(), "{:?}", clip.lead_or_why());
        assert!(
            clip.kept[0].start > 104.7 && clip.kept[0].start < 105.5,
            "{:?}",
            clip.kept
        );
        assert!(clip.video_seconds() <= 60.0);
        // With the moment further in, the stop is taken.
        let mut later = talking_clip((100.0, 158.5), (118.0, 124.0));
        for word in later.words.iter_mut() {
            word.text = word.text.trim_end_matches('.').to_string();
        }
        let stop = later
            .words
            .iter()
            .position(|word| word.start > 109.0)
            .unwrap();
        later.words[stop - 1].text.push('.');
        assert!(later.set_hook(true).unwrap());
        assert!(
            later.kept[0].start > 108.8 && later.kept[0].start < 109.1,
            "{:?}",
            later.kept
        );
        assert!(later.video_seconds() <= 60.0);
    }

    #[test]
    fn a_clip_with_a_long_silence_where_the_cut_falls_is_cut_in_the_silence_so_that_its_moment_keeps_room(
    ) {
        // Words at the start, then nothing from 103 to 108.6 s; the moment is at 114 s (14 s in). The excess is 4.3 s: the next word is at 108.6, which would leave only 5.4 s
        // before the moment, so the cut is made in the silence at the 4.3 s.
        let mut clip = clip_of(&[(100.0, 158.3)]);
        clip.words = vec![
            word("a", 100.0, 100.3),
            word("b", 101.0, 101.4),
            word("c", 102.5, 102.9),
            word("d", 108.6, 109.0),
            word("e", 109.5, 110.0),
            word("f", 114.0, 114.5),
        ];
        clip.best_moment = Some(BestMoment {
            start: 114.0,
            end: 120.0,
            by: MomentBy::Rules,
        });
        assert!(clip.set_hook(true).unwrap());
        assert!(clip.lead().is_some(), "{:?}", clip.lead_or_why());
        assert!(
            clip.kept[0].start > 104.0 && clip.kept[0].start < 105.0,
            "{:?}",
            clip.kept
        );
        assert!(clip.video_seconds() <= 60.0);
    }

    #[test]
    fn a_clip_that_cannot_make_room_plays_without_its_lead_and_never_runs_past_the_longest() {
        // The moment sits near the start: trimming enough would cut it (the lead would be at the clip's start), so there is no room and no hook.
        let mut early = talking_clip((100.0, 160.0), (106.0, 112.0));
        assert!(early.set_hook(true).unwrap());
        assert_eq!(
            (early.kept[0].start, early.seconds(), early.lead_or_why()),
            (100.0, 60.0, Err(NoLead::TooLong))
        );
        assert_eq!(early.lead_seconds(), 0.0);
        // The guard holds for a clip the hook was put on some other way: 58 s and a 6 s lead is not played.
        let mut by_hand = talking_clip((100.0, 158.0), (140.0, 146.0));
        by_hand.recipe = Some(recipe(true));
        assert_eq!(by_hand.lead_or_why(), Err(NoLead::TooLong));
        assert!(by_hand.video_seconds() <= 60.0);
        // A new gaming clip is made with room: the same clip, trimmed with no edit recorded.
        by_hand.make_room_for_hook();
        by_hand.steps.clear();
        assert!(
            by_hand.lead().is_some() && by_hand.video_seconds() <= 60.0,
            "{}",
            by_hand.video_seconds()
        );
        assert!(by_hand.kept[0].start > 100.0 && by_hand.kept[0].end == 158.0);
    }

    #[test]
    fn a_clip_whose_style_does_not_say_so_plays_from_its_beginning() {
        let mut off = with_moment(118.0, 124.0);
        off.recipe = Some(recipe(false));
        assert_eq!(off.lead_or_why(), Err(NoLead::Off));
        off.recipe = None;
        assert_eq!(off.lead_or_why(), Err(NoLead::Off));
        assert_eq!(
            (off.lead(), off.lead_seconds(), off.video_seconds()),
            (None, 0.0, 30.0)
        );
    }

    #[test]
    fn a_clip_with_no_best_moment_plays_from_its_beginning() {
        let mut clip = with_moment(118.0, 124.0);
        clip.best_moment = None;
        assert_eq!(clip.lead_or_why(), Err(NoLead::NoMoment));
    }

    #[test]
    fn a_clip_under_twenty_seconds_plays_from_its_beginning() {
        let mut clip = with_moment(110.0, 116.0);
        clip.kept = spans(&[(100.0, 119.9)]);
        assert_eq!(clip.lead_or_why(), Err(NoLead::ShortClip));
        clip.kept = spans(&[(100.0, 120.0)]);
        assert_eq!(
            clip.lead(),
            Some(Span {
                start: 110.0,
                end: 116.0
            })
        );
    }

    #[test]
    fn a_moment_that_a_later_cut_ran_through_or_took_out_is_not_shown_first_and_the_file_is_not_broken(
    ) {
        let mut clip = with_moment(118.0, 124.0);
        (clip.kept, clip.cuts) = {
            let cut = clip_of(&[(100.0, 121.0), (122.0, 135.0)]);
            (cut.kept, cut.cuts)
        };
        assert_eq!(clip.lead_or_why(), Err(NoLead::Cut));
        (clip.kept, clip.cuts) = {
            let cut = clip_of(&[(100.0, 117.0), (125.0, 140.0)]);
            (cut.kept, cut.cuts)
        };
        assert_eq!(clip.lead_or_why(), Err(NoLead::Cut));
        assert_eq!(super::super::check::broken(&clip), None);
        // A hair outside the kept part still counts, and is played up to the part's edge.
        (clip.kept, clip.cuts) = {
            let cut = clip_of(&[(100.0, 110.0), (118.04, 140.0)]);
            (cut.kept, cut.cuts)
        };
        assert_eq!(
            clip.lead(),
            Some(Span {
                start: 118.04,
                end: 124.0
            })
        );
    }

    #[test]
    fn a_moment_that_is_too_short_or_too_long_is_not_shown_first_and_the_lead_is_five_seconds_at_least(
    ) {
        assert_eq!(with_moment(118.0, 122.9).lead_or_why(), Err(NoLead::Length));
        assert_eq!(with_moment(118.0, 126.5).lead_or_why(), Err(NoLead::Length));
        // Five seconds is the floor and eight the most; a moment of two and a half seconds, as it was, does not play.
        assert_eq!(
            with_moment(118.0, 123.0).lead(),
            Some(Span {
                start: 118.0,
                end: 123.0
            })
        );
        assert!(with_moment(118.0, 126.0).lead().is_some());
        assert_eq!(with_moment(118.0, 120.5).lead_or_why(), Err(NoLead::Length));
        // A moment made five seconds long by arithmetic is a bit under it, and still plays.
        assert!(with_moment(118.7, 118.7 + 5.0).lead().is_some());
        // A hair outside the kept part counts as inside, but the edge cuts the moment to under the floor: it does not play.
        let mut clip = with_moment(117.52, 122.54);
        (clip.kept, clip.cuts) = {
            let cut = clip_of(&[(100.0, 122.5), (130.0, 140.0)]);
            (cut.kept, cut.cuts)
        };
        assert_eq!(clip.lead_or_why(), Err(NoLead::Length));
    }

    #[test]
    fn a_kept_part_under_five_seconds_has_no_room_for_a_lead_and_the_clip_says_why() {
        // The moment is the whole of a part of 4.9 seconds: it is not too short as a moment, the part is too short for any lead.
        let mut clip = with_moment(121.0, 125.9);
        (clip.kept, clip.cuts) = {
            let cut = clip_of(&[(100.0, 120.0), (121.0, 125.9), (127.0, 140.0)]);
            (cut.kept, cut.cuts)
        };
        assert_eq!(clip.lead_or_why(), Err(NoLead::NoRoom));
        assert_eq!(
            (clip.lead(), clip.lead_seconds(), clip.video_seconds()),
            (None, 0.0, clip.seconds())
        );
        clip.best_moment = Some(BestMoment {
            start: 121.0,
            end: 126.0,
            by: MomentBy::Rules,
        });
        clip.kept[1].end = 126.0;
        assert_eq!(
            clip.lead(),
            Some(Span {
                start: 121.0,
                end: 126.0
            })
        );
        // The rules choose what the part holds, and the clip then says there is no room: a moment is not made of the parts round it.
        let mut short = clip_of(&[(100.0, 112.0), (112.06, 115.86), (115.9, 130.0)]);
        let card = short.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        card.peak_at = Some((13.0 / 25.0) as f32);
        short.recipe = Some(recipe(true));
        short.best_moment = choose(&short, None, None);
        let moment = short
            .best_moment
            .expect("the part's seconds are the moment");
        assert!(
            moment.start >= 112.06 && moment.end <= 115.86 && moment.end - moment.start < 5.0,
            "{moment:?}"
        );
        assert_eq!(short.lead_or_why(), Err(NoLead::NoRoom));
    }

    #[test]
    fn a_moment_that_begins_less_far_into_the_clip_than_the_lead_is_long_is_not_shown_first() {
        assert_eq!(
            with_moment(104.75, 110.75).lead_or_why(),
            Err(NoLead::AtStart)
        );
        assert_eq!(
            with_moment(100.0, 106.0).lead_or_why(),
            Err(NoLead::AtStart)
        );
        assert!(with_moment(106.0, 112.0).lead().is_some());
        // The distance is the lead's own length: a lead of five seconds may begin five seconds in, one of six not before six.
        assert_eq!(
            with_moment(104.9, 109.9).lead_or_why(),
            Err(NoLead::AtStart)
        );
        assert!(with_moment(105.0, 110.0).lead().is_some());
        assert_eq!(
            with_moment(105.5, 111.5).lead_or_why(),
            Err(NoLead::AtStart)
        );
        // The seconds are the clip's own: what was cut before the moment does not count.
        let mut clip = with_moment(112.5, 118.5);
        (clip.kept, clip.cuts) = {
            let cut = clip_of(&[(100.0, 103.0), (110.0, 140.0)]);
            (cut.kept, cut.cuts)
        };
        assert_eq!(clip.lead_or_why(), Err(NoLead::AtStart));
        clip.best_moment = Some(BestMoment {
            start: 113.0,
            end: 119.0,
            by: MomentBy::Manual,
        });
        assert!(clip.lead().is_some());
    }

    #[test]
    fn the_rule_gives_what_the_shared_cases_say_and_the_numbers_are_the_ones_the_caption_drawing_has(
    ) {
        let file: Value = serde_json::from_str(CASES).unwrap();
        let ours = numbers();
        assert_eq!(
            file["numbers"],
            json!({"shortest_clip": ours.shortest_clip, "plays_from": ours.plays_from, "plays_to": ours.plays_to, "edge": EDGE, "longest_total": ours.longest_total})
        );
        let cases = file["cases"].as_array().unwrap();
        // Every reason is among them.
        for why in [
            "off",
            "no_moment",
            "short_clip",
            "cut",
            "no_room",
            "length",
            "at_start",
            "too_long",
        ] {
            assert!(
                cases.iter().any(|case| case["why"] == why),
                "no case for {why}"
            );
        }
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let kept: Vec<(f64, f64)> =
                serde_json::from_value(case["clip"]["kept"].clone()).unwrap();
            let mut clip = clip_of(&kept);
            clip.recipe = serde_json::from_value(case["clip"]["recipe"].clone()).unwrap();
            clip.best_moment = serde_json::from_value(case["clip"]["best_moment"].clone()).unwrap();
            let wanted: Option<(f64, f64)> = serde_json::from_value(case["lead"].clone()).unwrap();
            match (clip.lead_or_why(), wanted) {
                (Ok(lead), Some((start, end))) => assert!(
                    (lead.start - start).abs() < 1e-9 && (lead.end - end).abs() < 1e-9,
                    "{name}: {lead:?}"
                ),
                (Err(why), None) => assert_eq!(json!(why), case["why"], "{name}"),
                (found, wanted) => panic!("{name}: {found:?}, not {wanted:?}"),
            }
        }
    }

    /// What is said round the payoff of the gaming proof clip "Kai shoots at cops": "The" was heard 4.6 seconds before the rest of its line.
    fn kai() -> ClipFile {
        let mut clip = clip_of(&[(523.08, 552.53)]);
        clip.words = [
            ("Here", 537.445, 537.765),
            ("we", 537.765, 537.925),
            ("go.", 537.925, 538.405),
            ("Come", 539.685, 539.925),
            ("on.", 539.925, 540.245),
            ("Come", 540.245, 540.325),
            ("on.", 540.325, 540.485),
            ("Oh,", 541.285, 541.765),
            ("shit.", 541.765, 542.485),
            ("The", 542.485, 542.965),
            ("car's", 547.605, 547.925),
            ("over", 547.925, 548.085),
            ("myself.", 548.085, 548.485),
            ("Get", 549.14, 549.86),
            ("out.", 550.18, 550.82),
            ("Shit.", 550.9, 552.18),
        ]
        .into_iter()
        .map(|(text, start, end)| word(text, start, end))
        .collect();
        clip
    }

    #[test]
    fn a_six_second_line_with_a_hole_in_it_is_taken_whole_with_a_little_room_after_it() {
        let mut clip = kai();
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Joke, 542.485, 548.485));
        // The line is six seconds (the first word of it was heard 4.6 seconds before the rest): inside five to seven, so it is taken as it is, with the room after "myself."
        // that the silence before "Get" allows.
        let found = choose(&clip, None, None);
        close(found, 542.485, 548.485 + 0.12);
        assert_eq!(found.unwrap().by, MomentBy::Rules);
        // The same line named by the model is fitted the same way, and says who chose it.
        let named = choose(
            &clip,
            Some(Span {
                start: 542.485,
                end: 548.485,
            }),
            None,
        );
        close(named, 542.485, 548.485 + 0.12);
        assert_eq!(named.unwrap().by, MomentBy::Model);
    }

    #[test]
    fn a_joke_that_is_seen_is_cut_round_the_second_the_clip_peaks_at_and_the_picker_s_payoff_sentence_is_taken_before_a_joke_line(
    ) {
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 542.485, 548.485));
        // 548.0 of the video.
        card.peak_at = Some((24.92 / 29.45) as f32);
        // The seconds round the peak are 1.2 s before it to 4.8 s after, but the clip ends 4.53 s after it: they are moved back, to the last five seconds.
        close(choose(&clip, None, None), 547.43, 552.53);
        // A joke in the words: the sentence the payoff lands in is taken before the joke line.
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Roast, 549.14, 550.82));
        // (The pictures put the payoff at "Oh, shit.", 541.5 of the video.)
        card.peak_at = Some((18.42 / 29.45) as f32);
        let payoff = Some(Span {
            start: 541.285,
            end: 542.485,
        });
        // "Oh, shit." is 1.2 s and begins a clause; it grows forwards into what follows it (the rest of the five seconds) and not back before it, with a little room
        // before "Oh,", which a silence comes before.
        close(choose(&clip, None, payoff), 541.285 - 0.05, 546.385);
        // Without the story it is the joke line, "Get out.", when that is where the pictures put the payoff (549.6): with the clip ending 2.9 s after it, it
        // grows back, to the last five seconds.
        clip.scorecard.as_mut().unwrap().peak_at = Some((26.52 / 29.45) as f32);
        close(choose(&clip, None, None), 547.43, 552.53);
    }

    #[test]
    fn the_most_striking_second_the_model_saw_is_the_moment_before_the_joke_s_own_quiet_line_and_one_outside_the_clip_is_ignored(
    ) {
        // A joke in the words ("Get out." at 549.1, said over a quiet picture; the payoff sentence is the same line) and the model that looked at the frames names the
        // car going over, 548.0, as the most striking second: the clip opens with a moment that holds it and the reaction after it.
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Roast, 549.14, 550.82));
        card.peak_at = Some((26.52 / 29.45) as f32);
        let payoff = Some(Span {
            start: 549.14,
            end: 550.82,
        });
        close(choose(&clip, None, payoff), 547.43, 552.53);
        clip.scorecard.as_mut().unwrap().striking_at = Some(548.0);
        let found = choose(&clip, None, payoff).unwrap();
        assert!(
            found.start <= 548.0 + numbers().starts_by
                && found.end >= 548.0 + numbers().holds_after,
            "{found:?} does not hold 548.0"
        );
        assert_eq!(found.by, MomentBy::Rules);
        // A seen joke too, and the striking second wins over where the pictures put the payoff.
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Fail, 549.14, 550.82));
        clip.scorecard.as_mut().unwrap().peak_at = Some((18.42 / 29.45) as f32);
        let found = choose(&clip, None, None).unwrap();
        assert!(
            found.start <= 548.0 + numbers().starts_by
                && found.end >= 548.0 + numbers().holds_after,
            "{found:?}"
        );
        // A second that is not inside the clip (a cut took it out) is not used: the payoff is, as before ("Come on. Come on. Oh, shit." and what follows it).
        clip.scorecard.as_mut().unwrap().striking_at = Some(100.0);
        let found = choose(
            &clip,
            None,
            Some(Span {
                start: 541.285,
                end: 542.485,
            }),
        )
        .unwrap();
        assert!(
            found.start <= 541.5 + numbers().starts_by
                && found.end >= 541.5 + numbers().holds_after,
            "{found:?}"
        );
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
    fn a_gaming_moment_holds_the_payoff_second_and_the_reaction_after_it_not_only_the_words_said_before(
    ) {
        // The pictures put the payoff at the car (548.0 of the video); the words said before it ("Oh, shit.", the joke line) are not the moment: five seconds from
        // there on do not reach the reaction after the car.
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Roast, 541.285, 542.485));
        card.peak_at = Some((24.92 / 29.45) as f32);
        let found = choose(
            &clip,
            None,
            Some(Span {
                start: 541.285,
                end: 542.485,
            }),
        )
        .unwrap();
        assert!(
            found.start <= 548.0 + numbers().starts_by
                && found.end >= 548.0 + numbers().holds_after,
            "{found:?} does not hold 548.0"
        );
        close(Some(found), 547.43, 552.53);
        // With the picture's payoff in the words said (the same joke line, no later payoff), it is the line, as before, and what follows it.
        clip.scorecard.as_mut().unwrap().peak_at = Some((18.4 / 29.45) as f32);
        close(
            choose(
                &clip,
                None,
                Some(Span {
                    start: 541.285,
                    end: 542.485,
                }),
            ),
            541.285 - 0.05,
            546.385,
        );
    }

    #[test]
    fn a_moment_inside_a_kept_part_under_five_seconds_is_what_the_part_holds_and_has_no_room_for_a_lead(
    ) {
        // The payoff is in a kept part of 0.8 s (a gaming clip cut into pieces by its short pauses): nothing of 5 s can be taken from it, and the clip says so.
        let mut clip = clip_of(&[(100.0, 112.0), (112.06, 112.86), (112.9, 130.0)]);
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        card.peak_at = Some((12.4 / 29.9) as f32);
        clip.recipe = Some(recipe(true));
        clip.best_moment = choose(&clip, None, None);
        close(clip.best_moment, 112.06, 112.86);
        assert_eq!(clip.lead_or_why(), Err(NoLead::NoRoom));
    }

    #[test]
    fn a_payoff_near_the_end_of_the_clip_has_its_moment_grown_back_and_not_past_the_part_s_edge() {
        // The payoff is at 550.0, between "Get" and "out." and the long shout "Shit." (550.9 to 552.18); the clip ends at 552.53. Five seconds round it do not fit
        // after it, so they begin at 547.43 (5.1 s before the clip's end), a little before "car's" (547.6).
        let mut clip = kai();
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        card.peak_at = Some((26.92 / 29.45) as f32);
        let found = choose(&clip, None, None);
        close(found, 547.43, 552.53);
        clip.recipe = Some(recipe(true));
        clip.best_moment = found;
        assert_eq!(
            clip.lead(),
            Some(Span {
                start: 547.43,
                end: 552.53
            })
        );
    }

    #[test]
    fn a_payoff_that_is_a_picture_with_nothing_said_is_the_seconds_round_it_and_stays_inside_the_clip(
    ) {
        let mut clip = clip_of(&[(100.0, 130.0)]);
        let card = clip.scorecard.as_mut().unwrap();
        card.joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        // A crash 15 s in: a little before it to well after it, 1.2 s before and 4.8 s after: the crash and what the players do about it.
        card.peak_at = Some(0.5);
        let found = choose(&clip, None, None);
        close(found, 113.8, 119.8);
        // It plays, from 13.8 s into the clip.
        clip.recipe = Some(recipe(true));
        clip.best_moment = found;
        assert_eq!(clip.lead().map(|lead| lead.seconds()), Some(6.0));
        // One in the last second of the clip: the moment ends where the clip does, begins six seconds before, and still holds it.
        clip.scorecard.as_mut().unwrap().peak_at = Some((29.5 / 30.0) as f32);
        let found = choose(&clip, None, None).unwrap();
        close(Some(found), 124.0, 130.0);
        assert!(found.end >= 129.5 + 0.5);
        // The same peak on a podcast clip (no joke) is only where the sound is lively: it stays what it was.
        let mut talk = clip_of(&[(100.0, 130.0)]);
        talk.scorecard.as_mut().unwrap().peak_at = Some(0.5);
        close(choose(&talk, None, None), 113.8, 119.8);
        // One in the first seconds of the clip: the moment begins with the clip and is grown to the other side, and then is not shown first (the viewer sees it anyway).
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.05);
        clip.best_moment = choose(&clip, None, None);
        // (A little before the peak, 1.2 s, and six seconds long: 1.5 s into the clip.)
        let found = clip.best_moment.unwrap();
        assert!(
            (found.start - 100.3).abs() < 1e-3 && (found.end - found.start - 6.0).abs() < 1e-6,
            "{found:?}"
        );
        assert_eq!(clip.lead_or_why(), Err(NoLead::AtStart));
    }

    /// A talk of plain words, each 0.3 s with a tenth between them, from second 100: "w0 w1 w2, w3 ..." (a comma after every third).
    fn talk(count: usize) -> Vec<ClipWord> {
        (0..count)
            .map(|index| {
                word(
                    &format!("w{index}{}", if index % 3 == 2 { "," } else { "" }),
                    100.0 + 0.4 * index as f64,
                    100.3 + 0.4 * index as f64,
                )
            })
            .collect()
    }

    #[test]
    fn a_three_word_tag_grows_back_to_the_start_of_its_clause_and_then_forwards_until_it_is_five_seconds(
    ) {
        let mut clip = clip_of(&[(99.0, 131.0)]);
        clip.words = talk(75);
        // Words 31 to 33 (112.4 to 113.5): "w31 w32, w33".
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(112.4, 113.5)];
        // Back to "w30", which begins the clause (112.0), then forwards five seconds, to the end of the word that is cut there, "w42" (117.1): 5.1 s, with half the
        // gap as room at each end.
        close(choose(&clip, None, None), 112.0 - 0.05, 117.1 + 0.05);
        // A line that is five to seven seconds is taken as it is.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(112.0, 117.1)];
        close(choose(&clip, None, None), 112.0 - 0.05, 117.1 + 0.05);
        // One of 2.7 s is not: it is as long as the one above.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(112.0, 114.7)];
        close(choose(&clip, None, None), 112.0 - 0.05, 117.1 + 0.05);
        // A long one keeps its end, and starts at a word that begins a clause in its last seven seconds: "w18" (107.2) for one that ends with "w33" (113.5).
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(104.0, 113.5)];
        close(choose(&clip, None, None), 107.2 - 0.05, 113.5 + 0.05);
    }

    #[test]
    fn a_chosen_moment_is_fitted_a_tenth_over_the_floor_so_that_on_whole_frames_no_lead_is_under_five_seconds(
    ) {
        assert!(
            (numbers().plays_from - 5.0).abs() < 1e-9 && (numbers().shortest - 5.1).abs() < 1e-9
        );
        // At 29.97 frames a second each end of the moment moves by up to half a frame: the frames of any chosen moment are never fewer than five seconds' worth.
        let frames = |moment: BestMoment| {
            ((moment.end * 29.97).round() - (moment.start * 29.97).round()) / 29.97
        };
        let mut clip = kai();
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        for share in [0.2, 0.35, 0.5, 0.65, 0.8, 0.95] {
            clip.scorecard.as_mut().unwrap().peak_at = Some(share);
            let moment = choose(&clip, None, None).unwrap();
            assert!(
                moment.end - moment.start >= numbers().shortest - 1e-6 && frames(moment) >= 5.0,
                "{moment:?}"
            );
        }
        let mut talk_clip = clip_of(&[(99.0, 131.0)]);
        talk_clip.words = talk(75);
        for (start, end) in [
            (104.0, 106.3),
            (112.0, 114.3),
            (124.0, 126.3),
            (129.0, 130.0),
        ] {
            talk_clip.scorecard.as_mut().unwrap().punchlines = vec![tag(start, end)];
            let moment = choose(&talk_clip, None, None).unwrap();
            assert!(
                moment.end - moment.start >= numbers().shortest - 1e-6 && frames(moment) >= 5.0,
                "{moment:?}"
            );
        }
    }

    #[test]
    fn a_line_with_no_room_after_it_is_grown_back_before_it() {
        let mut clip = clip_of(&[(99.0, 131.0)]);
        clip.words = talk(75);
        // The last words of the clip, "w72, w73 w74" are 128.8 to 129.9: the clip ends at 131, so the moment ends there and begins five seconds before it.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(128.8, 129.9)];
        let found = choose(&clip, None, None).unwrap();
        assert!(
            found.end >= 129.9
                && found.end <= 131.0
                && found.end - found.start >= 5.0 - 1e-6
                && found.end - found.start <= 7.0,
            "{found:?}"
        );
        // It begins on a word, not across one.
        assert!(
            clip.words
                .iter()
                .all(|word| !(word.start < found.start && found.start < word.end)),
            "{found:?} cuts a word"
        );
    }

    #[test]
    fn a_moment_across_a_removed_pause_keeps_the_side_it_ends_on() {
        let mut clip = clip_of(&[(99.0, 110.0), (114.0, 131.0)]);
        // The talk goes on after the pause that was cut: the words from 114.4 on are those of the second kept part.
        clip.words = talk(27)
            .into_iter()
            .chain(talk(40).into_iter().map(|mut word| {
                (word.start, word.end) = (word.start + 14.4, word.end + 14.4);
                word
            }))
            .collect();
        // A line from 108.0 (before the pause) to 115.5 (after it): what is after the pause is "w0 w1 w2," (114.4 to 115.5), which grows forwards to five seconds,
        // to the end of the word that is cut there (119.5).
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(108.0, 115.5)];
        let found = choose(&clip, None, None).unwrap();
        close(Some(found), 114.4 - 0.05, 119.5 + 0.05);
        // It lies inside one kept part, so it can be shown first.
        clip.recipe = Some(recipe(true));
        clip.best_moment = Some(found);
        assert_eq!(clip.lead().map(|lead| lead.start), Some(found.start));
        // A line that was cut out altogether is no moment: the next thing picking said is used, and with none there is no moment.
        clip.scorecard.as_mut().unwrap().punchlines = vec![tag(111.0, 113.0)];
        assert_eq!(choose(&clip, None, None), None);
        assert_eq!(
            choose(
                &clip,
                Some(Span {
                    start: 111.0,
                    end: 113.0
                }),
                None
            ),
            None
        );
    }

    #[test]
    fn a_moment_with_few_words_is_cut_round_the_payoff_second_and_not_across_a_word() {
        let mut clip = clip_of(&[(100.0, 130.0)]);
        clip.scorecard.as_mut().unwrap().joke = Some(joke(JokeKind::Fail, 0.0, 0.0));
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.5);
        // The payoff is at 115: 1.2 s before it to 4.8 s after.
        close(choose(&clip, None, None), 113.8, 119.8);
        // Words in those seconds are taken whole: "No" and "way" are the moment's words, grown forwards to five seconds, with room before "No".
        clip.words = vec![word("No", 113.9, 114.5), word("way", 116.5, 117.0)];
        let found = choose(&clip, None, None).unwrap();
        close(Some(found), 113.9 - 0.05, 119.0);
        // A word the end of the seconds would cut is not cut: "way" across 119.8 is taken in whole when it is the last word.
        clip.words = vec![word("way", 119.2, 120.4)];
        let found = choose(&clip, None, None).unwrap();
        assert!(
            found.start <= 115.0 + numbers().starts_by
                && found.end >= 115.0 + numbers().holds_after
                && found.end - found.start >= 5.0 - 1e-6,
            "{found:?}"
        );
        assert!(
            clip.words
                .iter()
                .all(|word| !(word.start < found.end && found.end < word.end)),
            "{found:?} cuts a word"
        );
        // At the very end of the clip the seconds are moved back inside it.
        clip.words = Vec::new();
        clip.scorecard.as_mut().unwrap().peak_at = Some(1.0);
        close(choose(&clip, None, None), 124.0, 130.0);
        // A clip with nothing to tell the moment by has none.
        clip.scorecard.as_mut().unwrap().peak_at = None;
        assert_eq!(choose(&clip, None, None), None);
    }

    #[test]
    fn a_podcast_clip_takes_the_punchline_nearest_its_peak_else_its_last_one_else_the_seconds_round_the_peak(
    ) {
        let mut clip = clip_of(&[(99.0, 131.0)]);
        clip.words = talk(75);
        let card = clip.scorecard.as_mut().unwrap();
        card.punchlines = vec![tag(104.0, 106.3), tag(112.0, 114.3), tag(124.0, 126.3)];
        // The peak is at 99 + 0.5 * 32 = 115: the middle one is nearest; it grows forwards to five seconds ("w42" ends at 117.1).
        card.peak_at = Some(0.5);
        close(choose(&clip, None, None), 111.95, 117.15);
        // With no peak, the last ("w72" ends at 129.1).
        clip.scorecard.as_mut().unwrap().peak_at = None;
        close(choose(&clip, None, None), 123.95, 129.15);
        // With no punchline, the words said wholly within the seconds round the peak (115.125: 113.925 to 119.925): "w35 ... w49" (114.0 to 119.9).
        let card = clip.scorecard.as_mut().unwrap();
        (card.punchlines, card.peak_at) = (Vec::new(), Some(0.503_906_25));
        close(choose(&clip, None, None), 113.95, 119.95);
    }

    #[test]
    fn the_hook_is_switched_on_and_off_in_one_undoable_edit_and_a_clip_with_no_room_for_a_lead_plays_without_one(
    ) {
        let mut clip = clip_of(&[(100.0, 130.0)]);
        clip.best_moment = Some(BestMoment {
            start: 118.0,
            end: 124.0,
            by: MomentBy::Rules,
        });
        assert_eq!(
            (clip.set_hook(false).unwrap(), clip.steps.len()),
            (false, 0)
        );
        assert!(clip.set_hook(true).unwrap());
        assert_eq!(
            (clip.lead(), clip.steps.len()),
            (
                Some(Span {
                    start: 118.0,
                    end: 124.0
                }),
                1
            )
        );
        assert!(!clip.set_hook(true).unwrap());
        assert!(clip.set_hook(false).unwrap());
        assert_eq!((clip.lead(), clip.steps.len()), (None, 2));
        assert!(clip.undo().unwrap().is_some());
        assert!(clip.lead().is_some());
        // A clip under 20 seconds is switched on all the same and plays from its beginning.
        let mut short = clip_of(&[(100.0, 112.0)]);
        short.best_moment = Some(BestMoment {
            start: 106.0,
            end: 111.0,
            by: MomentBy::Rules,
        });
        assert!(short.set_hook(true).unwrap());
        assert!(short.recipe.as_ref().unwrap().best_first);
        assert_eq!(short.lead(), None);
    }

    #[test]
    fn a_new_clip_has_its_best_moment_chosen_by_the_rules_whatever_its_style() {
        let clip = made();
        // The pick's punchline "wild" (12.0 to 12.5), grown to two seconds inside the kept part it is in.
        let moment = clip.best_moment.expect("the rules choose one");
        assert_eq!(moment.by, MomentBy::Rules);
        assert!(
            clip.kept
                .iter()
                .any(|part| part.start <= moment.start && moment.end <= part.end),
            "{moment:?} in {:?}",
            clip.kept
        );
        assert!(moment.start <= 12.0 && moment.end >= 12.5);
        // It has no style yet, and is only a few seconds long: nothing is shown first.
        assert_eq!(clip.lead(), None);
    }

    #[test]
    fn a_clip_file_without_the_new_fields_loads_and_saves_byte_for_byte_and_the_fields_are_written_only_when_set(
    ) {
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
        let mut new = with_moment(118.0, 124.0);
        new.best_moment.as_mut().unwrap().by = MomentBy::Model;
        let value = serde_json::to_value(&new).unwrap();
        assert_eq!(
            value["best_moment"],
            json!({"start": 118.0, "end": 124.0, "by": "model"})
        );
        assert_eq!(value["recipe"]["best_first"], json!(true));
        assert_eq!(serde_json::from_value::<ClipFile>(value).unwrap(), new);
    }

    #[test]
    fn a_best_moment_that_ends_before_it_starts_or_lies_outside_the_video_is_a_broken_file() {
        let broken = |start: f64, end: f64| {
            let mut clip = made();
            clip.best_moment = Some(BestMoment {
                start,
                end,
                by: MomentBy::Manual,
            });
            super::super::check::broken(&clip)
        };
        assert_eq!(broken(11.0, 12.5), None);
        assert!(broken(12.5, 11.0).unwrap().contains("best moment"));
        assert!(broken(11.0, 11.0).unwrap().contains("best moment"));
        assert!(broken(-1.0, 1.5).unwrap().contains("outside the video"));
        assert!(broken(99.0, 101.0).unwrap().contains("outside the video"));
    }
}
