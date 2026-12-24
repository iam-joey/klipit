//! "Would a viewer laugh or replay this?" for a gaming pick, from more than the model's say.
//!
//! The model names the joke (its line, its kind, why it is funny) and rates it 0 to 10. This checks that against the stream: the chat's
//! laughs at the stream's measured delay after the joke (LMAO, 💀, 😂, XD, "hahaha", "bhai 😂"), the streamer's own laugh, and how fast the
//! chat answers. The picks are then ordered by the total with that said in its adjustments, so a moment that is only loud no longer beats a
//! line that lands, and a calm streamer whose humour is in what he says is picked for the line.

use super::windows::Signals;
use crate::picks::{Adjustment, Joke, JokeKind, Pick};

/// The most points the evidence adds or takes off a total.
const MOST_UP: f32 = 2.5;
const MOST_DOWN: f32 = 1.5;
/// The model's laugh score of an ordinary funny clip: above it adds, below it takes off.
const MIDDLE: f32 = 5.0;

/// What the stream says about a joke, from 0 to 1 each.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Evidence {
    /// How much of the chat's answer (at the measured delay) is laughs, and how much faster than usual it comes.
    pub chat: f32,
    /// The share of the chat's messages in the answer that laugh, as it is, for the report.
    pub chat_share: f32,
    /// The streamer's own laugh in the seconds round the joke's end (the sound's laugh sign, as far as the chat bears it out).
    pub laughs: f32,
    /// Whether there was a chat at all.
    pub has_chat: bool,
}

/// The evidence for a joke that ends at `end` (seconds of the stream).
pub fn evidence(signals: &Signals, joke: &Joke) -> Evidence {
    let mut found = Evidence::default();
    let delay = signals.delay();
    if let Some(chat) = &signals.chat {
        found.has_chat = true;
        // The crowd answers `delay` seconds after the line is said and goes on for a few seconds.
        let from = ((joke.end + delay - 2.0).max(0.0)) as usize;
        let to = ((joke.end + delay + 7.0) as usize).min(chat.seconds());
        if from < to {
            let sum = |values: &[f32]| values[from..to].iter().sum::<f32>();
            let messages = sum(&chat.messages);
            let speed = chat.speed[from..to].iter().copied().fold(0.0f32, f32::max);
            if messages >= 4.0 {
                let share = sum(&chat.laugh) / messages;
                found.chat_share = share;
                // 10% laughs is nothing, 35% is a crowd; and the chat has to be coming faster than usual to count in full.
                let crowd = ((share - 0.08) / 0.27).clamp(0.0, 1.0);
                let rise = ((speed - 1.15) / 1.5).clamp(0.0, 1.0);
                found.chat = crowd * (0.4 + 0.6 * rise);
            }
        }
    }
    let audio = &signals.audio;
    let (from, to) = (
        ((joke.end - 1.0).max(0.0)) as usize,
        ((joke.end + 4.0) as usize).min(audio.laugh.len()),
    );
    if from < to {
        let weight = signals.lag.map_or(1.0, |lag| lag.signs[3]);
        found.laughs =
            (audio.laugh[from..to].iter().copied().fold(0.0f32, f32::max) * weight).clamp(0.0, 1.0);
    }
    found
}

/// The points the model's score and the evidence give a pick, with the reason in words.
pub fn points(joke: &Joke, evidence: &Evidence) -> (f32, String) {
    let model = (f32::from(joke.laugh) - MIDDLE) * 0.3;
    let crowd = if evidence.has_chat {
        1.0 * evidence.chat
    } else {
        0.0
    };
    let laugh = 0.5 * evidence.laughs;
    // A joke of the words is worth more when the chat bears it out; a chat that is silent about a joke rated high takes a little off.
    let silent = if evidence.has_chat && evidence.chat < 0.05 && joke.laugh >= 7 {
        -0.3
    } else {
        0.0
    };
    let total = (model + crowd + laugh + silent).clamp(-MOST_DOWN, MOST_UP);
    let mut said = vec![format!(
        "{} {}/10: \"{}\"",
        kind_word(joke.kind),
        joke.laugh,
        short(&joke.line)
    )];
    if evidence.has_chat {
        if evidence.chat > 0.05 {
            said.push(format!(
                "chat laughs {:.0}% at the stream's delay after it",
                100.0 * evidence.chat_share
            ));
        } else {
            said.push("the chat does not laugh at it".to_string());
        }
    }
    if evidence.laughs >= 0.25 {
        said.push("the streamer laughs".to_string());
    }
    (total, format!("funny: {}", said.join("; ")))
}

fn kind_word(kind: JokeKind) -> &'static str {
    match kind {
        JokeKind::ChatLaugh => "chat laugh",
        other => other.name(),
    }
}

fn short(line: &str) -> String {
    let line = line.trim();
    if line.chars().count() <= 70 {
        line.to_string()
    } else {
        format!("{}…", line.chars().take(69).collect::<String>())
    }
}

/// Adds the evidence of the stream to each pick's total (and says so in its adjustments), then puts the picks in order of their totals.
pub fn apply(picks: &mut [Pick], signals: &Signals) {
    for pick in picks.iter_mut() {
        let Some(joke) = &pick.joke else {
            continue;
        };
        let (points, reason) = points(joke, &evidence(signals, joke));
        pick.total = (pick.total + points).clamp(0.0, 10.0);
        pick.nudge += points;
        pick.adjustments.push(Adjustment { points, reason });
    }
    picks.sort_by(|a, b| b.total.total_cmp(&a.total).then(a.first.cmp(&b.first)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaming::audio;
    use crate::gaming::chat::Track;

    fn joke(laugh: u8, end: f64) -> Joke {
        Joke {
            kind: JokeKind::Roast,
            line: "tum toh gaadi se bhi slow ho".into(),
            why: "roasts chat's speed".into(),
            laugh,
            on_screen: String::new(),
            start: end - 3.0,
            end,
        }
    }

    fn signals(laugh_at: Option<usize>) -> Signals {
        let n = 200;
        let mut audio = audio::Track {
            level: vec![-30.0; n],
            jump: vec![0.0; n],
            loud: vec![0.0; n],
            scream: vec![0.0; n],
            laugh: vec![0.0; n],
            burst: vec![0.0; n],
        };
        if let Some(at) = laugh_at {
            audio.laugh[at] = 0.9;
        }
        Signals {
            version: 1,
            seconds: n,
            audio,
            chat: None,
            visual: None,
            lag: None,
            looked: None,
            ..Default::default()
        }
    }

    fn with_chat(mut signals: Signals, laughing: bool) -> Signals {
        let n = signals.seconds;
        let mut chat = Track {
            messages: vec![2.0; n],
            laugh: vec![0.0; n],
            cheer: vec![0.0; n],
            groan: vec![0.0; n],
            speed: vec![1.0; n],
            heat: vec![0.0; n],
            total: 400,
        };
        if laughing {
            // The joke ends at 60 s and the chat answers 12 s later.
            for second in 70..80 {
                chat.messages[second] = 10.0;
                chat.laugh[second] = 6.0;
                chat.speed[second] = 3.0;
            }
        }
        signals.chat = Some(chat);
        signals
    }

    #[test]
    fn a_chat_that_laughs_at_the_stream_delay_after_the_line_adds_points_and_a_silent_one_takes_a_little_off(
    ) {
        let joke = joke(8, 60.0);
        let loud = with_chat(signals(Some(61)), true);
        let silent = with_chat(signals(None), false);
        let (up, reason) = points(&joke, &evidence(&loud, &joke));
        let (down, said) = points(&joke, &evidence(&silent, &joke));
        assert!(up > 1.5 && down < up - 1.0, "{up} {down}");
        assert!(
            reason.contains("chat laughs") && reason.contains("streamer laughs"),
            "{reason}"
        );
        assert!(said.contains("does not laugh"), "{said}");
    }

    #[test]
    fn a_low_model_score_takes_points_off_and_the_change_is_bounded() {
        let weak = joke(1, 60.0);
        let (points, _) = points(&weak, &Evidence::default());
        assert!(points < 0.0 && points >= -MOST_DOWN);
        let big = joke(10, 60.0);
        let (points, _) = super::points(&big, &evidence(&with_chat(signals(Some(61)), true), &big));
        assert!(points <= MOST_UP);
    }

    #[test]
    fn picks_are_put_in_order_of_their_new_totals_and_a_pick_without_a_joke_is_left() {
        use crate::gaming::shape::tests::a_pick_scored;
        let signals = with_chat(signals(None), true);
        let mut quiet = a_pick_scored(10.0, 40.0, 7.0);
        quiet.joke = Some(joke(2, 30.0));
        let mut funny = a_pick_scored(50.0, 80.0, 6.5);
        funny.joke = Some(joke(9, 60.0));
        let bare = a_pick_scored(100.0, 130.0, 6.0);
        let mut picks = vec![quiet, funny, bare];
        apply(&mut picks, &signals);
        assert_eq!(
            picks[0].start,
            50.0,
            "{:?}",
            picks.iter().map(|p| (p.start, p.total)).collect::<Vec<_>>()
        );
        assert!(picks[0]
            .adjustments
            .last()
            .unwrap()
            .reason
            .starts_with("funny:"));
        assert!(picks
            .iter()
            .find(|p| p.start == 100.0)
            .unwrap()
            .adjustments
            .is_empty());
    }
}
