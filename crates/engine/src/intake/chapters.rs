//! Chapters a creator typed into the description of a video ("05:03 - Why Tigers Are Gentlemen") when the site did not turn them into
//! chapters itself.

use super::Chapter;

/// The fewest timestamps that make a list of chapters: one or two in a description are links to a moment, not a table of contents.
const FEWEST: usize = 3;
/// The longest a chapter's title is kept.
const TITLE_MOST: usize = 200;

/// The chapters listed in `description`, one on each line that starts with a timestamp, in order. Empty when there are fewer than
/// three that rise from one to the next, or when a timestamp is past the end of the video (`duration`, in seconds; 0 when not known).
pub fn from_description(description: &str, duration: f64) -> Vec<Chapter> {
    let mut starts: Vec<(f64, String)> = Vec::new();
    for line in description.lines() {
        let Some((start, title)) = timestamped(line) else {
            continue;
        };
        if starts.last().is_some_and(|(last, _)| start <= *last) {
            // A list that goes back is not a table of contents (a part of it was quoted twice, or the times are of something else).
            return Vec::new();
        }
        starts.push((start, title));
    }
    if starts.len() < FEWEST
        || (duration > 0.0 && starts.iter().any(|(start, _)| *start >= duration))
    {
        return Vec::new();
    }
    let ends: Vec<f64> = starts
        .iter()
        .skip(1)
        .map(|(start, _)| *start)
        .chain(std::iter::once(duration.max(starts[starts.len() - 1].0)))
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .map(|((start, title), end)| Chapter { start, end, title })
        .collect()
}

/// The time and the title of a line that starts with a time: "05:03 - Title", "(1:02:03) Title", "- 5:03 Title".
fn timestamped(line: &str) -> Option<(f64, String)> {
    let line = line.trim_start_matches(|letter: char| {
        letter.is_whitespace() || "-–—•*►▶→>[(".contains(letter)
    });
    let clock: String = line
        .chars()
        .take_while(|letter| letter.is_ascii_digit() || *letter == ':')
        .collect();
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|part| part.is_empty() || part.len() > 2)
    {
        return None;
    }
    let numbers: Vec<f64> = parts
        .iter()
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    if numbers[1..].iter().any(|number| *number >= 60.0) {
        return None;
    }
    let start = numbers
        .iter()
        .fold(0.0, |total, number| total * 60.0 + number);
    let title: String = line[clock.len()..]
        .trim_start_matches(|letter: char| letter.is_whitespace() || "-–—:|)]•.".contains(letter))
        .trim()
        .chars()
        .take(TITLE_MOST)
        .collect();
    (!title.is_empty()).then_some((start, title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_timestamps_in_the_description_is_read_as_chapters() {
        let description = "Tigers!\n\n00:00 - Intro\n05:03 - Why Tigers Are Gentlemen\n08:14 – Tiger vs Lion: Who Wins?\n1:02:03 Last words\n\nFollow us: x.com";
        let chapters = from_description(description, 4000.0);
        let seen: Vec<(f64, f64, &str)> = chapters
            .iter()
            .map(|c| (c.start, c.end, c.title.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (0.0, 303.0, "Intro"),
                (303.0, 494.0, "Why Tigers Are Gentlemen"),
                (494.0, 3723.0, "Tiger vs Lion: Who Wins?"),
                (3723.0, 4000.0, "Last words"),
            ]
        );
    }

    #[test]
    fn a_description_without_a_table_of_contents_gives_none() {
        // Times inside sentences, one or two links, times that go back, times past the end, and no titles are not chapters.
        assert!(from_description("At 5:03 he says it.\nSee 10:00 for more.", 1000.0).is_empty());
        assert!(from_description("00:00 Intro\n05:00 Middle", 1000.0).is_empty());
        assert!(
            from_description("00:00 Intro\n05:00 Middle\n03:00 Back\n09:00 End", 1000.0).is_empty()
        );
        assert!(from_description("00:00 Intro\n05:00 Middle\n99:00 End", 1000.0).is_empty());
        assert!(from_description("00:00\n05:00\n09:00", 1000.0).is_empty());
        assert!(from_description("", 1000.0).is_empty());
    }
}
