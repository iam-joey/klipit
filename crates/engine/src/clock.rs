//! Seconds as a clock for people: `0:12`, `1:05`, and from an hour up `1:02:05`.

/// `m:ss` to the nearest second, and `h:mm:ss` from an hour up.
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    match (whole / 3600, whole / 60 % 60, whole % 60) {
        (0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (hours, minutes, seconds) => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn minutes_and_seconds_under_an_hour_and_hours_from_an_hour_up() {
        assert_eq!(
            [0.0, 12.4, 61.6, 3599.4, 3600.0, 3725.0, -4.0].map(clock),
            ["0:00", "0:12", "1:02", "59:59", "1:00:00", "1:02:05", "0:00"]
        );
    }
}
