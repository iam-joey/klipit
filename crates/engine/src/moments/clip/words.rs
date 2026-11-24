//! What the words and the sound under them say about a clip: which words are stressed, and where nothing is said.
//!
//! A word is stressed when it is louder than the words around it, when it is an exclamation or a punchline the model marked
//! when the clip was picked, or one of the keywords of the captions, and more so when it lands before a pause. Nothing here
//! asks a model anything. Silence is read from the gaps between words, and the sound says whether the gap is quiet or only
//! has no talk in it (music, a game, a laugh).

use super::series::{self, scaled};
use super::settings::{DeadAir, Emphasis};
use super::sound::{Levels, Loudness};
use crate::clips::ClipWord;
use crate::moments::words::phrase_matches;
use crate::speech::plain;

/// A word of a clip that is kept, with the stretch of the clip it is in.
#[derive(Debug, Clone, Copy)]
pub struct Said<'a> {
    pub word: &'a ClipWord,
    /// The kept part of the clip (counted from 0) the word is in: a pause is only measured between words of one part.
    pub part: usize,
}

/// What marks words out besides how loud they are.
#[derive(Debug, Default)]
pub struct Marks {
    /// Phrases that are exclamations, as written in the word list.
    pub exclamations: Vec<String>,
    /// The words the picking marked as the payoff of the clip: when each stretch starts and ends.
    pub punchlines: Vec<(f64, f64)>,
    /// The words the captions highlight, as plain lower-case words.
    pub keywords: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stress {
    pub start: f64,
    pub end: f64,
    pub strength: f32,
    pub reasons: Vec<&'static str>,
}

/// The stressed words and phrases of `words` (the kept words, in order).
pub fn emphasis(words: &[Said], sound: &Loudness, marks: &Marks, rules: &Emphasis) -> Vec<Stress> {
    let peaks: Vec<f32> = words
        .iter()
        .map(|said| {
            sound
                .peak(said.word.start, said.word.end)
                .unwrap_or(f32::MIN)
        })
        .collect();
    let spoken: Vec<String> = words.iter().map(|said| plain(&said.word.text)).collect();
    let mut exclaimed = vec![false; words.len()];
    for (first, last, _) in phrase_matches(&spoken, &marks.exclamations) {
        exclaimed[first..=last].fill(true);
    }
    let mut scored: Vec<Option<(f32, Vec<&'static str>)>> = Vec::with_capacity(words.len());
    for (at, said) in words.iter().enumerate() {
        let mut reasons: Vec<&'static str> = Vec::new();
        let mut score = 0.0;
        let mut add = |amount: f32, weight: f32, reason: &'static str| {
            if amount > 0.0 {
                score += amount * weight;
                reasons.push(reason);
            }
        };
        // Louder than the words around it, which is what the speaker's own level is at that moment.
        let around =
            &peaks[at.saturating_sub(rules.around)..(at + rules.around + 1).min(peaks.len())];
        let usual = series::middle(&mut around.to_vec());
        add(
            scaled(peaks[at] - usual, rules.louder.0, rules.louder.1),
            rules.weights.loud,
            "louder",
        );
        let gap_after = words
            .get(at + 1)
            .filter(|next| next.part == said.part)
            .map_or(0.0, |next| (next.word.start - said.word.end) as f32);
        add(
            scaled(gap_after, rules.pause.0, rules.pause.1),
            rules.weights.pause,
            "before a pause",
        );
        add(
            f32::from(exclaimed[at]),
            rules.weights.exclamation,
            "exclamation",
        );
        let punchline = marks
            .punchlines
            .iter()
            .any(|&(start, end)| said.word.start < end && said.word.end > start);
        add(f32::from(punchline), rules.weights.punchline, "punchline");
        add(
            f32::from(marks.keywords.contains(&spoken[at])),
            rules.weights.keyword,
            "keyword",
        );
        // A short word is only stressed for what it is (an exclamation), not because the voice is louder on it.
        let small = spoken[at].chars().count() < rules.shortest_word;
        let counts = score >= rules.least && !(small && !exclaimed[at] && !punchline);
        scored.push(counts.then_some((score.min(1.0), reasons)));
    }
    // Stressed words that follow each other are one phrase.
    let mut found: Vec<Stress> = Vec::new();
    let mut last: Option<usize> = None;
    for (at, entry) in scored.into_iter().enumerate() {
        let Some((score, reasons)) = entry else {
            continue;
        };
        let word = words[at].word;
        match (found.last_mut(), last) {
            (Some(phrase), Some(before))
                if before + 1 == at
                    && words[before].part == words[at].part
                    && word.start - phrase.end <= rules.join =>
            {
                phrase.end = word.end;
                phrase.strength = phrase.strength.max(score);
                for reason in reasons {
                    if !phrase.reasons.contains(&reason) {
                        phrase.reasons.push(reason);
                    }
                }
            }
            _ => found.push(Stress {
                start: word.start,
                end: word.end,
                strength: score,
                reasons,
            }),
        }
        last = Some(at);
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// Nobody speaks and there is hardly a sound.
    Silence,
    /// Nobody speaks, but something else is heard: music, a game, a laugh.
    NoTalk,
    /// A filler such as "um".
    Filler,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dead {
    pub start: f64,
    pub end: f64,
    pub strength: f32,
    pub gap: Gap,
}

/// The stretches of the kept `words` where nothing is said: the pauses between words and the fillers.
pub fn dead_air(
    words: &[Said],
    sound: &Loudness,
    levels: Levels,
    is_filler: &dyn Fn(&str) -> bool,
    rules: &DeadAir,
) -> Vec<Dead> {
    let mut found = Vec::new();
    for pair in words.windows(2) {
        let (before, after) = (pair[0], pair[1]);
        let (start, end) = (before.word.end, after.word.start);
        if before.part != after.part || end - start < rules.shortest {
            continue;
        }
        let heard = sound.between(start, end);
        let mean = heard.iter().sum::<f32>() / heard.len().max(1) as f32;
        let quiet = heard.is_empty() || mean <= levels.floor + rules.quiet_within;
        found.push(Dead {
            start,
            end,
            strength: scaled(
                (end - start) as f32,
                (rules.shortest * 0.5) as f32,
                rules.longest as f32,
            ) * if quiet { 1.0 } else { rules.noisy },
            gap: if quiet { Gap::Silence } else { Gap::NoTalk },
        });
    }
    for said in words.iter().filter(|said| is_filler(&said.word.text)) {
        found.push(Dead {
            start: said.word.start,
            end: said.word.end,
            strength: rules.filler,
            gap: Gap::Filler,
        });
    }
    found.sort_by(|a, b| a.start.total_cmp(&b.start));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moments::clip::settings::Settings;

    fn rules() -> Settings {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here")).unwrap()
    }

    fn word(text: &str, start: f64, end: f64) -> ClipWord {
        ClipWord {
            text: text.into(),
            start,
            end,
            confidence: 0.9,
            fix: None,
        }
    }

    fn said(words: &[ClipWord]) -> Vec<Said<'_>> {
        words.iter().map(|word| Said { word, part: 0 }).collect()
    }

    /// Ten seconds of sound at 16 kHz: quiet talk, with `loud` seconds louder.
    fn sound(loud: &[(f64, f64)]) -> Loudness {
        let samples: Vec<f32> = (0..160_000)
            .map(|at| {
                let t = at as f64 / 16_000.0;
                let level = if loud.iter().any(|&(from, to)| t >= from && t < to) {
                    0.4
                } else {
                    0.1
                };
                (t * 2.0 * std::f64::consts::PI * 200.0).sin() as f32 * level
            })
            .collect();
        Loudness::of(&samples, 0.0)
    }

    /// Words of half a second, one after another, from the second `from`.
    fn run_of(texts: &[&str], from: f64) -> Vec<ClipWord> {
        texts
            .iter()
            .enumerate()
            .map(|(at, text)| word(text, from + at as f64 * 0.5, from + at as f64 * 0.5 + 0.4))
            .collect()
    }

    #[test]
    fn a_word_much_louder_than_the_ones_around_it_is_stressed() {
        let rules = rules().emphasis;
        let words = run_of(
            &[
                "we", "walked", "into", "the", "terrible", "storm", "and", "left",
            ],
            1.0,
        );
        // "terrible" starts at 3.0.
        let found = emphasis(
            &said(&words),
            &sound(&[(3.0, 3.4)]),
            &Marks::default(),
            &rules,
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].start, found[0].end), (3.0, 3.4));
        assert_eq!(found[0].reasons, ["louder"]);
        assert!(emphasis(&said(&words), &sound(&[]), &Marks::default(), &rules).is_empty());
    }

    #[test]
    fn exclamations_punchlines_and_keywords_stress_words_that_are_not_louder() {
        let rules = rules().emphasis;
        let words = run_of(
            &[
                "so",
                "oh",
                "my",
                "god",
                "that",
                "was",
                "unbelievable",
                "really",
            ],
            1.0,
        );
        let marks = Marks {
            exclamations: vec!["oh my god".into()],
            punchlines: vec![(4.0, 4.4)],
            keywords: vec!["really".into()],
        };
        let found = emphasis(&said(&words), &sound(&[]), &marks, &rules);
        // "oh my god" is one phrase; "unbelievable" is the punchline; "really" is only a keyword, which is not enough.
        let heard: Vec<(f64, f64)> = found
            .iter()
            .map(|stress| (stress.start, stress.end))
            .collect();
        assert!(heard.contains(&(1.5, 2.9)), "{found:?}");
        assert!(heard.contains(&(4.0, 4.4)), "{found:?}");
        assert!(!heard.iter().any(|&(start, _)| start >= 4.4), "{found:?}");
    }

    #[test]
    fn a_short_word_is_not_stressed_just_for_being_loud() {
        let rules = rules().emphasis;
        let words = run_of(
            &[
                "we", "walked", "into", "a", "terrible", "storm", "and", "left",
            ],
            1.0,
        );
        let found = emphasis(
            &said(&words),
            &sound(&[(2.5, 2.9)]),
            &Marks::default(),
            &rules,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_pause_between_words_is_dead_air_if_it_is_quiet_and_less_so_if_something_is_heard() {
        let rules = rules();
        let words = [
            word("well", 1.0, 1.4),
            word("so", 2.6, 3.0),
            word("yes", 3.1, 3.4),
            word("no", 5.0, 5.3),
        ];
        // Quiet at 1.4 to 2.6 and at 3.4 to 5.0: both gaps are silence, the longer one is stronger.
        let quiet = Loudness::of(&vec![0.001; 160_000], 0.0);
        let found = dead_air(
            &said(&words),
            &quiet,
            quiet.levels(),
            &|_| false,
            &rules.dead_air,
        );
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|gap| gap.gap == Gap::Silence));
        assert!(found[1].strength > found[0].strength);
        // With sound under the first gap it is only a gap in the talk.
        let loud: Vec<f32> = (0..160_000)
            .map(|at| {
                if (22_400..41_600).contains(&at) {
                    0.3 * ((at as f32) * 0.05).sin()
                } else {
                    0.0005
                }
            })
            .collect();
        let sound = Loudness::of(&loud, 0.0);
        let found = dead_air(
            &said(&words),
            &sound,
            sound.levels(),
            &|_| false,
            &rules.dead_air,
        );
        assert_eq!(found[0].gap, Gap::NoTalk);
        assert_eq!(found[1].gap, Gap::Silence);
    }

    #[test]
    fn a_pause_is_not_measured_across_a_cut_and_a_filler_is_dead_air_by_itself() {
        let rules = rules();
        let words = [
            word("well", 1.0, 1.4),
            word("um", 1.5, 1.8),
            word("so", 4.0, 4.3),
        ];
        let mut across = said(&words);
        across[2].part = 1;
        let quiet = Loudness::of(&vec![0.001; 160_000], 0.0);
        let found = dead_air(
            &across,
            &quiet,
            quiet.levels(),
            &|text| text == "um",
            &rules.dead_air,
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].gap, found[0].start, found[0].end),
            (Gap::Filler, 1.5, 1.8)
        );
    }
}
