//! "About 3 minutes left" that holds still.
//!
//! An estimate made fresh each time (the time so far, scaled by what is left) wobbles: one slow clip and it reads a minute
//! more, the next quick one and it reads a minute less. A person watching sees 3, 4, 3, 4. So the number shown only goes down
//! as time passes, and goes up only when the estimate is clearly higher and stays there for a while.

use std::time::{Duration, Instant};

/// An estimate must be this many times what is shown to count as clearly higher.
const RISE_FACTOR: f64 = 1.25;
/// ... and stay so for this long before the number shown goes up.
const RISE_AFTER: Duration = Duration::from_secs(15);
/// How much of the newest clip's time goes into the average time a clip takes.
const NEWEST_SHARE: f64 = 0.3;

/// The minutes to show for `seconds` left: 0 (for "less than a minute") under a minute, else the nearest minute.
pub fn minutes_for(seconds: f64) -> u32 {
    if seconds < 60.0 {
        0
    } else {
        (seconds / 60.0).round() as u32
    }
}

/// What is shown for one running step.
#[derive(Debug, Default)]
pub struct Eta {
    /// The step it is for, and the minutes shown for it.
    shown: Option<(usize, u32)>,
    /// Since when the estimate has been clearly higher than what is shown.
    higher_since: Option<Instant>,
}

impl Eta {
    /// The minutes to show for step `step`, which has an estimated `seconds` left at `now`.
    pub fn show(&mut self, step: usize, seconds: f64, now: Instant) -> u32 {
        let target = minutes_for(seconds);
        let shown = match self.shown {
            Some((on, shown)) if on == step => shown,
            _ => {
                self.higher_since = None;
                self.shown = Some((step, target));
                return target;
            }
        };
        let kept = if target <= shown {
            self.higher_since = None;
            target
        } else if seconds >= RISE_FACTOR * (shown as f64 * 60.0).max(60.0) {
            let since = *self.higher_since.get_or_insert(now);
            if now.duration_since(since) >= RISE_AFTER {
                self.higher_since = None;
                target
            } else {
                shown
            }
        } else {
            self.higher_since = None;
            shown
        };
        self.shown = Some((step, kept));
        kept
    }
}

/// How long a clip takes to make, as an average that follows the newest clips most.
#[derive(Debug, Default)]
pub struct Pace(Option<f64>);

impl Pace {
    /// Takes in how many seconds a clip took.
    pub fn add(&mut self, seconds: f64) {
        self.0 = Some(self.0.map_or(seconds, |average| {
            average + NEWEST_SHARE * (seconds - average)
        }));
    }

    /// The seconds a clip usually takes, once one has been made.
    pub fn seconds(&self) -> Option<f64> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn under_a_minute_reads_as_less_than_a_minute_and_the_rest_rounds_to_the_nearest() {
        for (seconds, minutes) in [
            (0.0, 0),
            (59.0, 0),
            (60.0, 1),
            (89.0, 1),
            (90.0, 2),
            (179.0, 3),
            (200.0, 3),
            (211.0, 4),
        ] {
            assert_eq!(minutes_for(seconds), minutes, "{seconds} s");
        }
    }

    #[test]
    fn noise_around_a_boundary_does_not_make_the_number_jump_up_and_down() {
        let (mut eta, start) = (Eta::default(), Instant::now());
        // Each reading is 5 s after the last, and wobbles by a minute either side of 3 (which is counting down all the while).
        let wobble = [
            190.0, 215.0, 175.0, 225.0, 170.0, 230.0, 165.0, 222.0, 160.0, 228.0,
        ];
        let shown: Vec<u32> = wobble
            .iter()
            .enumerate()
            .map(|(turn, left)| eta.show(2, *left, at(start, turn as u64 * 5)))
            .collect();
        assert_eq!(shown[0], 3);
        // Some readings round to 4, but they are never 25% above 3 minutes (225 s) for long: 4 is never shown.
        assert!(shown.iter().all(|minutes| *minutes <= 3), "{shown:?}");
        // The number never went up from one reading to the next.
        assert!(shown.windows(2).all(|pair| pair[1] <= pair[0]), "{shown:?}");
    }

    #[test]
    fn the_number_counts_down_at_once_but_goes_up_only_when_clearly_higher_for_a_while() {
        let (mut eta, start) = (Eta::default(), Instant::now());
        assert_eq!(eta.show(3, 300.0, at(start, 0)), 5);
        assert_eq!(eta.show(3, 240.0, at(start, 5)), 4);
        // Clearly higher (400 s against 4 minutes is more than 25% up), but only for a moment: still 4.
        assert_eq!(eta.show(3, 400.0, at(start, 10)), 4);
        assert_eq!(eta.show(3, 400.0, at(start, 20)), 4);
        // Back down, and the wait to go up starts again.
        assert_eq!(eta.show(3, 230.0, at(start, 22)), 4);
        assert_eq!(eta.show(3, 400.0, at(start, 25)), 4);
        assert_eq!(eta.show(3, 410.0, at(start, 39)), 4);
        // 15 s of being clearly higher: now it goes up.
        assert_eq!(eta.show(3, 420.0, at(start, 40)), 7);
        // And it still counts down.
        assert_eq!(eta.show(3, 100.0, at(start, 45)), 2);
        assert_eq!(eta.show(3, 20.0, at(start, 50)), 0);
        // From "less than a minute" it takes a clear rise (75 s) to read a minute.
        assert_eq!(eta.show(3, 70.0, at(start, 60)), 0);
        assert_eq!(eta.show(3, 90.0, at(start, 70)), 0);
        assert_eq!(eta.show(3, 90.0, at(start, 86)), 2);
    }

    #[test]
    fn another_step_starts_from_its_own_estimate() {
        let (mut eta, start) = (Eta::default(), Instant::now());
        assert_eq!(eta.show(1, 120.0, at(start, 0)), 2);
        assert_eq!(eta.show(2, 600.0, at(start, 1)), 10);
    }

    #[test]
    fn the_time_a_clip_takes_is_an_average_that_leans_to_the_newest() {
        let mut pace = Pace::default();
        assert_eq!(pace.seconds(), None);
        pace.add(10.0);
        assert_eq!(pace.seconds(), Some(10.0));
        pace.add(20.0);
        assert!((pace.seconds().unwrap() - 13.0).abs() < 1e-9);
        // One long clip does not double the estimate.
        pace.add(40.0);
        assert!(pace.seconds().unwrap() < 22.0);
    }
}
