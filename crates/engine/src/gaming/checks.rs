//! The last checks on a gaming clip's cut, made in code after the model has chosen its start and end.
//!
//! The model that cuts a clip and the viewer that judges it both let four faults through in the test runs, each of which a program can
//! see without them:
//!
//! * the picker's own punch line was outside the final cut (the clip ended six seconds before the line its title was built on);
//! * a clip ended a fraction of a second before the loudest second of its reaction (a shout or a laugh that the cut then chopped off);
//! * a clip of 15 to 20 seconds stopped in the middle of its story, where a short clip is right only for one beat that ends on its punch;
//! * a clip ran on past the last sentence of the outcome the picker named and ended on a question or on the first line of the next
//!   thing ("Okay. Where are the jets?"), which a viewer takes for a clip cut off at the start of something else.
//!
//! So: the joke's line is brought inside the cut; an end that falls just before a loud or laughing second is moved past it, to the next
//! place a line is finished; and a clip under [`super::limits::short_needs_punch`] seconds that does not end on its punch is grown to the
//! next finished outcome (the end the picker gave it, or the next finished line that makes it long enough), or dropped when there is
//! none; and an end on a question or on the line that opens the next thing, after the picker's last sentence of the outcome, goes back
//! to the last sentence before it that is neither (never into the outcome, and never off a punch line, even one that is a question: "What
//! am I doing?"). Nothing here makes a clip longer than the longest a clip may be.

use super::limits::{longest, short_needs_punch, shortest_kept};
use super::shape::{end_from, ends_on_its_punch, punches, retarget, start_near, transcribed_until};
use super::windows::Signals;
use crate::picks::endings::{is_question, starts_the_next_thing};
use crate::picks::{Adjustment, Pick};
use crate::speech::Transcript;

/// The mark an adjustment of these checks starts with.
pub const MARK: &str = "cut check:";
/// A sound flag (a shout, a laugh, a burst, a loud second) counts from this strength, as in the reasons the model is shown.
const FLAGGED: f32 = 0.25;
/// How far past a loud second, and past the joke's line, an end is looked for.
const REACH: f64 = 8.0;
/// A short clip is grown by at most this much.
const MOST_GROWN: f64 = 20.0;
/// The beat of setup kept before the joke's line when the start has to move to hold it.
const BEFORE_LINE: f64 = 0.8;

/// What the checks did to one clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    /// Nothing was wrong.
    Fine,
    /// The start or the end moved.
    Moved,
    /// It is too short, does not end on its punch, and nothing finished follows it: it is not a clip.
    Drop,
}

/// The second of the stream, at the end of a clip that ends at `end` or just after it, in which a shout, a laugh or a burst is heard
/// that the clip does not hold whole: the cut is within about a second before it.
fn loud_second_at_the_end(signals: &Signals, end: f64) -> Option<usize> {
    let audio = &signals.audio;
    let flagged = |second: usize| {
        [&audio.loud, &audio.scream, &audio.laugh, &audio.burst]
            .iter()
            .any(|track| track.get(second).is_some_and(|value| *value >= FLAGGED))
    };
    let at = end.max(0.0) as usize;
    (at..=at + 1).find(|second| flagged(*second) && *second as f64 + 1.0 > end + 0.3)
}

/// Where a cut that ends at `end` goes back to when its last sentence is a question or opens the next thing and comes after the last
/// sentence of the outcome the picker named (`until`): the end of the last sentence before it that is neither, a breath after it, but
/// never earlier than the end of the sentence the picker closed on. A sentence that holds a punch line (`punches`: the joke's line and the
/// marked punchlines) is never cut, whatever it is. `None` when the end is fine, or when going back would leave the clip under the least
/// a clip may be.
fn back_to_the_outcome(
    transcript: &Transcript,
    start: f64,
    end: f64,
    until: f64,
    punches: &[f64],
) -> Option<f64> {
    let sentences = &transcript.sentences;
    let closing = sentences
        .iter()
        .rposition(|sentence| sentence.start < until - 0.05)?;
    let held = sentences
        .iter()
        .rposition(|sentence| sentence.start < end - 0.3)?;
    let holds_a_punch = |at: usize| {
        punches
            .iter()
            .any(|punch| *punch >= sentences[at].start - 0.05 && *punch <= sentences[at].end + 0.5)
    };
    let wrong = |at: usize| {
        at > closing
            && !holds_a_punch(at)
            && (is_question(&sentences[at].text) || starts_the_next_thing(&sentences[at].text))
    };
    if held <= closing || !wrong(held) {
        return None;
    }
    let mut last = held;
    while wrong(last) {
        last -= 1;
    }
    let sentence = &sentences[last];
    let word = transcript
        .words
        .get(sentence.first_word + sentence.word_count.saturating_sub(1))
        .filter(|word| (word.end - sentence.end).abs() < 1.5)?;
    let quiet = transcript
        .words
        .get(sentence.first_word + sentence.word_count)
        .map_or(9.0, |next| next.start - word.end);
    let back = word.end + 0.35f64.min((quiet - 0.06).max(0.0));
    (back < end - 0.05 && back - start >= shortest_kept()).then_some(back)
}

/// Checks the cut of `pick` (see the module's notes) and mends it. `dead` says whether a second of the stream is a pause screen, a menu
/// or a map. What was done is told in the pick's adjustments, with no points.
pub fn check(
    pick: &mut Pick,
    transcript: &Transcript,
    signals: Option<&Signals>,
    dead: &dyn Fn(f64) -> bool,
    duration: f64,
) -> Checked {
    let (was_start, was_end) = (pick.start, pick.end);
    let moment = pick
        .peak_at
        .map(|share| pick.start + f64::from(share) * (pick.end - pick.start));
    let at = moment.unwrap_or((pick.start + pick.end) / 2.0);
    let (mut start, mut end) = (pick.start, pick.end);
    let mut said: Vec<String> = Vec::new();
    // 1. The picker's punch line is inside the cut.
    let line = pick
        .joke
        .as_ref()
        .filter(|joke| joke.end > joke.start)
        .map(|joke| (joke.start, joke.end));
    if let Some((line_start, line_end)) = line {
        if line_start < start + 0.2 {
            // The start of the sentence the line is in, else a place to start a beat before the line.
            let low = (line_start - 10.0).max(0.0);
            let sentence = transcript
                .sentences
                .iter()
                .map(|s| s.start)
                .filter(|at| *at >= low && *at <= line_start + 0.05)
                .max_by(f64::total_cmp);
            start = sentence.unwrap_or_else(|| {
                start_near(
                    line_start - 2.0,
                    low,
                    line_start - BEFORE_LINE,
                    &transcript.sentences,
                    &transcript.words,
                )
                .min(line_start)
                .max(low)
            });
            said.push(format!("the picker's punch line (\"{}\") began before the clip did: the start is {start:.1} s (it was {was_start:.1})", pick.joke.as_ref().map_or("", |joke| joke.line.as_str())));
        }
        if line_end > end - 0.05 {
            end = end_from(line_end, line_end + REACH, transcript, dead)
                .unwrap_or(line_end + 0.15)
                .min(duration);
            said.push(format!("the picker's punch line (\"{}\") was after the clip's end: the end is {end:.1} s (it was {was_end:.1})", pick.joke.as_ref().map_or("", |joke| joke.line.as_str())));
        }
    }
    // 2. The clip does not stop just before a shout or a laugh: the end goes past it, to where a line is finished.
    if let Some(signals) = signals {
        for _ in 0..2 {
            let Some(second) = loud_second_at_the_end(signals, end) else {
                break;
            };
            let from = second as f64 + 1.0;
            let Some(later) = end_from(
                from,
                (from + REACH).min(duration).min(start + longest()),
                transcript,
                dead,
            ) else {
                break;
            };
            if later <= end + 0.05 {
                break;
            }
            said.push(format!("the clip ended just before a loud or laughing second ({second} s): the end is {later:.1} s (it was {end:.1})"));
            end = later;
        }
    }
    // 3. The clip does not end on a question or on the first line of the next thing after the picker's last sentence of the outcome:
    // it goes back to the last sentence that is neither, when what is left is still a clip (22 s, or a beat that ends on its punch). The
    // end is then the picker's own outcome and is not grown again by the next step.
    let mut closed_on_the_outcome = false;
    // (Not when the stand-alone pass chose the end on a question on purpose, because the action had not landed before it.)
    let on_purpose = pick
        .adjustments
        .iter()
        .any(|adjustment| adjustment.reason.contains(super::standalone::QUESTION_END));
    if let Some(until) = pick
        .story
        .as_ref()
        .map(|story| story.until)
        .filter(|until| *until > start && !on_purpose)
    {
        let back =
            back_to_the_outcome(transcript, start, end, until, &punches(pick)).filter(|back| {
                back - start >= short_needs_punch() || ends_on_its_punch(pick, start, *back, moment)
            });
        if let Some(back) = back {
            said.push(format!("the clip ended on a question or on the line that begins the next thing, after the outcome the picker closed on ({until:.1} s): the end is {back:.1} s (it was {end:.1})"));
            end = back;
            closed_on_the_outcome = true;
        }
    }
    // 4. A short clip stays only when it is one beat that ends on its punch; another is grown to the next finished outcome.
    if !closed_on_the_outcome
        && end - start < short_needs_punch()
        && !ends_on_its_punch(pick, start, end, moment)
    {
        // Only as far as the stream was written down: what follows a hole in the transcript is not known, and is not grown into.
        let known =
            (transcribed_until(&transcript.words, (end - 2.0).max(start)) + 0.5).min(duration);
        let until = (end + MOST_GROWN).min(start + longest()).min(known);
        // The end the picker gave the outcome, when the cut stops short of it; else the next finished line that makes the clip long enough.
        let told = pick.story.as_ref().map(|story| story.until).filter(|told| {
            *told > end + 1.0 && *told <= until && *told - start >= short_needs_punch()
        });
        let grown = told
            .and_then(|told| end_from(told - 0.05, until, transcript, dead))
            .or_else(|| {
                end_from(
                    (end + 1.0).max(start + short_needs_punch()),
                    until,
                    transcript,
                    dead,
                )
            });
        match grown {
            Some(later) => {
                said.push(format!("{:.0} s long and not ending on its punch: grown to the next finished line, the end is {later:.1} s (it was {end:.1})", end - start));
                end = later;
            }
            None => {
                note(pick, format!("{:.0} s long, it does not end on its punch and nothing finished follows it: not a clip", end - start));
                return Checked::Drop;
            }
        }
    }
    // Never over the longest: the setup gives way, to the start of a sentence, but not the punch line.
    if end - start > longest() {
        let latest = line
            .map_or(f64::MAX, |(line_start, _)| line_start - BEFORE_LINE)
            .min(at - 3.0);
        let later = start_near(
            end - longest(),
            end - longest(),
            end - longest() + 5.0,
            &transcript.sentences,
            &transcript.words,
        )
        .max(end - longest());
        start = later.min(latest).max(start);
        end = end.min(start + longest());
        said.push(format!(
            "brought inside {:.0} s: the start is {start:.1} s",
            longest()
        ));
    }
    if said.is_empty() {
        return Checked::Fine;
    }
    retarget(pick, transcript, start, end, at.clamp(start, end));
    note(pick, said.join("; "));
    Checked::Moved
}

fn note(pick: &mut Pick, text: String) {
    pick.adjustments.push(Adjustment {
        points: 0.0,
        reason: format!("{MARK} {text}"),
    });
}

/// Checks every pick of `picks` (see [`check`]) and takes out those that are not clips. Returns how many were moved and how many dropped.
pub fn apply(
    picks: &mut Vec<Pick>,
    transcript: &Transcript,
    signals: Option<&Signals>,
    duration: f64,
) -> (usize, usize) {
    let dead = super::gate::dead_seconds(signals.and_then(|signals| signals.visual.as_ref()));
    let (mut moved, before) = (0, picks.len());
    picks.retain_mut(
        |pick| match check(pick, transcript, signals, &dead, duration) {
            Checked::Fine => true,
            Checked::Moved => {
                moved += 1;
                true
            }
            Checked::Drop => false,
        },
    );
    (moved, before - picks.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaming::audio;
    use crate::gaming::shape::tests::a_pick_scored;
    use crate::picks::{Joke, JokeKind, Story};
    use crate::speech::{Sentence, Word};

    /// 200 s of speech: a sentence of eight words every 5 s (3.6 s of words, then 1.4 s of nothing).
    fn talk() -> Transcript {
        let (mut words, mut sentences) = (Vec::new(), Vec::new());
        for s in 0..40 {
            let first = words.len();
            for w in 0..8 {
                let start = s as f64 * 5.0 + w as f64 * 0.45;
                words.push(Word {
                    text: if w == 7 { "end.".into() } else { "w".into() },
                    start,
                    end: start + 0.4,
                    confidence: 0.9,
                });
            }
            sentences.push(Sentence {
                text: "w".into(),
                start: s as f64 * 5.0,
                end: s as f64 * 5.0 + 3.55,
                first_word: first,
                word_count: 8,
            });
        }
        Transcript {
            language: "en".into(),
            model: "x".into(),
            words,
            sentences,
        }
    }

    fn joke(start: f64, end: f64) -> Joke {
        Joke {
            kind: JokeKind::Fail,
            line: "I didn't even click that".into(),
            why: "he fell out by accident".into(),
            laugh: 8,
            on_screen: String::new(),
            start,
            end,
        }
    }

    fn pick(start: f64, end: f64, line: (f64, f64)) -> Pick {
        let mut pick = a_pick_scored(start, end, 6.0);
        pick.joke = Some(joke(line.0, line.1));
        pick.peak_at = Some(0.5);
        pick
    }

    fn quiet(seconds: usize) -> Signals {
        let audio = audio::Track {
            level: vec![-30.0; seconds],
            jump: vec![0.0; seconds],
            loud: vec![0.0; seconds],
            scream: vec![0.0; seconds],
            laugh: vec![0.0; seconds],
            burst: vec![0.0; seconds],
        };
        Signals {
            version: 1,
            seconds,
            audio,
            chat: None,
            visual: None,
            lag: None,
            looked: None,
            ..Default::default()
        }
    }

    const LIVE: &dyn Fn(f64) -> bool = &|_| false;

    #[test]
    fn a_punch_line_that_is_after_the_clips_end_is_brought_inside_it() {
        let transcript = talk();
        // The clip is 40 to 63.6 s and the picker's line is said at 65.9 to 68.5 s, in the sentence after its end.
        let mut one = pick(40.0, 63.6, (65.9, 68.5));
        assert_eq!(
            check(&mut one, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        // The end is after the line, on the end of its sentence (68.55 s) and a breath.
        assert!(
            one.end > 68.5 && one.end < 69.0 && one.start == 40.0,
            "{} {}",
            one.start,
            one.end
        );
        assert!(
            one.adjustments.last().unwrap().reason.starts_with(MARK)
                && one
                    .adjustments
                    .last()
                    .unwrap()
                    .reason
                    .contains("after the clip's end")
        );
        assert_eq!(one.last, 14);
        // A line that began before the clip's start: the start moves to the sentence that holds it.
        let mut early = pick(52.0, 80.0, (50.4, 53.0));
        assert_eq!(
            check(&mut early, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert_eq!((early.start, early.end), (50.0, 80.0));
        // A line inside the clip changes nothing.
        let mut fine = pick(40.0, 68.9, (60.0, 63.0));
        assert_eq!(
            check(&mut fine, &transcript, None, LIVE, 200.0),
            Checked::Fine
        );
        assert!(fine.adjustments.is_empty());
    }

    #[test]
    fn a_clip_does_not_end_just_before_a_shout_or_a_laugh() {
        let transcript = talk();
        // The clip ends at 68.9 s; the laugh is in second 69 (and nobody talks until 70).
        let mut signals = quiet(200);
        signals.audio.laugh[69] = 0.6;
        let mut one = pick(40.0, 68.9, (60.0, 63.0));
        assert_eq!(
            check(&mut one, &transcript, Some(&signals), LIVE, 200.0),
            Checked::Moved
        );
        // The end goes past the laugh to where the next line is finished (73.55 s and a breath): the streamer talks from 70 s on.
        assert!(one.end > 73.5 && one.end < 74.0, "{}", one.end);
        assert!(one
            .adjustments
            .last()
            .unwrap()
            .reason
            .contains("loud or laughing second (69 s)"));
        // A laugh the clip already holds whole, or one three seconds on, moves nothing.
        let mut held = quiet(200);
        held.audio.laugh[67] = 1.0;
        held.audio.scream[72] = 1.0;
        let mut same = pick(40.0, 68.9, (60.0, 63.0));
        assert_eq!(
            check(&mut same, &transcript, Some(&held), LIVE, 200.0),
            Checked::Fine
        );
        // With nobody talking after the laugh, the clip ends when the laughing second is over.
        let mut silent = talk();
        silent.words.retain(|word| word.start < 69.0);
        silent.sentences.retain(|sentence| sentence.start < 69.0);
        let mut one = pick(40.0, 68.9, (60.0, 63.0));
        assert_eq!(
            check(&mut one, &silent, Some(&signals), LIVE, 200.0),
            Checked::Moved
        );
        assert_eq!(one.end, 70.0);
    }

    #[test]
    fn a_short_clip_stays_only_when_it_ends_on_its_punch_else_it_is_grown_to_the_next_finished_line_or_dropped(
    ) {
        let transcript = talk();
        // 16 s long, and its line ends 2 s before its end: one beat on its punch. It stays as it is.
        let mut beat = pick(50.0, 66.0, (60.5, 64.0));
        assert_eq!(
            check(&mut beat, &transcript, None, LIVE, 200.0),
            Checked::Fine
        );
        // 18 s long with its line 14 s before the end (and the moment as far): it stopped in the middle of something. It is grown to the
        // first finished line that makes it 22 s: the sentence that ends at 73.55 s.
        let mut cut_short = pick(50.0, 68.6, (51.0, 54.0));
        cut_short.peak_at = Some(0.2);
        assert_eq!(
            check(&mut cut_short, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(
            cut_short.end > 73.5
                && cut_short.end < 74.0
                && cut_short.end - cut_short.start >= short_needs_punch(),
            "{}",
            cut_short.end
        );
        // The picker said where the outcome ends (83.55 s): the clip is grown to there.
        let mut told = pick(50.0, 68.6, (51.0, 54.0));
        told.peak_at = Some(0.2);
        told.story = Some(Story {
            setup: "s".into(),
            payoff: 11,
            outcome: "o".into(),
            from: 50.0,
            payoff_from: 50.0,
            payoff_to: 53.55,
            until: 83.55,
        });
        assert_eq!(
            check(&mut told, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(told.end > 83.5 && told.end < 84.0, "{}", told.end);
        // Nothing is written down after it (a hole in the transcript): it cannot be grown, and is not a clip.
        let mut holed = talk();
        holed.words.retain(|word| word.start < 69.0);
        holed.sentences.retain(|sentence| sentence.start < 69.0);
        let mut stub = pick(50.0, 68.6, (51.0, 54.0));
        stub.peak_at = Some(0.2);
        assert_eq!(check(&mut stub, &holed, None, LIVE, 200.0), Checked::Drop);
        // `apply` takes it out and counts it.
        let mut picks = vec![pick(50.0, 66.0, (60.5, 64.0)), stub];
        assert_eq!(apply(&mut picks, &holed, None, 200.0), (0, 1));
        assert_eq!(picks.len(), 1);
    }

    /// Sentences given as (text, first second, last second): their words spread evenly between the two, and a transcript of them.
    fn said(parts: &[(&str, f64, f64)]) -> Transcript {
        let (mut words, mut sentences) = (Vec::new(), Vec::new());
        for (text, from, to) in parts {
            let first = words.len();
            let each: Vec<&str> = text.split_whitespace().collect();
            let step = (to - from) / each.len() as f64;
            for (index, word) in each.iter().enumerate() {
                let start = from + index as f64 * step;
                words.push(Word {
                    text: (*word).into(),
                    start,
                    end: start + step * 0.9,
                    confidence: 0.9,
                });
            }
            sentences.push(Sentence {
                text: (*text).into(),
                start: *from,
                end: *to,
                first_word: first,
                word_count: each.len(),
            });
        }
        Transcript {
            language: "en".into(),
            model: "x".into(),
            words,
            sentences,
        }
    }

    /// A pick of `start` to `end` whose outcome the picker closed on at `until`, with its punch line at `line`.
    fn closed_on(start: f64, end: f64, until: f64, line: (f64, f64)) -> Pick {
        let mut pick = pick(start, end, line);
        pick.story = Some(Story {
            setup: "s".into(),
            payoff: 2,
            outcome: "o".into(),
            from: start,
            payoff_from: line.0,
            payoff_to: line.1,
            until,
        });
        pick
    }

    #[test]
    fn a_clip_that_ran_on_past_the_outcome_to_a_question_or_the_first_line_of_the_next_thing_goes_back_to_the_outcome(
    ) {
        // The aunt clip of a test run: the picker closed on "We are in." (62 s); the stand-alone pass moved the end onto "Okay. Where are
        // the jets?", the first lines of the next thing.
        let transcript = said(&[
            ("I have never invaded the base.", 38.0, 41.0),
            ("I am just here to visit my aunt.", 50.0, 53.0),
            ("Here comes the tank.", 55.0, 58.0),
            ("We are in.", 59.0, 62.0),
            ("Okay.", 62.8, 63.6),
            ("Where are the jets?", 64.0, 66.5),
        ]);
        let mut aunt = closed_on(38.0, 66.85, 62.0, (50.0, 53.0));
        assert_eq!(
            check(&mut aunt, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        // The end is a breath after "We are in." and no later; the outcome is whole and the next thing is not in the clip.
        assert!(
            aunt.end > 62.0 && aunt.end < 62.5 && aunt.start == 38.0,
            "{} {}",
            aunt.start,
            aunt.end
        );
        assert!(aunt
            .adjustments
            .last()
            .unwrap()
            .reason
            .contains("question or on the line that begins the next thing"));
        // A question that is the only thing after the outcome goes too; a statement after the outcome stays (the aftermath is kept).
        let questions = said(&[
            ("I have never invaded the base.", 38.0, 41.0),
            ("We are in.", 59.0, 62.0),
            ("So where are the jets?", 62.8, 65.0),
        ]);
        let mut one = closed_on(38.0, 65.35, 62.0, (50.0, 53.0));
        assert_eq!(
            check(&mut one, &questions, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(one.end > 62.0 && one.end < 62.5, "{}", one.end);
        let reacts = said(&[
            ("I have never invaded the base.", 38.0, 41.0),
            ("We are in.", 59.0, 62.0),
            ("That was insane.", 62.8, 65.0),
        ]);
        let mut kept = closed_on(38.0, 65.35, 62.0, (50.0, 53.0));
        assert_eq!(check(&mut kept, &reacts, None, LIVE, 200.0), Checked::Fine);
        assert_eq!(kept.end, 65.35);
    }

    #[test]
    fn an_end_on_a_question_the_model_chose_on_purpose_because_the_action_had_not_landed_is_left_alone(
    ) {
        // The aunt clip again: the car is in the air at "We are in." and lands during the questions that follow.
        let transcript = said(&[
            ("I have never invaded the base.", 38.0, 41.0),
            ("Here comes the tank.", 55.0, 58.0),
            ("We are in.", 59.0, 62.0),
            ("Where are the jets?", 62.5, 65.4),
        ]);
        let mut chosen = closed_on(38.0, 65.75, 58.0, (50.0, 53.0));
        chosen.adjustments.push(Adjustment { points: 0.0, reason: format!("stand-alone pass: start 38.0 -> 38.0 s; {} ENDS ON A QUESTION: the car lands at 64", super::super::standalone::QUESTION_END) });
        assert_eq!(
            check(&mut chosen, &transcript, None, LIVE, 200.0),
            Checked::Fine
        );
        assert_eq!(chosen.end, 65.75);
        // Without that note the question after the outcome is cut.
        let mut plain = closed_on(38.0, 65.75, 58.0, (50.0, 53.0));
        assert_eq!(
            check(&mut plain, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(plain.end < 62.5, "{}", plain.end);
    }

    #[test]
    fn a_punch_line_that_is_itself_a_question_is_never_cut_and_the_outcome_is_never_cut_into() {
        // "What am I doing?" is the line the clip is built on, said after the sentence the picker closed on: the clip keeps it.
        let transcript = said(&[
            ("I am the biggest plane in the sky.", 30.0, 34.0),
            ("Here I go.", 55.0, 58.0),
            ("What am I doing?", 59.0, 61.5),
        ]);
        let mut plane = closed_on(30.0, 61.85, 58.0, (59.0, 61.5));
        assert_eq!(
            check(&mut plane, &transcript, None, LIVE, 200.0),
            Checked::Fine
        );
        assert_eq!(plane.end, 61.85);
        // With the picker's line elsewhere, the same question is cut, but only back to the sentence the picker closed on, never into it.
        let mut other = closed_on(30.0, 61.85, 58.0, (31.0, 34.0));
        assert_eq!(
            check(&mut other, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(other.end > 58.0 && other.end < 58.5, "{}", other.end);
        // Nothing the picker named is cut: a clip that ends on the sentence it closed on is as it was, question or not.
        let ends_on_it = said(&[
            ("I am the biggest plane in the sky.", 30.0, 34.0),
            ("What am I doing?", 55.0, 58.0),
        ]);
        let mut same = closed_on(30.0, 58.35, 58.0, (31.0, 34.0));
        assert_eq!(
            check(&mut same, &ends_on_it, None, LIVE, 200.0),
            Checked::Fine
        );
        // A cut back that would leave the clip too short is not made.
        let short = said(&[
            ("I am the biggest plane in the sky.", 38.0, 41.0),
            ("Here I go.", 41.5, 44.0),
            ("Okay.", 44.5, 45.0),
        ]);
        let mut tiny = closed_on(38.0, 45.35, 44.0, (39.0, 41.0));
        assert_eq!(check(&mut tiny, &short, None, LIVE, 200.0), Checked::Fine);
        assert_eq!(tiny.end, 45.35);
    }

    #[test]
    fn roman_hindi_next_steps_and_questions_after_the_outcome_are_cut_too() {
        let transcript = said(&[
            ("Main jet mein ghus gaya.", 30.0, 34.0),
            ("Dekho hum andar hain.", 55.0, 58.0),
            ("Chalo.", 58.8, 59.4),
            ("Ab jet kahan hai?", 60.0, 62.0),
        ]);
        let mut hindi = closed_on(30.0, 62.35, 58.0, (31.0, 34.0));
        assert_eq!(
            check(&mut hindi, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(hindi.end > 58.0 && hindi.end < 58.5, "{}", hindi.end);
    }

    #[test]
    fn no_check_makes_a_clip_longer_than_the_longest() {
        let transcript = talk();
        // 59 s long, and the line is 4 s after its end: holding the line makes 64 s, so the start gives way to a sentence start.
        let mut long = pick(40.0, 99.0, (100.5, 103.0));
        long.peak_at = Some(0.9);
        assert_eq!(
            check(&mut long, &transcript, None, LIVE, 200.0),
            Checked::Moved
        );
        assert!(
            long.end > 103.0 && long.end - long.start <= longest() + 1e-6 && long.start >= 44.0,
            "{} {}",
            long.start,
            long.end
        );
        assert!(
            transcript
                .sentences
                .iter()
                .any(|s| (s.start - long.start).abs() < 1e-6),
            "{}",
            long.start
        );
    }
}
