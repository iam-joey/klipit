//! Where a sentence ends when the transcript does not say.
//!
//! Hinglish (and some English) transcripts come with little or no punctuation, and clips start and end on sentences. A "sentence"
//! is then a phrase: it ends at a pause, where another voice takes over, or, when the speaker runs on, before a word that opens
//! something ("toh", "but") or after one that closes it ("hai", "tha"). It does not end between two words that belong together:
//! after one that needs the next ("ki", "the"), or before one that finishes the last ("hai", "ko").

use std::ops::Range;

use super::speakers::{voice_at, Voice};
use super::{ms, Word, SENTENCE_LONGEST};

/// A pause this long ends a phrase, unless the words on both sides of it belong together.
const PAUSE: f64 = 0.6;
/// A pause this long ends a phrase whatever the words say.
const LONG_PAUSE: f64 = 1.2;
/// A run of more words than this is cut at its best edge, when it has a good one.
const SOFT: usize = 20;
/// The fewest words on each side of such a cut.
const LEAST: usize = 6;
/// What an edge must score to be good: a closing or opening word, or 0.3 seconds of silence.
const GOOD: f64 = 3.0;
/// ...and in a run twice as long as it should be, where a weaker one ("and", "because") will do.
const FAIR: f64 = 2.0;
/// Another voice counts when both it and the one before say at least this many words: a single one is often the service's mistake.
const VOICE_WORDS: usize = 3;

/// Words that need the one after them.
const HOLDS: &[&str] = &[
    "a", "an", "to", "of", "and", "but", "or", "because", "if", "with", "my", "your", "our", "their", "his", "her", "is", "are",
    "was", "were", "be", "been", "i", "i'm", "it's", "that's", "there's", "very", "really", "just", "have", "has", "had", "don't",
    "for", "from", "in", "on", "at", "into", "between", "below", "above", "than",
];
/// The same in Roman Hindi, looked for only in Hindi talk: "us" and "so" are other words in English.
const HINDI_HOLDS: &[&str] = &[
    "ki", "ke", "ka", "aur", "ya", "lekin", "magar", "kyunki", "kyuki", "agar", "jab", "jo", "toh", "jaise", "jaisa", "ek", "apne",
    "apni", "apna", "mere", "meri", "mera", "aapke", "aapka", "aapki", "uske", "uska", "uski", "iske", "iska", "iski", "hamare",
    "hamara", "hamari", "har", "bahut", "saara", "saare", "saari", "ko", "se", "ne", "mein", "wala", "wale", "wali", "kisi", "koi",
    "un", "us", "itna", "kitna", "jitna", "sabse", "yeh", "ye", "woh", "wo", "main", "hum", "aap",
];

/// Words that finish what the one before them began.
const LEANS: &[&str] = &["than", "of", "either", "though"];
/// The same in Roman Hindi: helper verbs and postpositions, which come after their word.
const HINDI_LEANS: &[&str] = &[
    "hai", "hain", "ho", "hoon", "hun", "tha", "thi", "hoga", "hogi", "honge", "ka", "ke", "ki", "ko", "se", "mein", "ne", "wala",
    "wale", "wali", "bhi", "na", "hi", "gaya", "gayi", "gaye", "raha", "rahi", "rahe", "karta", "karti", "karte", "karna",
    "karni", "karne", "sakta", "sakti", "sakte", "paata", "paate", "paa", "lena", "dena", "diya", "liya", "liye", "jata", "jati",
    "jate", "jaata", "jaati", "jaate", "chahiye", "hota", "hoti", "hote", "hua", "hui", "hue", "baare", "saath", "tarah",
];

/// Words a Hindi phrase ends on: the verb comes last.
const CLOSERS: &[&str] = &[
    "hai", "hain", "tha", "thi", "hoga", "hogi", "honge", "ho", "hoon", "hun", "gaya", "gayi", "gaye", "chahiye", "karo", "karein",
    "rakho", "kare", "karen", "hota", "hoti", "hote", "hua", "hui", "doge", "loge", "paaoge",
];

/// What comes before "the" when it is the Hindi "were" and not the English article.
const BEFORE_WERE: &[&str] = &[
    "aaye", "gaye", "rahe", "karte", "hote", "hue", "kiye", "diye", "liye", "wale", "sakte", "chuke", "lagte", "dete", "lete", "paate",
    "jaate", "jate", "aate", "bole", "bante", "milte", "rehte", "kehte", "chahte", "bhi", "log", "sab", "pehle", "ke",
];

/// "if" and "when" in Hindi, whose clause is not finished until its answer, and how the answer starts.
const ASKS: &[&str] = &["agar", "jab"];
const ANSWERS: &[&str] = &["toh", "to", "tab"];
/// How many words on an "if" or a "when" is still waiting for its answer.
const WAITS: usize = 8;

/// What a phrase opens with, and how much that says about the edge before it.
const OPENERS: &[(&str, f64)] = &[
    ("so", 3.0), ("but", 3.0), ("and then", 3.0), ("now", 3.0), ("okay", 3.0), ("alright", 3.0), ("anyway", 3.0),
    ("finally", 3.0), ("also", 3.0), ("and i", 3.0), ("and i've", 3.0), ("and we", 3.0), ("and it", 3.0), ("because i", 3.0),
    ("for example", 3.0), ("first", 2.0), ("second", 2.0), ("and", 2.0), ("because", 2.0), ("if", 2.0), ("when", 2.0),
    ("then", 2.0), ("i", 1.0), ("i'm", 1.0), ("it's", 1.0), ("that's", 1.0), ("we", 1.0), ("you", 1.0), ("there's", 1.0),
    ("honestly", 1.0), ("actually", 1.0), ("basically", 1.0),
];
/// The same in Roman Hindi.
const HINDI_OPENERS: &[(&str, f64)] = &[
    ("toh", 3.0), ("lekin", 3.0), ("magar", 3.0), ("phir", 3.0), ("fir", 3.0), ("dekho", 3.0), ("dekhiye", 3.0), ("aur", 2.0),
    ("kyunki", 2.0), ("agar", 2.0), ("jab", 2.0), ("isliye", 2.0), ("matlab", 2.0), ("aap", 1.0), ("main", 1.0), ("hum", 1.0),
    ("yeh", 1.0), ("woh", 1.0), ("mujhe", 1.0),
];

/// A word as it is compared with the lists: lower case, letters, digits and apostrophes.
fn plain(word: &str) -> String {
    word.chars()
        .map(|letter| if letter == '’' { '\'' } else { letter })
        .filter(|letter| letter.is_alphanumeric() || *letter == '\'')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The edge after one word of a run.
struct Edge {
    score: f64,
    /// The words on both sides of it belong together.
    held: bool,
}

/// The edge after word `at` of `said` (the run's words, plain), the run starting at word `from` of `words`.
fn edge(words: &[Word], said: &[String], from: usize, at: usize, hindi: bool) -> Edge {
    let (before, after) = (&words[from + at], &words[from + at + 1]);
    let (last, next) = (said[at].as_str(), said[at + 1].as_str());
    let comma = before.text.ends_with([',', ';', ':']);
    let earlier = |back: usize| at.checked_sub(back).map_or("", |at| said[at].as_str());
    // "the" is "the" in English and, after some words, "were" in Hindi.
    let were = |word: &str, after: &str| hindi && word == "the" && BEFORE_WERE.contains(&after);
    let closer = hindi && CLOSERS.contains(&last);
    // "jo tha" ("which was") and "jo problems hain" ("the problems there are") go on: the verb closes nothing.
    let which_was = closer && (earlier(1) == "jo" || earlier(2) == "jo");
    let closes = (closer && !which_was) || were(last, earlier(1));
    // A comma says the speaker did stop, whatever the word.
    let holds = !comma && (HOLDS.contains(&last) || (hindi && HINDI_HOLDS.contains(&last)) || (last == "the" && !were(last, earlier(1))));
    // "to" is also how "toh" is written, which follows a closing word.
    let leans = LEANS.contains(&next) || (hindi && HINDI_LEANS.contains(&next)) || were(next, last) || (next == "to" && !closes);
    let waiting = hindi
        && said[at.saturating_sub(WAITS - 1)..=at]
            .iter()
            .rev()
            .take_while(|word| !ANSWERS.contains(&word.as_str()))
            .any(|word| ASKS.contains(&word.as_str()));
    let opens = OPENERS
        .iter()
        .chain(HINDI_OPENERS.iter().filter(|_| hindi))
        .filter(|(phrase, _)| phrase.split(' ').enumerate().all(|(n, word)| said.get(at + 1 + n).is_some_and(|said| said == word)))
        .map(|(_, weight)| *weight)
        .fold(0.0, f64::max);
    // A tenth of a second counts one; whole milliseconds, so that equal silences score the same.
    let silence = ms(after.start - before.end).clamp(0.0, 1.0) * 10.0;
    let marked = if comma { 3.0 } else { 0.0 } + if closes { 3.0 } else { 0.0 };
    Edge { score: silence + marked + opens, held: holds || leans || waiting || which_was }
}

/// Whether another voice takes over after word `at`: a few words of one voice, then a few of another.
fn takes_over(spoken: &[Option<u32>], at: usize) -> bool {
    let (Some(before), Some(after)) = (spoken[at], spoken[at + 1]) else { return false };
    let only = |words: &[Option<u32>], voice| words.len() == VOICE_WORDS && words.iter().all(|said| *said == Some(voice));
    before != after
        && only(&spoken[(at + 1).saturating_sub(VOICE_WORDS)..=at], before)
        && only(&spoken[at + 1..spoken.len().min(at + 1 + VOICE_WORDS)], after)
}

/// Adds to `ends` where each phrase of the words in `run` ends (one past its last word). `voices` are who talks when, empty when
/// that is not known.
pub(super) fn split(words: &[Word], run: Range<usize>, voices: &[Voice], language: &str, ends: &mut Vec<usize>) {
    // The Hindi lists are for Hindi and Hinglish only: "na" ends a word in Telugu, and "us" is English too.
    let hindi = matches!(language.split('-').next(), Some("hi" | "multi"));
    let from = run.start;
    let said: Vec<String> = words[run.clone()].iter().map(|word| plain(&word.text)).collect();
    let spoken: Vec<Option<u32>> = words[run.clone()].iter().map(|word| voice_at(voices, (word.start + word.end) / 2.0)).collect();
    let edges: Vec<Edge> = (0..said.len().saturating_sub(1)).map(|at| edge(words, &said, from, at, hindi)).collect();
    // First the edges that are plain to hear.
    let mut pieces = Vec::new();
    let mut start = 0;
    for (at, found) in edges.iter().enumerate() {
        let silence = ms(words[from + at + 1].start - words[from + at].end);
        // Where voices change is often a word out, so it parts two words that belong together no more than a breath does.
        if silence >= LONG_PAUSE || ((silence >= PAUSE || takes_over(&spoken, at)) && !found.held) {
            pieces.push(start..at + 1);
            start = at + 1;
        }
    }
    pieces.push(start..said.len());
    // Then each piece that runs on is cut at its best edge, and the halves again, first half first.
    pieces.reverse();
    while let Some(piece) = pieces.pop() {
        let length = piece.len();
        let need = if length > 2 * SOFT { FAIR } else { GOOD };
        // Where to cut: a good edge before any other, and of two alike the one nearer the middle.
        let best = |held_too: bool| {
            (piece.start + LEAST - 1..piece.end.saturating_sub(LEAST))
                .filter(|&at| held_too || !edges[at].held)
                .map(|at| {
                    let aside = ((at + 1 - piece.start) as f64 - length as f64 / 2.0).abs() / length as f64;
                    (at, edges[at].score >= need, edges[at].score - 2.0 * aside)
                })
                .max_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
        };
        let cut = (length > SOFT)
            .then(|| best(false).filter(|(_, good, _)| *good || length > SENTENCE_LONGEST).or_else(|| best(true).filter(|_| length > SENTENCE_LONGEST)))
            .flatten();
        match cut {
            Some((at, ..)) => {
                pieces.push(at + 1..piece.end);
                pieces.push(piece.start..at + 1);
            }
            None => ends.push(from + piece.end),
        }
    }
}
