//! What can be cut from a recording without a model: filler words, long pauses, a few words said twice over, a sentence
//! given up and begun again, a sentence said again (the earlier takes go) and the words said to ask for another take.
//! Every find is a [`Candidate`] with the gentlest strength that takes it; nothing is cut here.

use crate::aiedit::MARGIN;
use crate::clips::Rules;
use crate::speech::{Sentence, Word};

use super::{Candidate, Reason, Sound, Strength};

/// A silence longer than this is shortened, from each strength on.
const PAUSES: [(f64, Strength); 3] = [(1.5, Strength::Light), (0.8, Strength::Normal), (0.45, Strength::Strong)];
/// The silence left after a sentence and before the next, which is more than within one: a sentence needs a breath.
const AFTER_SENTENCE: (f64, f64) = (0.18, 0.12);
/// A sound this long inside a pause is talk the words do not have (or a laugh), and stays. A shorter one (a breath, an
/// "um" nobody wrote down, a knock) goes with the pause.
const TALK: f64 = 0.7;
/// A sound this close to a word is the word: its end or its start was timed short.
const TOUCHING: f64 = 0.08;
/// The longest run of words looked for twice over.
const MOST_REPEATED: usize = 4;
/// A single word said twice is only a stumble when it is one of these: "very very" and "no no" are said on purpose.
const STUMBLES: [&str; 22] = ["i", "the", "a", "an", "we", "it", "and", "to", "of", "is", "but", "in", "that", "this", "he", "she", "they", "you", "so", "my", "was", "if"];
/// The same in Hindi, in the Roman spelling: only words that are never meant twice. Not "haan haan" or "ek ek", and not
/// two words written alike: "ki ki" (की कि), "main main" (मैं main), "mein mein" (में मैं), "ke ke" (a name, K K) or
/// "agar agar" (the jelly).
const HINDI_STUMBLES: [&str; 6] = ["toh", "matlab", "ka", "ko", "lekin", "kyunki"];
/// English stumble words that are also Hindi ones (थे, "in in" for इन इन, "so so"), and so are left in Hindi talk.
const ALSO_HINDI: [&str; 6] = ["the", "to", "is", "so", "in", "he"];
/// A hum: right after a question it is the answer, not a filler.
const HUMS: [&str; 5] = ["hm", "hmm", "hmmm", "mm", "mmm"];
/// Of those, the ones that can also end a clause: "but with it, it teleported me" is one "it" and then another, unless
/// the first opens the sentence or follows a joining word ("and it, it was").
const ENDS_A_CLAUSE: [&str; 4] = ["it", "that", "this", "you"];
const JOINS: [&str; 6] = ["and", "but", "so", "because", "then", "like"];
/// How much of two sentences must be the same words, in order, for one to be another take of the other.
const SAME_TAKE: f64 = 0.7;
/// How many sentences on another take is looked for.
const TAKES_AHEAD: usize = 3;
/// How much of the take that goes must be said again by the one that stays, unless it broke off: "I want you to be happy.
/// I want you to be healthy." is two things said, and both stay.
const SAID_AGAIN: f64 = 0.9;
/// How far an edge of a cut of words moves to find quiet.
const SNAP: f64 = 0.18;
/// What is said to ask for another take; the sentence that says it goes.
const AGAIN: [&str; 6] = ["let me start over", "let me start again", "let me try that again", "let me redo", "let me say that again", "scratch that"];
/// The same, only as the last words of their sentence: "take two eggs" and "one more time I was wrong" are talk.
const AGAIN_LAST: [&str; 3] = ["take two", "take three", "one more time"];
/// Words that are only padding when they stand between two commas ("it was, like, huge").
const PADDING: [&str; 5] = ["like", "you know", "i mean", "basically", "literally"];

/// A word as it is compared: lower case, letters and digits only.
pub(super) fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', ')']).ends_with(['.', '?', '!', '।'])
}

/// Whether what was said breaks off rather than ends.
fn breaks_off(text: &str) -> bool {
    let text = text.trim_end();
    text.ends_with('-') || text.ends_with('—') || text.ends_with("...") || text.ends_with('…') || !ends_sentence(text)
}

/// The stretch that takes out words `first` to `last`: the silence kept beside a word is left on both sides, and no part
/// of a word that goes is left behind.
pub(super) fn around(words: &[Word], (first, last): (usize, usize), duration: f64) -> (f64, f64) {
    let from = match first.checked_sub(1).map(|before| &words[before]) {
        Some(before) => (before.end + MARGIN).min(words[first].start).max(before.end),
        None => 0.0,
    };
    let to = match words.get(last + 1) {
        Some(next) => (next.start - MARGIN).max(words[last].end).min(next.start),
        None => duration,
    };
    (from, to.min(duration))
}

/// Moves the edges of a cut of words to where it is quiet, so that it starts after the word before has died away and
/// ends before the next one starts. Never into the time of a word that stays, and what goes is still all but gone.
pub(super) fn snap(cut: &mut Candidate, words: &[Word], sound: &Sound) {
    let Some((first, last)) = cut.words else { return };
    // (An edge that is already inside a neighbour, which speaks over what goes, goes no further in.)
    let before = first.checked_sub(1).map_or(0.0, |before| words[before].end).min(cut.from);
    let after = words.get(last + 1).map_or(f64::INFINITY, |next| next.start).max(cut.to);
    // Never far into what goes: a short "uh" run into its neighbours is quietest in its own middle.
    let quarter = |word: &Word| (word.end - word.start) / 4.0;
    let from = sound.quiet_near(cut.from, (cut.from - SNAP).max(before), (cut.from + SNAP).min(words[first].start + quarter(&words[first])));
    let to = sound.quiet_near(cut.to, (cut.to - SNAP).max(words[last].end - quarter(&words[last])), (cut.to + SNAP).min(after));
    if to > from {
        (cut.from, cut.to) = (from, to);
    }
}

fn of_words(words: &[Word], range: (usize, usize), duration: f64, reason: Reason, level: Strength) -> Candidate {
    let (from, to) = around(words, range, duration);
    Candidate { from, to, reason, level, words: Some(range) }
}

/// Everything the rules find.
pub(super) fn candidates(words: &[Word], sentences: &[Sentence], duration: f64, language: &str, rules: &Rules, sound: Option<&Sound>) -> Vec<Candidate> {
    let answers = |index: usize| {
        let asked = index.checked_sub(1).is_some_and(|before| words[before].text.trim_end_matches(['"', '\'', ')']).ends_with('?'));
        asked && HUMS.contains(&plain(&words[index].text).as_str())
    };
    let filler: Vec<bool> = words.iter().enumerate().map(|(index, word)| rules.is_filler(&word.text) && !answers(index)).collect();
    let mut found = Vec::new();
    fillers(words, &filler, duration, &mut found);
    pauses(words, &filler, duration, sound, &mut found);
    repeats(words, &filler, duration, language == "hi", &mut found);
    takes(words, sentences, &filler, duration, &mut found);
    padding(words, duration, &mut found);
    found
}

fn fillers(words: &[Word], filler: &[bool], duration: f64, found: &mut Vec<Candidate>) {
    let mut first = 0;
    while first < words.len() {
        if !filler[first] {
            first += 1;
            continue;
        }
        let mut last = first;
        while filler.get(last + 1) == Some(&true) {
            last += 1;
        }
        found.push(of_words(words, (first, last), duration, Reason::Filler, Strength::Light));
        first = last + 1;
    }
}

/// The quiet stretches of the gap between two words, from `from` to `to`: all of it when nothing is known of the sound.
fn quiet(sound: Option<&Sound>, mut from: f64, mut to: f64) -> Vec<(f64, f64)> {
    let mut found = Vec::new();
    if let Some(sound) = sound {
        let mut sounds = sound.sounds(from, to);
        if let Some(&(_, end)) = sounds.first().filter(|(start, _)| from > 0.0 && *start <= from + TOUCHING) {
            from = end;
            sounds.remove(0);
        }
        if let Some(&(start, _)) = sounds.last().filter(|(_, end)| *end >= to - TOUCHING) {
            to = start;
            sounds.pop();
        }
        for (start, end) in sounds.into_iter().filter(|(start, end)| end - start > TALK) {
            found.push((from, start));
            from = end;
        }
    }
    found.push((from, to));
    found
}

/// Silences between two words that stay, and before the first and after the last. (One beside a filler goes with it.)
fn pauses(words: &[Word], filler: &[bool], duration: f64, sound: Option<&Sound>, found: &mut Vec<Candidate>) {
    // `left` and `right`: the silence kept at the gap's two ends.
    let mut add = |(start, end): (f64, f64), (left, right): (f64, f64)| {
        let stretches = quiet(sound, start, end);
        for (from, to) in stretches {
            if let Some((_, level)) = PAUSES.iter().find(|(longer, _)| to - from > *longer) {
                let left = if from <= 0.0 { 0.0 } else { left };
                let right = if to >= duration { 0.0 } else { right };
                let (from, to) = (from + left, to - right);
                if to - from >= 0.05 {
                    found.push(Candidate { from, to, reason: Reason::Pause, level: *level, words: None });
                }
            }
        }
    };
    let (Some(first), Some(last)) = (words.first(), words.last()) else { return };
    if !filler[0] {
        add((0.0, first.start), (0.0, MARGIN));
    }
    // Two people may speak at once: the silence starts when the last of the words so far has ended.
    let mut heard_to = 0.0f64;
    for (index, pair) in words.windows(2).enumerate() {
        heard_to = heard_to.max(pair[0].end);
        if !filler[index] && !filler[index + 1] {
            add((heard_to, pair[1].start), if ends_sentence(&pair[0].text) { AFTER_SENTENCE } else { (MARGIN, MARGIN) });
        }
    }
    if !filler[words.len() - 1] {
        add((heard_to.max(last.end), duration), (MARGIN, 0.0));
    }
}

/// "I think I think we should": the first of two runs of the same words.
fn repeats(words: &[Word], filler: &[bool], duration: f64, hindi: bool, found: &mut Vec<Candidate>) {
    let stumble = |word: &str| match hindi {
        true => HINDI_STUMBLES.contains(&word) || (STUMBLES.contains(&word) && !ALSO_HINDI.contains(&word)),
        false => STUMBLES.contains(&word),
    };
    let spoken: Vec<usize> = (0..words.len()).filter(|&index| !filler[index]).collect();
    let said: Vec<String> = spoken.iter().map(|&index| plain(&words[index].text)).collect();
    let mut at = 0;
    while at < spoken.len() {
        let run = (1..=MOST_REPEATED).rev().find(|&run| {
            at + 2 * run <= spoken.len()
                && said[at..at + run] == said[at + run..at + 2 * run]
                && said[at..at + run].iter().all(|word| !word.is_empty())
                // One word over and over is a stumble only when it is one of those: "haan haan haan haan" is meant.
                && (stumble(&said[at]) || (run > 1 && said[at..at + run].iter().any(|word| *word != said[at])))
                // "Kya baat, kya baat!" and "ek do, ek do" are said twice for effect.
                && !(hindi && run > 1 && words[spoken[at + run - 1]].text.ends_with(','))
                // "connected to retinas, the retinas, the telescope" names them again; nothing was stumbled over.
                && !(run > 1 && words[spoken[at]].text.ends_with(',') && ["the", "a", "an"].contains(&said[at + run - 1].as_str()))
                // Said twice with a full stop between, or long after, is said on purpose.
                && !spoken[at..at + run].iter().any(|&index| ends_sentence(&words[index].text))
                && words[spoken[at + run]].start - words[spoken[at + run - 1]].end < 2.0
        });
        let two_clauses = run == Some(1)
            && ENDS_A_CLAUSE.contains(&said[at].as_str())
            && words[spoken[at]].text.ends_with(',')
            && spoken[at].checked_sub(1).is_some_and(|before| !ends_sentence(&words[before].text) && !JOINS.contains(&plain(&words[before].text).as_str()));
        match run.filter(|_| !two_clauses) {
            Some(run) => {
                let range = (spoken[at], spoken[at + run] - 1);
                let level = if run == 1 { Strength::Light } else { Strength::Normal };
                found.push(of_words(words, range, duration, Reason::FalseStart, level));
                at += run;
            }
            None => at += 1,
        }
    }
}

/// The length of the longest run of words the two share in order (not necessarily side by side).
fn shared(one: &[String], other: &[String]) -> usize {
    let mut row = vec![0usize; other.len() + 1];
    for word in one {
        let mut before = 0;
        for (index, next) in other.iter().enumerate() {
            let above = row[index + 1];
            row[index + 1] = if word == next { before + 1 } else { above.max(row[index]) };
            before = above;
        }
    }
    row[other.len()]
}

/// Sentences given up and begun again, sentences said again, and the words that ask for another take.
fn takes(words: &[Word], sentences: &[Sentence], filler: &[bool], duration: f64, found: &mut Vec<Candidate>) {
    // A long sentence is compared by its first words only, which bounds the work.
    let said: Vec<Vec<String>> = sentences
        .iter()
        .map(|sentence| {
            (sentence.first_word..(sentence.first_word + sentence.word_count).min(words.len()))
                .filter(|&index| !filler[index])
                .map(|index| plain(&words[index].text))
                .filter(|word| !word.is_empty())
                .take(60)
                .collect()
        })
        .collect();
    let range = |index: usize| {
        let sentence = &sentences[index];
        (sentence.first_word, (sentence.first_word + sentence.word_count.max(1) - 1).min(words.len() - 1))
    };
    let mut gone = vec![false; sentences.len()];
    for (index, one) in said.iter().enumerate() {
        let joined = format!(" {} ", one.join(" "));
        let asks = AGAIN.iter().any(|cue| joined.contains(&format!(" {cue} "))) || AGAIN_LAST.iter().any(|cue| joined.ends_with(&format!(" {cue} ")));
        if one.len() <= 8 && asks {
            gone[index] = true;
            found.push(of_words(words, range(index), duration, Reason::Retake, Strength::Normal));
        }
    }
    for index in 0..sentences.len() {
        if gone[index] || said[index].len() < 2 {
            continue;
        }
        let one = &said[index];
        for later in index + 1..sentences.len().min(index + 1 + TAKES_AHEAD) {
            if gone[later] {
                continue;
            }
            let other = &said[later];
            let same_start = one.iter().zip(other).take_while(|(a, b)| a == b).count();
            // Given up: broken off, and the next one begins with the same words and goes further.
            let given_up = later == index + 1 && same_start >= 2 && one.len() <= other.len() && breaks_off(&sentences[index].text) && (same_start == one.len() || same_start >= 3);
            let again = one.len() >= 4 && other.len() >= 4 && shared(one, other) as f64 / one.len().max(other.len()) as f64 >= SAME_TAKE;
            if !given_up && !again {
                continue;
            }
            // The later take is kept, unless it broke off and the earlier one did not.
            let worse = if !given_up && breaks_off(&sentences[later].text) && !breaks_off(&sentences[index].text) { later } else { index };
            if !given_up && !breaks_off(&sentences[worse].text) && (shared(one, other) as f64) < SAID_AGAIN * said[worse].len() as f64 {
                continue;
            }
            gone[worse] = true;
            let reason = if given_up { Reason::FalseStart } else { Reason::Retake };
            found.push(of_words(words, range(worse), duration, reason, Strength::Normal));
            break;
        }
    }
}

/// "like", "you know" and the rest between two commas: cut only when the person asks for a hard cut.
fn padding(words: &[Word], duration: f64, found: &mut Vec<Candidate>) {
    for first in 1..words.len() {
        if !words[first - 1].text.ends_with(',') {
            continue;
        }
        for length in 1..=2 {
            let Some(run) = words.get(first..first + length) else { break };
            let said = run.iter().map(|word| plain(&word.text)).collect::<Vec<_>>().join(" ");
            if run[length - 1].text.ends_with(',') && PADDING.contains(&said.as_str()) {
                found.push(of_words(words, (first, first + length - 1), duration, Reason::Filler, Strength::Strong));
            }
        }
    }
}
