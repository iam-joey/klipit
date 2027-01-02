//! The clean look of "Edit my video": the few words it opens with, and punch-ins on the starts of sentences in place of
//! the zooms that hide jump cuts. The captions' part (two to four words, one of them highlighted) is drawn by
//! `packages/captions`, and the framing (`layouts::plan`) drops a punch-in where the person is already close.

use std::collections::{BTreeMap, BTreeSet};

use crate::clips::{self, Span};
use super::{JUMP, ZOOM_APART};
use crate::speech::{ms, Sentence, Word};

/// How close a punch-in comes.
pub const PUNCH: f64 = 1.15;
/// A punch in, or back out, no sooner and no later than this after the last one (seconds of the finished video).
const LEAST: f64 = 4.0;
const MOST: f64 = 8.0;
/// None this close to the end: it would not be seen.
const END: f64 = 1.5;
/// A gap before a word that reads as a breath.
const BREATH: f64 = 0.15;

/// In and out in turn, each 4 to 8 seconds after the last: on the start of a sentence, else after a breath or a comma,
/// else on any word, and so never inside one. A jump cut is hidden by the next of them: it is made exactly on the cut.
pub(super) fn punches(kept: &[Span], words: &[Word], sentences: &[Sentence]) -> Vec<clips::Zoom> {
    let starts: BTreeSet<usize> = sentences.iter().map(|sentence| sentence.first_word).collect();
    // Each kept word: when it is said in the finished video, how good a place it is, and when it is in the recording.
    let mut said: Vec<(f64, u8, f64)> = Vec::new();
    let mut before = 0.0;
    for span in kept {
        for (place, word) in words.iter().enumerate().filter(|(_, word)| word.start >= span.start && word.start < span.end) {
            let rank = match place.checked_sub(1).map(|last| &words[last]) {
                None => 0,
                Some(_) if starts.contains(&place) => 2,
                Some(last) if word.start - last.end >= BREATH || last.text.ends_with(',') => 1,
                Some(_) => 0,
            };
            said.push((before + word.start - span.start, rank, word.start));
        }
        before += span.seconds();
    }
    // The jump cuts: when each is in the finished video, and where the recording goes on after it (kept as it is: a step rounded to after
    // the start of its stretch would be eased into, a frame late).
    let mut jumps = kept.windows(2).scan(0.0, |clock, pair| {
        *clock += pair[0].seconds();
        Some((*clock, pair[1].start, pair[1].start - pair[0].end))
    }).filter(|(.., jumped)| *jumped >= JUMP).peekable();
    let mut steps: Vec<clips::Zoom> = Vec::new();
    let (mut last, mut close) = (0.0, false);
    loop {
        // No punch so soon before a cut that the cut could not change the picture again.
        let until = jumps.peek().map_or(f64::INFINITY, |(at, ..)| at - ZOOM_APART).min(before - END);
        let mut ahead = said.iter().filter(|(at, ..)| at - last >= LEAST && *at <= until).peekable();
        let (at, source) = match ahead.peek() {
            Some(&&first) => {
                // The best place in the window, the soonest of the best; after a long silence, the first there is.
                let (at, _, source) = ahead.take_while(|(at, ..)| at - last <= MOST).copied().reduce(|best, next| if next.1 > best.1 { next } else { best }).unwrap_or(first);
                (at, ms(source))
            }
            None => {
                let Some((at, source, _)) = jumps.next() else { return steps };
                // Nor on a cut this close to the end, where a punch would not be seen.
                if at > before - END {
                    return steps;
                }
                // Two cuts close together: the picture does not flick there and back.
                if at - last < ZOOM_APART {
                    continue;
                }
                (at, source)
            }
        };
        close = !close;
        steps.push(clips::Zoom { at: source, zoom: if close { PUNCH } else { 1.0 } });
        last = at;
    }
}

/// Words that are never highlighted: fillers, adverbs, pronouns, helping and everyday verbs, and the like in Hindi written in Roman letters.
const PLAIN: &str = "about absolutely actually after again almost also always amazing another anyone anything around away back basically because been before being better both called came cannot come comes coming could couple definitely didn does doing done down during each either else enough even ever every everyone everything exactly feel feeling find first from gave getting give goes going funny gonna good great guess guys happen happened happens have having hello here honestly into itself just kind know knows last least less like liked literally little look looked looking lots made make makes making many main maybe mean means might more most much must myself need needs never next nice nobody nothing obviously okay once only other others over people personally please pretty probably quite rather really right said same says seen should show since some someone something sometimes sort start started starting starts still stuff such super sure take takes taking tell telling than thank thanks that their them then there these they thing things think thinking this those though through time times today together told tomorrow tonight totally tried tries trying under until upon very want wanted wanting wants watch watching ways welcome well went were what whatever when where whether which while whole whom whose will with within without would yeah year years yesterday your yours yourself \
aapka aapke aapki aapko abhi accha agar andar apna apne apni baad baare baat baatein bada bade badi bahar bahot bahut batao bataye bhai bhot bilkul bohot chahiye chahe dekh dekhiye dekho ekjaampal example exampal dena deta dete diya gaya gayi hain hamara hamare hamesha hamko hoga hogi honge hota hote hoti humko isko iske jaaye jaisa jaise jata jate jati jaye jayega kabhi kaise kaisa karenge karega karegi karein karke karna karne karta karte karti kisi kiya kiye kuch kyaare kyunki kyun lekin lena leta lete liya liye matlab milta milti mein mera mere meri mujhe hisaab hisab pahla pahle pata pehla pehle phir raha rahe rahi raho sabhi saare saath sakta sakte sakti samajh samjho sirf thoda theek tumhara tumko unka unke unki uska uske uski usko waise wahan wala wale wali yaani yahan zyada";
/// Words that are numbers ("one" is left out: it is mostly "one of").
const NUMBERS: &str = "two three four five six seven eight nine ten eleven twelve fifteen twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million billion lakh crore percent double triple half hazaar";
/// Words that end in "ly" and are not adverbs.
const LY: &str = "apply assembly anomaly family italy monopoly rally reply supply";
/// The most words a video is given to highlight.
const MOST_HIGHLIGHTS: usize = 8;
/// A word with less than this going for it (said once and not stressed, say) is not highlighted.
const LEAST_SCORE: f64 = 1.0;

/// `text` as a word is matched: its letters, digits and apostrophes, small.
fn bare(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == '\'').collect()
}

/// What "vlog" and "vlogs" have in common.
fn stem(word: &str) -> &str {
    word.strip_suffix('s').filter(|rest| rest.len() > 3).unwrap_or(word)
}

fn listed(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|one| one == word)
}

fn number(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit()) || listed(NUMBERS, word)
}

/// Whether a word says something by itself.
fn says_something(word: &str) -> bool {
    number(word) || (word.chars().count() >= 4 && !word.contains('\'') && !listed(PLAIN, word) && (!word.ends_with("ly") || listed(LY, word)))
}

/// The words to highlight of what is `said`, the strongest first: numbers, the words of the opening line (`point`: what the talk is about),
/// those the talk comes back to, and those the speaker stresses (`stressed`, each with its strength). Never a filler. One form of each word.
pub(super) fn highlights<'a>(said: impl Iterator<Item = &'a str>, stressed: impl Iterator<Item = (&'a str, f32)>, point: &str) -> Vec<String> {
    // For each stem: how often each form of it is said, and how hard it is stressed at most.
    let mut found: BTreeMap<String, (BTreeMap<String, usize>, f32)> = BTreeMap::new();
    for word in said.map(bare).filter(|word| says_something(word)) {
        *found.entry(stem(&word).to_string()).or_default().0.entry(word).or_default() += 1;
    }
    for (text, strength) in stressed {
        if let Some((_, held)) = found.get_mut(stem(&bare(text))) {
            *held = held.max(strength);
        }
    }
    let point: BTreeSet<String> = point.split_whitespace().map(bare).map(|word| stem(&word).to_string()).collect();
    let mut best: Vec<(f64, usize, String)> = found
        .into_iter()
        .filter_map(|(root, (forms, strength))| {
            let count: usize = forms.values().sum();
            let form = forms.into_iter().max_by_key(|(_, count)| *count)?.0;
            let score = if number(&form) { 3.0 } else { 0.0 }
                + if point.contains(&root) { 2.5 } else { 0.0 }
                + if count > 1 { count.min(5) as f64 * 0.4 } else { 0.0 }
                // (Any stress counts, and a hard one for more.)
                + if strength > 0.0 { 0.6 + f64::from(strength) * 1.5 } else { 0.0 };
            (score >= LEAST_SCORE).then_some((score, count, form))
        })
        .collect();
    best.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
    best.into_iter().take(MOST_HIGHLIGHTS).map(|(_, _, word)| word).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word every half second; every twelfth starts a sentence.
    fn talk(count: usize) -> (Vec<Word>, Vec<Sentence>) {
        let words = (0..count).map(|n| Word { text: format!("w{n}"), start: n as f64 * 0.5, end: n as f64 * 0.5 + 0.4, confidence: 1.0 }).collect();
        let sentences = (0..count).step_by(12).map(|first| Sentence { text: String::new(), start: first as f64 * 0.5, end: first as f64 * 0.5 + 5.9, first_word: first, word_count: 12 }).collect();
        (words, sentences)
    }

    #[test]
    fn punches_go_in_and_out_on_sentence_starts_and_never_inside_a_word() {
        let (words, sentences) = talk(60);
        let steps = punches(&[Span { start: 0.0, end: 30.0 }], &words, &sentences);
        assert_eq!(steps.iter().map(|step| (step.at, step.zoom)).collect::<Vec<_>>(), [(6.0, PUNCH), (12.0, 1.0), (18.0, PUNCH), (24.0, 1.0), (28.0, PUNCH)]);
        // A stretch cut out moves the times of the finished video: each step is still on the start of a word of what is kept.
        let kept = [Span { start: 0.0, end: 5.0 }, Span { start: 11.0, end: 30.0 }];
        let steps = punches(&kept, &words, &sentences);
        let mut last = 0.0;
        for step in &steps {
            assert!(words.iter().any(|word| (word.start - step.at).abs() < 1e-9), "{}", step.at);
            let at = if step.at < 5.0 { step.at } else { step.at - 6.0 };
            assert!((LEAST..=MOST).contains(&(at - last)) && at <= 24.0 - END, "{at} after {last}");
            last = at;
        }
        assert!(!steps.is_empty());
        assert!(punches(&[Span { start: 0.0, end: 5.0 }], &words, &sentences).is_empty());
        // The picture changes on a jump cut, on the very moment the recording goes on; not on one that hardly jumps.
        let kept = [Span { start: 0.0, end: 14.0 }, Span { start: 16.25, end: 30.0 }];
        let steps = punches(&kept, &words, &sentences);
        let cut = steps.iter().position(|step| step.at == 16.25).expect("a step on the cut");
        assert_ne!(steps[cut].zoom, steps[cut - 1].zoom);
        let kept = [Span { start: 0.0, end: 14.0 }, Span { start: 14.1, end: 30.0 }];
        assert!(punches(&kept, &words, &sentences).iter().all(|step| step.at != 14.1));
        // Nor on a jump cut in the last moments.
        let kept = [Span { start: 0.0, end: 14.0 }, Span { start: 16.25, end: 17.25 }];
        let steps = punches(&kept, &words, &sentences);
        assert!(!steps.is_empty() && steps.iter().all(|step| step.at < 14.0), "{steps:?}");
    }

    #[test]
    fn numbers_the_point_and_what_comes_back_are_highlighted_and_never_a_filler() {
        let said = "I always really just studied for 9 years and the exams, the exams, those exams were totally nothing like studying honestly because that's medicine";
        let stressed = [("always", 0.9), ("really", 0.9), ("just", 0.8), ("honestly", 0.9), ("that's", 0.9), ("medicine", 0.9)];
        let chosen = highlights(said.split_whitespace(), stressed.into_iter(), "Nine years of study. Nothing left.");
        // The number, the word that comes back and the stressed one; no filler however hard it is said.
        assert_eq!(chosen, ["9", "medicine", "exams"]);
        // The words of the opening line are the point, whatever else is said once.
        assert_eq!(highlights("your comfort zone is a small place".split_whitespace(), std::iter::empty(), "Leave your comfort zone"), ["comfort", "zone"]);
        // One form of a word, and no more than a few.
        let many = (0..20).map(|n| format!("word{n} word{n} word{n}")).collect::<Vec<_>>().join(" ");
        assert_eq!(highlights(many.split_whitespace(), std::iter::empty(), "").len(), MOST_HIGHLIGHTS);
        assert_eq!(highlights("vlog vlogs vlogs".split_whitespace(), std::iter::empty(), ""), ["vlogs"]);
    }
}
