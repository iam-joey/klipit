//! Reads the founder's message: a video link, and the few words they may have added ("gaming", "hindi", "shorts only", "5 clips").

use std::sync::OnceLock;

use regex::Regex;

/// What was understood. A `None` is "not said": the bot picks a sensible default and shows it for the founder to change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Intent {
    pub url: String,
    /// `podcast` or `gaming`.
    pub kind: Option<String>,
    /// `short`, `long` or `both`.
    pub lengths: Option<String>,
    pub count: Option<i64>,
    /// A two-letter language code.
    pub language: Option<String>,
    /// A page named in the message.
    pub page: Option<String>,
}

pub(crate) fn word_in(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        let mut from = 0;
        while let Some(at) = text[from..].find(word) {
            let start = from + at;
            let end = start + word.len();
            let before = text[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            let after = text[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
            if before && after {
                return true;
            }
            from = end;
        }
        false
    })
}

/// The first video link in `text`.
pub fn find_link(text: &str) -> Option<String> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let link = LINK.get_or_init(|| Regex::new(r#"https?://[^\s<>"']+"#).expect("link rule"));
    link.find(text).map(|found| found.as_str().trim_end_matches([')', ',', '.', '!', '?']).to_string())
}

/// Reads a message that has a link in it. `pages` are the names of the pages that can be posted to.
pub fn read(text: &str, pages: &[String]) -> Option<Intent> {
    let url = find_link(text)?;
    let words = text.replace(&url, " ").to_lowercase();
    let mut intent = Intent { url: url.clone(), ..Intent::default() };
    let host = url.to_lowercase();
    if word_in(&words, &["gaming", "gameplay", "game", "stream", "twitch"]) {
        intent.kind = Some("gaming".into());
    } else if word_in(&words, &["podcast", "interview", "talk", "conversation"]) {
        intent.kind = Some("podcast".into());
    } else if host.contains("twitch.tv") {
        intent.kind = Some("gaming".into());
    }
    let short = word_in(&words, &["short", "shorts"]);
    let long = word_in(&words, &["long", "longs", "longer"]);
    intent.lengths = match (short, long) {
        (true, false) => Some("short".into()),
        (false, true) => Some("long".into()),
        (true, true) => Some("both".into()),
        _ => word_in(&words, &["both"]).then(|| "both".into()),
    };
    static COUNT: OnceLock<Regex> = OnceLock::new();
    let count = COUNT.get_or_init(|| Regex::new(r"\b(\d{1,2})\s*(?:clips?|reels?|videos?|shorts?)\b").expect("count rule"));
    intent.count = count.captures(&words).and_then(|found| found[1].parse().ok()).filter(|count| (1..=30).contains(count));
    if word_in(&words, &["hindi", "hinglish"]) {
        intent.language = Some("hi".into());
    } else if word_in(&words, &["english"]) {
        intent.language = Some("en".into());
    }
    intent.page = pages.iter().find(|page| word_in(&words, &[page.to_lowercase().as_str()])).cloned();
    Some(intent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_with_a_few_words() {
        let pages = vec!["Podcast Page".to_string(), "Gamer".to_string()];
        let intent = read("gaming https://www.youtube.com/watch?v=abc123 shorts only 5 clips hindi", &pages).unwrap();
        assert_eq!(intent.url, "https://www.youtube.com/watch?v=abc123");
        assert_eq!(intent.kind.as_deref(), Some("gaming"));
        assert_eq!(intent.lengths.as_deref(), Some("short"));
        assert_eq!(intent.count, Some(5));
        assert_eq!(intent.language.as_deref(), Some("hi"));
        assert_eq!(intent.page, None);
    }

    #[test]
    fn a_bare_link_asks_for_nothing_it_was_not_told() {
        let intent = read("https://youtu.be/xyz", &[]).unwrap();
        assert_eq!(intent, Intent { url: "https://youtu.be/xyz".into(), ..Intent::default() });
        assert_eq!(read("https://www.twitch.tv/videos/123", &[]).unwrap().kind.as_deref(), Some("gaming"));
        assert!(read("hello there", &[]).is_none());
    }

    #[test]
    fn a_page_can_be_named_and_a_link_may_end_a_sentence() {
        let pages = vec!["Gamer".to_string()];
        let intent = read("post this (https://youtu.be/xyz) on gamer please.", &pages).unwrap();
        assert_eq!(intent.url, "https://youtu.be/xyz");
        assert_eq!(intent.page.as_deref(), Some("Gamer"));
        let intent = read("podcast https://youtu.be/xyz long", &pages).unwrap();
        assert_eq!((intent.kind.as_deref(), intent.lengths.as_deref()), (Some("podcast"), Some("long")));
        // "gamer" is not the word "game".
        let intent = read("https://youtu.be/xyz the gamerz", &[]).unwrap();
        assert_eq!(intent.kind, None);
    }
}
