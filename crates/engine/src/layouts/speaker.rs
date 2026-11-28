//! Who is talking: in a shot with two or more faces, the mouth that moves while
//! the words are said belongs to the speaker.
//!
//! This is the least proven part of the layouts. Each word is given to the person
//! whose mouth moved clearly the most while it was said; a word with no clear
//! winner is left open. Open words join their neighbours, a turn that lasts only
//! a moment joins the one before it, and when too few of the words could be given
//! to anyone, nobody is picked and the picture is shown whole instead.

use super::settings;
use super::tracks::Person;

/// A stretch of a shot in which one person talks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    /// The position of the person in the shot, left to right.
    pub person: usize,
}

/// A spoken word: when it starts and ends.
pub type Spoken = (f64, f64);

/// Who talks when over `from` to `to`, or `None` when it cannot be told.
/// The turns follow each other without a gap and cover the whole stretch.
pub fn turns(
    people: &[Person],
    words: &[Spoken],
    (from, to): (f64, f64),
    rules: &settings::Speaker,
) -> Option<Vec<Turn>> {
    if people.len() < 2 || words.is_empty() {
        return None;
    }
    // Each word goes to the person whose mouth moved most, if they clearly moved most.
    let given: Vec<Option<usize>> = words
        .iter()
        .map(|&(start, end)| clear_winner(people, start, end, rules))
        .collect();
    let (sure, total): (f64, f64) =
        words
            .iter()
            .zip(&given)
            .fold((0.0, 0.0), |(sure, total), (&(start, end), who)| {
                let length = (end - start).max(0.01);
                (
                    sure + if who.is_some() { length } else { 0.0 },
                    total + length,
                )
            });
    if sure / total < rules.least_sure {
        return None;
    }
    // A word nobody could be given to belongs with the word before it, and the first ones with the first person found.
    let mut current = given.iter().flatten().next().copied()?;
    let who: Vec<usize> = given
        .iter()
        .map(|word| {
            current = word.unwrap_or(current);
            current
        })
        .collect();
    let mut runs: Vec<(usize, usize, usize)> = Vec::new(); // person, first word, last word
    for (index, &person) in who.iter().enumerate() {
        match runs.last_mut() {
            Some(run) if run.0 == person => run.2 = index,
            _ => runs.push((person, index, index)),
        }
    }
    // A turn that lasts only a moment (a "yeah") joins the one before it, or after it when it is first.
    let mut index = 0;
    while runs.len() > 1 && index < runs.len() {
        let seconds = words[runs[index].2].1 - words[runs[index].1].0;
        if seconds < rules.min_turn {
            let into = if index == 0 { 1 } else { index - 1 };
            let (low, high) = (index.min(into), index.max(into));
            let person = runs[into].0;
            let merged = (person, runs[low].1, runs[high].2);
            runs.splice(low..=high, [merged]);
            // The turn that took it may now sit next to another turn of the same person.
            let mut together: Vec<(usize, usize, usize)> = Vec::new();
            for run in runs.drain(..) {
                match together.last_mut() {
                    Some(last) if last.0 == run.0 => last.2 = run.2,
                    _ => together.push(run),
                }
            }
            runs = together;
            index = 0;
        } else {
            index += 1;
        }
    }
    // The picture moves a moment before the first word of a turn, but never back into the turn before.
    let mut found = Vec::new();
    for (position, &(person, first, _)) in runs.iter().enumerate() {
        let start = if position == 0 {
            from
        } else {
            let before = words[runs[position - 1].2].1;
            (words[first].0 - rules.lead)
                .max((before + words[first].0) / 2.0)
                .min(words[first].0)
        };
        found.push(Turn {
            start,
            end: to,
            person,
        });
    }
    for position in 0..found.len().saturating_sub(1) {
        found[position].end = found[position + 1].start;
    }
    Some(found)
}

fn clear_winner(
    people: &[Person],
    start: f64,
    end: f64,
    rules: &settings::Speaker,
) -> Option<usize> {
    // A little either side, since the looks come only five times a second.
    let moved: Vec<f64> = people
        .iter()
        .map(|person| person.mouth_between(start - 0.1, end + 0.1).unwrap_or(0.0))
        .collect();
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
    (strongest >= rules.least_motion && strongest >= rules.ratio * next).then_some(best)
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

    /// Someone whose mouth moves by `moved(t)` at each look, five a second over ten seconds.
    fn person(x: f64, moved: impl Fn(f64) -> f32) -> Person {
        let times: Vec<f64> = (0..50).map(|look| look as f64 * 0.2).collect();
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

    /// Words of 0.4 s, one every half second, from `from` to `to`.
    fn words(from: f64, to: f64) -> Vec<Spoken> {
        let mut at = from;
        let mut said = Vec::new();
        while at + 0.4 <= to {
            said.push((at, at + 0.4));
            at += 0.5;
        }
        said
    }

    #[test]
    fn the_mouth_that_moves_while_the_words_are_said_is_the_speaker() {
        let people = [person(500.0, |_| 0.1), person(1300.0, |_| 0.8)];
        let found = turns(&people, &words(0.0, 9.0), (0.0, 10.0), &rules()).unwrap();
        assert_eq!(
            found,
            [Turn {
                start: 0.0,
                end: 10.0,
                person: 1
            }]
        );
    }

    #[test]
    fn the_picture_follows_the_talk_from_one_person_to_the_other_a_moment_before_the_words() {
        let left = |t: f64| if t < 5.0 { 0.9 } else { 0.1 };
        let people = [
            person(500.0, left),
            person(1300.0, move |t| if left(t) > 0.5 { 0.1 } else { 0.9 }),
        ];
        let found = turns(&people, &words(0.0, 9.5), (0.0, 10.0), &rules()).unwrap();
        assert_eq!(
            found.iter().map(|turn| turn.person).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(found[0].start, 0.0);
        assert_eq!(found[0].end, found[1].start);
        assert!(found[1].start > 4.5 && found[1].start <= 5.0, "{found:?}");
        assert_eq!(found[1].end, 10.0);
    }

    #[test]
    fn a_yeah_from_the_other_person_does_not_take_the_picture() {
        let people = [
            person(500.0, |t| if (4.0..4.5).contains(&t) { 0.1 } else { 0.9 }),
            person(1300.0, |t| if (4.0..4.5).contains(&t) { 0.9 } else { 0.1 }),
        ];
        let found = turns(&people, &words(0.0, 9.5), (0.0, 10.0), &rules()).unwrap();
        assert_eq!(
            found,
            [Turn {
                start: 0.0,
                end: 10.0,
                person: 0
            }]
        );
    }

    #[test]
    fn when_nobody_clearly_moves_more_it_is_not_sure_and_neither_when_there_is_nothing_to_go_on() {
        let people = [person(500.0, |_| 0.5), person(1300.0, |_| 0.55)];
        assert_eq!(
            turns(&people, &words(0.0, 9.0), (0.0, 10.0), &rules()),
            None
        );
        let still = [person(500.0, |_| 0.0), person(1300.0, |_| 0.0)];
        assert_eq!(turns(&still, &words(0.0, 9.0), (0.0, 10.0), &rules()), None);
        assert_eq!(turns(&people, &[], (0.0, 10.0), &rules()), None);
        assert_eq!(
            turns(&people[..1], &words(0.0, 9.0), (0.0, 10.0), &rules()),
            None
        );
    }
}
