//! The chat replay of a YouTube live: when the crowd goes wild, the streamer just did something. The replay is a list of messages
//! with the second of the stream each was written at; how fast they come, and how many are laughs ("LMAO", "💀", "😂"), a cheer
//! ("W", "LETS GOOO") or a groan ("L", "RIP"), says which moments a crowd reacted to.
//!
//! The crowd is slower than the moment: people see it, then type. A chat spike is read as the payoff some seconds before it, as many
//! as [`super::lag`] measures for the stream (12 s on the two streams checked, not the 4 s first assumed).

use std::io::BufRead;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::problem::Problem;

/// The messages of this many seconds are counted together.
const WINDOW: usize = 5;
/// What is usual is the middle value of this many seconds each side.
const USUAL: usize = 150;

const LAUGH: [&str; 27] = [
    "lmao", "lmfao", "lol", "haha", "hahaha", "kek", "lul", "dead", "dying", "crying", "bruh",
    "bro", "💀", "😂", "🤣", "😭", "skull", "rofl", "lmaoo",
    // Also how Hindi and Hinglish chat laughs: "hahahaha", "xd", "hehe", "lolol", "bhai 😂" (the emoji), "😆", "😹".
    "hahahaha", "xd", "hehe", "ahaha", "lolol", "😆", "😹", "hasi",
];
const CHEER: [&str; 17] = [
    "w", "goat", "omg", "wtf", "pog", "pogers", "pogchamp", "letsgo", "insane", "crazy", "clip",
    "🔥", "😱", "🤯", "wow", "noway", "wooo",
];
const GROAN: [&str; 11] = [
    "l", "rip", "cooked", "oof", "yikes", "rekt", "f", "unlucky", "cringe", "🤡", "💔",
];

/// One message: the second of the stream and what it says, in lower case.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub at: f64,
    pub text: String,
}

/// The chat, second by second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Messages written in each second.
    pub messages: Vec<f32>,
    /// How many of them have a laugh, a cheer and a groan in them.
    pub laugh: Vec<f32>,
    pub cheer: Vec<f32>,
    pub groan: Vec<f32>,
    /// How many times faster than usual the messages of the five seconds around it come (1 is usual).
    pub speed: Vec<f32>,
    /// From 0 to 1: a burst of chat, with a lot of it laughs, cheers or groans.
    pub heat: Vec<f32>,
    /// How many messages the whole replay has.
    pub total: usize,
}

impl Track {
    pub fn seconds(&self) -> usize {
        self.heat.len()
    }

    /// The text for a stretch: "chat 4.2x usual, 60% laughs".
    pub fn describe(&self, from: usize, to: usize) -> Option<String> {
        let to = to.min(self.seconds());
        if from >= to {
            return None;
        }
        let range = from..to;
        let peak = range.clone().map(|s| self.speed[s]).fold(0.0f32, f32::max);
        let sum = |values: &[f32]| range.clone().map(|s| values[s]).sum::<f32>();
        let messages = sum(&self.messages);
        if peak < 1.5 || messages < 5.0 {
            return None;
        }
        let (laugh, cheer, groan) = (
            sum(&self.laugh) / messages,
            sum(&self.cheer) / messages,
            sum(&self.groan) / messages,
        );
        let mut kinds = Vec::new();
        if laugh >= 0.08 {
            kinds.push(format!("{:.0}% laughs (LMAO, 💀, 😂)", 100.0 * laugh));
        }
        if cheer >= 0.08 {
            kinds.push(format!("{:.0}% cheers (W, OMG, LETS GO)", 100.0 * cheer));
        }
        if groan >= 0.08 {
            kinds.push(format!("{:.0}% groans (L, RIP)", 100.0 * groan));
        }
        Some(format!(
            "chat {peak:.1}x faster than usual{}",
            if kinds.is_empty() {
                String::new()
            } else {
                format!(", {}", kinds.join(", "))
            }
        ))
    }
}

/// The text of a message line of the replay, in lower case, with each emoji as its character or its short name.
fn text_of(renderer: &Value) -> String {
    let mut text = String::new();
    for run in renderer["message"]["runs"].as_array().into_iter().flatten() {
        if let Some(words) = run["text"].as_str() {
            text.push_str(words);
        } else if let Some(emoji) = run.get("emoji") {
            let id = emoji["emojiId"].as_str().unwrap_or_default();
            // A standard emoji's id is the character; a channel's own has an id of letters, and a short name.
            if !id.is_empty() && !id.is_ascii() {
                text.push_str(id);
            } else if let Some(name) = emoji["shortcuts"][0].as_str() {
                text.push_str(name.trim_matches(':'));
            }
        }
        text.push(' ');
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The messages of the chat replay saved by yt-dlp (`--write-subs --sub-langs live_chat`): one JSON object a line. A line that is not JSON (or not
/// text) is skipped. `cancel` stops it every so many lines.
pub fn read(file: &Path, cancel: &AtomicBool) -> Result<Vec<Message>> {
    let mut reader = std::io::BufReader::new(
        std::fs::File::open(file)
            .with_context(|| format!("the chat replay {} is not there", file.display()))?,
    );
    let mut messages = Vec::new();
    let mut line = Vec::new();
    for number in 0usize.. {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if number % 20_000 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(Problem::cancelled().into());
        }
        let Ok(entry) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let Some(replay) = entry.get("replayChatItemAction") else {
            continue;
        };
        let at = replay["videoOffsetTimeMsec"]
            .as_str()
            .and_then(|text| text.parse::<f64>().ok())
            .unwrap_or(f64::NAN)
            / 1000.0;
        if !at.is_finite() || at < 0.0 {
            continue;
        }
        for action in replay["actions"].as_array().into_iter().flatten() {
            let item = &action["addChatItemAction"]["item"];
            for kind in ["liveChatTextMessageRenderer", "liveChatPaidMessageRenderer"] {
                if let Some(renderer) = item.get(kind) {
                    messages.push(Message {
                        at,
                        text: text_of(renderer),
                    });
                }
            }
        }
    }
    Ok(messages)
}

/// A word with each run of the same letter made one: "lmaooo" is "lmao", "wwww" is "w".
fn collapsed(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        if out.chars().last() != Some(c) {
            out.push(c);
        }
    }
    out
}

/// The words of a message: runs of letters, numbers and the emoji that count, with an apostrophe inside a word ("he'll" is one word, not a groan "l").
fn words_of(text: &str) -> impl Iterator<Item = &str> {
    let is_emoji = |c: char| "💀😂🤣😭🔥😱🤯🤡💔😆😹".contains(c);
    text.split(move |c: char| !c.is_alphanumeric() && !is_emoji(c) && c != '\'' && c != '’')
        .filter(|word| !word.is_empty())
}

/// Whether a word is a laugh by its shape: "haha", "hahah", "ahahah", "hahahahaha" (four or more letters, "h" and "a" taking turns).
fn laughs_in_shape(word: &str) -> bool {
    let letters: Vec<char> = word.chars().collect();
    letters.len() >= 4 && letters.iter().all(|c| matches!(c, 'h' | 'a')) && letters.windows(2).all(|pair| pair[0] != pair[1])
}

fn has_any(text: &str, words: &[&str]) -> bool {
    let is_emoji = |c: char| "💀😂🤣😭🔥😱🤯🤡💔😆😹".contains(c);
    words_of(text)
        .any(|word| words.contains(&word) || words.contains(&collapsed(word).as_str()))
        || words
            .iter()
            .any(|w| w.chars().any(is_emoji) && text.contains(w))
}

/// The chat as a second-by-second track over `seconds` seconds of stream.
pub fn track(messages: &[Message], seconds: usize) -> Track {
    let mut out = Track {
        messages: vec![0.0; seconds],
        laugh: vec![0.0; seconds],
        cheer: vec![0.0; seconds],
        groan: vec![0.0; seconds],
        speed: vec![1.0; seconds],
        heat: vec![0.0; seconds],
        total: messages.len(),
    };
    for message in messages {
        let second = message.at as usize;
        if second >= seconds {
            continue;
        }
        out.messages[second] += 1.0;
        out.laugh[second] += f32::from(u8::from(has_any(&message.text, &LAUGH) || words_of(&message.text).any(laughs_in_shape)));
        out.cheer[second] += f32::from(u8::from(has_any(&message.text, &CHEER)));
        out.groan[second] += f32::from(u8::from(has_any(&message.text, &GROAN)));
    }
    // Messages in the window around each second, and what is usual for it.
    let counts = windowed(&out.messages, WINDOW);
    let usual = usual_of(&counts, USUAL);
    let (laughs, cheers, groans) = (
        windowed(&out.laugh, WINDOW),
        windowed(&out.cheer, WINDOW),
        windowed(&out.groan, WINDOW),
    );
    for second in 0..seconds {
        // At least one message in a window is the usual, so a quiet chat does not make one message a spike.
        let speed = (counts[second] + 1.0) / (usual[second].max(1.0) + 1.0);
        out.speed[second] = speed;
        let rise = ((speed - 1.6) / 3.0).clamp(0.0, 1.0);
        // How much of the burst is a laugh, a cheer or a groan; a spike of plain chatter is worth less.
        let reacting = ((laughs[second] + cheers[second] + groans[second])
            / counts[second].max(1.0))
        .clamp(0.0, 1.0);
        let enough = (counts[second] / 8.0).clamp(0.0, 1.0);
        out.heat[second] = rise * (0.55 + 0.45 * (reacting / 0.35).clamp(0.0, 1.0)) * enough;
    }
    out
}

/// The sum of `values` over the `width` seconds around each second.
fn windowed(values: &[f32], width: usize) -> Vec<f32> {
    let half = width / 2;
    let mut prefix = vec![0.0f32; values.len() + 1];
    for (at, value) in values.iter().enumerate() {
        prefix[at + 1] = prefix[at] + value;
    }
    (0..values.len())
        .map(|at| prefix[(at + half + 1).min(values.len())] - prefix[at.saturating_sub(half)])
        .collect()
}

/// The middle value of `radius` seconds each side, sampled every five seconds and held (the chat is slow to change).
fn usual_of(values: &[f32], radius: usize) -> Vec<f32> {
    let step = 5;
    let mut sampled = Vec::new();
    let mut around: Vec<f32> = Vec::new();
    let mut at = 0;
    while at < values.len() {
        around.clear();
        around.extend(
            values[at.saturating_sub(radius)..(at + radius + 1).min(values.len())]
                .iter()
                .step_by(2),
        );
        let middle = around.len() / 2;
        sampled.push(*around.select_nth_unstable_by(middle, f32::total_cmp).1);
        at += step;
    }
    (0..values.len())
        .map(|at| sampled[(at / step).min(sampled.len() - 1)])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(offset: &str, runs: Value) -> String {
        json!({"replayChatItemAction": {"videoOffsetTimeMsec": offset, "actions": [{"addChatItemAction": {"item": {"liveChatTextMessageRenderer": {"message": {"runs": runs}}}}}]}}).to_string()
    }

    #[test]
    fn a_replay_file_gives_the_messages_with_their_second_and_their_emoji_as_characters() {
        let file = std::env::temp_dir().join(format!("clipkit-chat-{}.json", std::process::id()));
        let lines = [
            line("12500", json!([{"text": "LMAOOO "}, {"emoji": {"emojiId": "💀", "shortcuts": [":skull:"]}}])),
            line("-3000", json!([{"text": "before the stream"}])),
            line("90000", json!([{"emoji": {"emojiId": "UCabc/xyz", "shortcuts": [":yt-bonk:"]}}])),
            "not json".to_string(),
            "\u{ff}\u{ff} not text".to_string(),
            json!({"replayChatItemAction": {"videoOffsetTimeMsec": "5000", "actions": [{"addChatItemAction": {"item": {"liveChatViewerEngagementMessageRenderer": {}}}}]}}).to_string(),
        ];
        std::fs::write(&file, lines.join("\n")).unwrap();
        let messages = read(&file, &AtomicBool::new(false)).unwrap();
        std::fs::remove_file(&file).ok();
        assert_eq!(messages.len(), 2);
        assert_eq!(
            (messages[0].at, messages[0].text.as_str()),
            (12.5, "lmaooo 💀")
        );
        assert_eq!(messages[1].text, "yt-bonk");
    }

    #[test]
    fn laughs_cheers_and_groans_are_known_by_their_words_and_stretched_letters() {
        assert!(has_any("lmaooooo", &LAUGH));
        assert!(has_any("he is dead 💀", &LAUGH));
        // How Hindi and Hinglish chat laughs.
        for text in ["hahahaha", "XD", "bhai 😂", "ye kya tha 😹😹", "lolol"] {
            assert!(has_any(&text.to_lowercase(), &LAUGH), "{text}");
        }
        assert!(!has_any("bhai kya khel hai", &LAUGH));
        assert!(
            has_any("wwww", &["w"]) && has_any("w streamer", &CHEER) && has_any("poggers", &CHEER)
        );
        assert!(has_any("rip bro", &GROAN) && has_any("l", &GROAN));
        assert!(!has_any("what a wonderful day", &["w", "l"]));
    }

    #[test]
    fn a_burst_of_laughs_in_a_steady_chat_is_hot_and_an_empty_chat_is_not() {
        // One message a second for ten minutes, and from 300 to 306 s thirty a second, most of them laughs.
        let mut messages = Vec::new();
        for second in 0..600 {
            let count = if (300..306).contains(&second) { 30 } else { 1 };
            for _ in 0..count {
                let text = if (300..306).contains(&second) {
                    "lmao 💀"
                } else {
                    "hello"
                };
                messages.push(Message {
                    at: f64::from(second),
                    text: text.into(),
                });
            }
        }
        let found = track(&messages, 600);
        assert!(found.heat[303] > 0.8, "{}", found.heat[303]);
        assert!(found.heat[100] < 0.05);
        let text = found.describe(300, 306).unwrap();
        assert!(text.contains("laughs"), "{text}");
        assert!(found.describe(50, 60).is_none());
        // Nothing said, nothing hot.
        assert!(track(&[], 100).heat.iter().all(|h| *h == 0.0));
    }

    #[test]
    fn a_contraction_is_not_a_groan_and_a_laugh_is_known_by_its_shape() {
        assert!(!has_any("he'll win", &GROAN) && !has_any("i'll clip that", &GROAN));
        assert!(has_any("lll", &GROAN) && has_any("l", &GROAN), "a groan that is a letter said more than once still is one");
        let laughed = |text: &str| track(&[Message { at: 0.0, text: text.into() }], 5).laugh[0] > 0.0;
        assert!(laughed("hahahahaha") && laughed("hahah") && laughed("ahahah") && laughed("so haha funny"));
        assert!(!laughed("ha") && !laughed("hahh") && !laughed("haaah") && !laughed("hello"));
    }

    #[test]
    fn a_busy_chat_that_is_always_busy_has_no_spikes() {
        let messages: Vec<Message> = (0..600 * 20)
            .map(|i| Message {
                at: f64::from(i) / 20.0,
                text: "lol".into(),
            })
            .collect();
        let found = track(&messages, 600);
        assert!(found.heat.iter().all(|h| *h < 0.1));
    }
}
