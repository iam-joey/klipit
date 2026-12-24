//! Telling Hindi and Hinglish speech from English.
//!
//! A speech model that is left to find the language itself listens to the first half minute and often calls Hinglish
//! (Hindi with English words in it) English, or Urdu. It then writes one word, or Urdu letters, for a whole reel. This
//! file holds what the engine uses to doubt such an answer: the words that give Hinglish away, when a transcript is too
//! thin for the sound it came from, and how to settle on one language from several short listens.

use super::Word;

/// The language code Hindi and Hinglish speech is transcribed as.
pub const HINDI: &str = "hi";

/// How long one listen for the language is, in seconds. A speech model looks at about this much.
const WINDOW: f64 = 30.0;
/// A recording up to this long is listened to once, at its start; a longer one at three places.
const SHORT_RECORDING: f64 = 90.0;
/// Where the extra listens begin, as a share of the recording.
const WINDOW_AT: [f64; 3] = [0.08, 0.45, 0.8];

/// A recording of at least this many seconds with fewer words than this per second has lost its speech: people talk at two
/// to three words a second, and a reel with a few seconds of talking in it has still more than this. A reel is short, so
/// ten seconds is already enough to judge.
const THINNEST: f64 = 0.15;
const THIN_FROM_SECONDS: f64 = 10.0;

/// How much of a transcript is Hindi, in Latin letters or not, before it is called Hindi: English text has almost none.
const HINDI_SHARE: f64 = 0.15;
/// Fewer words than this say nothing about the language.
const MOST_UNSURE: usize = 8;
/// Speech that mixes Hindi into English is told by the Devanagari words a listen that keeps both languages writes for the
/// Hindi ones: at least this many, and at least this share of all the words. English has none, so a few are enough.
const MIXED_AT_LEAST: usize = 5;
const MIXED_SHARE: f64 = 0.04;

/// How Hindi that a model told the speech is English left out is looked for: a window of this many seconds that is loud (someone is
/// talking) but has fewer words than this per second is speech the model could not write down. People say two to three words a second.
const GAP_WINDOW: usize = 8;
const GAP_STRIDE: usize = 2;
const GAP_WORDS_PER_SECOND: f64 = 0.75;
/// A second counts as talking when it is not among the quietest of the recording (its rank among the recording's seconds, 0 to 1),
/// and a window when this share of its seconds do.
const GAP_LOUD_RANK: f32 = 0.3;
const GAP_LOUD_SHARE: f64 = 0.6;
/// A stretch to listen to again has this many seconds more on each side, and is cut in pieces no longer than the longest.
const GAP_PAD: f64 = 1.0;
const GAP_LONGEST: f64 = 40.0;
/// How much is listened to again: at most this share of the recording (but always up to a minute) and these many seconds and
/// pieces, however much is left out.
const GAP_MOST_SHARE: f64 = 0.15;
const GAP_LEAST_SECONDS: f64 = 60.0;
const GAP_MOST_SECONDS: f64 = 600.0;
const GAP_MOST_PIECES: usize = 20;
/// What a listen again must find to be taken up: this many Devanagari words, and this share of its words.
const GAP_AT_LEAST: usize = 2;
const GAP_SHARE: f64 = 0.2;

/// The Hindi words that are not also English ones, as Hinglish is typed in Latin letters. All lower case. The ones that
/// are words of English too ("to", "me", "main", "the") are left out on purpose.
const ROMAN_WORDS: &[&str] = &[
    "hai", "hain", "nahi", "nahin", "nhi", "kya", "kyun", "kyunki", "kaise", "kaisa", "kahan",
    "kab", "kaun", "kitna", "aur", "toh", "ko", "ke", "ki", "ka", "ek", "bhi", "yeh", "ye", "woh",
    "wo", "vo", "mein", "se", "par", "lekin", "magar", "kuch", "bahut", "bohot", "bhai", "yaar",
    "matlab", "accha", "achha", "acha", "theek", "thik", "abhi", "jab", "tab", "hum", "tum", "aap",
    "mera", "meri", "mere", "tera", "teri", "tere", "humara", "hamara", "apna", "apni", "apne",
    "raha", "rahi", "rahe", "tha", "thi", "hota", "hoti", "hote", "karna", "karte", "karta",
    "karti", "kiya", "gaya", "gayi", "bola", "bolte", "dekho", "dekh", "suno", "samajh", "sab",
    "log", "zindagi", "paisa", "paise", "kaam", "baat", "waqt", "ghar", "lagta", "lagti",
    "chahiye", "sakta", "sakte", "bilkul", "isliye",
];

/// Hindi words that are English words too, which [`ROMAN_WORDS`] leaves out because they say nothing about a language, but which are
/// still Hindi where Hindi is spoken: nobody should "correct" them.
const HOMOGRAPHS: &[&str] = &[
    "main", "to", "me", "ho", "hi", "do", "mat", "bas", "par", "din",
];

/// Whether `word` (lower case, no punctuation) is a Hindi word as Hinglish is typed in Latin letters: one of the words that give
/// Hinglish away, a common one, or a Hindi word that is an English word as well.
pub fn is_roman_hindi(word: &str) -> bool {
    ROMAN_WORDS.contains(&word) || HOMOGRAPHS.contains(&word) || super::roman::is_common_roman(word)
}

/// Whether `text` has a letter of the Devanagari script, the one Hindi is written in.
pub fn has_devanagari(text: &str) -> bool {
    text.chars().any(is_devanagari)
}

pub fn is_devanagari(letter: char) -> bool {
    ('\u{0900}'..='\u{097F}').contains(&letter)
}

/// How much of the transcript is Hindi: the share of its words that are written in Devanagari or are one of the Hindi words
/// that Hinglish is typed with.
pub fn hindi_share(words: &[Word]) -> f64 {
    if words.is_empty() {
        return 0.0;
    }
    let hindi = words
        .iter()
        .filter(|word| {
            has_devanagari(&word.text) || ROMAN_WORDS.contains(&super::plain(&word.text).as_str())
        })
        .count();
    hindi as f64 / words.len() as f64
}

/// Whether words heard by a model that keeps every language (Hindi in Devanagari, English in Latin letters) have Hindi in
/// them: Hindi spoken in between the English, or all of it. A model told the speech is English drops those words instead.
pub fn has_hindi_in_it(words: &[Word]) -> bool {
    let hindi = words
        .iter()
        .filter(|word| has_devanagari(&word.text))
        .count();
    hindi >= MIXED_AT_LEAST && hindi as f64 >= MIXED_SHARE * words.len() as f64
}

/// Whether the words, taken together, are Hindi or Hinglish.
pub fn is_hindi(words: &[Word]) -> bool {
    words.len() >= MOST_UNSURE && hindi_share(words) >= HINDI_SHARE
}

/// Whether the words are too few for `seconds` of sound that is not Hindi: the speech was lost, not absent.
pub fn is_thin(words: &[Word], seconds: f64) -> bool {
    seconds >= THIN_FROM_SECONDS && (words.len() as f64) < THINNEST * seconds
}

/// Whether a transcript made with the language found by the model (`found`) should be made again as Hindi, to see whether
/// it was Hindi all along: the language is one that Hinglish is mistaken for, or the words are Hindi ones, or there are
/// hardly any. `seconds` is how long the sound is, when known.
pub fn worth_hearing_as_hindi(found: &str, words: &[Word], seconds: Option<f64>) -> bool {
    if found == HINDI {
        return false;
    }
    found == "ur" || is_hindi(words) || seconds.is_some_and(|seconds| is_thin(words, seconds))
}

/// Which of two transcripts of the same sound to keep, after the second was made with the language forced to Hindi: the
/// Hindi one, unless it lost a good part of the words (which would say the speech is not Hindi after all).
pub fn keep_forced(first: &[Word], forced: &[Word]) -> bool {
    !forced.is_empty() && forced.len() * 5 >= first.len() * 4
}

/// The stretches, as `(start, end)` in seconds, where someone talks (`loudness` is how loud each second is next to the rest, 0 to 1)
/// and the transcript has hardly a word: what a model told the speech is English leaves out when the speaker goes into Hindi for a
/// sentence. The worst-covered come first when there are more than are worth listening to again; the result is in time order.
pub fn unheard_stretches(words: &[Word], loudness: &[f32]) -> Vec<(f64, f64)> {
    let seconds = loudness.len();
    if seconds < GAP_WINDOW {
        return Vec::new();
    }
    // Words that start in each second, and a running total of them, and of the seconds that are loud.
    let mut said = vec![0usize; seconds + 1];
    for word in words {
        if let Some(count) = said.get_mut(word.start.max(0.0) as usize) {
            *count += 1;
        }
    }
    let total =
        |counts: &[usize], from: usize| counts[from..from + GAP_WINDOW].iter().sum::<usize>();
    let loud: Vec<usize> = loudness
        .iter()
        .map(|rank| usize::from(*rank >= GAP_LOUD_RANK))
        .collect();
    // The windows that are talked through with too few words, as (start, words in it).
    let mut flagged: Vec<(usize, usize)> = Vec::new();
    for from in (0..=seconds - GAP_WINDOW).step_by(GAP_STRIDE) {
        let count = total(&said, from);
        if (count as f64) < GAP_WORDS_PER_SECOND * GAP_WINDOW as f64
            && loud[from..from + GAP_WINDOW].iter().sum::<usize>() as f64
                >= GAP_LOUD_SHARE * GAP_WINDOW as f64
        {
            flagged.push((from, count));
        }
    }
    // Windows that touch or overlap are one stretch.
    let mut stretches: Vec<(usize, usize, usize)> = Vec::new(); // start, end, words
    for (from, count) in flagged {
        match stretches.last_mut() {
            Some(last) if from <= last.1 => {
                last.1 = from + GAP_WINDOW;
                last.2 = last.2.min(count);
            }
            _ => stretches.push((from, from + GAP_WINDOW, count)),
        }
    }
    // Pieces of at most `GAP_LONGEST`, the emptiest first, as long as they are worth the listening.
    let mut pieces: Vec<(f64, f64, usize)> = Vec::new();
    for (from, until, count) in stretches {
        let (from, until) = (
            (from as f64 - GAP_PAD).max(0.0),
            (until as f64 + GAP_PAD).min(seconds as f64),
        );
        let parts = ((until - from) / GAP_LONGEST).ceil().max(1.0);
        let length = (until - from) / parts;
        for part in 0..parts as usize {
            pieces.push((
                from + length * part as f64,
                from + length * (part + 1) as f64,
                count,
            ));
        }
    }
    pieces.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.total_cmp(&b.0)));
    let (mut left, mut kept) = (
        (GAP_MOST_SHARE * seconds as f64).clamp(GAP_LEAST_SECONDS, GAP_MOST_SECONDS),
        Vec::new(),
    );
    for (from, until, _) in pieces {
        if kept.len() == GAP_MOST_PIECES || until - from > left {
            continue;
        }
        left -= until - from;
        kept.push((from, until));
    }
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    kept
}

/// Whether the words a stretch was listened to again with have Hindi in them (Devanagari words): then they take the place of what
/// was heard there. A listen that finds only English or nothing changes nothing.
pub fn found_hindi(words: &[Word]) -> bool {
    let hindi = words
        .iter()
        .filter(|word| has_devanagari(&word.text))
        .count();
    hindi >= GAP_AT_LEAST && hindi as f64 >= GAP_SHARE * words.len() as f64
}

/// How near the edge of a listened-again stretch a word of the transcript is kept unless a new word covers it: the stretch is cut out
/// of the sound, so the words at its edges may be half in it and are not heard whole.
const EDGE_KEPT: f64 = 0.8;

/// `words` with the ones heard in `(from, until)` replaced by `found`, which were heard there again; the rest are as they were. A word
/// within [`EDGE_KEPT`] of the edge stays when no new word is said over it, since the new listen only had part of it.
pub fn replace_between(words: Vec<Word>, found: Vec<Word>, (from, until): (f64, f64)) -> Vec<Word> {
    let middle = |word: &Word| (word.start + word.end) / 2.0;
    let found: Vec<Word> = found
        .into_iter()
        .filter(|word| (from..until).contains(&middle(word)))
        .collect();
    let covered = |word: &Word| {
        found
            .iter()
            .any(|new| new.start < word.end && word.start < new.end)
    };
    let replaced = |word: &Word| {
        let at = middle(word);
        (from..until).contains(&at)
            && (at >= from + EDGE_KEPT && at < until - EDGE_KEPT || covered(word))
    };
    let mut merged: Vec<Word> = words.into_iter().filter(|word| !replaced(word)).collect();
    merged.extend(found);
    merged.sort_by(|a, b| a.start.total_cmp(&b.start));
    merged
}

/// The places to listen at to find the language, as `(start, length)` in seconds, for a recording of `seconds`.
pub fn listening_windows(seconds: f64) -> Vec<(f64, f64)> {
    if seconds <= SHORT_RECORDING {
        return vec![(0.0, WINDOW)];
    }
    WINDOW_AT
        .iter()
        .map(|share| {
            let start = (seconds * share).min(seconds - WINDOW).max(0.0);
            (start.floor(), WINDOW)
        })
        .collect()
}

/// The language that most of the listens found. Hindi and the languages it is mistaken for (Urdu) count together as Hindi
/// when that gives them the most; a tie between Hindi and anything else is Hindi, since a listen that hears Hinglish
/// is likelier to call it English than a listen that hears English is to call it Hindi.
pub fn pick_language(votes: &[String]) -> Option<String> {
    let hindi = |vote: &&String| vote.as_str() == HINDI || vote.as_str() == "ur";
    let for_hindi = votes.iter().filter(hindi).count();
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for vote in votes.iter().filter(|vote| !hindi(vote)) {
        match counts.iter_mut().find(|(code, _)| *code == vote.as_str()) {
            Some((_, count)) => *count += 1,
            None => counts.push((vote.as_str(), 1)),
        }
    }
    let other = counts.iter().max_by_key(|(_, count)| *count).copied();
    match other {
        Some((code, count)) if count > for_hindi => Some(code.to_string()),
        _ if for_hindi > 0 => Some(HINDI.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Vec<Word> {
        text.split_whitespace()
            .enumerate()
            .map(|(at, word)| Word {
                text: word.to_string(),
                start: at as f64,
                end: at as f64 + 0.5,
                confidence: 0.9,
            })
            .collect()
    }

    #[test]
    fn devanagari_is_found_by_its_letters() {
        assert!(has_devanagari("यह important है") && has_devanagari("है।"));
        assert!(!has_devanagari("yeh bahut important hai"));
    }

    #[test]
    fn a_few_devanagari_words_among_english_ones_are_hindi_in_it_and_english_alone_is_not() {
        let english = "so what we do is we take the money and we put it in the bank ".repeat(5);
        assert!(!has_hindi_in_it(&said(&english)));
        assert!(!has_hindi_in_it(&[]));
        // Hindi said between the English: what a model that is told it is English leaves out.
        let mixed = format!("{english} और जब तक आप option search करोगे तब तक economy का डब्बा गोल");
        assert!(has_hindi_in_it(&said(&mixed)));
        // Four words, or a share this small of a long talk, are a name or a greeting, not Hindi.
        assert!(!has_hindi_in_it(&said(&format!("{english} नमस्ते आप सब को"))));
        assert!(!has_hindi_in_it(&said(&format!(
            "{} नमस्ते आप सब को और",
            english.repeat(3)
        ))));
        assert!(has_hindi_in_it(&said("यह बहुत important है और हम सब को")));
    }

    #[test]
    fn hinglish_typed_in_latin_letters_is_hindi_and_english_is_not() {
        assert!(is_hindi(&said(
            "yeh bahut important hai kyunki aap log ko samajh nahi aata ki paisa kaise kamate hain"
        )));
        assert!(is_hindi(&said(
            "यह बहुत important है और हम सब को इसे समझना चाहिए ना"
        )));
        assert!(!is_hindi(&said(
            "the main thing to me is that we make the show for people who like to listen to it"
        )));
        // A handful of words says nothing, whatever they are.
        assert!(!is_hindi(&said("kya hai yeh")));
    }

    #[test]
    fn a_transcript_that_is_far_too_thin_for_its_sound_has_lost_its_speech() {
        // One word for 23 seconds, as the model found for a Hinglish reel; two to three words a second is talking.
        assert!(!is_thin(&said("Yes"), 8.0), "a few seconds are not judged");
        assert!(
            is_thin(&said("Yes"), 23.0),
            "the reel with one word for 23 seconds"
        );
        assert!(!is_thin(&said("Yes. Yes. Yes. Yes. Yes."), 23.0));
        assert!(!is_thin(&said(&"word ".repeat(80)), 33.0));
    }

    #[test]
    fn a_language_is_doubted_when_it_is_urdu_or_the_words_are_hindi_or_there_are_hardly_any() {
        let hinglish = said(
            "yeh bahut important hai kyunki aap log ko samajh nahi aata ki paisa kaise kamate hain",
        );
        let english = said(
            "the main thing to me is that we make the show for people who like to listen to it",
        );
        assert!(worth_hearing_as_hindi("en", &hinglish, Some(20.0)));
        assert!(worth_hearing_as_hindi("ur", &english, Some(20.0)));
        assert!(worth_hearing_as_hindi("en", &said("Yes"), Some(40.0)));
        assert!(!worth_hearing_as_hindi("en", &english, Some(20.0)));
        assert!(!worth_hearing_as_hindi("en", &english, None));
        // What was heard as Hindi is not doubted again.
        assert!(!worth_hearing_as_hindi("hi", &said("Yes"), Some(40.0)));
    }

    #[test]
    fn the_forced_hindi_transcript_is_kept_unless_it_lost_many_words() {
        assert!(keep_forced(&said("Yes"), &said(&"word ".repeat(57))));
        assert!(keep_forced(
            &said(&"word ".repeat(100)),
            &said(&"word ".repeat(90))
        ));
        assert!(!keep_forced(
            &said(&"word ".repeat(100)),
            &said(&"word ".repeat(60))
        ));
        assert!(!keep_forced(&said("Yes"), &[]));
    }

    #[test]
    fn a_long_recording_is_listened_to_at_three_places_and_a_short_one_at_its_start() {
        assert_eq!(listening_windows(40.0), [(0.0, 30.0)]);
        let long = listening_windows(3600.0);
        assert_eq!(long.len(), 3);
        assert!(long
            .windows(2)
            .all(|pair| pair[0].0 + pair[0].1 <= pair[1].0));
        // The last listen never runs past the end.
        assert!(listening_windows(100.0)
            .iter()
            .all(|(start, length)| start + length <= 100.0));
    }

    #[test]
    fn the_language_most_listens_found_wins_and_hindi_wins_a_tie() {
        let votes = |codes: &[&str]| {
            codes
                .iter()
                .map(|code| code.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pick_language(&votes(&["en", "en", "hi"])).as_deref(),
            Some("en")
        );
        assert_eq!(
            pick_language(&votes(&["en", "hi", "hi"])).as_deref(),
            Some("hi")
        );
        assert_eq!(pick_language(&votes(&["en", "hi"])).as_deref(), Some("hi"));
        // Urdu, which is what Hindi speech is often taken for, counts for Hindi.
        assert_eq!(
            pick_language(&votes(&["en", "ur", "hi"])).as_deref(),
            Some("hi")
        );
        assert_eq!(pick_language(&votes(&["es"])).as_deref(), Some("es"));
        assert_eq!(pick_language(&[]), None);
    }

    /// Words that start at the given seconds, each half a second long.
    fn at_seconds(starts: &[f64], text: &str) -> Vec<Word> {
        starts
            .iter()
            .map(|start| Word {
                text: text.to_string(),
                start: *start,
                end: start + 0.5,
                confidence: 0.9,
            })
            .collect()
    }

    #[test]
    fn talk_with_hardly_a_word_for_it_is_a_stretch_to_listen_to_again_and_talk_with_its_words_is_not(
    ) {
        // 100 seconds, all loud. Three words a second to second 40, a handful in the 40 to 60 (a sentence in Hindi was left out),
        // three words a second again after.
        let loud = vec![0.7f32; 100];
        let mut starts: Vec<f64> = (0..40)
            .flat_map(|s| [s as f64, s as f64 + 0.3, s as f64 + 0.6])
            .collect();
        starts.extend([45.0, 52.0]);
        starts.extend((60..100).flat_map(|s| [s as f64, s as f64 + 0.3, s as f64 + 0.6]));
        let stretches = unheard_stretches(&at_seconds(&starts, "word"), &loud);
        assert_eq!(stretches.len(), 1, "{stretches:?}");
        // The gap, a second more either side, and nothing outside it.
        assert!(
            stretches[0].0 >= 33.0
                && stretches[0].0 <= 40.0
                && stretches[0].1 >= 60.0
                && stretches[0].1 <= 67.0,
            "{stretches:?}"
        );
        // Words all the way: nothing.
        let all: Vec<f64> = (0..100)
            .flat_map(|s| [s as f64, s as f64 + 0.3, s as f64 + 0.6])
            .collect();
        assert!(unheard_stretches(&at_seconds(&all, "word"), &loud).is_empty());
    }

    #[test]
    fn a_quiet_stretch_with_no_words_is_a_pause_and_not_speech_left_out() {
        let mut loudness = vec![0.7f32; 100];
        for quiet in &mut loudness[30..60] {
            *quiet = 0.05;
        }
        let starts: Vec<f64> = (0..30)
            .chain(60..100)
            .flat_map(|s| [s as f64, s as f64 + 0.3, s as f64 + 0.6])
            .collect();
        assert!(unheard_stretches(&at_seconds(&starts, "word"), &loudness).is_empty());
        // A recording shorter than a window says nothing.
        assert!(unheard_stretches(&[], &[0.9; 5]).is_empty());
    }

    #[test]
    fn what_is_listened_to_again_is_limited_to_a_share_of_the_recording_and_cut_in_pieces() {
        // A 1000 second recording, loud, with not a word in it: 15% of it at most, in pieces of at most 40 seconds.
        let loud = vec![0.7f32; 1000];
        let stretches = unheard_stretches(&[], &loud);
        let total: f64 = stretches.iter().map(|(from, until)| until - from).sum();
        assert!(total <= 150.0 + 1e-6 && total > 100.0, "{total}");
        assert!(stretches
            .iter()
            .all(|(from, until)| until - from <= 40.0 + 1e-6));
        assert!(stretches.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        assert!(stretches.len() <= 20);
    }

    #[test]
    fn a_listen_again_is_taken_up_only_when_it_has_hindi_and_replaces_what_was_there() {
        assert!(found_hindi(&said("तो मैं यह बात कहूंगा that is the point")));
        assert!(!found_hindi(&said(
            "so that is the point of all this talk here"
        )));
        assert!(!found_hindi(&said(
            "नमस्ते and then a long english sentence follows it all the way through"
        )));
        assert!(!found_hindi(&[]));
        let heard = said("a b c d e f");
        let again = vec![
            Word {
                text: "यह".into(),
                start: 2.1,
                end: 2.4,
                confidence: 0.9,
            },
            Word {
                text: "बात".into(),
                start: 3.0,
                end: 3.4,
                confidence: 0.9,
            },
            // Outside the range it was heard for: not used.
            Word {
                text: "बाहर".into(),
                start: 9.0,
                end: 9.4,
                confidence: 0.9,
            },
        ];
        // A longer range, so that what is inside it is not near an edge.
        let merged = replace_between(heard.clone(), again.clone(), (1.0, 5.0));
        let texts: Vec<&str> = merged.iter().map(|word| word.text.as_str()).collect();
        // The words that sat in 1 to 5 seconds, away from its edges, are gone (c at 2.0 to 2.5, d at 3.0 to 3.5); b and e, which are
        // at the edges and not said over, stay.
        assert_eq!(texts, ["a", "b", "यह", "बात", "e", "f"]);
        assert!(merged.windows(2).all(|pair| pair[0].start <= pair[1].start));
        // At the edge: "a" is replaced because a new word is said over it, "b" is inside, and "c" is near the end and kept.
        let at_edge = replace_between(
            said("a b c"),
            vec![Word {
                text: "यह".into(),
                start: 0.1,
                end: 0.4,
                confidence: 0.9,
            }],
            (0.0, 2.6),
        );
        assert_eq!(
            at_edge
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>(),
            ["यह", "c"]
        );
    }
}
