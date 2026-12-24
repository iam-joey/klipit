//! Names and subjects for a speech model to listen for, taken from what the site says about the video.
//!
//! A speech model writes a name it has not met the way it sounds ("Jensen" as "Jensin", "Sushant Sareen" as "Sushant Sarin").
//! The title, the channel, the chapters and the description of a video hold the names of the guest, the host, the show and
//! the places and people talked about, spelled right. [`from_info`] picks those out as a short list that a service that
//! takes "key terms" (Deepgram's nova-3) is told about, and the proofreading of the words uses them too.
//!
//! The list is kept small and safe: only runs of capitalised words (names, places, shows), only ones that are not common
//! words of a title ("How", "Why", "Returns"), a single capitalised word only when it comes more than once, and nothing
//! from the lines of a description that are links, sponsors or "follow me on". A video that is a file on this Mac has
//! only a file name for a title, so it gets none.

use std::collections::HashMap;

use crate::intake::{Kind, VideoInfo};

/// The most terms given to the speech model.
pub const MOST_TERMS: usize = 24;
/// The most words a term has: names are two or three words, anything longer is a phrase of a title.
const LONGEST_TERM: usize = 3;
/// Only this much of the description is read: the first lines say what the video is about.
const DESCRIPTION_READ: usize = 2500;

/// Words that start or end a run of capitalised words, or split it, because they are only capitalised in a title: question
/// words, small words, and the words titles are made of. Hindi ones are Roman, as Hinglish titles are typed. Lower case.
const COMMON: &[&str] = &[
    "a",
    "an",
    "the",
    "and",
    "or",
    "but",
    "of",
    "in",
    "on",
    "at",
    "to",
    "for",
    "from",
    "with",
    "without",
    "by",
    "as",
    "into",
    "about",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "do",
    "does",
    "did",
    "can",
    "could",
    "will",
    "would",
    "should",
    "may",
    "might",
    "must",
    "how",
    "why",
    "what",
    "when",
    "where",
    "who",
    "whom",
    "which",
    "whose",
    "this",
    "that",
    "these",
    "those",
    "it",
    "its",
    "i",
    "we",
    "you",
    "he",
    "she",
    "they",
    "my",
    "our",
    "your",
    "his",
    "her",
    "their",
    "not",
    "no",
    "yes",
    "all",
    "any",
    "more",
    "most",
    "very",
    "too",
    "so",
    "than",
    "then",
    "just",
    "only",
    "also",
    "vs",
    "ft",
    "feat",
    "x",
    "ep",
    "episode",
    "part",
    "new",
    "old",
    "best",
    "top",
    "real",
    "full",
    "final",
    "first",
    "last",
    "next",
    "every",
    "one",
    "two",
    "three",
    "watch",
    "returns",
    "return",
    "back",
    "update",
    "live",
    "official",
    "podcast",
    "show",
    "interview",
    "talk",
    "story",
    "stories",
    "truth",
    "secret",
    "secrets",
    "untold",
    "ultimate",
    "complete",
    "guide",
    "explained",
    "reveals",
    "revealed",
    "says",
    "said",
    "now",
    "today",
    "here",
    "there",
    "get",
    "got",
    "make",
    "out",
    "up",
    "down",
    "off",
    "over",
    "under",
    "after",
    "before",
    "between",
    "against",
    "through",
    "during",
    "across",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "help",
    "took",
    "take",
    "changed",
    "change",
    "lose",
    "lost",
    "working",
    "made",
    "know",
    "need",
    "want",
    "like",
    "love",
    "life",
    "time",
    "world",
    "people",
    "way",
    "things",
    "thing",
    "man",
    "woman",
    "sir",
    "madam",
    "ji",
    "mr",
    "mrs",
    "ms",
    "dr",
    "intro",
    "introduction",
    "conclusion",
    "message",
    "thoughts",
    "question",
    "questions",
    "subscribe",
    "follow",
    "check",
    "download",
    "click",
    "share",
    "link",
    "mail",
    "email",
    "website",
    "instagram",
    "youtube",
    "facebook",
    "twitter",
    "spotify",
    "episode",
    "overall",
    "in",
    "if",
    "we",
    "let",
    "lets",
    "us",
    "me",
    "ka",
    "ki",
    "ke",
    "ko",
    "se",
    "mein",
    "main",
    "par",
    "aur",
    "ya",
    "kya",
    "kyun",
    "kaise",
    "kaun",
    "kab",
    "kahan",
    "hai",
    "hain",
    "tha",
    "thi",
    "the",
    "hum",
    "tum",
    "aap",
    "yeh",
    "woh",
    "ye",
    "wo",
    "ek",
    "bhi",
    "toh",
    "nahi",
    "ab",
    "jab",
    "phir",
];

/// A description's line that starts with one of these is boilerplate (links, sponsors, calls to follow), not about the video.
const BOILERPLATE: &[&str] = &[
    "download",
    "check out",
    "check ",
    "follow",
    "share your",
    "mail",
    "email",
    "subscribe",
    "click",
    "for all",
    "for any",
    "in case",
    "link",
    "website",
    "instagram",
    "youtube",
    "facebook",
    "twitter",
    "x:",
    "business",
    "sponsor",
    "use code",
    "get ",
    "visit",
    "join",
    "watch ",
    "stream ",
    "listen on",
    "available on",
    "buy ",
    "order ",
    "shop ",
];

/// The terms of the video, most useful first: names, places and subjects spelled as the site spells them. Empty for a file on
/// this Mac, whose "title" is only its file name.
///
/// A title and the chapters are written in Title Case, where every word has a capital and a run of capitalised words says nothing
/// ("Four Wars Shaking"); a name is told there by coming in two places of the page (the guest is in the title and a chapter, the
/// place in two chapters). The description is written in sentences, where a capitalised word in the middle of one is a name.
pub fn from_info(info: &VideoInfo) -> Vec<String> {
    if info.kind != Kind::Link {
        return Vec::new();
    }
    // How many places of the page have each phrase, by lower-case key, with its spelling and where it was first met.
    let mut found: HashMap<String, Met> = HashMap::new();
    let mut order = 0usize;
    let mut meet = |phrase: Vec<String>, places: usize| {
        order += 1;
        let spelling = phrase.join(" ");
        let met = found.entry(spelling.to_lowercase()).or_insert_with(|| Met {
            spelling,
            places: 0,
            order,
        });
        met.places += places;
    };
    // A place with Title Case: each phrase of one to three words in it counts once for the place.
    let titled = |text: &str, meet: &mut dyn FnMut(Vec<String>, usize)| {
        let mut seen: Vec<String> = Vec::new();
        for stretch in stretches(text, false) {
            for from in 0..stretch.len() {
                for to in from + 1..=stretch.len().min(from + LONGEST_TERM) {
                    let phrase = stretch[from..to].to_vec();
                    if seen.contains(&phrase.join(" ").to_lowercase()) {
                        continue;
                    }
                    seen.push(phrase.join(" ").to_lowercase());
                    meet(phrase, 1);
                }
            }
        }
    };
    titled(&info.title, &mut meet);
    for chapter in &info.chapters {
        titled(&chapter.title, &mut meet);
    }
    // The channel is a name as it stands.
    if let Some(channel) = &info.channel {
        for stretch in stretches(channel, false) {
            if stretch.len() <= LONGEST_TERM {
                meet(stretch, NAME);
            }
        }
    }
    if let Some(description) = &info.description {
        let read: String = description.chars().take(DESCRIPTION_READ).collect();
        for line in read.lines() {
            let lower = line.trim().to_lowercase();
            if lower.is_empty()
                || line.contains("://")
                || line.contains('@')
                || BOILERPLATE.iter().any(|start| lower.starts_with(start))
                || lower
                    .chars()
                    .next()
                    .is_some_and(|first| first.is_ascii_digit())
            {
                continue;
            }
            for stretch in stretches(line, true) {
                // A name of two or three capitalised words in a sentence is a name; a single one counts as one place.
                let places = if stretch.len() >= 2 { NAME } else { 1 };
                if stretch.len() <= LONGEST_TERM {
                    meet(stretch, places);
                }
            }
        }
    }
    let mut kept: Vec<Met> = found
        .into_values()
        .filter(|met| met.places >= NAME)
        .collect();
    kept.sort_by(|a, b| {
        let weight = |met: &Met| met.places * 4 + met.spelling.split_whitespace().count();
        weight(b).cmp(&weight(a)).then(a.order.cmp(&b.order))
    });
    // A phrase that is only part of a longer one that comes as often ("Sareen" in "Sushant Sareen") is not given on its own.
    let all: Vec<(String, usize)> = kept
        .iter()
        .map(|met| (met.spelling.to_lowercase(), met.places))
        .collect();
    let words = |text: &str| {
        text.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    kept.retain(|met| {
        let mine = words(&met.spelling.to_lowercase());
        !all.iter().any(|(other, places)| {
            let other = words(other);
            other.len() > mine.len()
                && *places >= met.places
                && other
                    .windows(mine.len())
                    .any(|part| part == mine.as_slice())
        })
    });
    kept.into_iter()
        .take(MOST_TERMS)
        .map(|met| met.spelling)
        .collect()
}

/// How many places a phrase must be in to be a term: two, or a name written in a sentence.
const NAME: usize = 2;

/// A phrase as it was met in the video's text.
struct Met {
    spelling: String,
    places: usize,
    order: usize,
}

/// The stretches of capitalised words in `text` (names, places, shows), ended by a common word of a title ("How", "Ki", "Show") or
/// by a punctuation mark. In `prose` (text written in sentences) a word that only
/// starts a sentence is not a capitalised word, unless another follows it.
fn stretches(text: &str, prose: bool) -> Vec<Vec<String>> {
    let mut found: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let flush = |current: &mut Vec<String>, found: &mut Vec<Vec<String>>| {
        if !current.is_empty() {
            found.push(std::mem::take(current));
        }
    };
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut sentence_start = true;
    for (at, token) in tokens.iter().enumerate() {
        // Letters, with an inner apostrophe or hyphen kept; the possessive "'s" is not part of a name.
        let stripped = token.trim_matches(|letter: char| !letter.is_alphanumeric());
        let word = stripped
            .strip_suffix("'s")
            .or_else(|| stripped.strip_suffix("’s"))
            .unwrap_or(stripped);
        let name_like = word.chars().count() >= 2
            && word.chars().next().is_some_and(char::is_uppercase)
            && word.chars().all(|letter| letter.is_alphabetic() || matches!(letter, '\'' | '’' | '-'))
            // An all-capitals word of a shouting title is not a name; a short one ("BLA", "TRS") is an acronym.
            && !(word.chars().count() > 5 && word.chars().all(char::is_uppercase));
        let followed_by_name = tokens.get(at + 1).is_some_and(|next| {
            let next = next.trim_matches(|letter: char| !letter.is_alphanumeric());
            next.chars().next().is_some_and(char::is_uppercase) && !is_common(next)
        });
        let counts =
            name_like && !is_common(word) && !(prose && sentence_start && !followed_by_name);
        if counts {
            current.push(word.to_string());
        } else {
            flush(&mut current, &mut found);
        }
        // A mark that ends a phrase ends the stretch: "Jauhar, Art, Jains" are three.
        if token.ends_with([',', ';', ':', '.', '!', '?', '|', '–', '—', ')', '('])
            || token
                .chars()
                .last()
                .is_some_and(|last| !last.is_alphanumeric() && !matches!(last, '\'' | '’' | '-'))
        {
            flush(&mut current, &mut found);
        }
        sentence_start = token.ends_with(['.', '!', '?', '।']);
    }
    flush(&mut current, &mut found);
    found
}

fn is_common(word: &str) -> bool {
    let lower = word.to_lowercase();
    COMMON.contains(&lower.as_str())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::intake::Chapter;

    pub(crate) fn link(
        title: &str,
        channel: &str,
        chapters: &[&str],
        description: &str,
    ) -> VideoInfo {
        VideoInfo {
            key: "youtube-x".into(),
            kind: Kind::Link,
            origin: "https://youtu.be/x".into(),
            title: title.into(),
            channel: (!channel.is_empty()).then(|| channel.into()),
            duration: 3600.0,
            width: 1280,
            height: 720,
            fps: 25.0,
            chapters: chapters
                .iter()
                .enumerate()
                .map(|(at, title)| Chapter {
                    start: at as f64 * 60.0,
                    end: at as f64 * 60.0 + 60.0,
                    title: (*title).into(),
                })
                .collect(),
            has_captions: false,
            language: None,
            description: (!description.is_empty()).then(|| description.into()),
        }
    }

    fn lower(terms: &[String]) -> Vec<String> {
        terms.iter().map(|term| term.to_lowercase()).collect()
    }

    #[test]
    fn the_guest_the_host_and_the_places_talked_about_are_found_in_a_podcast_page() {
        let info = link(
            "IND-PAK Geopolitics Update - Baloch Army, Iran War & USA ft. Sushant Sareen On TRS",
            "Ranveer Allahbadia",
            &["How Asim Munir Took Control", "Is Balochistan Already Independent?", "Asim Munir's Iran Visit", "Working With Ajit Doval"],
            "Download my meditation and wellness app, Swa:aha.\nhttps://app.level.game/?c=zSbmYn\n\nIn this episode of The Ranveer Show, We sit down with Sushant Sareen, a geopolitical analyst, about Operation Sindoor and Balochistan. He worked with Ajit Doval.\n\n00:00 – Sushant Sareen On TRS",
        );
        let terms = lower(&from_info(&info));
        for wanted in [
            "sushant sareen",
            "ranveer allahbadia",
            "asim munir",
            "balochistan",
            "operation sindoor",
            "ajit doval",
        ] {
            assert!(terms.contains(&wanted.to_string()), "{wanted} in {terms:?}");
        }
        // Title words, questions and the boilerplate of the description are not names.
        for unwanted in [
            "how",
            "is",
            "download",
            "working",
            "swa",
            "update",
            "geopolitics update",
            "in",
            "we",
            "four wars shaking",
            "balochistan already independent",
            "iran war",
        ] {
            assert!(
                !terms.contains(&unwanted.to_string()),
                "{unwanted} in {terms:?}"
            );
        }
        assert!(terms.len() <= MOST_TERMS);
    }

    #[test]
    fn a_single_capitalised_word_counts_only_when_it_comes_more_than_once() {
        let info = link(
            "Why Pollution Kills",
            "",
            &["Delhi Winters", "The Delhi Problem"],
            "A talk about Delhi.",
        );
        let terms = lower(&from_info(&info));
        assert!(terms.contains(&"delhi".to_string()), "{terms:?}");
        assert!(
            !terms.contains(&"pollution".to_string()) && !terms.contains(&"kills".to_string()),
            "{terms:?}"
        );
    }

    #[test]
    fn hindi_particles_in_a_roman_title_do_not_join_names() {
        let info = link(
            "Rajasthan Ki Jai! | Rajveer Sir Returns On TRS | Jauhar, Art, Jains & Ancient History",
            "Ranveer Allahbadia",
            &[
                "Rajasthan Ki Ancient Origins",
                "Rajveer Sir's Mahabharata Connection",
            ],
            "",
        );
        let terms = lower(&from_info(&info));
        assert!(
            terms.contains(&"rajasthan".to_string())
                && terms.contains(&"rajveer".to_string())
                && terms.contains(&"ranveer allahbadia".to_string()),
            "{terms:?}"
        );
        assert!(
            !terms
                .iter()
                .any(|term| term.contains(" ki ") || term.starts_with("ki ") || term == "ki"),
            "{terms:?}"
        );
    }

    #[test]
    fn a_file_on_this_mac_gives_none_and_a_name_is_not_given_twice() {
        let mut info = link("Raj Shamani Interview", "Raj Shamani", &[], "");
        let terms = from_info(&info);
        assert_eq!(
            terms
                .iter()
                .filter(|term| term.eq_ignore_ascii_case("Raj Shamani"))
                .count(),
            1
        );
        info.kind = Kind::File;
        assert!(from_info(&info).is_empty());
    }

    #[test]
    fn a_word_that_only_starts_a_sentence_is_not_a_name_but_two_that_do_are() {
        let info = link(
            "A talk",
            "",
            &[],
            "Today we talk about money. Warren Buffett explains. Compounding is the key.",
        );
        let terms = lower(&from_info(&info));
        assert!(terms.contains(&"warren buffett".to_string()), "{terms:?}");
        assert!(
            !terms.contains(&"compounding".to_string()) && !terms.contains(&"today".to_string()),
            "{terms:?}"
        );
    }

    #[test]
    fn the_list_is_never_longer_than_the_most() {
        let chapters: Vec<String> = (0..80)
            .map(|n| format!("Chapter About Person{} Smithson", "x".repeat(n + 1)))
            .collect();
        let names: Vec<&str> = chapters.iter().map(String::as_str).collect();
        let info = link("Title", "", &names, "");
        assert!(from_info(&info).len() <= MOST_TERMS);
    }
}
