//! The shape of a gaming clip: the picker's own start and end, brought inside the limits, with the aftermath kept.
//!
//! The picker reads the story and says where a stranger has to start, where the payoff lands and where the outcome is over. The shaping
//! does not cut that: an earlier version moved every start to 14 s before the payoff and every end to a few seconds after it, and the
//! clips opened after their setup and stopped before their outcome. It finds the payoff (the end of the joke's line when the humour is in
//! the words, else the strongest second of the reaction near where the picker put it), gives a clip that stops before its reaction has
//! peaked the aftermath (the laugh, the "bro what": 4 to 10 seconds after the peak, to the end of a finished line, never in the middle
//! of a word), lets a clip whose reaction is still heard at its end run on until that has died away (and no further: the line after it
//! is the next thing, and a clip that took it in looked cut off in the middle of that), gives a payoff with no setup at all the lines
//! that run on into it, and brings the clip inside the limits (`limits.json`): not under the least length, unless it is one beat that
//! ends on its punch, and never over the longest.

use super::limits::{longest, shortest};
use super::windows::Signals;
use crate::picks::{Adjustment, Pick};
use crate::speech::{Sentence, Transcript, Word};

/// The longest a clip the model picks may be (see `limits.json`, which holds the numbers; `LONGEST` is the same number as its `longest`
/// for the picker's range, which is a constant, and a test holds the two together).
pub const LONGEST: f64 = 60.0;
/// The shortest a clip the model picks may be before it is shaped: the shaping adds the aftermath to one beat that was picked bare.
pub const PICKED_SHORTEST: f64 = 10.0;
/// A payoff that the picker's start leaves less than [`PAYOFF_AT_LEAST`] seconds of setup gets the lines before it that run on into it,
/// to at most [`PAYOFF_BY`] seconds before it. A start the picker put earlier than that is never moved later.
pub const PAYOFF_BY: f64 = 14.0;
pub const PAYOFF_AT_LEAST: f64 = 9.0;
/// A clip ends on its punch when the joke's line, a marked punchline or the moment itself is within this many seconds of its end.
pub const PUNCH_TAIL: f64 = 8.0;
/// The aftermath window: a pick that stops before its payoff has been reacted to ends this long after the reaction's peak, at least and
/// at most (a word that is being said at the end is finished, up to [`FINISH_WORD`] more). The reaction's own end sets where in between.
/// A pick that already runs past its payoff keeps its own end, or runs on only until a reaction that is still heard has died away.
pub const TAIL: (f64, f64) = (4.0, 10.0);
/// The clip ends this long after the reaction has died away, when no finished line ends sooner.
const AFTER_OVER: f64 = 0.8;
/// A line is finished (and the clip may end after it) when nothing is said for this long after it.
const PAUSE: f64 = 0.5;
/// A shorter pause that still lets a cut be made short of the next word.
const SHORT_PAUSE: f64 = 0.2;
/// A clip may be this many seconds shorter than the shortest when that lets it end on a finished line or clause.
const LENGTH_GIVE: f64 = 2.0;
/// A line that ends this long after the window is still finished rather than cut.
const LINE_GRACE: f64 = 1.0;
/// A clip whose reaction has died away while a line is being said runs on to the end of that line: this many seconds at most, or to the
/// end of the aftermath window ([`TAIL`]) when that is later.
const RUN_ON: f64 = 4.0;
/// A real pause is worth waiting this much longer for than the aftermath window.
const EXTRA_FOR_A_PAUSE: f64 = 3.0;
/// The breath kept after the last word of a clip: room for a held last frame or a fade that does not run over the word.
const BREATH: f64 = 0.35;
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
    let (from, to) = (
        (at - 2.0).max(0.0) as usize,
        ((at + 5.0) as usize).min(live.len().saturating_sub(1)),
    );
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
pub(super) fn start_near(
    target: f64,
    low: f64,
    high: f64,
    sentences: &[Sentence],
    words: &[Word],
) -> f64 {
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
            return word.end + breath_after(word.end, words);
        }
        // Cut before the word instead, at the end of the last word that finished: not mid-word.
        let before = words
            .iter()
            .map(|w| w.end)
            .filter(|end| *end <= word.start + 0.01)
            .max_by(f64::total_cmp);
        return match before {
            Some(end) if end >= least => end + breath_after(end, words),
            _ => word.end + breath_after(word.end, words),
        };
    }
    target
}

/// Where a clip with its payoff at `at`, whose reaction is over at `reaction`, ends: on a FINISHED beat, looked for from [`TAIL`]`.0` to
/// [`TAIL`]`.1` after the payoff and not before the reaction has died away. In order of preference:
/// 1. the end of a complete line (a sentence) that nothing follows for [`PAUSE`], and a breath after it;
/// 2. a word that is followed by a pause as long, the reaction over;
/// 3. the end of a complete line with a shorter pause after it (the cut is made in the pause, short of the next word);
/// 4. the end of a complete line that the next one follows at once (a streamer who does not stop): the cut is on the line's last word, and
///    the finish (a short fade) is what keeps it from being a chop;
/// 5. the reaction's own end when no word is being said then (a laugh or a scream dying down with no words).
///
/// Never in the middle of a word, and never in the middle of a sentence. `None` when none of them is in the window.
pub fn finished_end(
    words: &[Word],
    sentences: &[Sentence],
    at: f64,
    reaction: f64,
    duration: f64,
) -> Option<f64> {
    let (low, high) = (at + TAIL.0, at + TAIL.1);
    let settled = (reaction + 0.3).max(low);
    // How long nothing is said after `end`: 9 s when nothing is.
    let quiet_after = |end: f64| {
        words
            .iter()
            .find(|word| word.start >= end - 0.01)
            .map_or(9.0, |word| word.start - end)
    };
    let inside_a_word = |time: f64| {
        words
            .iter()
            .any(|word| word.start < time - 0.02 && word.end > time + 0.02)
    };
    // A line ends where its last word does (the sentence's own time can be a little off from the words).
    let line_end = |sentence: &Sentence| {
        words
            .get(sentence.first_word + sentence.word_count.saturating_sub(1))
            .map(|word| word.end)
            .filter(|end| (end - sentence.end).abs() < 1.5)
            .unwrap_or(sentence.end)
    };
    let mut lines: Vec<f64> = sentences
        .iter()
        .map(line_end)
        .filter(|end| *end >= settled && *end <= high + EXTRA_FOR_A_PAUSE)
        .collect();
    lines.sort_by(f64::total_cmp);
    // The cut a breath after the end, but short of the word that follows, and never through a word: two people talking over each other
    // have lines that end while the other's word is still being said (the cut then waits for that word to end).
    let clear = |mut at: f64| {
        for _ in 0..3 {
            match words
                .iter()
                .find(|word| word.start < at - 0.02 && word.end > at + 0.02)
            {
                Some(word) => at = (word.end + breath_after(word.end, words)).min(duration),
                None => break,
            }
        }
        at
    };
    let cut =
        |end: f64| clear((end + BREATH.min((quiet_after(end) - 0.06).max(0.0))).min(duration));
    // A real pause (1, 2): looked for to the end of the window, and then a few seconds past it, since a quiet end beats a tight tail.
    for reach in [high, high + EXTRA_FOR_A_PAUSE] {
        if let Some(end) = lines
            .iter()
            .find(|end| **end <= reach && quiet_after(**end) >= PAUSE)
        {
            return Some(cut(*end));
        }
        let pause = words
            .windows(2)
            .filter(|pair| {
                pair[1].start - pair[0].end >= PAUSE
                    && pair[0].end >= settled
                    && pair[0].end <= reach
            })
            .map(|pair| pair[0].end)
            .min_by(f64::total_cmp);
        if let Some(end) = pause {
            return Some(cut(end));
        }
    }
    // A shorter pause (3), then the line with the most room after it (4). A line that ends a second past the window is finished in
    // preference to a cut in the middle of it.
    let late = high + LINE_GRACE;
    if let Some(end) = lines
        .iter()
        .find(|end| **end <= late && quiet_after(**end) >= SHORT_PAUSE)
    {
        return Some(cut(*end));
    }
    if let Some(end) = lines.iter().filter(|end| **end <= late).max_by(|a, b| {
        quiet_after(**a)
            .total_cmp(&quiet_after(**b))
            .then(b.total_cmp(a))
    }) {
        return Some(clear(end.min(duration)));
    }
    // A streamer whose sentences run on for ten seconds (Hindi speech is written as one long sentence): the last clause end (a word the
    // transcript closes with a comma, a full stop, a question or an exclamation mark) in the window.
    let clause = words
        .iter()
        .filter(|word| {
            word.end >= settled
                && word.end <= high
                && word.text.ends_with([',', '.', '?', '!', ';'])
        })
        .map(|word| word.end)
        .max_by(f64::total_cmp);
    if let Some(end) = clause {
        return Some(clear(end.min(duration)));
    }
    if settled <= high
        && !inside_a_word(settled)
        && words
            .iter()
            .all(|word| word.end <= settled + 0.01 || word.start >= settled + PAUSE)
    {
        return Some(settled.min(duration));
    }
    None
}

/// The first place at or after `from`, and not after `until`, where a clip can end: the end of a word that closes a sentence or that
/// nothing follows for [`PAUSE`], a breath after it and never into the next word; or `from` itself when nobody is talking then. Not
/// where `dead` says the last two seconds were a pause screen, a menu or a map.
pub(super) fn end_from(
    from: f64,
    until: f64,
    transcript: &Transcript,
    dead: &dyn Fn(f64) -> bool,
) -> Option<f64> {
    let words = &transcript.words;
    if from > until {
        return None;
    }
    let talking = words
        .iter()
        .any(|word| word.start < from + PAUSE && word.end > from - 0.02);
    if !talking {
        return Some(from);
    }
    let closes: std::collections::HashSet<usize> = transcript
        .sentences
        .iter()
        .map(|s| (s.first_word + s.word_count).saturating_sub(1))
        .collect();
    words.iter().enumerate().find_map(|(index, word)| {
        if word.end < from - 0.02 || word.end > until {
            return None;
        }
        let quiet = words
            .get(index + 1)
            .map_or(9.0, |next| next.start - word.end);
        if !(closes.contains(&index) || quiet >= PAUSE) {
            return None;
        }
        let at = word.end + BREATH.min((quiet - 0.06).max(0.0));
        (!(dead(at - 1.0) && dead(at - 2.0))).then_some(at)
    })
}

/// How far the transcript goes without a hole after `from`: the end of the last word before the first gap of more than [`HOLE`] seconds between
/// two words (or the last word). `from` itself when no word is near it.
pub(super) fn transcribed_until(words: &[Word], from: f64) -> f64 {
    let mut until = from;
    for pair in words.windows(2) {
        if pair[0].end < from - HOLE {
            continue;
        }
        if pair[1].start - pair[0].end > HOLE && pair[0].end >= from {
            return pair[0].end;
        }
        until = until.max(pair[1].end);
    }
    until
}

/// A gap this long between two words is a hole in the transcript, not a pause.
const HOLE: f64 = 6.0;

/// A little breath after the word that ends at `end`, never into the word that follows it.
fn breath_after(end: f64, words: &[Word]) -> f64 {
    let gap = words
        .iter()
        .find(|word| word.start >= end - 0.01)
        .map_or(9.0, |word| word.start - end);
    0.15f64.min((gap - 0.03).max(0.0))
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
    let mut before: Vec<&Sentence> = sentences
        .iter()
        .filter(|s| s.start < start - 0.05)
        .collect();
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

/// Where the joke is in a pick: its line's first and last second, and whether the humour is in the words (a joke, a roast, wordplay,
/// sarcasm) rather than in what happens (a fail, rage, a reveal).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub start: f64,
    pub end: f64,
    pub verbal: bool,
}

impl Anchor {
    pub fn of(joke: &crate::picks::Joke) -> Option<Self> {
        use crate::picks::JokeKind;
        (joke.end > joke.start).then_some(Self {
            start: joke.start,
            end: joke.end,
            verbal: matches!(
                joke.kind,
                JokeKind::Joke | JokeKind::Roast | JokeKind::Wordplay | JokeKind::Sarcasm
            ),
        })
    }
}

/// What the picker said of a pick, as the shaping uses it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    /// Where the joke's line is.
    pub anchor: Option<Anchor>,
    /// The first and last second of the sentence the picker put the payoff in.
    pub payoff: Option<(f64, f64)>,
    /// Where the joke's line and each marked punchline end.
    pub punches: Vec<f64>,
}

impl Told {
    pub fn of(pick: &Pick) -> Self {
        Self {
            anchor: pick.joke.as_ref().and_then(Anchor::of),
            payoff: pick
                .story
                .as_ref()
                .filter(|story| story.payoff_to > story.payoff_from)
                .map(|story| (story.payoff_from, story.payoff_to)),
            punches: punches(pick),
        }
    }
}

/// Where the joke's line and each marked punchline of `pick` end, in seconds of the stream.
pub(super) fn punches(pick: &Pick) -> Vec<f64> {
    let joke = pick
        .joke
        .as_ref()
        .filter(|joke| joke.end > joke.start)
        .map(|joke| joke.end);
    joke.into_iter()
        .chain(pick.punchlines.iter().map(|punch| punch.end))
        .collect()
}

/// Whether a clip of `start` to `end` ends on one of `punches`: it is said inside the clip, within [`PUNCH_TAIL`] of its end.
fn on_a_punch(punches: &[f64], start: f64, end: f64) -> bool {
    punches
        .iter()
        .any(|punch| *punch > start && *punch <= end + 0.3 && end - *punch <= PUNCH_TAIL)
}

/// Whether `pick`, cut as `start` to `end` with its moment at `moment`, is one beat that ends on its punch: the joke's line, a marked
/// punchline or the moment itself lands in its last [`PUNCH_TAIL`] seconds. Only such a clip may be shorter than the least length.
pub fn ends_on_its_punch(pick: &Pick, start: f64, end: f64, moment: Option<f64>) -> bool {
    let mut all = punches(pick);
    all.extend(moment);
    on_a_punch(&all, start, end)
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
    shaped_with(
        strengths,
        live,
        transcript,
        start,
        end,
        duration,
        &Told::default(),
    )
}

/// [`shaped`] for a clip the picker said more of (see [`Told`]): a joke that is in the words has its payoff at the end of its line, a
/// payoff the picker placed is looked for in the signals near that sentence (and is that sentence when they show nothing there), and
/// the clip keeps the joke's whole line. The picker's start is never moved later and its end never earlier, unless the clip is longer
/// than the longest a clip may be.
pub fn shaped_with(
    strengths: &[f32],
    live: &[f32],
    transcript: &Transcript,
    start: f64,
    end: f64,
    duration: f64,
    told: &Told,
) -> (f64, f64, Option<f64>) {
    let sentences = &transcript.sentences;
    let words = &transcript.words;
    let anchor = told.anchor;
    let verbal =
        anchor.filter(|anchor| anchor.verbal && anchor.end > start && anchor.end < end + 3.0);
    // Where the picker put the payoff, when that is inside the pick: the signals' strongest second near it, or the sentence itself.
    let placed = told
        .payoff
        .filter(|(from, to)| *to > start && *from < end)
        .map(|(from, to)| {
            payoff(strengths, (from - 3.5).max(start - 1.5), to + 3.5)
                .map_or(to.min(from + 6.0), |(at, _)| at)
        });
    let first = match (verbal, placed) {
        (Some(anchor), _) => anchor.end,
        (None, Some(at)) => at,
        (None, None) => match payoff(strengths, start, end) {
            Some((at, _)) => at,
            None => {
                // No payoff that the picker or the signals can show: the clip is only brought inside the longest, from its start, and
                // keeps its end.
                let new_start = bounded_start(start, end, sentences, words);
                return (new_start, end.min(new_start + longest()), None);
            }
        },
    };
    let top = if live.len() == strengths.len() && (first as usize) < live.len() {
        peak(live, first)
    } else {
        first as usize
    };
    let at = top as f64;
    // Whether a reaction is heard or seen at the peak, and where it is over.
    let heard = live.len() == strengths.len() && top < live.len() && live[top] >= LEAST;
    let reaction = if heard {
        reaction_end(live, top)
    } else {
        at + TAIL.0 - 1.0
    };
    // The payoff the setup is built for: the end of the joke's line, or the reaction's first strong second.
    let pay = if verbal.is_some() { first.min(at) } else { at };
    // Only as far as the stream was written down: a hole in the transcript (the speech service was asked for the windows round the best
    // moments, not the whole stream) is not aftermath, it is not known, so the clip does not run into it.
    let known_until = transcribed_until(words, first);
    let reaction = reaction.min(known_until);
    let cap = (known_until + 0.5).max(at + 2.0);
    // The aftermath: a finished beat after the reaction (see `finished_end`), or where the reaction ends when there is none.
    let target = (reaction + AFTER_OVER).clamp(at + TAIL.0, at + TAIL.1);
    let aftermath = finished_end(words, sentences, at, reaction, duration)
        .unwrap_or_else(|| end_at(target, at + TAIL.0 - 0.3, words))
        .min(duration)
        .min(cap);
    // The end is the picker's (the last sentence of the outcome): nothing it kept is cut. A pick whose reaction is still heard at its end
    // runs on until that has died away: to there when nobody is talking then, else to the end of the line being said, and it takes in
    // no line after that. A pick that stops before a payoff nobody is heard reacting to gets the aftermath.
    let picked = end.min(duration);
    let over = reaction + AFTER_OVER;
    let mut new_end = if heard && picked < over {
        end_from(
            over,
            (over + RUN_ON).max(at + TAIL.1).min(cap),
            transcript,
            &|_| false,
        )
        .or_else(|| finished_end(words, sentences, at, reaction, duration))
        .unwrap_or_else(|| end_at(over, picked, words))
        .min(duration)
        .min(cap)
        .max(picked)
    } else if picked < first + 0.3 {
        aftermath.max(picked)
    } else {
        picked
    };
    // The start is the picker's (the first sentence a stranger needs). Only a payoff it left almost no setup gets the lines before it,
    // when they belong to it.
    let mut new_start = setup_start(pay, start, sentences);
    // The clip keeps the joke's whole line, and a beat of setup before it.
    if let Some(anchor) = anchor {
        if anchor.start - new_start < 0.8 {
            let earlier = start_near(
                anchor.start - 2.0,
                anchor.start - 7.0,
                anchor.start - 0.8,
                sentences,
                words,
            );
            new_start = earlier.min(new_start);
        }
    }
    // Long enough to be a clip (one beat that ends on its punch may be shorter, down to the least a clip is kept at): the aftermath is
    // let run on first (up to TAIL.1 after the peak, to a finished line or the end of a word), then more setup is taken, from the
    // sentence starts before it.
    let least = if on_a_punch(&told.punches, new_start, new_end) {
        shortest_kept()
    } else {
        shortest()
    };
    if new_end - new_start < least && new_end < at + TAIL.1 && new_end < cap {
        let wanted = (new_start + least).min(at + TAIL.1).min(cap);
        // A finished end up to LENGTH_GIVE short of the least beats a cut in the middle of a line that makes it long enough.
        let later = finished_end(words, sentences, at, wanted - 0.3 - LENGTH_GIVE, duration)
            .filter(|end| *end >= wanted - LENGTH_GIVE && *end <= at + TAIL.1 + FINISH_WORD);
        new_end = later
            .unwrap_or_else(|| end_at(wanted, wanted - 0.3, words))
            .min(duration)
            .min(cap)
            .max(new_end);
    }
    if new_end - new_start < least {
        let want = new_end - least;
        let earlier = start_near(
            want,
            want - 5.0,
            want.min(new_start - 0.5),
            sentences,
            words,
        );
        new_start = if earlier < new_start {
            earlier
        } else {
            want.min(new_start)
        };
    }
    // And never longer than the longest: the setup gives way first, to the start of a sentence, but not the joke's line nor the last
    // seconds before the payoff; when the clip would still not fit, the outcome does.
    if new_end - new_start > longest() {
        let latest = anchor
            .map_or(f64::MAX, |anchor| anchor.start - 0.5)
            .min(pay - 3.0);
        new_start = start_near(
            new_end - longest(),
            new_end - longest(),
            new_end - longest() + 5.0,
            sentences,
            words,
        )
        .max(new_end - longest())
        .min(latest)
        .max(new_start);
    }
    if new_end - new_start > longest() {
        new_end = end_at(new_start + longest(), new_start + longest() - 1.0, words)
            .min(new_start + longest());
    }
    (new_start.max(0.0), new_end, Some(pay))
}

/// The start of a clip with no payoff to build on: its own, or, when it is longer than the longest, the sentence start that brings it inside.
fn bounded_start(start: f64, end: f64, sentences: &[Sentence], words: &[Word]) -> f64 {
    if end - start > longest() {
        start_near(
            end - longest(),
            end - longest(),
            end - longest() + 5.0,
            sentences,
            words,
        )
        .max(end - longest())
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

/// A shaped clip shorter than this (a joke at the very start of the video, or one with a hole in the transcript after it, so that the
/// aftermath could not be kept) is dropped: it is not a clip (see `limits.json`).
pub fn shortest_kept() -> f64 {
    super::limits::shortest_kept()
}

/// Drops the picks that the shaping left shorter than [`shortest_kept`]. Returns how many.
pub fn without_stubs(picks: &mut Vec<Pick>) -> usize {
    let before = picks.len();
    picks.retain(|pick| pick.end - pick.start >= shortest_kept());
    before - picks.len()
}

/// Drops the picks whose total score is under [`weakest_kept`](super::limits::weakest_kept): filler that a stream with many clips in it would otherwise
/// keep only because a count was not yet reached. Returns how many.
pub fn without_weak(picks: &mut Vec<Pick>) -> usize {
    let before = picks.len();
    let weakest = super::limits::weakest_kept();
    picks.retain(|pick| pick.total >= weakest);
    before - picks.len()
}

/// A dead screen (a pause, a menu, a map) that the clip ends on for this many seconds is cut off it.
const DEAD_TAIL: usize = 2;

/// Cuts the dead-screen tail (see [`DEAD_TAIL`]) off every pick that ends on one: the clip then ends at the end of the last word before it
/// (a word that is finished), when that leaves the payoff 3 seconds of aftermath and the clip is not under 15 seconds. Returns how many were cut.
pub fn without_dead_tails(
    picks: &mut [Pick],
    transcript: &Transcript,
    track: &super::visual::Track,
) -> usize {
    let words = &transcript.words;
    let mut cut = 0;
    for pick in picks {
        let Some(dead) = super::gate::dead_tail(
            track,
            pick.start.floor() as usize,
            pick.end.ceil() as usize,
            DEAD_TAIL,
        ) else {
            continue;
        };
        let at = pick.peak_at.map_or((pick.start + pick.end) / 2.0, |peak| {
            pick.start + f64::from(peak) * (pick.end - pick.start)
        });
        let end = end_at(dead as f64 - 0.3, at + 3.0, words).min(dead as f64 - 0.05);
        if end < at + 3.0 || end - pick.start < shortest_kept() {
            continue;
        }
        let was = pick.end;
        retarget(pick, transcript, pick.start, end, at);
        pick.adjustments.push(Adjustment {
            points: 0.0,
            reason: format!("the clip ended on a pause screen, menu or map from {dead} s: cut to end {was:.0} -> {end:.1} s"),
        });
        cut += 1;
    }
    cut
}

/// Moves `pick` to `start`..`end` with its moment at `at`: the sentence numbers follow, and where the moment is in the clip.
pub fn retarget(pick: &mut Pick, transcript: &Transcript, start: f64, end: f64, at: f64) {
    let sentences = &transcript.sentences;
    pick.start = start;
    pick.end = end;
    if let Some(first) = sentences.iter().position(|s| s.end > start + 0.05) {
        pick.first = first + 1;
    }
    if let Some(last) = sentences.iter().rposition(|s| s.start < end - 0.05) {
        pick.last = (last + 1).max(pick.first);
    }
    pick.peak_at = Some((((at - start) / (end - start)).clamp(0.0, 1.0)) as f32);
}

/// Two picks whose spans come this close (or overlap at all) are the same bit.
const NEAR_REPEAT: f64 = 3.0;

/// Takes out of `picks` any that overlap an earlier (better) one or come within [`NEAR_REPEAT`] seconds of it, since the same reaction
/// picked twice is one clip.
pub fn without_repeats(picks: &mut Vec<Pick>) {
    let mut kept: Vec<(f64, f64)> = Vec::new();
    picks.retain(|pick| {
        // Two clips that touch or are a few seconds apart are one bit told twice (a dense, edited upload has a bit every few seconds, so
        // anything nearer than this is the same scene's aftermath).
        let repeat = kept
            .iter()
            .any(|(start, end)| pick.start < *end + NEAR_REPEAT && *start < pick.end + NEAR_REPEAT);
        if !repeat {
            kept.push((pick.start, pick.end));
        }
        !repeat
    });
}

/// Shapes every pick of a gaming video: the picker's start and end, the aftermath the signals show and the limits (see [`shaped_with`]).
/// `Pick::first` and `last` are moved to the sentences the new times start and end in, and the change is told in the pick's adjustments,
/// with no points.
pub fn apply(picks: &mut [Pick], transcript: &Transcript, signals: &Signals, duration: f64) {
    let strengths = signals.strengths();
    let live = signals.live();
    for pick in picks {
        let (start, end) = (pick.start, pick.end);
        let (new_start, new_end, at) = shaped_with(
            &strengths,
            &live,
            transcript,
            start,
            end,
            duration,
            &Told::of(pick),
        );
        if (new_start - start).abs() < 0.05 && (new_end - end).abs() < 0.05 && at.is_none() {
            continue;
        }
        retarget(
            pick,
            transcript,
            new_start,
            new_end,
            at.unwrap_or(new_start),
        );
        if at.is_none() {
            pick.peak_at = None;
        }
        let note = match at {
            Some(at) => format!(
                "gaming shape: the payoff is {:.0} s into a clip of {:.0} s; the start moved {:+.1} s and the end {:+.1} s (the picked clip was {:.0} s long)",
                at - new_start,
                new_end - new_start,
                new_start - start,
                new_end - end,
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
    pub(crate) fn talk(seconds: usize) -> Transcript {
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
        Pick {
            total,
            ..a_pick(start, end, 1, 1)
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
            short_title: String::new(),
            reason: "He screams.".into(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            nudge: 0.0,
            adjustments: Vec::new(),
            early_energy: None,
            peak_at: None,
            striking_at: None,
            mature: Vec::new(),
            punchlines: Vec::new(),
            best_moment: None,
            joke: None,
            story: None,
            keywords: Vec::new(),
            risky: false,
            chapter: None,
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
    fn a_pick_with_a_total_under_the_least_is_filler_and_goes_whatever_the_count() {
        let mut picks = vec![
            a_pick_scored(0.0, 40.0, 7.1),
            a_pick_scored(100.0, 140.0, 4.0),
            a_pick_scored(200.0, 240.0, 3.72),
            a_pick_scored(300.0, 340.0, 3.1),
        ];
        assert_eq!(without_weak(&mut picks), 2);
        assert_eq!(
            picks.iter().map(|pick| pick.start).collect::<Vec<_>>(),
            [0.0, 100.0]
        );
        assert_eq!(without_weak(&mut picks), 0);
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
    fn the_setup_and_the_outcome_the_picker_chose_are_kept() {
        // A 48 s pick with the payoff at 40 s, 32 s after its start: the old shaping moved the start to 14 s before the payoff and the end
        // to a few seconds after it. Nothing of the pick is cut now.
        let transcript = talk(100);
        let s = strengths(100, &[(40, 1.0), (41, 0.9), (42, 0.5)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 8.0, 56.0, 100.0);
        assert_eq!((start, end, at), (8.0, 56.0, Some(40.0)));
        // A pick that stops as the payoff comes gets the reaction: it runs on until that has died away and the line being said is finished.
        let (start, end, _) = shaped(&s, &s, &transcript, 8.0, 40.5, 100.0);
        assert_eq!(start, 8.0);
        assert!(
            end >= 40.0 + TAIL.0 - 0.01 && end <= 40.0 + TAIL.1 + FINISH_WORD + 0.3,
            "{end}"
        );
        assert!(
            !transcript
                .words
                .iter()
                .any(|w| w.start + 0.01 < end && w.end - 0.01 > end),
            "{end} is inside a word"
        );
    }

    #[test]
    fn a_clip_whose_reaction_is_still_heard_at_its_end_runs_on_until_it_has_died_away_and_takes_in_no_new_line(
    ) {
        // The punch line ends at 41.5 s and the picker ends the clip there; the laugh that began at 40 s is heard until 43 s. Nothing is said
        // until a new line at 46 s (the streamer moves on): the clip ends when the laugh is over, not after the new line.
        let mut transcript = talk(100);
        transcript
            .words
            .retain(|w| w.end <= 41.5 || w.start >= 46.0);
        let s = strengths(100, &[(40, 1.0), (41, 0.9), (42, 0.5)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 20.0, 41.5, 100.0);
        assert_eq!((start, at), (20.0, Some(40.0)));
        assert!(end > 43.0 && end < 44.5, "{end}");
        // A reaction that is over when the clip ends moves nothing.
        assert_eq!(shaped(&s, &s, &transcript, 20.0, 44.5, 100.0).1, 44.5);
    }

    #[test]
    fn a_pick_longer_than_the_longest_gives_up_setup_first_and_starts_on_a_sentence() {
        // 4 to 80 s with the payoff at 70 s: 76 s. The start gives way, to a sentence start that leaves 60 s; the end stays.
        let transcript = talk(100);
        let s = strengths(100, &[(70, 1.0), (71, 0.9)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 4.0, 80.0, 100.0);
        assert_eq!((end, at), (80.0, Some(70.0)));
        assert!(
            end - start <= longest() + 1e-6 && end - start >= 50.0,
            "{start}"
        );
        assert!(
            transcript
                .sentences
                .iter()
                .any(|sentence| (sentence.start - start).abs() < 1e-9),
            "{start}"
        );
    }

    #[test]
    fn the_payoff_is_where_the_picker_put_it_when_the_signals_are_louder_in_the_setup() {
        // A shout at 12 s, in the setup; the picker put the payoff in the sentence of 40 to 47.8 s, where the signals show a weaker laugh at 44.
        let transcript = talk(100);
        let s = strengths(100, &[(12, 1.0), (44, 0.5)]);
        let told = Told {
            payoff: Some((40.0, 47.8)),
            ..Told::default()
        };
        let (start, end, at) = shaped_with(&s, &s, &transcript, 8.0, 56.0, 100.0, &told);
        assert_eq!((start, end, at), (8.0, 56.0, Some(44.0)));
        // Without the picker's word the loudest second is taken for it.
        assert_eq!(shaped(&s, &s, &transcript, 8.0, 56.0, 100.0).2, Some(12.0));
        // Where the signals show nothing at all, the picker's sentence is the payoff.
        let (_, _, at) = shaped_with(
            &vec![0.0; 100],
            &vec![0.0; 100],
            &transcript,
            8.0,
            56.0,
            100.0,
            &told,
        );
        assert_eq!(at, Some(46.0));
    }

    #[test]
    fn a_clip_with_the_payoff_early_keeps_its_start_and_is_made_long_enough() {
        let transcript = talk(100);
        let s = strengths(100, &[(23, 1.0)]);
        let (start, end, _) = shaped(&s, &s, &transcript, 16.0, 30.0, 100.0);
        assert!(
            start <= 16.0,
            "the start is not moved later when the clip is short"
        );
        assert!(
            end <= 23.0 + TAIL.1 + 0.7 && end - start >= shortest() - 0.01,
            "{start} {end}"
        );
        // A payoff in the first seconds of a pick still gets a clip of the least length, with the setup taken from before the pick.
        let one = strengths(100, &[(52, 1.0)]);
        let (start, end, _) = shaped(&one, &one, &transcript, 50.0, 60.0, 100.0);
        assert!(
            end - start >= shortest() - 0.01 && start < 50.0,
            "{start} {end}"
        );
    }

    #[test]
    fn one_beat_that_ends_on_its_punch_may_be_shorter_than_the_least_length_and_is_not_padded() {
        let transcript = talk(100);
        // The joke's line is said at 44 to 48 s (the humour is in what happens, not in the words) and the reaction is at 49 s: the clip
        // of 40 to 50 s gets its aftermath and nothing more, since it ends on its punch.
        let s = strengths(100, &[(49, 1.0)]);
        let told = Told {
            anchor: Some(Anchor {
                start: 44.0,
                end: 48.0,
                verbal: false,
            }),
            payoff: None,
            punches: vec![48.0],
        };
        let (start, end, _) = shaped_with(&s, &s, &transcript, 40.0, 50.0, 100.0, &told);
        assert!(
            end - start >= shortest_kept() && end - start < shortest() && start >= 38.0,
            "{start} {end}"
        );
        // The same clip with no punch named is not one beat on its punch: it is made the least length.
        let (start, end, _) = shaped(&s, &s, &transcript, 40.0, 50.0, 100.0);
        assert!(end - start >= shortest() - 0.01, "{start} {end}");
    }

    #[test]
    fn a_clip_ends_on_its_punch_when_the_line_or_the_moment_is_in_its_last_seconds() {
        let mut pick = a_pick(100.0, 118.0, 1, 2);
        // Nothing is known of the punch: it does not.
        assert!(!ends_on_its_punch(&pick, 100.0, 118.0, None));
        // The moment 5 s before the end: it does; 12 s before: it does not.
        assert!(ends_on_its_punch(&pick, 100.0, 118.0, Some(113.0)));
        assert!(!ends_on_its_punch(&pick, 100.0, 118.0, Some(106.0)));
        // The joke's line ends 3 s before the end: it does, and not when the cut stops before the line.
        pick.joke = Some(crate::picks::Joke {
            kind: crate::picks::JokeKind::Joke,
            line: "x".into(),
            why: "it is funny".into(),
            laugh: 7,
            on_screen: String::new(),
            start: 112.0,
            end: 115.0,
        });
        assert!(ends_on_its_punch(&pick, 100.0, 118.0, None));
        assert!(!ends_on_its_punch(&pick, 100.0, 110.0, None));
    }

    #[test]
    fn the_clip_keeps_the_aftermath_and_never_ends_in_the_middle_of_a_word() {
        let transcript = talk(100);
        // A scream that peaks at 40 and dies away over four seconds.
        let s = strengths(
            100,
            &[(40, 1.0), (41, 0.9), (42, 0.8), (43, 0.7), (44, 0.2)],
        );
        let (_, end, at) = shaped(&s, &s, &transcript, 28.0, 40.5, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(
            end - 40.0 >= TAIL.0 && end - 40.0 <= TAIL.1 + FINISH_WORD + 0.2,
            "{end}"
        );
        assert!(
            !transcript
                .words
                .iter()
                .any(|w| w.start + 0.01 < end && w.end - 0.01 > end),
            "{end} is inside a word"
        );
        // The same reaction with the words pushed so that a word runs over the end: the clip ends after the word, or before it.
        let mut late = transcript.clone();
        for word in &mut late.words {
            word.start += 0.5;
            word.end += 0.5;
        }
        let (_, end, _) = shaped(&s, &s, &late, 28.0, 40.5, 100.0);
        assert!(
            !late
                .words
                .iter()
                .any(|w| w.start + 0.01 < end && w.end - 0.01 > end),
            "{end} is inside a word"
        );
        assert!(
            end - 40.0 <= TAIL.1 + FINISH_WORD + 0.2 && end - 40.0 >= TAIL.0 - 0.8,
            "{end}"
        );
    }

    /// Words of 0.4 s with a pause after every fifth, and a sentence for each five of them.
    fn lines(count: usize, pause: f64) -> Transcript {
        let (mut words, mut sentences, mut at) = (Vec::new(), Vec::new(), 0.0);
        for line in 0..count {
            let first = words.len();
            let began = at;
            for _ in 0..5 {
                words.push(word("w", at, at + 0.4));
                at += 0.5;
            }
            sentences.push(Sentence {
                text: "w w w w w".into(),
                start: began,
                end: at - 0.1,
                first_word: first,
                word_count: 5,
            });
            at += pause;
            let _ = line;
        }
        Transcript {
            language: "en".into(),
            model: "x".into(),
            words,
            sentences,
        }
    }

    #[test]
    fn the_end_is_a_finished_line_nothing_follows_for_a_beat_after_the_reaction_and_never_while_someone_talks(
    ) {
        // Lines of 2.5 s with a 0.8 s pause after each: they end at 2.4, 5.7, 9.0, 12.3, 15.6, 18.9, 22.2...
        let transcript = lines(12, 0.8);
        let end =
            finished_end(&transcript.words, &transcript.sentences, 10.0, 11.0, 100.0).unwrap();
        // The first line that ends at least 4 s after the payoff and after the reaction: 15.6 (+ a breath).
        assert!((end - (15.6 + BREATH)).abs() < 1e-6, "{end}");
        assert!(!transcript
            .words
            .iter()
            .any(|w| w.start + 0.01 < end && w.end - 0.01 > end));
        // A late reaction (over at 17) moves the end to the next finished line.
        let later =
            finished_end(&transcript.words, &transcript.sentences, 10.0, 17.0, 100.0).unwrap();
        assert!((later - (18.9 + BREATH)).abs() < 1e-6, "{later}");
        // Talk that never pauses ends on the last word of a complete line, never in the middle of a sentence or a word.
        let nonstop = lines(12, 0.0);
        let end = finished_end(&nonstop.words, &nonstop.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(
            nonstop.sentences.iter().any(|s| (s.end - end).abs() < 1e-6),
            "{end}"
        );
        // A shorter pause (0.3 s) has the cut made in it, short of the next word.
        let short = lines(12, 0.3);
        let end = finished_end(&short.words, &short.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(
            !short
                .words
                .iter()
                .any(|w| w.start - 0.02 < end && w.end > end),
            "{end}"
        );
        assert!(
            short
                .sentences
                .iter()
                .any(|s| end > s.end && end - s.end < 0.4),
            "{end}"
        );
        // A laugh with no words after the payoff: the clip ends when the laugh has died away.
        let mut quiet = lines(3, 0.8);
        quiet.words.retain(|w| w.end < 9.5);
        quiet.sentences.retain(|s| s.end < 9.5);
        let end = finished_end(&quiet.words, &quiet.sentences, 10.0, 12.0, 100.0).unwrap();
        // The reaction is over at 12 (+0.3), but the aftermath is kept to 4 s after the payoff: 14.0, with no word being said.
        assert!((end - 14.0).abs() < 1e-6, "{end}");
    }

    #[test]
    fn the_end_never_cuts_through_a_word_someone_else_is_saying_over_the_line_and_a_run_on_sentence_ends_at_a_clause(
    ) {
        // Someone else's "go" runs from 15.0 to 16.4, over the end of the line that ends at 15.6.
        let mut crosstalk = lines(12, 0.8);
        crosstalk.words.push(word("go.", 15.0, 16.4));
        crosstalk.words.sort_by(|a, b| a.start.total_cmp(&b.start));
        let end = finished_end(&crosstalk.words, &crosstalk.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(
            !crosstalk
                .words
                .iter()
                .any(|w| w.start + 0.02 < end && w.end - 0.02 > end),
            "{end}"
        );
        // One sentence that never ends (nobody stops for breath) with a comma every fifth word: the cut is at the last comma in the window.
        let words: Vec<Word> = (0..60)
            .map(|i| {
                word(
                    if i % 5 == 4 { "w," } else { "w" },
                    i as f64 * 0.5,
                    i as f64 * 0.5 + 0.5,
                )
            })
            .collect();
        let long = Transcript {
            language: "hi".into(),
            model: "x".into(),
            words,
            sentences: vec![Sentence {
                text: "w ".repeat(60),
                start: 0.0,
                end: 30.0,
                first_word: 0,
                word_count: 60,
            }],
        };
        let end = finished_end(&long.words, &long.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(
            end >= 14.0 && end <= 20.0 && ((end * 2.0) as usize) % 5 == 0,
            "{end}"
        );
    }

    #[test]
    fn a_clip_is_never_longer_than_the_longest_even_with_a_joke_early_and_sentences_whose_word_numbers_are_wrong(
    ) {
        let mut transcript = talk(300);
        // A transcript whose sentences point at the wrong words (the first word's number is far off): their ends are the sentence's own.
        for sentence in &mut transcript.sentences {
            sentence.first_word += 120;
        }
        let s = strengths(300, &[(104, 1.0), (105, 0.8)]);
        let told = Told {
            anchor: Some(Anchor {
                start: 99.0,
                end: 105.0,
                verbal: true,
            }),
            ..Told::default()
        };
        let (start, end, _) = shaped_with(&s, &s, &transcript, 96.0, 118.0, 300.0, &told);
        assert!(
            end - start <= longest() + 1e-6 && end > 105.0 && start <= 98.5,
            "{start} {end}"
        );
        // A pick of 90 s round the same joke comes inside the longest, and keeps the joke's line.
        let (start, end, _) = shaped_with(&s, &s, &transcript, 40.0, 130.0, 300.0, &told);
        assert!(
            end - start <= longest() + 1e-6 && start <= 98.5 && end > 105.0,
            "{start} {end}"
        );
    }

    #[test]
    fn a_clip_does_not_run_into_a_hole_in_the_transcript() {
        // Words up to 110 s, then nothing until 400 s (the speech service was not asked for it): the payoff is at 105 s.
        let mut transcript = talk(111);
        transcript
            .words
            .extend((400..420).map(|i| word("w", f64::from(i), f64::from(i) + 0.8)));
        let s = strengths(420, &[(105, 1.0), (106, 0.9)]);
        // (The pick ends on the payoff's own sentence; the aftermath is what would run into the hole.)
        let (_, end, _) = shaped(&s, &s, &transcript, 96.0, 105.6, 420.0);
        assert!(end <= 111.5 + 0.01 && end > 106.0, "{end}");
        assert_eq!(transcribed_until(&transcript.words, 105.0), 110.8);
        assert_eq!(transcribed_until(&transcript.words[..50], 5.0), 49.8);
    }

    #[test]
    fn a_payoff_with_no_setup_gets_the_lines_before_it_when_they_run_on_from_them() {
        let transcript = talk(100);
        // The pick starts at 38 and the peak is at 40: the sentences before it (32 to 39.8, 24 to 31.8) are the same stretch of talk.
        let s = strengths(100, &[(40, 1.0), (41, 0.9)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 38.0, 48.0, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(
            start <= 32.0
                && 40.0 - start >= PAYOFF_AT_LEAST - 1.0
                && 40.0 - start <= PAYOFF_BY + 2.0,
            "{start}"
        );
        assert!(end - start <= longest());
        // Lines that are far before it (a gap of seconds) are another moment: not added, and only the clip's least length is made up.
        let gappy = Transcript {
            language: "en".into(),
            model: "x".into(),
            words: vec![
                word("a", 20.0, 20.5),
                word("b", 38.0, 38.8),
                word("c", 40.0, 40.8),
                word("d", 41.0, 41.8),
            ],
            sentences: vec![
                Sentence {
                    text: "a".into(),
                    start: 20.0,
                    end: 20.5,
                    first_word: 0,
                    word_count: 1,
                },
                Sentence {
                    text: "b c d".into(),
                    start: 38.0,
                    end: 41.8,
                    first_word: 1,
                    word_count: 3,
                },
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
            looked: None,
            ..Default::default()
        };
        // The pick stops on the payoff: it is given its aftermath, and keeps its start.
        let mut picks = vec![a_pick(8.0, 40.5, 2, 6)];
        apply(&mut picks, &transcript, &signals, 100.0);
        let pick = &picks[0];
        assert!(
            pick.start == 8.0 && pick.end >= 44.0 && pick.end < 40.0 + TAIL.1 + 1.0,
            "{} {}",
            pick.start,
            pick.end
        );
        assert!(pick.peak_at.unwrap() > 0.4 && pick.peak_at.unwrap() < 0.9);
        assert_eq!(pick.adjustments.last().unwrap().points, 0.0);
        assert!(
            pick.adjustments
                .last()
                .unwrap()
                .reason
                .contains("the payoff is 32 s into a clip of"),
            "{}",
            pick.adjustments.last().unwrap().reason
        );
        assert!(pick.first == 2 && pick.last >= 6);
        // A pick that holds its setup and its outcome is left as the picker cut it; only where its payoff is, is told.
        let mut whole = vec![a_pick(8.0, 56.0, 2, 7)];
        apply(&mut whole, &transcript, &signals, 100.0);
        assert_eq!(
            (whole[0].start, whole[0].end, whole[0].first, whole[0].last),
            (8.0, 56.0, 2, 7)
        );
        assert!((f64::from(whole[0].peak_at.unwrap()) - 32.0 / 48.0).abs() < 1e-6);
    }

    #[test]
    fn the_same_reaction_picked_twice_is_one_clip_and_the_better_one_stays() {
        let mut picks = vec![
            a_pick(5472.0, 5489.0, 1, 3),
            a_pick(5475.0, 5489.0, 2, 3),
            a_pick(7000.0, 7015.0, 9, 10),
            // Starts where the better one ends: the same stretch.
            a_pick(5488.0, 5500.0, 3, 4),
            a_pick(5600.0, 5615.0, 5, 6),
        ];
        without_repeats(&mut picks);
        assert_eq!(
            picks.iter().map(|p| p.start as u32).collect::<Vec<_>>(),
            [5472, 7000, 5600]
        );
    }

    #[test]
    fn clips_that_touch_or_come_within_a_few_seconds_of_a_better_one_are_the_same_bit() {
        let mut picks = vec![
            a_pick(2000.0, 2020.0, 1, 3),
            // Starts 1 s after the better one ends: the same bit told on.
            a_pick(2021.0, 2040.0, 4, 6),
            // A bit of its own, a minute on.
            a_pick(2100.0, 2118.0, 9, 10),
        ];
        without_repeats(&mut picks);
        assert_eq!(
            picks.iter().map(|p| p.start as u32).collect::<Vec<_>>(),
            [2000, 2100]
        );
    }

    #[test]
    fn a_stub_of_a_clip_is_dropped() {
        assert_eq!(shortest_kept(), 15.0);
        let mut picks = vec![
            a_pick(0.0, 14.1, 1, 2),
            a_pick(100.0, 118.0, 3, 4),
            a_pick(200.0, 215.0, 5, 6),
        ];
        assert_eq!(without_stubs(&mut picks), 1);
        assert_eq!(
            picks.iter().map(|p| p.start as u32).collect::<Vec<_>>(),
            [100, 200]
        );
    }

    #[test]
    fn a_clip_that_ends_on_a_pause_screen_is_cut_off_it_at_the_end_of_a_word() {
        use super::super::visual::Track;
        let transcript = talk(120);
        let mut track = Track::new(120);
        for s in 0..120 {
            track.covered[s] = true;
            track.detail[s] = 10.0;
            track.still[s] = 5.0;
        }
        for s in 58..70 {
            track.detail[s] = 3.0;
            track.still[s] = 0.2;
        }
        let mut late = a_pick(40.0, 64.0, 5, 8);
        late.peak_at = Some(0.4);
        let mut fine = a_pick(10.0, 30.0, 2, 3);
        fine.peak_at = Some(0.5);
        let mut picks = vec![late, fine];
        assert_eq!(without_dead_tails(&mut picks, &transcript, &track), 1);
        assert!(
            picks[0].end <= 58.0
                && picks[0].end >= 56.0
                && picks[0]
                    .adjustments
                    .last()
                    .unwrap()
                    .reason
                    .contains("pause screen"),
            "{}",
            picks[0].end
        );
        assert_eq!(picks[1].end, 30.0);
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
    fn a_pick_with_no_signal_is_only_kept_inside_the_longest_and_keeps_its_end() {
        let transcript = talk(100);
        // Inside the longest: untouched.
        assert_eq!(
            shaped(
                &vec![0.0; 100],
                &vec![0.0; 100],
                &transcript,
                0.0,
                50.0,
                100.0
            ),
            (0.0, 50.0, None)
        );
        // 90 s long: it starts on the sentence that leaves it 60 s or a little less, and ends where it did (it once lost both ends, and
        // a 50 s pick came out 6 s long).
        let (start, end, at) = shaped(
            &vec![0.0; 100],
            &vec![0.0; 100],
            &transcript,
            0.0,
            90.0,
            100.0,
        );
        assert_eq!((end, at), (90.0, None));
        assert!(
            end - start <= longest() + 0.01 && end - start >= longest() - 5.0,
            "{start}"
        );
        assert!(
            transcript
                .sentences
                .iter()
                .any(|sentence| (sentence.start - start).abs() < 1e-9),
            "{start}"
        );
    }
}
