//! The shape of a gaming clip: 18 to 30 seconds, the payoff 9 to 14 seconds in, and the aftermath kept: the clip ends 4 to 8 seconds after
//! the reaction peaks, while it is still entertaining.
//!
//! The reels that did best in the study of 304 gaming reels were 24 s long against 30 for the rest, reached the payoff at about 12 s
//! (18 s for the rest) and kept about 7 s after it (the laugh, the "bro what", the chat answering). Round two cut the tail to 2 s and the
//! founder found the clips ended before they had landed, so the tail is the aftermath again. The model finds the moment and the sentences
//! around it and names the joke; this finds the payoff (the end of the joke's line when the humour is in the words, else the loudest
//! second of the reaction), ends the clip on the end of a word (never in the middle of one) once the reaction has died away, and gives the
//! payoff the setup it needs when the lines before it belong to it.

use super::limits::{normal_longest, shortest};
use super::windows::Signals;
use crate::picks::{Adjustment, Pick};
use crate::speech::{Sentence, Transcript, Word};

/// The clip is at least this long and at most this (see `limits.json`, which holds the numbers; `LONGEST` is the same number for the
/// picker's range, which is a constant, and a test holds the two together).
pub const LONGEST: f64 = 30.0;
/// The shortest a clip the model picks may be before it is shaped: the shaping adds the setup and the aftermath.
pub const PICKED_SHORTEST: f64 = 10.0;
/// The payoff comes this many seconds into the clip, or earlier; and when the moment has the lines for it, not much earlier than the
/// least.
pub const PAYOFF_BY: f64 = 14.0;
pub const PAYOFF_AT_LEAST: f64 = 9.0;
/// Seconds kept after the reaction's peak: the clip ends this long after it, at least and at most (a word that is being said at the end
/// is finished, up to [`FINISH_WORD`] more). The reaction's own end sets where in between.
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
/// A real pause is worth waiting this much longer for than the aftermath window.
const EXTRA_FOR_A_PAUSE: f64 = 3.0;
/// The breath kept after the last word of a clip: room for a held last frame or a fade (see `gaming::edit`'s finish) that does not run over the word.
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
pub fn finished_end(words: &[Word], sentences: &[Sentence], at: f64, reaction: f64, duration: f64) -> Option<f64> {
    let (low, high) = (at + TAIL.0, at + TAIL.1);
    let settled = (reaction + 0.3).max(low);
    // How long nothing is said after `end`: 9 s when nothing is.
    let quiet_after = |end: f64| words.iter().find(|word| word.start >= end - 0.01).map_or(9.0, |word| word.start - end);
    let inside_a_word = |time: f64| words.iter().any(|word| word.start < time - 0.02 && word.end > time + 0.02);
    // A line ends where its last word does (the sentence's own time can be a little off from the words).
    let line_end = |sentence: &Sentence| {
        words
            .get(sentence.first_word + sentence.word_count.saturating_sub(1))
            .map(|word| word.end)
            .filter(|end| (end - sentence.end).abs() < 1.5)
            .unwrap_or(sentence.end)
    };
    let mut lines: Vec<f64> = sentences.iter().map(line_end).filter(|end| *end >= settled && *end <= high + EXTRA_FOR_A_PAUSE).collect();
    lines.sort_by(f64::total_cmp);
    // The cut a breath after the end, but short of the word that follows, and never through a word: two people talking over each other
    // have lines that end while the other's word is still being said (the cut then waits for that word to end).
    let clear = |mut at: f64| {
        for _ in 0..3 {
            match words.iter().find(|word| word.start < at - 0.02 && word.end > at + 0.02) {
                Some(word) => at = (word.end + breath_after(word.end, words)).min(duration),
                None => break,
            }
        }
        at
    };
    let cut = |end: f64| clear((end + BREATH.min((quiet_after(end) - 0.06).max(0.0))).min(duration));
    // A real pause (1, 2): looked for to the end of the window, and then a few seconds past it, since a quiet end beats a tight tail.
    for reach in [high, high + EXTRA_FOR_A_PAUSE] {
        if let Some(end) = lines.iter().find(|end| **end <= reach && quiet_after(**end) >= PAUSE) {
            return Some(cut(*end));
        }
        let pause = words
            .windows(2)
            .filter(|pair| pair[1].start - pair[0].end >= PAUSE && pair[0].end >= settled && pair[0].end <= reach)
            .map(|pair| pair[0].end)
            .min_by(f64::total_cmp);
        if let Some(end) = pause {
            return Some(cut(end));
        }
    }
    // A shorter pause (3), then the line with the most room after it (4). A line that ends a second past the window is finished in
    // preference to a cut in the middle of it.
    let late = high + LINE_GRACE;
    if let Some(end) = lines.iter().find(|end| **end <= late && quiet_after(**end) >= SHORT_PAUSE) {
        return Some(cut(*end));
    }
    if let Some(end) = lines.iter().filter(|end| **end <= late).max_by(|a, b| quiet_after(**a).total_cmp(&quiet_after(**b)).then(b.total_cmp(a))) {
        return Some(clear(end.min(duration)));
    }
    // A streamer whose sentences run on for ten seconds (Hindi speech is written as one long sentence): the last clause end (a word the
    // transcript closes with a comma, a full stop, a question or an exclamation mark) in the window.
    let clause = words
        .iter()
        .filter(|word| word.end >= settled && word.end <= high && word.text.ends_with([',', '.', '?', '!', ';']))
        .map(|word| word.end)
        .max_by(f64::total_cmp);
    if let Some(end) = clause {
        return Some(clear(end.min(duration)));
    }
    if settled <= high && !inside_a_word(settled) && words.iter().all(|word| word.end <= settled + 0.01 || word.start >= settled + PAUSE) {
        return Some(settled.min(duration));
    }
    None
}

/// How far the transcript goes without a hole after `from`: the end of the last word before the first gap of more than [`HOLE`] seconds between
/// two words (or the last word). `from` itself when no word is near it.
fn transcribed_until(words: &[Word], from: f64) -> f64 {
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
    let gap = words.iter().find(|word| word.start >= end - 0.01).map_or(9.0, |word| word.start - end);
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
            verbal: matches!(joke.kind, JokeKind::Joke | JokeKind::Roast | JokeKind::Wordplay | JokeKind::Sarcasm),
        })
    }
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
    shaped_with(strengths, live, transcript, start, end, duration, None)
}

/// [`shaped`] for a clip whose joke is known: a joke that is in the words has its payoff at the end of its line, the reaction's peak
/// is looked for after it, and the clip keeps the whole line.
pub fn shaped_with(
    strengths: &[f32],
    live: &[f32],
    transcript: &Transcript,
    start: f64,
    end: f64,
    duration: f64,
    anchor: Option<Anchor>,
) -> (f64, f64, Option<f64>) {
    let sentences = &transcript.sentences;
    let words = &transcript.words;
    let verbal = anchor.filter(|anchor| anchor.verbal && anchor.end > start && anchor.end < end + 3.0);
    let first = match (verbal, payoff(strengths, start, end)) {
        (Some(anchor), _) => anchor.end,
        (None, Some((first, _))) => first,
        (None, None) => {
            // No payoff that the signals can show: keep the length in bounds and leave the rest.
            return (
                bounded_start(start, end, sentences, words),
                end.min(start + normal_longest()),
                None,
            );
        }
    };
    let top = if live.len() == strengths.len() && (first as usize) < live.len() { peak(live, first) } else { first as usize };
    let at = top as f64;
    let reaction = if live.len() == strengths.len() && top < live.len() && live[top] >= LEAST {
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
    // The clip ends on a finished beat after the aftermath (see `finished_end`), or where the reaction does when there is none.
    let target = (reaction + AFTER_OVER).clamp(at + TAIL.0, at + TAIL.1);
    let new_end = finished_end(words, sentences, at, reaction, duration)
        .unwrap_or_else(|| end_at(target, at + TAIL.0 - 0.3, words))
        .min(duration)
        .min((known_until + 0.5).max(at + 2.0));
    // The setup: kept to what the payoff needs. A start that is more than PAYOFF_BY before it moves forward to the nearest sentence; one
    // that is less than PAYOFF_AT_LEAST gets the lines before it, when they belong to it.
    let mut new_start = start;
    if pay - new_start > PAYOFF_BY {
        new_start = start_near(pay - PAYOFF_BY + 2.0, pay - PAYOFF_BY - 0.5, pay - 3.0, sentences, words).max(start);
    } else {
        new_start = setup_start(pay, start, sentences);
    }
    // The clip keeps the joke's whole line, and a beat of setup before it.
    if let Some(anchor) = anchor {
        if anchor.start - new_start < 0.8 {
            let earlier = start_near(anchor.start - 2.0, anchor.start - 7.0, anchor.start - 0.8, sentences, words);
            new_start = earlier.min(new_start);
        }
    }
    // Long enough to be a clip: the aftermath is let run on first (up to TAIL.1 after the peak, to a finished line or the end of a word),
    // then more setup is taken, from the sentence starts before it.
    let mut new_end = new_end;
    let cap = (known_until + 0.5).max(at + 2.0);
    if new_end - new_start < shortest() && new_end < at + TAIL.1 && new_end < cap {
        let wanted = (new_start + shortest()).min(at + TAIL.1).min(cap);
        // A finished end up to LENGTH_GIVE short of the shortest beats a cut in the middle of a line that makes it long enough.
        let later = finished_end(words, sentences, at, wanted - 0.3 - LENGTH_GIVE, duration).filter(|end| *end >= wanted - LENGTH_GIVE && *end <= at + TAIL.1 + FINISH_WORD);
        new_end = later.unwrap_or_else(|| end_at(wanted, wanted - 0.3, words)).min(duration).min(cap).max(new_end);
    }
    if new_end - new_start < shortest() {
        let want = new_end - shortest();
        let earlier = start_near(want, want - 5.0, want.min(new_start - 0.5), sentences, words);
        new_start = if earlier < new_start { earlier } else { want.min(new_start) };
    }
    // And not longer than the normal longest: the setup gives way first, but not the joke's line; when the line would still not fit, the aftermath does.
    if new_end - new_start > normal_longest() {
        let latest = anchor.map_or(f64::MAX, |anchor| anchor.start - 0.5);
        new_start = start_near(new_end - normal_longest(), new_end - normal_longest(), new_end - normal_longest() + 5.0, sentences, words)
            .max(new_end - normal_longest())
            .min(latest);
    }
    if new_end - new_start > normal_longest() {
        new_end = end_at(new_start + normal_longest(), new_start + normal_longest() - 1.0, words).min(new_start + normal_longest());
    }
    (new_start.max(0.0), new_end, Some(pay))
}

fn bounded_start(start: f64, end: f64, sentences: &[Sentence], words: &[Word]) -> f64 {
    if end - start > normal_longest() {
        start_near(
            end - normal_longest(),
            end - normal_longest(),
            end - normal_longest() + 5.0,
            sentences,
            words,
        )
        .max(end - normal_longest())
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
    super::limits::Limits::built_in().shortest_kept
}

/// Drops the picks that the shaping left shorter than [`shortest_kept`]. Returns how many.
pub fn without_stubs(picks: &mut Vec<Pick>) -> usize {
    let before = picks.len();
    picks.retain(|pick| pick.end - pick.start >= shortest_kept());
    before - picks.len()
}

/// A dead screen (a pause, a menu, a map) that the clip ends on for this many seconds is cut off it.
const DEAD_TAIL: usize = 2;

/// Cuts the dead-screen tail (see [`DEAD_TAIL`]) off every pick that ends on one: the clip then ends at the end of the last word before it
/// (a word that is finished), when that leaves the payoff 3 seconds of aftermath and the clip is not under 15 seconds. Returns how many were cut.
pub fn without_dead_tails(picks: &mut [Pick], transcript: &Transcript, track: &super::visual::Track) -> usize {
    let (sentences, words) = (&transcript.sentences, &transcript.words);
    let mut cut = 0;
    for pick in picks {
        let Some(dead) = super::gate::dead_tail(track, pick.start.floor() as usize, pick.end.ceil() as usize, DEAD_TAIL) else {
            continue;
        };
        let at = pick.peak_at.map_or((pick.start + pick.end) / 2.0, |peak| pick.start + f64::from(peak) * (pick.end - pick.start));
        let end = end_at(dead as f64 - 0.3, at + 3.0, words).min(dead as f64 - 0.05);
        if end < at + 3.0 || end - pick.start < SHORTEST_AFTER_TRIM {
            continue;
        }
        let was = pick.end;
        pick.end = end;
        if let Some(last) = sentences.iter().rposition(|s| s.start < end - 0.05) {
            pick.last = (last + 1).max(pick.first);
        }
        pick.peak_at = Some((((at - pick.start) / (end - pick.start)).clamp(0.0, 1.0)) as f32);
        pick.adjustments.push(Adjustment {
            points: 0.0,
            reason: format!("the clip ended on a pause screen, menu or map from {dead} s: cut to end {was:.0} -> {end:.1} s"),
        });
        cut += 1;
    }
    cut
}

/// The shortest a clip is left after a dead tail is cut off it.
const SHORTEST_AFTER_TRIM: f64 = 15.0;

/// Two picks whose spans come this close (or overlap at all) are the same bit.
const NEAR_REPEAT: f64 = 3.0;

/// Takes out of `picks` any that overlap an earlier (better) one by more than a third of the shorter, since the same reaction picked
/// twice is one clip.
pub fn without_repeats(picks: &mut Vec<Pick>) {
    let mut kept: Vec<(f64, f64)> = Vec::new();
    picks.retain(|pick| {
        let length = pick.end - pick.start;
        let repeat = kept.iter().any(|(start, end)| {
            let overlap = (pick.end.min(*end) - pick.start.max(*start)).max(0.0);
            // Two clips that touch or are a few seconds apart are one bit told twice (a dense, edited upload has a bit every few seconds, so
            // anything nearer than this is the same scene's aftermath).
            overlap > 1.0 && overlap > length.min(end - start) / 3.0 || pick.start < *end + NEAR_REPEAT && *start < pick.end + NEAR_REPEAT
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
        let anchor = pick.joke.as_ref().and_then(Anchor::of);
        let (new_start, new_end, at) = shaped_with(&strengths, &live, transcript, start, end, duration, anchor);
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
            punchlines: Vec::new(),
            joke: None,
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
        // A 56 s pick with the payoff at 40 s: the tail is cut to the aftermath (4 to 9 s after the peak), the setup to about 14 s.
        let transcript = talk(100);
        let s = strengths(100, &[(40, 1.0), (41, 0.9), (42, 0.5)]);
        let (start, end, at) = shaped(&s, &s, &transcript, 8.0, 64.0, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(end >= 40.0 + TAIL.0 - 0.01 && end <= 40.0 + TAIL.1 + FINISH_WORD + 0.3, "{end}");
        assert!(
            40.0 - start <= PAYOFF_BY + 0.01 && 40.0 - start >= 5.0,
            "{start}"
        );
        assert!(end - start >= shortest() && end - start <= normal_longest());
        // The start is a sentence start, or at least the start of a word (never in the middle of one).
        assert!(transcript.words.iter().any(|w| (w.start - start).abs() < 1e-9), "{start}");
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
            end <= 23.0 + TAIL.1 + 0.7 && end - start >= shortest() - 0.01,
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
            end - start >= shortest() - 0.01 && start < 50.0,
            "{start} {end}"
        );
    }

    #[test]
    fn the_clip_keeps_the_aftermath_and_never_ends_in_the_middle_of_a_word() {
        let transcript = talk(100);
        // A scream that peaks at 40 and dies away over four seconds.
        let s = strengths(100, &[(40, 1.0), (41, 0.9), (42, 0.8), (43, 0.7), (44, 0.2)]);
        let (_, end, at) = shaped(&s, &s, &transcript, 28.0, 52.0, 100.0);
        assert_eq!(at, Some(40.0));
        assert!(end - 40.0 >= TAIL.0 && end - 40.0 <= TAIL.1 + FINISH_WORD + 0.2, "{end}");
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
        assert!(end - 40.0 <= TAIL.1 + FINISH_WORD + 0.2 && end - 40.0 >= TAIL.0 - 0.8, "{end}");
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
            sentences.push(Sentence { text: "w w w w w".into(), start: began, end: at - 0.1, first_word: first, word_count: 5 });
            at += pause;
            let _ = line;
        }
        Transcript { language: "en".into(), model: "x".into(), words, sentences }
    }

    #[test]
    fn the_end_is_a_finished_line_nothing_follows_for_a_beat_after_the_reaction_and_never_while_someone_talks() {
        // Lines of 2.5 s with a 0.8 s pause after each: they end at 2.4, 5.7, 9.0, 12.3, 15.6, 18.9, 22.2...
        let transcript = lines(12, 0.8);
        let end = finished_end(&transcript.words, &transcript.sentences, 10.0, 11.0, 100.0).unwrap();
        // The first line that ends at least 4 s after the payoff and after the reaction: 15.6 (+ a breath).
        assert!((end - (15.6 + BREATH)).abs() < 1e-6, "{end}");
        assert!(!transcript.words.iter().any(|w| w.start + 0.01 < end && w.end - 0.01 > end));
        // A late reaction (over at 17) moves the end to the next finished line.
        let later = finished_end(&transcript.words, &transcript.sentences, 10.0, 17.0, 100.0).unwrap();
        assert!((later - (18.9 + BREATH)).abs() < 1e-6, "{later}");
        // Talk that never pauses ends on the last word of a complete line, never in the middle of a sentence or a word.
        let nonstop = lines(12, 0.0);
        let end = finished_end(&nonstop.words, &nonstop.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(nonstop.sentences.iter().any(|s| (s.end - end).abs() < 1e-6), "{end}");
        // A shorter pause (0.3 s) has the cut made in it, short of the next word.
        let short = lines(12, 0.3);
        let end = finished_end(&short.words, &short.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(!short.words.iter().any(|w| w.start - 0.02 < end && w.end > end), "{end}");
        assert!(short.sentences.iter().any(|s| end > s.end && end - s.end < 0.4), "{end}");
        // A laugh with no words after the payoff: the clip ends when the laugh has died away.
        let mut quiet = lines(3, 0.8);
        quiet.words.retain(|w| w.end < 9.5);
        quiet.sentences.retain(|s| s.end < 9.5);
        let end = finished_end(&quiet.words, &quiet.sentences, 10.0, 12.0, 100.0).unwrap();
        // The reaction is over at 12 (+0.3), but the aftermath is kept to 4 s after the payoff: 14.0, with no word being said.
        assert!((end - 14.0).abs() < 1e-6, "{end}");
    }

    #[test]
    fn the_end_never_cuts_through_a_word_someone_else_is_saying_over_the_line_and_a_run_on_sentence_ends_at_a_clause() {
        // Someone else's "go" runs from 15.0 to 16.4, over the end of the line that ends at 15.6.
        let mut crosstalk = lines(12, 0.8);
        crosstalk.words.push(word("go.", 15.0, 16.4));
        crosstalk.words.sort_by(|a, b| a.start.total_cmp(&b.start));
        let end = finished_end(&crosstalk.words, &crosstalk.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(!crosstalk.words.iter().any(|w| w.start + 0.02 < end && w.end - 0.02 > end), "{end}");
        // One sentence that never ends (nobody stops for breath) with a comma every fifth word: the cut is at the last comma in the window.
        let words: Vec<Word> = (0..60).map(|i| word(if i % 5 == 4 { "w," } else { "w" }, i as f64 * 0.5, i as f64 * 0.5 + 0.5)).collect();
        let long = Transcript {
            language: "hi".into(),
            model: "x".into(),
            words,
            sentences: vec![Sentence { text: "w ".repeat(60), start: 0.0, end: 30.0, first_word: 0, word_count: 60 }],
        };
        let end = finished_end(&long.words, &long.sentences, 10.0, 11.0, 100.0).unwrap();
        assert!(end >= 14.0 && end <= 20.0 && ((end * 2.0) as usize) % 5 == 0, "{end}");
    }

    #[test]
    fn a_clip_is_never_longer_than_the_longest_even_with_a_joke_early_and_sentences_whose_word_numbers_are_wrong() {
        let mut transcript = talk(300);
        // A transcript whose sentences point at the wrong words (the first word's number is far off): their ends are the sentence's own.
        for sentence in &mut transcript.sentences {
            sentence.first_word += 120;
        }
        let s = strengths(300, &[(104, 1.0), (105, 0.8)]);
        let anchor = Anchor { start: 99.0, end: 105.0, verbal: true };
        let (start, end, _) = shaped_with(&s, &s, &transcript, 96.0, 118.0, 300.0, Some(anchor));
        assert!(end - start <= normal_longest() + 1e-6 && end > 105.0 && start <= 98.5, "{start} {end}");
    }

    #[test]
    fn a_clip_does_not_run_into_a_hole_in_the_transcript() {
        // Words up to 110 s, then nothing until 400 s (the speech service was not asked for it): the payoff is at 105 s.
        let mut transcript = talk(111);
        transcript.words.extend((400..420).map(|i| word("w", f64::from(i), f64::from(i) + 0.8)));
        let s = strengths(420, &[(105, 1.0), (106, 0.9)]);
        let (_, end, _) = shaped(&s, &s, &transcript, 96.0, 118.0, 420.0);
        assert!(end <= 111.5 + 0.01, "{end}");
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
        assert!(start <= 32.0 && 40.0 - start >= PAYOFF_AT_LEAST - 1.0, "{start}");
        assert!(end - start <= normal_longest());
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
            pick.end - pick.start <= normal_longest() && pick.end < 40.0 + TAIL.1 + 1.0,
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
        assert_eq!(picks.iter().map(|p| p.start as u32).collect::<Vec<_>>(), [2000, 2100]);
    }

    #[test]
    fn a_stub_of_a_clip_is_dropped() {
        let mut picks = vec![a_pick(0.0, 14.1, 1, 2), a_pick(100.0, 118.0, 3, 4), a_pick(200.0, 215.0, 5, 6)];
        assert_eq!(without_stubs(&mut picks), 1);
        assert_eq!(picks.iter().map(|p| p.start as u32).collect::<Vec<_>>(), [100, 200]);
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
        assert!(picks[0].end <= 58.0 && picks[0].end >= 56.0 && picks[0].adjustments.last().unwrap().reason.contains("pause screen"), "{}", picks[0].end);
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
    fn a_pick_with_no_signal_is_only_kept_inside_the_longest() {
        let transcript = talk(100);
        let (start, end, at) = shaped(&vec![0.0; 100], &vec![0.0; 100], &transcript, 0.0, 50.0, 100.0);
        assert_eq!(at, None);
        assert!(end - start <= normal_longest() + 0.01);
    }
}
