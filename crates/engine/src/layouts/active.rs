//! Who to show in a shot with several people: the one who talks, both of two who go back and forth, or everyone.
//!
//! Each word is given to the person whose lips move while it is said ([`Person::motion`]). When the speech service told the voices apart
//! ([`crate::speech::speakers`]), a voice is first tied to the person whose lips moved most while that voice talked, over all its words
//! in the shot, and from then on its words are that person's: one word's lips can be hidden or mistaken, a voice's words together cannot.
//! A word nobody can be given to joins the one before it, unless there are several of them in a row (crosstalk, laughter, a voice that is
//! not in the picture), and then everyone is shown. Nobody gets the picture for less than a moment, so that it does not jump about, and
//! three quick turns between the same two people show the two of them together.

use std::collections::BTreeMap;

use super::settings;
use super::tracks::Person;
use crate::clips::ClipWord;
use crate::speech::speakers::{self, Voice};

/// A word of the clip, and the voice that said it when the speech service could tell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Said {
    pub start: f64,
    pub end: f64,
    pub voice: Option<u32>,
}

/// The words of a clip with the voice that said each, when the speech service told the voices apart.
pub fn said(words: &[ClipWord], voices: &[Voice]) -> Vec<Said> {
    words
        .iter()
        .map(|word| Said {
            start: word.start,
            end: word.end,
            voice: speakers::voice_at(voices, (word.start + word.end) / 2.0),
        })
        .collect()
}

/// Who is shown. People are numbered as in the shot, left to right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Who {
    One(usize),
    /// Two people who go back and forth: the first goes on top, the other below.
    Pair(usize, usize),
    /// Crosstalk, or no telling who it is: the whole group.
    Everyone,
}

/// A stretch of a shot with the same people shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub start: f64,
    pub end: f64,
    pub who: Who,
}

/// The one a run of words is given to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Given {
    Person(usize),
    Open,
}

/// A voice's lips must move this many times more for one person than for the next to tie the voice to them.
const VOICE_RATIO: f64 = 1.5;
/// Two lip movements this many times apart are not a mistake of the lips: the clearer one beats the voice.
const LIPS_OVER_VOICE: f64 = 2.5;
/// A little either side of a word, since the looks come only five times a second.
const AROUND: f64 = 0.1;
/// Words this far (seconds) either side of one are looked at for crosstalk, and this many people talking in that time is crosstalk.
const CROSSTALK_SPAN: f64 = 2.5;
const CROSSTALK_PEOPLE: usize = 3;
/// A group's turns are held this much longer than `min_shot` before the picture moves on.
const GROUP_HOLD: f64 = 1.5;

/// Who is shown when over `from` to `to`. `said` are the words around (those in the shot, also outside the stretch, tie voices to
/// people); the beats follow each other without a gap and cover the whole stretch.
pub fn beats(
    people: &[Person],
    said: &[Said],
    (from, to): (f64, f64),
    rules: &settings::Speaker,
) -> Vec<Beat> {
    let inside: Vec<Said> = said
        .iter()
        .copied()
        .filter(|word| word.end > from && word.start < to)
        .collect();
    // With no words, or a stretch too short to be worth cutting (a moment between two camera cuts), the lips alone decide.
    if people.len() < 2 || inside.is_empty() || to - from < rules.min_shot {
        return vec![Beat {
            start: from,
            end: to,
            who: only_motion(people, (from, to), rules),
        }];
    }
    let moved = |word: &Said| -> Vec<f64> {
        people
            .iter()
            .map(|person| person.motion(word.start - AROUND, word.end + AROUND))
            .collect()
    };
    let link = tie_voices(said, &moved, rules);
    let given: Vec<Given> = inside
        .iter()
        .map(|word| {
            let moved = moved(word);
            let linked = word.voice.and_then(|voice| link.get(&voice)).copied();
            match (winner(&moved, rules), linked) {
                (Some(by_lips), Some(by_voice))
                    if by_lips != by_voice
                        && moved[by_lips] >= LIPS_OVER_VOICE * moved[by_voice] =>
                {
                    Given::Person(by_lips)
                }
                (Some(_), Some(by_voice)) | (None, Some(by_voice)) => Given::Person(by_voice),
                (Some(by_lips), None) => Given::Person(by_lips),
                (None, None) => Given::Open,
            }
        })
        .collect();
    let given = crosstalk(&inside, given);
    let hold = rules.min_shot
        + if people.len() >= rules.group {
            GROUP_HOLD
        } else {
            0.0
        };
    let runs = held(runs_of(&inside, &given, rules), hold);
    let mut beats = Vec::new();
    for (position, run) in runs.iter().enumerate() {
        let start = if position == 0 {
            from
        } else {
            let before = runs[position - 1].last;
            (run.first - rules.lead)
                .max((before + run.first) / 2.0)
                .min(run.first)
        };
        beats.push(Beat {
            start,
            end: to,
            who: match run.who {
                Given::Person(person) => Who::One(person),
                Given::Open => Who::Everyone,
            },
        });
    }
    for position in 0..beats.len().saturating_sub(1) {
        beats[position].end = beats[position + 1].start;
    }
    back_and_forth(beats, &runs, rules)
}

/// The person whose lips moved clearly the most over the stretch; everyone when nobody's did. A stretch only a moment long (between two
/// camera cuts) is not worth showing the whole group for, so a smaller lead is enough there.
fn only_motion(people: &[Person], (from, to): (f64, f64), rules: &settings::Speaker) -> Who {
    let moved: Vec<f64> = people
        .iter()
        .map(|person| person.motion(from, to))
        .collect();
    let ratio = if to - from < rules.min_shot {
        SHORT_RATIO
    } else {
        rules.ratio
    };
    match (people.len(), winner_by(&moved, rules.least_active, ratio)) {
        (1, _) => Who::One(0),
        (_, Some(person)) => Who::One(person),
        _ => Who::Everyone,
    }
}

/// Over a stretch this short a person whose lips move this many times more than the next one's is the one talking.
const SHORT_RATIO: f64 = 1.15;

/// Whose lips moved clearly the most: more than `least_active`, and `ratio` times more than the next person's.
fn winner(moved: &[f64], rules: &settings::Speaker) -> Option<usize> {
    winner_by(moved, rules.least_active, rules.ratio)
}

fn winner_by(moved: &[f64], least: f64, ratio: f64) -> Option<usize> {
    let (best, strongest) = moved
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let next = moved
        .iter()
        .copied()
        .enumerate()
        .filter(|(person, _)| *person != best)
        .map(|(_, value)| value)
        .fold(0.0, f64::max);
    (strongest >= least && strongest >= ratio * next).then_some(best)
}

/// The person each voice belongs to in this shot: the one whose lips moved most, of the words of the voice taken together, when clearly.
fn tie_voices(
    said: &[Said],
    moved: &dyn Fn(&Said) -> Vec<f64>,
    rules: &settings::Speaker,
) -> BTreeMap<u32, usize> {
    // For each voice, the share of its words' lip movement that each person had, weighed by how long the words are.
    let mut shares: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
    for word in said {
        let Some(voice) = word.voice else { continue };
        let moved = moved(word);
        let total: f64 = moved.iter().sum();
        if total < rules.least_active {
            continue;
        }
        let length = (word.end - word.start).max(0.05);
        let share = shares
            .entry(voice)
            .or_insert_with(|| vec![0.0; moved.len()]);
        for (person, value) in moved.iter().enumerate() {
            share[person] += length * value / total;
        }
    }
    shares
        .into_iter()
        .filter_map(|(voice, share)| {
            let (best, most) = share
                .iter()
                .copied()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))?;
            let next = share
                .iter()
                .copied()
                .enumerate()
                .filter(|(person, _)| *person != best)
                .map(|(_, value)| value)
                .fold(0.0, f64::max);
            (most >= VOICE_RATIO * next).then_some((voice, best))
        })
        .collect()
}

/// Words in a stretch where several people talk in turn, quickly, are nobody's: it is crosstalk.
fn crosstalk(said: &[Said], mut given: Vec<Given>) -> Vec<Given> {
    let crowded: Vec<bool> = said
        .iter()
        .map(|word| {
            let mut talking: Vec<usize> = said
                .iter()
                .zip(&given)
                .filter(|(other, _)| (other.start - word.start).abs() <= CROSSTALK_SPAN)
                .filter_map(|(_, given)| match given {
                    Given::Person(person) => Some(*person),
                    Given::Open => None,
                })
                .collect();
            talking.sort_unstable();
            talking.dedup();
            talking.len() >= CROSSTALK_PEOPLE
        })
        .collect();
    for (given, crowded) in given.iter_mut().zip(crowded) {
        if crowded {
            *given = Given::Open;
        }
    }
    given
}

/// A run of words given to the same person, or to no one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    who: Given,
    /// When its first word starts and its last word ends.
    first: f64,
    last: f64,
}

impl Run {
    fn seconds(&self) -> f64 {
        self.last - self.first
    }
}

/// The words as runs. Words nobody was given go with the word before (the first ones with the next person's), unless they last
/// `crowd` seconds, which is crosstalk and stays open.
fn runs_of(said: &[Said], given: &[Given], rules: &settings::Speaker) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (word, &who) in said.iter().zip(given) {
        match runs.last_mut() {
            Some(run) if run.who == who => run.last = word.end,
            _ => runs.push(Run {
                who,
                first: word.start,
                last: word.end,
            }),
        }
    }
    // A short open run is not crosstalk: it joins the run before it, or the one after it when it is first.
    let mut index = 0;
    while runs.len() > 1 && index < runs.len() {
        if runs[index].who == Given::Open && runs[index].seconds() < rules.crowd {
            let into = if index == 0 { 1 } else { index - 1 };
            absorb(&mut runs, index, into);
            index = 0;
        } else {
            index += 1;
        }
    }
    runs
}

/// A run that is shorter than `hold` seconds joins the run before it, or the one after it when it is first; the shortest goes first.
fn held(mut runs: Vec<Run>, hold: f64) -> Vec<Run> {
    while runs.len() > 1 {
        let Some((short, _)) = runs
            .iter()
            .enumerate()
            .filter(|(_, run)| run.seconds() < hold)
            .min_by(|a, b| a.1.seconds().total_cmp(&b.1.seconds()))
        else {
            break;
        };
        let into = if short == 0 { 1 } else { short - 1 };
        absorb(&mut runs, short, into);
    }
    runs
}

/// Run `from` taken into run `into` (next to it); runs of the same kind that then meet are one.
fn absorb(runs: &mut Vec<Run>, from: usize, into: usize) {
    let (low, high) = (from.min(into), from.max(into));
    let merged = Run {
        who: runs[into].who,
        first: runs[low].first,
        last: runs[high].last,
    };
    runs.splice(low..=high, [merged]);
    let mut together: Vec<Run> = Vec::new();
    for run in runs.drain(..) {
        match together.last_mut() {
            Some(last) if last.who == run.who => last.last = run.last,
            _ => together.push(run),
        }
    }
    *runs = together;
}

/// Three or more quick turns in a row between the same two people are shown as the two of them, the one who began on top.
fn back_and_forth(beats: Vec<Beat>, runs: &[Run], rules: &settings::Speaker) -> Vec<Beat> {
    let quick = |index: usize| {
        matches!(beats[index].who, Who::One(_)) && runs[index].seconds() < rules.quick_turn
    };
    let person = |index: usize| match beats[index].who {
        Who::One(person) => person,
        _ => usize::MAX,
    };
    let mut made: Vec<Beat> = Vec::new();
    let mut index = 0;
    while index < beats.len() {
        let mut end = index;
        if quick(index) && index + 1 < beats.len() && quick(index + 1) {
            let pair = (person(index), person(index + 1));
            while end + 1 < beats.len()
                && quick(end + 1)
                && person(end + 1) == [pair.0, pair.1][(end + 1 - index) % 2]
            {
                end += 1;
            }
        }
        if end >= index + 2 {
            made.push(Beat {
                start: beats[index].start,
                end: beats[end].end,
                who: Who::Pair(person(index), person(index + 1)),
            });
        } else {
            end = index;
            made.push(beats[index]);
        }
        index = end + 1;
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::settings::Settings;
    use crate::layouts::tracks::Point;

    fn rules() -> settings::Speaker {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .speaker
    }

    /// Someone whose mouth moves by `moved(t)` at each look, five a second over thirty seconds.
    fn person(x: f64, moved: impl Fn(f64) -> f32) -> Person {
        let times: Vec<f64> = (0..150).map(|look| look as f64 * 0.2).collect();
        Person {
            track: times
                .iter()
                .map(|&t| Point {
                    t,
                    x,
                    y: 300.0,
                    width: 200.0,
                    height: 250.0,
                })
                .collect(),
            raw: Vec::new(),
            mouth: times.iter().map(|&t| (t, moved(t))).collect(),
            looks: Vec::new(),
            share: 1.0,
        }
    }

    /// Words of 0.4 s, one every half second, from `from` to `to`, said by `voice(t)`.
    fn words(from: f64, to: f64, voice: impl Fn(f64) -> Option<u32>) -> Vec<Said> {
        let mut at = from;
        let mut said = Vec::new();
        while at + 0.4 <= to {
            said.push(Said {
                start: at,
                end: at + 0.4,
                voice: voice(at),
            });
            at += 0.5;
        }
        said
    }

    /// Who talks at `t`, one of `count` people taking turns of `turn` seconds.
    fn taking_turns(t: f64, turn: f64, count: usize) -> usize {
        (t / turn) as usize % count
    }

    fn ones(found: &[Beat]) -> Vec<usize> {
        found
            .iter()
            .map(|beat| match beat.who {
                Who::One(person) => person,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_mouth_that_moves_while_the_words_are_said_gets_the_picture() {
        let people = [person(400.0, |_| 0.1), person(1300.0, |_| 0.8)];
        let found = beats(&people, &words(0.0, 9.0, |_| None), (0.0, 10.0), &rules());
        assert_eq!(
            found,
            [Beat {
                start: 0.0,
                end: 10.0,
                who: Who::One(1)
            }]
        );
    }

    #[test]
    fn the_picture_follows_the_talk_a_moment_before_the_words_and_holds_a_quick_yeah_back() {
        let left = |t: f64| if t < 5.0 { 0.9 } else { 0.1 };
        let people = [
            person(400.0, left),
            person(1300.0, move |t| {
                if (11.0..11.6).contains(&t) {
                    0.9
                } else if left(t) > 0.5 {
                    0.1
                } else {
                    0.9
                }
            }),
        ];
        let found = beats(&people, &words(0.0, 19.5, |_| None), (0.0, 20.0), &rules());
        assert_eq!(ones(&found), [0, 1]);
        assert_eq!(found[0].end, found[1].start);
        assert!(found[1].start > 4.5 && found[1].start <= 5.0, "{found:?}");
        assert_eq!(found[1].end, 20.0);
    }

    #[test]
    fn a_voice_is_tied_to_the_face_it_moves_and_keeps_the_picture_where_the_lips_are_hidden() {
        // Voice 7 is the person on the right, who is talking all through. Their lips are only seen in the first seconds.
        let people = [
            person(400.0, |_| 0.1),
            person(1300.0, |t| if t < 6.0 { 0.9 } else { 0.1 }),
        ];
        let said = words(0.0, 19.5, |_| Some(7));
        let found = beats(&people, &said, (0.0, 20.0), &rules());
        assert_eq!(ones(&found), [1], "{found:?}");
        // Without the voice there is nothing to go on once the lips are still.
        let without = beats(&people, &words(0.0, 19.5, |_| None), (0.0, 20.0), &rules());
        assert_eq!(without.last().unwrap().who, Who::Everyone);
    }

    #[test]
    fn words_nobody_can_be_given_for_a_while_show_everyone_and_a_moment_of_them_does_not() {
        let people = [
            person(400.0, |t| if t < 8.0 { 0.9 } else { 0.1 }),
            person(1300.0, |t| if t < 8.0 { 0.1 } else { 0.1 }),
        ];
        // From 8 s on both mouths are still: a voice that is not in the picture, or laughter.
        let found = beats(&people, &words(0.0, 19.5, |_| None), (0.0, 20.0), &rules());
        assert_eq!(
            found.iter().map(|beat| beat.who).collect::<Vec<_>>(),
            [Who::One(0), Who::Everyone]
        );
        // Three words nobody was given, in the middle of someone's talk, are part of it.
        let blip = [
            person(400.0, |t| if (8.0..9.0).contains(&t) { 0.1 } else { 0.9 }),
            person(1300.0, |_| 0.1),
        ];
        let found = beats(&blip, &words(0.0, 19.5, |_| None), (0.0, 20.0), &rules());
        assert_eq!(ones(&found), [0]);
    }

    #[test]
    fn quick_turns_between_two_people_show_both_and_slow_ones_do_not() {
        let quick = |t: f64| taking_turns(t, 2.5, 2);
        let people = [
            person(300.0, move |t| if quick(t) == 0 { 0.9 } else { 0.1 }),
            person(900.0, move |t| if quick(t) == 1 { 0.9 } else { 0.1 }),
            person(1500.0, |_| 0.1),
        ];
        let found = beats(&people, &words(0.0, 19.9, |_| None), (0.0, 20.0), &rules());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].who, Who::Pair(0, 1));
        assert_eq!((found[0].start, found[0].end), (0.0, 20.0));
        let slow = |t: f64| taking_turns(t, 6.0, 2);
        let people = [
            person(300.0, move |t| if slow(t) == 0 { 0.9 } else { 0.1 }),
            person(900.0, move |t| if slow(t) == 1 { 0.9 } else { 0.1 }),
        ];
        let found = beats(&people, &words(0.0, 17.5, |_| None), (0.0, 18.0), &rules());
        assert_eq!(ones(&found), [0, 1, 0]);
    }

    #[test]
    fn three_people_taking_quick_turns_is_crosstalk_and_a_big_group_holds_a_speaker_longer() {
        let who = |t: f64| taking_turns(t, 1.5, 3);
        let people = [
            person(300.0, move |t| if who(t) == 0 { 0.9 } else { 0.1 }),
            person(900.0, move |t| if who(t) == 1 { 0.9 } else { 0.1 }),
            person(1500.0, move |t| if who(t) == 2 { 0.9 } else { 0.1 }),
        ];
        let found = beats(&people, &words(0.0, 14.5, |_| None), (0.0, 15.0), &rules());
        assert!(
            found.iter().all(|beat| beat.who == Who::Everyone),
            "{found:?}"
        );
        // In a group a speaker is held for min_shot + 1.5 s: turns of 5 s each get the picture, turns of 3 s are joined to their neighbours.
        let mut group = rules();
        group.group = 2;
        let by = |turn: f64| move |t: f64| taking_turns(t, turn, 2);
        let talk = |turn: f64| {
            let who = by(turn);
            [
                person(300.0, move |t| if who(t) == 0 { 0.9 } else { 0.1 }),
                person(900.0, move |t| if who(t) == 1 { 0.9 } else { 0.1 }),
            ]
        };
        let long = beats(
            &talk(5.0),
            &words(0.0, 19.95, |_| None),
            (0.0, 20.0),
            &group,
        );
        assert_eq!(ones(&long), [0, 1, 0, 1]);
        let short = beats(
            &talk(3.0),
            &words(0.0, 19.95, |_| None),
            (0.0, 20.0),
            &group,
        );
        assert!(
            short.iter().all(|beat| beat.end - beat.start >= 3.0),
            "{short:?}"
        );
    }

    #[test]
    fn with_no_words_the_lips_decide_if_they_clearly_can_and_one_person_is_shown_alone() {
        let people = [person(400.0, |_| 0.1), person(1300.0, |_| 0.8)];
        assert_eq!(
            beats(&people, &[], (0.0, 3.0), &rules())[0].who,
            Who::One(1)
        );
        let still = [person(400.0, |_| 0.0), person(1300.0, |_| 0.0)];
        assert_eq!(
            beats(&still, &[], (0.0, 3.0), &rules())[0].who,
            Who::Everyone
        );
        assert_eq!(
            beats(&people[..1], &[], (0.0, 3.0), &rules())[0].who,
            Who::One(0)
        );
    }
}
