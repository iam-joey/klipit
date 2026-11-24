//! Reading the captions a video site made itself (YouTube's "json3" format).

use anyhow::{Context, Result};
use serde_json::Value;

use super::{letters, longest_word, ms, Word};

/// The words in a captions file, in order. Each word ends where the next one
/// begins, or sooner if that would make it longer than it could take to say.
pub fn parse_json3(json: &str) -> Result<Vec<Word>> {
    let value: Value = serde_json::from_str(json).context("the captions file is not JSON")?;
    let mut words: Vec<Word> = Vec::new();
    for event in value["events"].as_array().into_iter().flatten() {
        let begins = event["tStartMs"].as_f64().unwrap_or(0.0);
        for piece in event["segs"].as_array().into_iter().flatten() {
            let text = piece["utf8"].as_str().unwrap_or_default().trim();
            // Line breaks, speaker marks (">>") and labels such as [Music] are not words.
            if letters(text) == 0 || text.starts_with('[') {
                continue;
            }
            let start = (begins + piece["tOffsetMs"].as_f64().unwrap_or(0.0)) / 1000.0;
            if let Some(previous) = words.last_mut() {
                previous.end = ms(previous.end.min(start).max(previous.start));
            }
            words.push(Word {
                text: text.to_string(),
                start: ms(start),
                end: ms(start + longest_word(text)),
                // The site does not say how sure it was of each word.
                confidence: 1.0,
            });
        }
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_word_timed_captions() {
        let json = r#"{"events":[
            {"tStartMs":0,"dDurationMs":5000,"segs":[{"utf8":"[Music]"}]},
            {"tStartMs":2780,"dDurationMs":4000,"segs":[
                {"utf8":"you've","acAsrConf":0},{"utf8":" >>","tOffsetMs":300},{"utf8":" said","tOffsetMs":480,"acAsrConf":0},{"utf8":" in","tOffsetMs":760}]},
            {"tStartMs":3900,"aAppend":1,"segs":[{"utf8":"\n"}]},
            {"tStartMs":6460,"segs":[{"utf8":"your"}]}]}"#;
        let words = parse_json3(json).unwrap();
        let read: Vec<(&str, f64, f64)> = words
            .iter()
            .map(|word| (word.text.as_str(), word.start, word.end))
            .collect();
        // "in" is followed by a pause, so it ends after the longest a two-letter word can take.
        assert_eq!(
            read,
            [
                ("you've", 2.78, 3.26),
                ("said", 3.26, 3.54),
                ("in", 3.54, 3.96),
                ("your", 6.46, 7.0)
            ]
        );
        assert!(words.iter().all(|word| !word.doubtful()));
    }

    #[test]
    fn a_file_with_no_captions_gives_no_words() {
        assert!(parse_json3(r#"{"events":[]}"#).unwrap().is_empty());
        assert!(parse_json3("WEBVTT").is_err());
    }
}
