//! Picking with no model: for a self-hosted install that has no key (see `model::heuristic`).
//!
//! The moment map (loud stretches, raised voices, quick-fire talk, exclamations and questions: see `moments`) says where the video is
//! lively. Each moment becomes a clip that starts on the sentence it falls in (one sentence earlier when that sentence is only the
//! answer to a question, or carries on from the one before with "and", "but", "so"), and runs on whole sentences to a length in the
//! range asked for, ending on a sentence that closes with a full stop, a question mark or an exclamation mark when there is one in
//! reach. The rest of picking (length checks, sponsor words, overlaps, the ranking, the opening checks) is unchanged.
//!
//! What this cannot do, and a model does: judge a hook, tell whether the thought is finished, write a title (the title is the first
//! words), find the punchlines and the words to highlight.

use super::{windows::Window, Candidate, Category, HookType, LengthKind, Scores, Settled};
use crate::moments::Moment;
use crate::music::Mood;
use crate::speech::Sentence;

/// The clips of one window: for each kind asked for, up to the number wanted (and one more, since the checks drop some).
pub fn clips(
    sentences: &[Sentence],
    moments: &[Moment],
    settled: &Settled,
    window: &Window,
    wanted: &[(Option<LengthKind>, usize)],
) -> Vec<Candidate> {
    let (low, high) = (*window.numbers.start() - 1, *window.numbers.end() - 1);
    if sentences.is_empty() || low > high || high >= sentences.len() {
        return Vec::new();
    }
    let strongest = moments
        .iter()
        .map(|moment| moment.score)
        .fold(f32::MIN_POSITIVE, f32::max);
    let mut here: Vec<&Moment> = moments
        .iter()
        .filter(|moment| moment.start >= window.from - 1.0 && moment.start < window.until)
        .collect();
    here.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut found = Vec::new();
    for (kind, count) in wanted {
        let (shortest, longest) = settled.range(*kind);
        let target = ((shortest + longest) / 2.0).min(45.0).max(shortest);
        let mut got = 0;
        for moment in &here {
            if got >= *count {
                break;
            }
            let Some((first, last)) = span(
                sentences,
                (low, high),
                moment.start,
                (shortest, longest),
                target,
            ) else {
                continue;
            };
            if taken.iter().any(|(a, b)| first <= *b && last >= *a) {
                continue;
            }
            taken.push((first, last));
            got += 1;
            found.push(candidate(
                sentences,
                (first, last),
                moment,
                strongest,
                *kind,
                settled,
            ));
        }
    }
    found
}

/// The sentences (0-based, inclusive) of a clip about the moment at `at` seconds, or none when the window has not enough around it.
fn span(
    sentences: &[Sentence],
    (low, high): (usize, usize),
    at: f64,
    (shortest, longest): (f64, f64),
    target: f64,
) -> Option<(usize, usize)> {
    let mut first = (low..=high)
        .rev()
        .find(|&index| sentences[index].start <= at)
        .unwrap_or(low);
    // Only the answer to a question, or the middle of a sentence's thought: the clip opens one sentence earlier.
    if first > low
        && (sentences[first - 1].text.trim_end().ends_with('?')
            || carries_on(&sentences[first].text))
    {
        first -= 1;
    }
    let length = |last: usize| sentences[last].end - sentences[first].start;
    let mut last = first;
    while last < high && length(last) < target {
        last += 1;
    }
    // Over the longest: shorter, down to one sentence.
    while last > first && length(last) > longest {
        last -= 1;
    }
    // Not at the end of a thought: on to one that is, if it fits.
    while last < high && !closes(&sentences[last].text) && length(last + 1) <= longest {
        last += 1;
    }
    (length(last) >= shortest && length(last) <= longest).then_some((first, last))
}

fn closes(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?'])
}

fn carries_on(text: &str) -> bool {
    let first = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_matches(|c: char| !c.is_alphanumeric());
    ["and", "but", "so", "because", "which", "then", "or", "that"]
        .iter()
        .any(|word| first.eq_ignore_ascii_case(word))
}

fn candidate(
    sentences: &[Sentence],
    (first, last): (usize, usize),
    moment: &Moment,
    strongest: f32,
    kind: Option<LengthKind>,
    settled: &Settled,
) -> Candidate {
    let lively = ((moment.score / strongest).clamp(0.0, 1.0) * 8.0).round() as u8 + 2;
    let opening = sentences[first].text.trim();
    let question = opening.ends_with('?');
    let hook = if question || opening.chars().any(|c| c.is_ascii_digit()) {
        7
    } else {
        5
    };
    let said = sentences[first..=last]
        .iter()
        .map(|sentence| sentence.text.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let sponsor = [
        "sponsor",
        "subscribe",
        "brought to you by",
        "promo code",
        "link in the description",
    ]
    .iter()
    .any(|word| said.contains(word));
    let category = if said.contains("haha") || said.contains("laugh") {
        Category::Funny
    } else if moment
        .reasons
        .iter()
        .any(|reason| reason.contains("exclam"))
    {
        Category::Freakout
    } else {
        Category::Discovery
    };
    let category = if settled.categories.contains(&category) {
        category
    } else {
        settled.categories.first().copied().unwrap_or(category)
    };
    Candidate {
        first: first + 1,
        last: last + 1,
        category,
        scores: Scores {
            hook,
            moment: lively,
            stands_alone: 5,
            energy: lively,
            share: lively.saturating_sub(1).max(1),
        },
        title: title(opening),
        short_title: String::new(),
        reason: format!(
            "Offline picker (no AI model): {}.",
            if moment.reasons.is_empty() {
                "a lively stretch".to_string()
            } else {
                moment.reasons.join(", ")
            }
        ),
        hook_type: Some(if question {
            HookType::Question
        } else {
            HookType::Other
        }),
        length_kind: kind,
        share_reason: String::new(),
        on_topic: None,
        mood: Some(Mood::Chill),
        punchlines: Vec::new(),
        best_moment: None,
        joke: None,
        story: None,
        keywords: Vec::new(),
        sponsor_or_intro: sponsor,
        risky: false,
    }
}

/// The first words of the opening sentence, up to 70 letters, cut between words.
fn title(opening: &str) -> String {
    let text = opening.trim().trim_end_matches(['.', ',', ';', ':']);
    if text.chars().count() <= 70 {
        return text.to_string();
    }
    let cut: String = text.chars().take(70).collect();
    match cut.rsplit_once(' ') {
        Some((words, _)) => words.trim_end_matches([',', ';', ':']).to_string(),
        None => cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sentence every 6 seconds, 5 long; the odd ones are questions.
    fn talk(count: usize) -> Vec<Sentence> {
        (0..count)
            .map(|at| Sentence {
                text: if at % 5 == 0 {
                    format!("Is sentence {} here?", at + 1)
                } else {
                    format!("Sentence {} goes on.", at + 1)
                },
                start: at as f64 * 6.0,
                end: at as f64 * 6.0 + 5.0,
                first_word: 0,
                word_count: 1,
            })
            .collect()
    }

    fn moment(start: f64, score: f32) -> Moment {
        Moment {
            start,
            end: start + 8.0,
            score,
            reasons: vec!["raised voice".into()],
        }
    }

    fn settled() -> Settled {
        crate::picks::Options::default()
            .settle(600.0, "podcast")
            .unwrap()
    }

    #[test]
    fn a_clip_is_whole_sentences_in_the_length_range_about_the_moment_and_the_best_moment_comes_first(
    ) {
        let sentences = talk(60);
        let window = Window {
            numbers: 1..=60,
            from: 0.0,
            until: 359.0,
        };
        let moments = [moment(100.0, 2.0), moment(250.0, 4.0)];
        let found = clips(&sentences, &moments, &settled(), &window, &[(None, 2)]);
        assert_eq!(found.len(), 2);
        for clip in &found {
            let seconds = sentences[clip.last - 1].end - sentences[clip.first - 1].start;
            assert!((20.0..=60.0).contains(&seconds), "{seconds}");
            assert!(!clip.title.is_empty() && clip.title.chars().count() <= 90);
        }
        // 250 s is in sentence 42 (index 41), which is not a question, so it opens there.
        assert!(found[0].first <= 42 && found[0].last >= 42);
        assert!(found[0].scores.moment > found[1].scores.moment);
        assert!(found[0].last < found[1].first || found[1].last < found[0].first);
    }

    #[test]
    fn a_clip_opens_on_the_question_an_answer_belongs_to() {
        let sentences = talk(60);
        let window = Window {
            numbers: 1..=60,
            from: 0.0,
            until: 359.0,
        };
        // 61 s is in sentence 11 (index 10), a question; 67 s is sentence 12, its answer.
        let found = clips(
            &sentences,
            &[moment(67.0, 3.0)],
            &settled(),
            &window,
            &[(None, 1)],
        );
        assert_eq!(found[0].first, 11);
    }

    #[test]
    fn a_window_too_short_for_the_range_gives_nothing() {
        let sentences = talk(1);
        let window = Window {
            numbers: 1..=1,
            from: 0.0,
            until: 5.0,
        };
        assert!(clips(
            &sentences,
            &[moment(6.0, 1.0)],
            &settled(),
            &window,
            &[(None, 1)]
        )
        .is_empty());
    }

    #[test]
    fn a_sponsor_read_is_marked_and_a_long_opening_sentence_is_a_short_title() {
        assert_eq!(title(&"word ".repeat(30)).split(' ').count(), 14);
        let mut sentences = talk(30);
        sentences[4].text = "This video is brought to you by a sponsor.".into();
        let window = Window {
            numbers: 1..=30,
            from: 0.0,
            until: 179.0,
        };
        let found = clips(
            &sentences,
            &[moment(24.0, 1.0)],
            &settled(),
            &window,
            &[(None, 1)],
        );
        assert!(found[0].sponsor_or_intro);
    }
}
