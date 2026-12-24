//! A person's own subtitles (a `.srt` or `.vtt` file) read as the words of a video, instead of listening to it.
//!
//! A subtitle file says what is shown from when to when, not when each word is said, so the words of a cue share the time of the cue,
//! each as long as its letters are of all the cue's letters. Everything after this treats them as the words of a transcript.
//!
//! Files in the wild are untidy, and a file that cannot be used is refused with what is wrong in plain words: a byte order mark, Windows line ends, cues
//! of several lines, a number line before a cue or none, missing blank lines, `<i>` and `{\an8}` marks, cues out of order or overlapping (the earlier one
//! is cut short where the next begins), and the rolling captions of a video site (a line repeated from the cue before) are all read.

use anyhow::Result;

use super::{letters, longest_word, ms, Word};
use crate::clock::clock;
use crate::problem::{Code, Problem};

/// The largest file read: subtitles for a day of talk are well under a megabyte.
const LARGEST: usize = 20 * 1024 * 1024;
/// The video's length, and by how much the subtitles may run over it before they are taken for another cut: a share of it, and some seconds.
const OVERRUN_SHARE: f64 = 0.05;
const OVERRUN_SECONDS: f64 = 10.0;
/// Subtitles that start later than this, or stop earlier than this before the video does, are said not to cover it: a share of it, and at least this many seconds.
const GAP_SHARE: f64 = 0.15;
const GAP_SECONDS: f64 = 30.0;
/// A file with invalid UTF-8 in it is UTF-8 with a few damaged bytes, not Latin-1, when it has this many letters above 127 that are fine for each damaged one.
const DAMAGED_BYTES_PER_LETTER: usize = 10;
/// A line is bad when it has "-->" but not two times; more than this share of cues bad is a file that is not subtitles.
const MOST_BAD: f64 = 0.5;

/// One thing shown from `start` to `end` (seconds from the start of the video).
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    /// Its lines, with the marks taken out.
    pub lines: Vec<String>,
}

impl Cue {
    fn text(&self) -> String {
        self.lines.join(" ")
    }
}

fn refused(what: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, what)
        .fix("Pick a .srt or .vtt subtitle file made for this video, or leave the subtitles out and let Clipkit listen instead.")
        .into()
}

/// The text of the file: UTF-8 (with or without its byte order mark), UTF-16 with its mark, or else Latin-1 (the old Windows way of writing English and
/// most European languages), which every byte can be read as. A UTF-8 file with a few damaged bytes (a Hindi one that was cut or copied badly) is still
/// UTF-8: the damaged bytes are lost, and the rest is not turned into Latin-1 nonsense. It is told from a Latin-1 file by its other letters: in Latin-1
/// almost every byte above 127 is invalid UTF-8, in a damaged UTF-8 file almost none is.
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], big: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| {
                if big {
                    u16::from_be_bytes([pair[0], pair[1]])
                } else {
                    u16::from_le_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, false);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, true);
    }
    let text = String::from_utf8_lossy(bytes);
    let lost = text.matches('\u{FFFD}').count();
    let kept = text
        .chars()
        .filter(|c| !c.is_ascii() && *c != '\u{FFFD}')
        .count();
    if lost == 0 || kept >= lost * DAMAGED_BYTES_PER_LETTER {
        text.into_owned()
    } else {
        bytes.iter().map(|&byte| char::from(byte)).collect()
    }
}

/// "00:01:02,500", "1:02.5", "02:03" as seconds; `None` for anything else.
fn time_of(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    // Hours, minutes and seconds count up by sixty; a comma may stand for the decimal point (SubRip), and nothing but digits is a number (no signs, no "inf").
    parts.iter().try_fold(0.0, |sum, part| {
        let number = part.replace(',', ".");
        number
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.')
            .then(|| number.parse::<f64>().ok())
            .flatten()
            .map(|n| sum * 60.0 + n)
    })
}

/// The two times of a line like `00:00:01,000 --> 00:00:03,500 align:start`: `None` when the line has no arrow, `Some(None)` when it has one but not two times.
fn timing(line: &str) -> Option<Option<(f64, f64)>> {
    let (left, right) = line.split_once("-->")?;
    let start = time_of(left);
    // Settings follow the end time in a WebVTT file: only the first word after the arrow is the time.
    let end = right.split_whitespace().next().and_then(time_of);
    Some(start.zip(end))
}

/// Whether the line is only a number, which is how a cue is numbered.
fn is_number(line: &str) -> bool {
    !line.trim().is_empty() && line.trim().chars().all(|c| c.is_ascii_digit())
}

/// The text of a line without the marks round it: `<i>`, `<c.yellow>`, `<00:00:01.000>`, `{\an8}`, and the Mac's and Windows' invisible marks; with the
/// entities a file may have (`&amp;`) written as what they are.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        // `<` starts a mark only when a tag or a time follows it and it is closed soon; "a < b" is text.
        if c == '<'
            && chars
                .get(at + 1)
                .is_some_and(|next| next.is_ascii_alphanumeric() || *next == '/')
        {
            if let Some(close) = chars[at..].iter().take(80).position(|&other| other == '>') {
                if !chars[at + 1..at + close].contains(&'<') {
                    at += close + 1;
                    continue;
                }
            }
        }
        if c == '{' && chars.get(at + 1) == Some(&'\\') {
            if let Some(close) = chars[at..].iter().take(80).position(|&other| other == '}') {
                at += close + 1;
                continue;
            }
        }
        if c == '&' {
            if let Some(close) = chars[at..].iter().take(8).position(|&other| other == ';') {
                let name: String = chars[at + 1..at + close].iter().collect();
                let decoded = match name.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" | "#39" => Some('\''),
                    "nbsp" => Some(' '),
                    "lrm" | "rlm" => Some('\u{200B}'),
                    _ => None,
                };
                if let Some(decoded) = decoded {
                    out.push(decoded);
                    at += close + 1;
                    continue;
                }
            }
        }
        out.push(c);
        at += 1;
    }
    // What is not said: the invisible marks, music notes, and the dash or ">>" that starts a line when someone else begins to speak.
    let cleaned: String = out.chars().filter(|c| !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{FEFF}' | '♪' | '♫')).collect();
    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = trimmed.trim_start_matches(">>").trim_start();
    let trimmed = trimmed.strip_prefix("- ").unwrap_or(trimmed);
    without_labels(trimmed)
}

/// A line without the labels of sounds that are not speech: `[Music]`, `[applause]`, `(laughs)` alone on a line.
fn without_labels(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        match rest[open..].find(']') {
            Some(close) if close <= 40 => {
                text.push_str(&rest[..open]);
                rest = &rest[open + close + 1..];
            }
            _ => break,
        }
    }
    text.push_str(rest);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let whole_label = |open: char, close: char| {
        text.starts_with(open) && text.ends_with(close) && text.matches(open).count() == 1
    };
    if whole_label('(', ')') {
        return String::new();
    }
    text
}

/// The cues of a subtitle file (SubRip or WebVTT, told by what is in it, not by its name), in the order they are shown, each cut short where
/// the next begins. A file that cannot be used is a plain problem saying what is wrong.
pub fn parse(bytes: &[u8]) -> Result<Vec<Cue>> {
    if bytes.is_empty() {
        return Err(refused("The subtitle file is empty."));
    }
    if bytes.len() > LARGEST {
        return Err(refused("The subtitle file is far too big to be subtitles (over 20 MB). It may be another kind of file."));
    }
    let text = decode(bytes);
    if text.chars().filter(|c| *c == '\0').count() > 4 {
        return Err(refused(
            "This does not look like a subtitle file: it is not text.",
        ));
    }
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    let mut cues: Vec<Cue> = Vec::new();
    let mut current: Option<Cue> = None;
    let mut bad: Vec<usize> = Vec::new();
    // A note, style or region block of a WebVTT file runs to the next blank line and is not a cue.
    let mut skipping = false;
    for (at, raw) in lines.iter().enumerate() {
        let line = *raw;
        if skipping {
            if line.trim().is_empty() {
                skipping = false;
            }
            continue;
        }
        if let Some(times) = timing(line) {
            cues.extend(current.take());
            match times {
                Some((start, end)) => {
                    current = Some(Cue {
                        start,
                        end,
                        lines: Vec::new(),
                    })
                }
                None => bad.push(at + 1),
            }
            continue;
        }
        if line.trim().is_empty() {
            cues.extend(current.take());
            continue;
        }
        match current.as_mut() {
            Some(cue) => {
                // A number on its own just before a time is the next cue's number (a file with no blank line between cues).
                let next_is_time = lines.get(at + 1).is_some_and(|next| timing(next).is_some());
                if is_number(line) && next_is_time {
                    cues.extend(current.take());
                } else {
                    let said = clean(line);
                    if !said.is_empty() {
                        cue.lines.push(said);
                    }
                }
            }
            None => {
                let head = line.trim();
                if head.starts_with("NOTE")
                    || head.starts_with("STYLE")
                    || head.starts_with("REGION")
                {
                    skipping = true;
                }
            }
        }
    }
    cues.extend(current.take());
    if cues.is_empty() {
        return Err(match bad.first() {
            Some(line) => refused(format!("The subtitle file could not be read: the times on line {line} are not like \"00:00:01,000 --> 00:00:03,000\".")),
            None => refused("This does not look like a subtitle file: it has no lines like \"00:00:01,000 --> 00:00:03,000\" that say when words are shown."),
        });
    }
    if bad.len() as f64 > cues.len() as f64 * MOST_BAD {
        return Err(refused(format!("The subtitle file is badly damaged: {} of its {} lines of times could not be read (the first is line {}).", bad.len(), bad.len() + cues.len(), bad[0])));
    }
    let said: Vec<Cue> = cues
        .into_iter()
        .filter(|cue| !cue.lines.is_empty())
        .collect();
    if said.is_empty() {
        return Err(refused("The subtitle file has times but no words in it."));
    }
    Ok(tidy(said))
}

/// The cues in the order they are shown, with a repeated line of a rolling caption taken out, an end that is not after its start given a length, and an
/// overlap with the next cue cut off the earlier one (or, for cues that start together, the later one moved to follow).
fn tidy(mut cues: Vec<Cue>) -> Vec<Cue> {
    for cue in &mut cues {
        if cue.start < 0.0 {
            cue.start = 0.0;
        }
        if cue.end <= cue.start {
            cue.end = cue.start
                + longest_word(&cue.text()) * cue.text().split_whitespace().count().max(1) as f64;
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
    let mut tidy: Vec<Cue> = Vec::with_capacity(cues.len());
    for mut cue in cues {
        if let Some(previous) = tidy.last_mut().filter(|previous| cue.start < previous.end) {
            // A rolling caption shows the last line of the cue before as the first line of the next.
            if cue.lines.first() == previous.lines.last() {
                cue.lines.remove(0);
            }
            if cue.lines.is_empty() {
                previous.end = previous.end.max(cue.end);
                continue;
            }
            if cue.start > previous.start {
                previous.end = cue.start;
            } else {
                // Shown together: said one after the other.
                let length = cue.end - cue.start;
                cue.start = previous.end;
                cue.end = cue.start + length;
            }
        }
        tidy.push(cue);
    }
    tidy
}

/// The words of the cues, in order: each cue's words share its time by their letters.
pub fn words(cues: &[Cue]) -> Vec<Word> {
    let mut words = Vec::new();
    for cue in cues {
        let spoken: Vec<&str> = cue
            .lines
            .iter()
            .flat_map(|line| line.split_whitespace())
            .collect();
        let weight = |word: &str| letters(word).max(1) as f64;
        let total: f64 = spoken.iter().map(|word| weight(word)).sum();
        let mut so_far = 0.0;
        let mut began = cue.start;
        for word in spoken {
            so_far += weight(word);
            let end = ms(cue.start + (cue.end - cue.start) * so_far / total);
            words.push(Word {
                text: word.to_string(),
                start: ms(began),
                end,
                confidence: 1.0,
            });
            began = end;
        }
    }
    words
}

/// How the subtitles lie against a video of `duration` seconds. Subtitles that run well past the end of the video are for another cut of it, and words
/// that do not line up with the sound would make clips that are wrong, so they are refused. Subtitles that start late or stop early are used, and the
/// answer says (in plain words) which part of the video has none. `None` when they cover it.
pub fn fit(cues: &[Cue], duration: f64) -> Result<Option<String>> {
    let Some(first) = cues.first() else {
        return Ok(None);
    };
    if duration <= 0.0 {
        return Ok(None);
    }
    let (starts, stops) = (
        first.start,
        cues.iter().map(|cue| cue.end).fold(0.0, f64::max),
    );
    if stops > duration * (1.0 + OVERRUN_SHARE) + OVERRUN_SECONDS {
        return Err(Problem::new(
            Code::BadInput,
            format!("These subtitles do not fit this video: they go on until {} but the video is only {} long. They are probably for a longer cut of it, so the words would not line up with what is said and the clips would be wrong.", clock(stops), clock(duration)),
        )
        .fix("Use the subtitles that were made for this exact video, or leave the subtitles out and let Clipkit listen instead.")
        .into());
    }
    let gap = (duration * GAP_SHARE).max(GAP_SECONDS);
    let mut notes = Vec::new();
    if starts > gap {
        notes.push(format!("The subtitles start at {}, so the first {} of the video has no words and no clip will come from it.", clock(starts), clock(starts)));
    }
    if duration - stops > gap {
        notes.push(format!("The subtitles stop at {} but the video goes on until {}, so the last {} has no words and no clip will come from it.", clock(stops), clock(duration), clock(duration - stops)));
    }
    Ok((!notes.is_empty()).then(|| notes.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(cue: &Cue) -> String {
        cue.lines.join(" / ")
    }

    #[test]
    fn reads_srt_with_a_byte_order_mark_windows_line_ends_numbers_and_several_lines() {
        let file = "\u{FEFF}1\r\n00:00:01,000 --> 00:00:03,500\r\nHello there,\r\nmy friend.\r\n\r\n2\r\n00:00:04,000 --> 00:00:05,000\r\nSecond.\r\n";
        let cues = parse(file.as_bytes()).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(
            (cues[0].start, cues[0].end, lines(&cues[0]).as_str()),
            (1.0, 3.5, "Hello there, / my friend.")
        );
        assert_eq!((cues[1].start, cues[1].end), (4.0, 5.0));
    }

    #[test]
    fn reads_webvtt_with_notes_styles_identifiers_settings_and_short_times() {
        let file = "WEBVTT - made by a tool\n\nNOTE this is a note\nover two lines\n\nSTYLE\n::cue { color: red }\n\nintro\n00:01.000 --> 00:02.500 align:start position:10%\n<v Ann>Hello <c.yellow>world</c>\n\n00:00:03.000 --> 00:00:04.000\n<00:00:03.100>Bye<00:00:03.500> now\n";
        let cues = parse(file.as_bytes()).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(
            (cues[0].start, cues[0].end, lines(&cues[0]).as_str()),
            (1.0, 2.5, "Hello world")
        );
        assert_eq!((cues[1].start, lines(&cues[1]).as_str()), (3.0, "Bye now"));
    }

    #[test]
    fn strips_marks_decodes_entities_and_leaves_out_what_is_not_said() {
        let file = "1\n00:00:01,000 --> 00:00:04,000\n<i>Tom &amp; Jerry</i> {\\an8}said a < b\n[Music]\n- ♪ la la ♪\n(applause)\n\n2\n00:00:05,000 --> 00:00:06,000\n[Applause]\n";
        let cues = parse(file.as_bytes()).unwrap();
        // The cue with only a sound label has no words and is left out.
        assert_eq!(cues.len(), 1);
        assert_eq!(lines(&cues[0]), "Tom & Jerry said a < b / la la");
    }

    #[test]
    fn cues_without_blank_lines_or_numbers_are_still_cues_and_out_of_order_ones_are_sorted() {
        let file = "00:00:05,000 --> 00:00:06,000\nlater\n3\n00:00:01,000 --> 00:00:02,000\nearlier\n00:00:03,000 --> 00:00:04,000\nmiddle\n";
        let cues = parse(file.as_bytes()).unwrap();
        assert_eq!(
            cues.iter().map(lines).collect::<Vec<_>>(),
            ["earlier", "middle", "later"]
        );
    }

    #[test]
    fn overlapping_cues_cut_the_earlier_short_and_cues_shown_together_are_said_one_after_the_other()
    {
        let file = "1\n00:00:01,000 --> 00:00:05,000\nfirst cue\n\n2\n00:00:03,000 --> 00:00:06,000\nsecond cue\n\n3\n00:00:03,000 --> 00:00:04,000\nthird cue\n";
        let cues = parse(file.as_bytes()).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (1.0, 3.0));
        assert_eq!(cues[1].start, 3.0);
        assert!(
            cues[2].start >= cues[1].end && cues[2].end > cues[2].start,
            "{cues:?}"
        );
        let said = words(&cues);
        assert!(
            said.windows(2).all(|pair| pair[1].start >= pair[0].start),
            "words never go back"
        );
    }

    #[test]
    fn a_rolling_caption_does_not_say_its_repeated_line_twice() {
        let file = "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nso the first thing\n\n00:00:02.000 --> 00:00:05.000\nso the first thing\nI tell every founder\n";
        let cues = parse(file.as_bytes()).unwrap();
        let said: Vec<String> = words(&cues).into_iter().map(|word| word.text).collect();
        assert_eq!(said.join(" "), "so the first thing I tell every founder");
    }

    #[test]
    fn a_cue_whose_end_is_not_after_its_start_is_given_a_length() {
        let cues = parse(b"1\n00:00:02,000 --> 00:00:02,000\nhello there\n").unwrap();
        assert!(cues[0].end > cues[0].start + 0.5, "{cues:?}");
    }

    #[test]
    fn words_share_the_cues_time_by_their_letters_and_each_ends_where_the_next_begins() {
        let cues = parse(b"1\n00:00:10,000 --> 00:00:14,000\nI am unbelievably happy\n").unwrap();
        let said = words(&cues);
        let read: Vec<(&str, f64, f64)> = said
            .iter()
            .map(|w| (w.text.as_str(), w.start, w.end))
            .collect();
        // Letters 1, 2, 12, 5 of 20.
        assert_eq!(read[0], ("I", 10.0, 10.2));
        assert_eq!(read[1], ("am", 10.2, 10.6));
        assert_eq!(read[3].2, 14.0);
        assert!(
            (read[2].2 - read[2].1) > 2.0 * (read[1].2 - read[1].1),
            "a long word gets a longer time: {read:?}"
        );
        assert!(read.windows(2).all(|pair| pair[0].2 == pair[1].1));
        assert!(said
            .iter()
            .all(|word| word.confidence == 1.0 && !word.doubtful()));
    }

    #[test]
    fn utf16_and_latin1_files_are_read() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\ncaf\u{e9} time\n";
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(lines(&parse(&utf16).unwrap()[0]), "café time");
        let latin1: Vec<u8> = text.chars().map(|c| c as u8).collect();
        assert_eq!(lines(&parse(&latin1).unwrap()[0]), "café time");
    }

    #[test]
    fn a_utf8_file_with_a_damaged_byte_is_still_utf8_and_a_latin1_file_is_still_latin1() {
        // A Hindi file with one bad byte in the middle of a line keeps its Devanagari (the damaged byte is lost), and is not turned into Latin-1.
        let mut hindi = "1\n00:00:01,000 --> 00:00:03,000\nमैं बहुत खुश हूँ और आज बहुत अच्छा दिन है\n"
            .as_bytes()
            .to_vec();
        let at = hindi.len() - 20;
        hindi[at] = 0xFF;
        let said = words(&parse(&hindi).unwrap());
        assert!(
            said.iter()
                .filter(|word| super::super::hindi::has_devanagari(&word.text))
                .count()
                >= 8,
            "{said:?}"
        );
        assert!(
            said.iter()
                .all(|word| !word.text.contains('Ã') && !word.text.contains('à')),
            "no Latin-1 nonsense: {said:?}"
        );
        // A Latin-1 file with several accents has no valid letters above 127 at all.
        let latin1: Vec<u8> =
            "1\n00:00:01,000 --> 00:00:02,000\nSeñor Müller dit « bonjour » à l'été\n"
                .chars()
                .map(|c| c as u8)
                .collect();
        assert_eq!(
            lines(&parse(&latin1).unwrap()[0]),
            "Señor Müller dit « bonjour » à l'été"
        );
    }

    #[test]
    fn a_file_that_cannot_be_used_is_refused_with_what_is_wrong() {
        let message = |bytes: &[u8]| Problem::of(&parse(bytes).unwrap_err()).message;
        assert!(message(b"").contains("empty"));
        assert!(message(b"just some words\nand more words\n").contains("no lines like"));
        assert!(message(b"1\n00:00:01 --> soon\nhello\n").contains("line 2"));
        assert!(message(b"1\n00:00:01,000 --> 00:00:02,000\n\n").contains("no words"));
        assert!(message(&[0u8; 100]).contains("not text"));
        let broken = "1\n00:00:01,000 --> 00:00:02,000\nok\n\n2\nxx --> yy\nbad\n\n3\nxx --> yy\nbad\n\n4\nxx --> yy\nbad\n";
        let problem = Problem::of(&parse(broken.as_bytes()).unwrap_err());
        assert!(
            problem.message.contains("badly damaged") && problem.message.contains("3 of its 4"),
            "{}",
            problem.message
        );
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.fix.unwrap().contains("subtitle file"));
        // A few damaged lines among good ones are skipped.
        let mostly = "1\n00:00:01,000 --> 00:00:02,000\nok\n\n2\n00:00:03,000 --> 00:00:04,000\nstill ok\n\n3\nxx --> yy\nbad\n";
        assert_eq!(parse(mostly.as_bytes()).unwrap().len(), 2);
    }

    #[test]
    fn the_subtitles_are_checked_against_the_length_of_the_video() {
        let cues = |from: f64, to: f64| {
            vec![
                Cue {
                    start: from,
                    end: from + 2.0,
                    lines: vec!["a".into()],
                },
                Cue {
                    start: to - 2.0,
                    end: to,
                    lines: vec!["b".into()],
                },
            ]
        };
        // They cover it, with a little to spare at either end.
        assert_eq!(fit(&cues(1.0, 595.0), 600.0).unwrap(), None);
        assert_eq!(fit(&cues(1.0, 620.0), 600.0).unwrap(), None);
        // They go on far past the end: another cut. Refused, in plain words.
        let problem = Problem::of(&fit(&cues(1.0, 900.0), 600.0).unwrap_err());
        assert!(
            problem.message.contains("15:00")
                && problem.message.contains("10:00")
                && problem.message.contains("longer cut"),
            "{}",
            problem.message
        );
        // They stop early or start late: used, and the part with no words is said.
        let early = fit(&cues(1.0, 200.0), 600.0).unwrap().unwrap();
        assert!(
            early.contains("stop at 3:20")
                && early.contains("until 10:00")
                && early.contains("last 6:40"),
            "{early}"
        );
        let late = fit(&cues(300.0, 600.0), 600.0).unwrap().unwrap();
        assert!(late.contains("start at 5:00"), "{late}");
        // A video of unknown length is not judged.
        assert_eq!(fit(&cues(1.0, 5000.0), 0.0).unwrap(), None);
        // Short videos have room: ten seconds over or thirty seconds short is nothing.
        assert_eq!(fit(&cues(1.0, 45.0), 40.0).unwrap(), None);
        assert_eq!(fit(&cues(1.0, 40.0), 60.0).unwrap(), None);
    }

    #[test]
    fn times_are_read_in_every_form_a_file_writes_them() {
        for (text, seconds) in [
            ("00:00:01,000", 1.0),
            ("01:02:03.5", 3723.5),
            ("1:02", 62.0),
            ("00:01.250", 1.25),
            ("0:0:7", 7.0),
            (" 00:00:02,5 ", 2.5),
        ] {
            assert_eq!(time_of(text), Some(seconds), "{text}");
        }
        for text in [
            "",
            "12",
            "a:b",
            "00:00:01,x",
            "1:2:3:4",
            "-1:00",
            "1:inf",
            "1:2.3.4",
            "1::2",
            ":30",
        ] {
            assert_eq!(time_of(text), None, "{text}");
        }
    }
}
