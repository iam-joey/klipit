//! The small tools every kind of moment is cut from: a signal that goes up and down over time becomes the stretches where it was high.

/// A stretch of time where a signal stayed high.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    pub start: f64,
    pub end: f64,
    /// The highest the signal got in it.
    pub peak: f32,
}

/// How a signal is cut into runs.
#[derive(Debug, Clone, Copy)]
pub struct Cut {
    /// A run starts when the signal reaches this...
    pub enter: f32,
    /// ...and goes on while it stays at this or above, which is lower, so that a signal that dips a little is not cut in two.
    pub leave: f32,
    /// A run shorter than this many seconds is dropped.
    pub shortest: f64,
    /// Runs closer than this many seconds are one.
    pub join: f64,
}

/// The runs of `values`, one for each time in `times` (in order, `step` seconds apart where nothing is missing). A value stands
/// for the half step either side of its time. A hole of more than two steps in the times ends a run: nothing was seen there.
pub fn runs(times: &[f64], values: &[f32], step: f64, cut: &Cut) -> Vec<Run> {
    let mut found: Vec<Run> = Vec::new();
    let mut open: Option<(usize, usize, f32)> = None; // first, last, peak
    let close = |open: &mut Option<(usize, usize, f32)>, found: &mut Vec<Run>| {
        if let Some((first, last, peak)) = open.take() {
            found.push(Run {
                start: times[first] - step / 2.0,
                end: times[last] + step / 2.0,
                peak,
            });
        }
    };
    for (at, (&time, &value)) in times.iter().zip(values).enumerate() {
        if open.is_some_and(|(_, last, _)| time - times[last] > 2.0 * step) {
            close(&mut open, &mut found);
        }
        match &mut open {
            Some((_, last, peak)) if value >= cut.leave => {
                *last = at;
                *peak = peak.max(value);
            }
            Some(_) => close(&mut open, &mut found),
            None if value >= cut.enter => open = Some((at, at, value)),
            None => {}
        }
    }
    close(&mut open, &mut found);
    let mut joined: Vec<Run> = Vec::new();
    for run in found {
        match joined.last_mut() {
            Some(last) if run.start - last.end <= cut.join => {
                last.end = run.end;
                last.peak = last.peak.max(run.peak);
            }
            _ => joined.push(run),
        }
    }
    joined.retain(|run| run.end - run.start >= cut.shortest - 1e-9);
    joined
}

/// Each value replaced by the middle one of the `radius` values either side of it and itself.
pub fn smooth(values: &[f32], radius: usize) -> Vec<f32> {
    (0..values.len())
        .map(|at| {
            let mut near =
                values[at.saturating_sub(radius)..(at + radius + 1).min(values.len())].to_vec();
            middle(&mut near)
        })
        .collect()
}

/// The middle value; 0 when there are none.
pub fn middle(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let half = values.len() / 2;
    *values.select_nth_unstable_by(half, f32::total_cmp).1
}

/// What is usual for the values: their middle, and how much they usually vary from it (the typical distance, scaled to match a
/// standard deviation), but never less than `least_spread`, so that values that hardly ever change do not make every flicker
/// a big event.
pub fn usual(values: &[f32], least_spread: f32) -> (f32, f32) {
    let middle_value = middle(&mut values.to_vec());
    let spread = middle(
        &mut values
            .iter()
            .map(|value| (value - middle_value).abs())
            .collect::<Vec<_>>(),
    );
    (middle_value, (spread * 1.4826).max(least_spread))
}

/// `value` brought to 0 at `from` and 1 at `full`, and held there.
pub fn scaled(value: f32, from: f32, full: f32) -> f32 {
    ((value - from) / (full - from)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUT: Cut = Cut {
        enter: 0.6,
        leave: 0.3,
        shortest: 0.4,
        join: 0.25,
    };

    fn times(count: usize) -> Vec<f64> {
        (0..count).map(|at| at as f64 * 0.2).collect()
    }

    #[test]
    fn a_run_starts_high_and_holds_while_the_signal_stays_above_the_lower_level() {
        let values = [0.0, 0.2, 0.7, 0.5, 0.35, 0.2, 0.0];
        let found = runs(&times(7), &values, 0.2, &CUT);
        assert_eq!(found.len(), 1);
        // Looks 2 to 4, each standing for 0.2 seconds around its time.
        assert!((found[0].start - 0.3).abs() < 1e-9 && (found[0].end - 0.9).abs() < 1e-9);
        assert_eq!(found[0].peak, 0.7);
    }

    #[test]
    fn a_signal_that_never_gets_high_enough_or_lasts_too_short_makes_no_run() {
        assert!(runs(&times(5), &[0.0, 0.5, 0.5, 0.5, 0.0], 0.2, &CUT).is_empty());
        assert!(runs(&times(5), &[0.0, 0.0, 0.9, 0.0, 0.0], 0.2, &CUT).is_empty());
    }

    #[test]
    fn runs_close_together_are_joined_and_far_apart_are_not() {
        let near = [0.9, 0.9, 0.0, 0.9, 0.9, 0.0, 0.0, 0.0, 0.0, 0.9, 0.9];
        let found = runs(&times(11), &near, 0.2, &CUT);
        assert_eq!(found.len(), 2);
        assert!((found[0].start + 0.1).abs() < 1e-9 && (found[0].end - 0.9).abs() < 1e-9);
    }

    #[test]
    fn a_hole_in_the_looks_ends_a_run_even_when_the_signal_is_still_high() {
        let at = [0.0, 0.2, 0.4, 5.0, 5.2, 5.4];
        let found = runs(&at, &[0.9; 6], 0.2, &Cut { join: 0.0, ..CUT });
        assert_eq!(found.len(), 2);
        assert!((found[0].end - 0.5).abs() < 1e-9 && (found[1].start - 4.9).abs() < 1e-9);
    }

    #[test]
    fn smoothing_takes_out_a_single_spike_and_keeps_a_step() {
        assert_eq!(
            smooth(&[1.0, 1.0, 9.0, 1.0, 1.0], 1),
            [1.0, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(
            smooth(&[1.0, 1.0, 5.0, 5.0, 5.0], 1),
            [1.0, 1.0, 5.0, 5.0, 5.0]
        );
    }

    #[test]
    fn what_is_usual_is_the_middle_and_the_typical_distance_from_it() {
        let (middle, spread) = usual(&[1.0, 2.0, 3.0, 4.0, 5.0, 3.0, 3.0], 0.01);
        assert_eq!(middle, 3.0);
        assert!((spread - 1.4826).abs() < 1e-4);
        // Values that never change do not get a spread that makes a flicker a big event.
        assert_eq!(usual(&[1.0, 1.0, 1.0, 1.1], 0.5), (1.0, 0.5));
    }

    #[test]
    fn scaling_holds_at_both_ends() {
        assert_eq!(
            (
                scaled(1.0, 2.0, 6.0),
                scaled(4.0, 2.0, 6.0),
                scaled(9.0, 2.0, 6.0)
            ),
            (0.0, 0.5, 1.0)
        );
    }
}
