//! Who is talking when, from the layouts' own speaker finder ([`crate::layouts::speaker`]): in a shot with several people, the
//! one whose mouth moves with the words.

use super::series::scaled;
use super::settings::Alone;
use crate::layouts::settings::Speaker;
use crate::layouts::speaker::{self, Spoken};
use crate::layouts::tracks::Person;

/// One person's stretch of talk.
#[derive(Debug, Clone, PartialEq)]
pub struct Talk {
    pub start: f64,
    pub end: f64,
    /// The position of the person in the shot, left to right.
    pub person: usize,
    /// How sure it is, from 0 to 1.
    pub strength: f32,
}

/// Who talks over `from` to `to` of a shot: the turns the speaker finder makes of the words `said`, or the one person there
/// is for the whole stretch if their mouth moves (a shot of someone listening is not them talking). Nothing when it cannot be
/// told or there is nobody.
pub fn turns(
    people: &[Person],
    said: &[Spoken],
    (from, to): (f64, f64),
    rules: &Speaker,
    alone: &Alone,
) -> Vec<Talk> {
    match people.len() {
        0 => Vec::new(),
        1 => {
            let moving = people[0].mouth_between(from, to).unwrap_or(0.0) as f32;
            let strength = scaled(moving, alone.from, alone.full);
            if strength < alone.least {
                return Vec::new();
            }
            vec![Talk {
                start: from,
                end: to,
                person: 0,
                strength,
            }]
        }
        count => speaker::turns(people, said, (from, to), rules)
            .unwrap_or_default()
            .into_iter()
            .map(|turn| Talk {
                start: turn.start,
                end: turn.end,
                person: turn.person,
                strength: dominance(people, turn.person, (turn.start, turn.end), count),
            })
            .collect(),
    }
}

/// How much of the mouth movement over a stretch is the person's: 0 when the movement is shared equally, 1 when it is all theirs.
fn dominance(people: &[Person], person: usize, (start, end): (f64, f64), count: usize) -> f32 {
    let moved: Vec<f64> = people
        .iter()
        .map(|other| other.mouth_between(start, end).unwrap_or(0.0))
        .collect();
    let total: f64 = moved.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let equal = 1.0 / count as f64;
    (((moved[person] / total - equal) / (1.0 - equal)).clamp(0.0, 1.0)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::blend::Blend;
    use crate::layouts::look::Look;
    use crate::layouts::settings::Settings;
    use crate::layouts::tracks::Point;

    fn person(x: f64, moved: f32) -> Person {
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
            mouth: times.iter().map(|&t| (t, moved)).collect(),
            looks: Vec::<(Point, Look, Option<Blend>)>::new(),
            share: 1.0,
        }
    }

    fn alone() -> Alone {
        crate::moments::clip::settings::Settings::load(
            &std::env::temp_dir().join("clipkit-test-no-settings-here"),
        )
        .unwrap()
        .alone
    }

    fn words() -> Vec<Spoken> {
        (0..18)
            .map(|at| (at as f64 * 0.5, at as f64 * 0.5 + 0.4))
            .collect()
    }

    fn rules() -> Speaker {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .speaker
    }

    #[test]
    fn one_person_in_the_shot_talks_the_whole_time_if_their_mouth_moves_and_nobody_means_nothing() {
        let found = turns(
            &[person(500.0, 0.4)],
            &words(),
            (0.0, 10.0),
            &rules(),
            &alone(),
        );
        assert_eq!(
            found,
            [Talk {
                start: 0.0,
                end: 10.0,
                person: 0,
                strength: 1.0
            }]
        );
        assert!(turns(&[], &words(), (0.0, 10.0), &rules(), &alone()).is_empty());
        // Someone whose mouth is still is listening.
        assert!(turns(
            &[person(500.0, 0.08)],
            &words(),
            (0.0, 10.0),
            &rules(),
            &alone()
        )
        .is_empty());
    }

    #[test]
    fn with_two_people_the_one_whose_mouth_moves_talks_and_the_strength_says_how_clearly() {
        let found = turns(
            &[person(500.0, 0.1), person(1300.0, 0.8)],
            &words(),
            (0.0, 10.0),
            &rules(),
            &alone(),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].person, 1);
        assert!(
            found[0].strength > 0.6 && found[0].strength < 1.0,
            "{found:?}"
        );
        // When it cannot be told, nothing is said.
        assert!(turns(
            &[person(500.0, 0.5), person(1300.0, 0.55)],
            &words(),
            (0.0, 10.0),
            &rules(),
            &alone()
        )
        .is_empty());
    }
}
