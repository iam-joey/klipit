//! Times as a person types them ("tomorrow 7:30pm", "27 Nov 18:00", "in 3 hours"), understood in the founder's timezone, and shown back in
//! plain words with the exact date and time.

use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Weekday};
use chrono_tz::Tz;
use regex::Regex;

type Result<T> = std::result::Result<T, String>;

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: [(&str, Weekday); 7] = [
    ("mon", Weekday::Mon),
    ("tue", Weekday::Tue),
    ("wed", Weekday::Wed),
    ("thu", Weekday::Thu),
    ("fri", Weekday::Fri),
    ("sat", Weekday::Sat),
    ("sun", Weekday::Sun),
];

const HELP: &str = "Try: tomorrow 7:30pm, today 9 pm, 27 Nov 18:00, in 3 hours.";

fn rule(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("time rule"))
}

fn month_number(name: &str) -> Option<u32> {
    MONTHS.iter().position(|month| name.starts_with(month)).map(|at| at as u32 + 1)
}

/// What the person typed, for the rules below: lower case, plain spaces, no filler words.
fn tidy(text: &str) -> String {
    static FILLER: OnceLock<Regex> = OnceLock::new();
    let lower = text.to_lowercase().replace([',', '@'], " ");
    let lower = rule(&FILLER, r"\b(at|on|the|of|post|schedule|it|please|for|by)\b").replace_all(&lower, " ");
    // 1st, 2nd, 3rd, 27th
    static ORDINAL: OnceLock<Regex> = OnceLock::new();
    let lower = rule(&ORDINAL, r"\b(\d{1,2})(st|nd|rd|th)\b").replace_all(&lower, "$1");
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A relative time: "in 3 hours", "in 45 min", "in an hour", "in half an hour", "in 2 days".
fn relative(text: &str, now: DateTime<Tz>) -> Option<DateTime<Tz>> {
    static RELATIVE: OnceLock<Regex> = OnceLock::new();
    let found = rule(&RELATIVE, r"^in (half an|an|a|\d+(?:\.\d+)?) ?(minutes?|mins?|m|hours?|hrs?|h|days?|d)$").captures(text)?;
    let amount = match &found[1] {
        "half an" => 0.5,
        "an" | "a" => 1.0,
        number => number.parse::<f64>().ok()?,
    };
    let minutes = match found[2].chars().next()? {
        'm' => amount,
        'h' => amount * 60.0,
        _ => amount * 1440.0,
    };
    Some(now + Duration::seconds((minutes * 60.0).round() as i64))
}

/// A date taken out of `text` (the text without it is returned too).
fn take_date(text: &str, now: DateTime<Tz>) -> Result<(Option<NaiveDate>, String)> {
    static ISO: OnceLock<Regex> = OnceLock::new();
    static DAY_MONTH: OnceLock<Regex> = OnceLock::new();
    static MONTH_DAY: OnceLock<Regex> = OnceLock::new();
    static SLASH: OnceLock<Regex> = OnceLock::new();
    let today = now.date_naive();
    let build = |year: Option<i32>, month: u32, day: u32| -> Result<NaiveDate> {
        let wrong = || format!("{day}/{month} is not a date I can read. {HELP}");
        match year {
            Some(year) => NaiveDate::from_ymd_opt(year, month, day).ok_or_else(wrong),
            None => {
                // No year: this year, unless that day has passed (then next year).
                let this = NaiveDate::from_ymd_opt(today.year(), month, day).ok_or_else(wrong)?;
                if this < today {
                    NaiveDate::from_ymd_opt(today.year() + 1, month, day).ok_or_else(wrong)
                } else {
                    Ok(this)
                }
            }
        }
    };
    let year_of = |text: Option<regex::Match>| -> Option<i32> {
        text.and_then(|year| year.as_str().parse::<i32>().ok()).map(|year| if year < 100 { 2000 + year } else { year })
    };
    if let Some(found) = rule(&ISO, r"\b(\d{4})-(\d{1,2})-(\d{1,2})\b").captures(text) {
        let date = build(found[1].parse().ok(), found[2].parse().unwrap_or(0), found[3].parse().unwrap_or(0))?;
        return Ok((Some(date), text.replacen(&found[0], " ", 1)));
    }
    if let Some(found) = rule(&DAY_MONTH, r"\b(\d{1,2}) ?(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*(?: (\d{4}))?\b").captures(text) {
        let month = month_number(&found[2]).unwrap_or(0);
        let date = build(year_of(found.get(3)), month, found[1].parse().unwrap_or(0))?;
        return Ok((Some(date), text.replacen(&found[0], " ", 1)));
    }
    if let Some(found) = rule(&MONTH_DAY, r"\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]* (\d{1,2})\b(?: (\d{4})\b)?").captures(text) {
        let month = month_number(&found[1]).unwrap_or(0);
        let date = build(year_of(found.get(3)), month, found[2].parse().unwrap_or(0))?;
        return Ok((Some(date), text.replacen(&found[0], " ", 1)));
    }
    // Day first, as people write it in India: 27/11, 27-11-2026.
    if let Some(found) = rule(&SLASH, r"\b(\d{1,2})[/-](\d{1,2})(?:[/-](\d{2,4}))?\b").captures(text) {
        let date = build(year_of(found.get(3)), found[2].parse().unwrap_or(0), found[1].parse().unwrap_or(0))?;
        return Ok((Some(date), text.replacen(&found[0], " ", 1)));
    }
    Ok((None, text.to_string()))
}

/// A day word: today, tonight, tomorrow, a day of the week.
fn take_day_word(text: &str, now: DateTime<Tz>) -> (Option<NaiveDate>, String, bool) {
    static WORD: OnceLock<Regex> = OnceLock::new();
    let today = now.date_naive();
    let Some(found) = rule(&WORD, r"\b(day after tomorrow|tomorrow|tmrw|tmr|today|tonight|(?:next )?(?:mon|tue|wed|thu|fri|sat|sun)[a-z]*)\b").captures(text) else {
        return (None, text.to_string(), false);
    };
    let word = found[1].to_string();
    let rest = text.replacen(&found[0], " ", 1);
    let (date, tonight) = match word.as_str() {
        "today" => (today, false),
        "tonight" => (today, true),
        "tomorrow" | "tmrw" | "tmr" => (today + Duration::days(1), false),
        "day after tomorrow" => (today + Duration::days(2), false),
        other => {
            let next = other.starts_with("next ");
            let name = other.trim_start_matches("next ");
            let weekday = DAYS.iter().find(|(short, _)| name.starts_with(short)).map(|(_, day)| *day).unwrap_or(Weekday::Mon);
            let mut ahead = (weekday.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64).rem_euclid(7);
            if next && ahead == 0 {
                ahead = 7;
            }
            (today + Duration::days(ahead), false)
        }
    };
    (Some(date), rest, tonight)
}

/// A clock time: 7:30pm, 7pm, 19:30, noon, midnight, morning, afternoon, evening, night.
fn take_time(text: &str) -> Result<(Option<NaiveTime>, String)> {
    static AMPM: OnceLock<Regex> = OnceLock::new();
    static CLOCK: OnceLock<Regex> = OnceLock::new();
    static WORD: OnceLock<Regex> = OnceLock::new();
    let at = |hour: u32, minute: u32| NaiveTime::from_hms_opt(hour, minute, 0).ok_or_else(|| format!("That is not a time of day. {HELP}"));
    if let Some(found) = rule(&AMPM, r"\b(\d{1,2})(?:[:.](\d{2}))? ?([ap])\.?m\b\.?").captures(text) {
        let (hour, minute): (u32, u32) = (found[1].parse().unwrap_or(99), found.get(2).map_or(0, |m| m.as_str().parse().unwrap_or(99)));
        if !(1..=12).contains(&hour) || minute > 59 {
            return Err(format!("{} is not a time of day. {HELP}", &found[0]));
        }
        let hour = hour % 12 + if &found[3] == "p" { 12 } else { 0 };
        return Ok((Some(at(hour, minute)?), text.replacen(&found[0], " ", 1)));
    }
    if let Some(found) = rule(&CLOCK, r"\b(\d{1,2})[:.](\d{2})\b").captures(text) {
        let (hour, minute): (u32, u32) = (found[1].parse().unwrap_or(99), found[2].parse().unwrap_or(99));
        if hour > 23 || minute > 59 {
            return Err(format!("{} is not a time of day. {HELP}", &found[0]));
        }
        return Ok((Some(at(hour, minute)?), text.replacen(&found[0], " ", 1)));
    }
    if let Some(found) = rule(&WORD, r"\b(noon|midnight|morning|afternoon|evening|night)\b").captures(text) {
        let hour = match &found[1] {
            "noon" => 12,
            "midnight" => 0,
            "morning" => 9,
            "afternoon" => 15,
            "evening" => 18,
            _ => 21,
        };
        return Ok((Some(at(hour, 0)?), text.replacen(&found[0], " ", 1)));
    }
    Ok((None, text.to_string()))
}

/// The moment of `date` and `time` in the zone.
fn moment(zone: Tz, date: NaiveDate, time: NaiveTime) -> Result<DateTime<Tz>> {
    zone.from_local_datetime(&date.and_time(time))
        .earliest()
        .ok_or_else(|| "That time does not exist on that day (the clocks change). Pick another time.".to_string())
}

/// Understands `text` as a time after `now`, or says in plain words what was not understood.
pub fn parse(text: &str, now: DateTime<Tz>) -> Result<DateTime<Tz>> {
    let zone = now.timezone();
    let text = tidy(text);
    if text.is_empty() {
        return Err(format!("Which time? {HELP}"));
    }
    if matches!(text.as_str(), "now" | "immediately" | "asap" | "right now") {
        return Ok(now);
    }
    if let Some(at) = relative(&text, now) {
        return Ok(at);
    }
    let (date, rest) = take_date(&text, now)?;
    let (day_word, rest, tonight) = if date.is_some() { (None, rest, false) } else { take_day_word(&rest, now) };
    let (time, _) = take_time(&rest)?;
    let time = time.or_else(|| tonight.then(|| NaiveTime::from_hms_opt(21, 0, 0)).flatten());
    let today = now.date_naive();
    let at = match (date.or(day_word), time) {
        (Some(date), Some(time)) => moment(zone, date, time)?,
        (None, Some(time)) => {
            // Only a time: the next time it is that.
            let this = moment(zone, today, time)?;
            if this > now {
                this
            } else {
                moment(zone, today + Duration::days(1), time)?
            }
        }
        (Some(_), None) => return Err(format!("Which time of day? For example: \"{text} 7pm\"")),
        (None, None) => return Err(format!("I could not read \"{text}\" as a time. {HELP}")),
    };
    if at < now - Duration::seconds(30) {
        return Err(format!("{} has already passed. Give me a time later than now.", describe(at, now)));
    }
    Ok(at)
}

/// The exact day and time in words: "Fri 27 Nov, 6:00 pm IST", with "today" or "tomorrow" in front when it is.
pub fn describe(at: DateTime<Tz>, now: DateTime<Tz>) -> String {
    let days = (at.date_naive() - now.date_naive()).num_days();
    let when = match days {
        0 => "today, ".to_string(),
        1 => "tomorrow, ".to_string(),
        _ => String::new(),
    };
    let year = if at.year() == now.year() { String::new() } else { format!(" {}", at.year()) };
    format!("{when}{}{year}, {}", at.format("%a %-d %b"), at.format("%-I:%M %p %Z"))
}

/// The buttons offered for a schedule: in 1 hour, today 6 pm, today 9 pm, tomorrow 9 am (a "today" time that has passed is left out).
pub fn quick_choices(now: DateTime<Tz>) -> Vec<(&'static str, DateTime<Tz>)> {
    let zone = now.timezone();
    let today = now.date_naive();
    let at = |date: NaiveDate, hour: u32| NaiveTime::from_hms_opt(hour, 0, 0).and_then(|time| moment(zone, date, time).ok());
    let mut choices = vec![("In 1 hour", now + Duration::hours(1))];
    if let Some(six) = at(today, 18).filter(|six| *six > now + Duration::minutes(5)) {
        choices.push(("Today 6 pm", six));
    }
    if let Some(nine) = at(today, 21).filter(|nine| *nine > now + Duration::minutes(5)) {
        choices.push(("Today 9 pm", nine));
    }
    if let Some(morning) = at(today + Duration::days(1), 9) {
        choices.push(("Tomorrow 9 am", morning));
    }
    choices
}

/// "post all approved every 3 hours [starting tomorrow 9am]": the gap in hours and the start as typed, if it is said.
pub fn parse_spread(text: &str) -> Option<(f64, Option<String>)> {
    static SPREAD: OnceLock<Regex> = OnceLock::new();
    let lower = text.to_lowercase();
    let found = rule(&SPREAD, r"every (\d+(?:\.\d+)?|an|one) ?(?:hours?|hrs?|h)\b(?: ?(?:starting|start|from|beginning)(?: at)? (.+))?").captures(&lower)?;
    let hours = match &found[1] {
        "an" | "one" => 1.0,
        number => number.parse::<f64>().ok()?,
    };
    (hours > 0.0 && hours <= 72.0).then(|| (hours, found.get(2).map(|start| start.as_str().trim().to_string()).filter(|start| !start.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ist() -> DateTime<Tz> {
        // 2026-11-27 15:00 in Kolkata, a Friday.
        let zone: Tz = "Asia/Kolkata".parse().unwrap();
        let base = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap().and_hms_opt(15, 0, 0).unwrap();
        zone.from_local_datetime(&base).unwrap()
    }

    fn show(text: &str) -> String {
        let now = ist();
        match parse(text, now) {
            Ok(at) => at.format("%Y-%m-%d %H:%M %Z").to_string(),
            Err(error) => format!("ERR {error}"),
        }
    }

    #[test]
    fn what_people_type_means_the_time_in_kolkata() {
        assert_eq!(show("tomorrow 7:30pm"), "2026-11-28 19:30 IST");
        assert_eq!(show("27 Nov 18:00"), "2026-11-27 18:00 IST");
        assert_eq!(show("in 3 hours"), "2026-11-27 18:00 IST");
        assert_eq!(show("in an hour"), "2026-11-27 16:00 IST");
        assert_eq!(show("in half an hour"), "2026-11-27 15:30 IST");
        assert_eq!(show("in 45 min"), "2026-11-27 15:45 IST");
        assert_eq!(show("today 9 pm"), "2026-11-27 21:00 IST");
        assert_eq!(show("tonight"), "2026-11-27 21:00 IST");
        assert_eq!(show("tomorrow 9 am"), "2026-11-28 09:00 IST");
        assert_eq!(show("tomorrow morning"), "2026-11-28 09:00 IST");
        assert_eq!(show("at 6pm"), "2026-11-27 18:00 IST");
        // A clock time that has passed today means tomorrow.
        assert_eq!(show("11am"), "2026-11-28 11:00 IST");
        assert_eq!(show("19:45"), "2026-11-27 19:45 IST");
        assert_eq!(show("Saturday 8pm"), "2026-11-28 20:00 IST");
        assert_eq!(show("next friday 10am"), "2026-12-04 10:00 IST");
        assert_eq!(show("28th Nov 7.30 pm"), "2026-11-28 19:30 IST");
        assert_eq!(show("Dec 3 noon"), "2026-12-03 12:00 IST");
        assert_eq!(show("1/12 6pm"), "2026-12-01 18:00 IST");
        assert_eq!(show("2026-12-25 09:00"), "2026-12-25 09:00 IST");
        assert_eq!(show("5 jan 9am"), "2027-01-05 09:00 IST");
        assert_eq!(show("now"), "2026-11-27 15:00 IST");
    }

    #[test]
    fn what_cannot_be_understood_is_said_in_plain_words() {
        assert!(show("whenever").starts_with("ERR I could not read"));
        assert!(show("tomorrow").starts_with("ERR Which time of day"));
        assert!(show("27 Nov 9am").contains("has already passed"), "{}", show("27 Nov 9am"));
        assert!(show("today 1pm").contains("has already passed"));
        assert!(show("31 Feb 9am").starts_with("ERR"));
        assert!(show("25:00").starts_with("ERR"));
        assert!(show("13pm").starts_with("ERR"));
        assert!(show("").starts_with("ERR Which time"));
    }

    #[test]
    fn the_time_is_echoed_back_exactly() {
        let now = ist();
        let at = parse("tomorrow 7:30pm", now).unwrap();
        assert_eq!(describe(at, now), "tomorrow, Sat 28 Nov, 7:30 PM IST");
        let at = parse("today 9pm", now).unwrap();
        assert_eq!(describe(at, now), "today, Fri 27 Nov, 9:00 PM IST");
        let at = parse("Dec 3 noon", now).unwrap();
        assert_eq!(describe(at, now), "Thu 3 Dec, 12:00 PM IST");
    }

    #[test]
    fn the_quick_choices_leave_out_times_that_have_passed() {
        let now = ist();
        let labels: Vec<_> = quick_choices(now).into_iter().map(|(label, _)| label).collect();
        assert_eq!(labels, ["In 1 hour", "Today 6 pm", "Today 9 pm", "Tomorrow 9 am"]);
        let late = now + Duration::hours(5); // 8 pm
        let labels: Vec<_> = quick_choices(late).into_iter().map(|(label, _)| label).collect();
        assert_eq!(labels, ["In 1 hour", "Today 9 pm", "Tomorrow 9 am"]);
    }

    #[test]
    fn a_spacing_request_is_understood() {
        assert_eq!(parse_spread("post all approved every 3 hours"), Some((3.0, None)));
        assert_eq!(parse_spread("Post all approved every 2h starting tomorrow 9am"), Some((2.0, Some("tomorrow 9am".into()))));
        assert_eq!(parse_spread("post everything every hour"), None);
        assert_eq!(parse_spread("hello"), None);
    }
}
