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

const LAUGH: &[&str] = &[
    "lmao",
    "lmfao",
    "lol",
    "haha",
    "hahaha",
    "kek",
    "lul",
    "dead",
    "dying",
    "crying",
    "bruh",
    "bro",
    "💀",
    "😂",
    "🤣",
    "😭",
    "skull",
    "rofl",
    "lmaoo",
    // Also how Hindi and Hinglish chat laughs: "hahahaha", "xd", "hehe", "lolol", "bhai 😂" (the emoji), "😆", "😹".
    "hahahaha",
    "xd",
    "hehe",
    "ahaha",
    "lolol",
    "😆",
    "😹",
    "hasi",
    // The names of the laughing emotes of Twitch and Kick chat.
    "kekw",
    "omegalul",
    "lulw",
    "pepelaugh",
    "icant",
    "kekl",
];
const CHEER: &[&str] = &[
    "w", "goat", "omg", "wtf", "pog", "pogers", "pogchamp", "letsgo", "insane", "crazy", "clip",
    "🔥", "😱", "🤯", "wow", "noway", "wooo",
    // The names of the cheering emotes of Twitch and Kick chat.
    "pogu", "poggies", "hype", "hypers", "gigachad", "clap",
];
const GROAN: &[&str] = &[
    "l",
    "rip",
    "cooked",
    "oof",
    "yikes",
    "rekt",
    "f",
    "unlucky",
    "cringe",
    "🤡",
    "💔",
    // Twitch and Kick emotes of a groan.
    "sadge",
    "pepehands",
    "monkas",
    "copium",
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

/// The text of a message of a Twitch or Kick replay: in lower case, in one line.
fn plain_text(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The messages of a chat replay: YouTube's, saved by yt-dlp (`--write-subs --sub-langs live_chat`), or Twitch's and Kick's, saved by
/// `intake::chatlog` (`{"at": second, "text": words}`): one JSON object a line. A line that is not JSON (or not text) is skipped. `cancel`
/// stops it every so many lines.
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
        if let (Some(at), Some(text)) = (entry["at"].as_f64(), entry["text"].as_str()) {
            if at.is_finite() && at >= 0.0 {
                messages.push(Message {
                    at,
                    text: plain_text(text),
                });
            }
            continue;
        }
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

/// Where the chat's biggest bursts are kept for the video, with what was said in each: small, and kept when the replay itself is given back, so that
/// what the crowd wrote at a moment can be shown with its clip later.
pub const SPIKES_FILE: &str = "gaming-chat-spikes.json";

/// One burst of chat: how fast it came against what is usual, and what the crowd wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spike {
    /// The second the burst is at its fastest, and the seconds it spans (where chat was at least twice the usual).
    pub peak: usize,
    pub from: usize,
    pub to: usize,
    /// Messages a second round the peak (five seconds), and what is usual for the stream there.
    pub per_second: f32,
    pub usual_per_second: f32,
    /// How many times faster than usual (the track's `speed`).
    pub speed: f32,
    /// The shares of the burst's messages that are laughs, cheers and groans.
    pub laugh: f32,
    pub cheer: f32,
    pub groan: f32,
    /// What was written most in the burst, with how many times (the top few; each text as it was written in lower case).
    pub top: Vec<(String, usize)>,
}

/// The `most` biggest bursts of the chat, biggest first, at least [`SPACING`] seconds apart.
pub fn spikes(messages: &[Message], track: &Track, most: usize) -> Vec<Spike> {
    const SPACING: usize = 20;
    let mut order: Vec<usize> = (0..track.seconds())
        .filter(|second| track.heat[*second] > 0.15)
        .collect();
    order.sort_by(|a, b| track.heat[*b].total_cmp(&track.heat[*a]).then(a.cmp(b)));
    let mut peaks: Vec<usize> = Vec::new();
    for second in order {
        if peaks.len() >= most {
            break;
        }
        if peaks.iter().all(|peak| peak.abs_diff(second) >= SPACING) {
            peaks.push(second);
        }
    }
    peaks.sort_unstable();
    peaks
        .into_iter()
        .map(|peak| {
            let around = peak.saturating_sub(2)..(peak + 3).min(track.seconds());
            let count: f32 = around.clone().map(|second| track.messages[second]).sum();
            let speed = track.speed[peak];
            // The track's speed is (count + 1) / (usual + 1) over the same five seconds.
            let usual = ((count + 1.0) / speed.max(0.01) - 1.0).max(0.0);
            let (mut from, mut to) = (peak, peak);
            while from > 0 && track.speed[from - 1] >= 2.0 && peak - from < 60 {
                from -= 1;
            }
            while to + 1 < track.seconds() && track.speed[to + 1] >= 2.0 && to - peak < 60 {
                to += 1;
            }
            let (lo, hi) = (from.saturating_sub(3) as f64, (to + 4) as f64);
            let mut counts: Vec<(String, usize)> = Vec::new();
            for message in messages
                .iter()
                .filter(|message| message.at >= lo && message.at < hi)
            {
                let text: String = message.text.trim().chars().take(120).collect();
                if text.is_empty() {
                    continue;
                }
                match counts.iter_mut().find(|(seen, _)| *seen == text) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((text, 1)),
                }
            }
            // Most written first; of the ones written once, the first written (stable sort).
            counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            counts.truncate(6);
            let share = |values: &[f32]| {
                around.clone().map(|second| values[second]).sum::<f32>() / count.max(1.0)
            };
            Spike {
                peak,
                from,
                to,
                per_second: count / around.len().max(1) as f32,
                usual_per_second: usual / around.len().max(1) as f32,
                speed,
                laugh: share(&track.laugh),
                cheer: share(&track.cheer),
                groan: share(&track.groan),
                top: counts,
            }
        })
        .collect()
}

/// What the chat did over the seconds `from` to `to` of the stream, as a line for the clip that holds them: the fastest it went against what
/// is usual, and what was written at the biggest burst in it. `None` when it did not go faster than the usual there.
pub fn describe_span(track: &Track, spikes: &[Spike], from: usize, to: usize) -> Option<String> {
    let to = to.min(track.seconds());
    if from >= to {
        return None;
    }
    let peak = (from..to).max_by(|a, b| track.speed[*a].total_cmp(&track.speed[*b]))?;
    let around = peak.saturating_sub(2)..(peak + 3).min(track.seconds());
    let count: f32 = around.clone().map(|second| track.messages[second]).sum();
    let speed = track.speed[peak];
    if speed < 1.5 {
        return Some(format!(
            "chat: nothing above the usual here (at most {speed:.1}x, {:.1} messages a second)",
            count / around.len().max(1) as f32
        ));
    }
    let usual = ((count + 1.0) / speed.max(0.01) - 1.0).max(0.0) / around.len().max(1) as f32;
    let top = spikes
        .iter()
        .filter(|spike| spike.peak + 10 >= from && spike.peak < to + 10)
        .max_by(|a, b| a.speed.total_cmp(&b.speed))
        .map(|spike| {
            spike
                .top
                .iter()
                .take(4)
                .map(|(text, n)| {
                    if *n > 1 {
                        format!("\"{text}\" x{n}")
                    } else {
                        format!("\"{text}\"")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|text| !text.is_empty());
    Some(format!(
        "chat: {speed:.1}x the usual at {} ({:.1} messages a second against {:.1} usual){}",
        crate::moments::clock(peak as f64),
        count / around.len().max(1) as f32,
        usual,
        top.map(|top| format!("; most written: {top}"))
            .unwrap_or_default()
    ))
}

/// Writes what the chat did at each of `picks` into its adjustments (no points): how fast it went against the usual, and what was written most at the biggest
/// burst. A stream with no chat gets nothing.
pub fn note_picks(
    folder: &Path,
    signals: &super::windows::Signals,
    picks: &mut [crate::picks::Pick],
) {
    let Some(track) = signals.chat.as_ref() else {
        return;
    };
    let saved: Vec<Spike> = crate::paths::read_json(&folder.join(SPIKES_FILE)).unwrap_or_default();
    for pick in picks {
        if let Some(reason) = describe_span(
            track,
            &saved,
            pick.start.floor().max(0.0) as usize,
            pick.end.ceil() as usize,
        ) {
            pick.adjustments.push(crate::picks::Adjustment {
                points: 0.0,
                reason,
            });
        }
    }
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
    letters.len() >= 4
        && letters.iter().all(|c| matches!(c, 'h' | 'a'))
        && letters.windows(2).all(|pair| pair[0] != pair[1])
}

fn has_any(text: &str, words: &[&str]) -> bool {
    let is_emoji = |c: char| "💀😂🤣😭🔥😱🤯🤡💔😆😹".contains(c);
    words_of(text).any(|word| words.contains(&word) || words.contains(&collapsed(word).as_str()))
        || words
            .iter()
            .any(|w| w.chars().any(is_emoji) && text.contains(w))
}

/// Whether a line of a Twitch or Kick replay is the site's own notice and not a person writing: a gifted sub, a new sub, a raid. A wave of them (one
/// gift of five subs is six lines in a second) is no crowd reacting to the stream.
pub fn is_notice(text: &str) -> bool {
    const NOTICES: [&str; 9] = [
        "gifted a tier",
        "is gifting",
        "gifted a sub",
        "gifted tier",
        "subscribed with prime",
        "subscribed at tier",
        "just subscribed",
        "is raiding",
        "raiders from",
    ];
    let text = text.to_lowercase();
    NOTICES.iter().any(|notice| text.contains(notice))
}

/// The chat as a second-by-second track over `seconds` seconds of stream.
pub fn track(messages: &[Message], seconds: usize) -> Track {
    track_in(messages, seconds, None)
}

/// The same with `play` (a second each: whether it is real play, see [`super::segments`]): what is usual is read over the seconds of play only,
/// and the chat of a stretch that is not play, and of the [`super::segments::GREETING`] seconds after one (the welcome back), is no burst.
pub fn track_in(messages: &[Message], seconds: usize, play: Option<&[bool]>) -> Track {
    let play = play.filter(|play| play.len() >= seconds && play.iter().any(|p| *p));
    let mut out = Track {
        messages: vec![0.0; seconds],
        laugh: vec![0.0; seconds],
        cheer: vec![0.0; seconds],
        groan: vec![0.0; seconds],
        speed: vec![1.0; seconds],
        heat: vec![0.0; seconds],
        total: messages
            .iter()
            .filter(|message| !is_notice(&message.text))
            .count(),
    };
    for message in messages {
        let second = message.at as usize;
        if second >= seconds || is_notice(&message.text) {
            continue;
        }
        out.messages[second] += 1.0;
        out.laugh[second] += f32::from(u8::from(
            has_any(&message.text, &LAUGH) || words_of(&message.text).any(laughs_in_shape),
        ));
        out.cheer[second] += f32::from(u8::from(has_any(&message.text, &CHEER)));
        out.groan[second] += f32::from(u8::from(has_any(&message.text, &GROAN)));
    }
    // Messages in the window around each second, and what is usual for it.
    let counts = windowed(&out.messages, WINDOW);
    let usual = usual_of(&counts, USUAL, play);
    let (laughs, cheers, groans) = (
        windowed(&out.laugh, WINDOW),
        windowed(&out.cheer, WINDOW),
        windowed(&out.groan, WINDOW),
    );
    // A burst is "enough" at this many messages in the five seconds: 8 for a busy chat, fewer for a stream whose chat is thin all through (its biggest
    // bursts, the top hundredth of the windows, are then what counts), so that the quiet chat of a small stream can still show a moment.
    let full = {
        let mut seen: Vec<f32> = (0..seconds)
            .filter(|second| play.is_none_or(|play| play[*second]))
            .map(|second| counts[second])
            .collect();
        seen.sort_unstable_by(f32::total_cmp);
        seen.get(seen.len().saturating_sub(1) * 99 / 100)
            .copied()
            .unwrap_or(8.0)
            .clamp(3.0, 8.0)
    };
    for second in 0..seconds {
        // At least one message in a window is the usual, so a quiet chat does not make one message a spike.
        let speed = (counts[second] + 1.0) / (usual[second].max(1.0) + 1.0);
        out.speed[second] = speed;
        let rise = ((speed - 1.6) / 3.0).clamp(0.0, 1.0);
        // How much of the burst is a laugh, a cheer or a groan; a spike of plain chatter is worth less.
        let reacting = ((laughs[second] + cheers[second] + groans[second])
            / counts[second].max(1.0))
        .clamp(0.0, 1.0);
        let enough = (counts[second] / full).clamp(0.0, 1.0);
        out.heat[second] = rise * (0.55 + 0.45 * (reacting / 0.35).clamp(0.0, 1.0)) * enough;
    }
    if let Some(play) = play {
        let mut quiet_for = 0;
        let mut greeting_until = 0;
        for second in 0..seconds {
            if play[second] {
                // Back from a stretch of at least this long: the chat that welcomes the streamer is not a moment.
                if quiet_for >= 20 {
                    greeting_until = second + super::segments::GREETING;
                }
                quiet_for = 0;
            } else {
                quiet_for += 1;
            }
            if !play[second] || second < greeting_until {
                out.heat[second] = 0.0;
            }
        }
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

/// The middle value of `radius` seconds each side, sampled every five seconds and held (the chat is slow to change). With `play`, only the seconds of
/// play count (a break's empty chat, or the crowd of a "just chatting" stretch, is not what this stream's play is like).
fn usual_of(values: &[f32], radius: usize, play: Option<&[bool]>) -> Vec<f32> {
    let step = 5;
    let mut sampled = Vec::new();
    let mut around: Vec<f32> = Vec::new();
    let mut at = 0;
    while at < values.len() {
        around.clear();
        let from = at.saturating_sub(radius);
        around.extend(
            values[from..(at + radius + 1).min(values.len())]
                .iter()
                .enumerate()
                .step_by(2)
                .filter(|(i, _)| play.is_none_or(|play| play[from + i]))
                .map(|(_, value)| value),
        );
        // A second with nothing but a break round it has no usual of its own: the one just before is held.
        let Some(middle) = around.len().checked_div(2).filter(|_| !around.is_empty()) else {
            sampled.push(sampled.last().copied().unwrap_or(0.0));
            at += step;
            continue;
        };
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
        assert!(
            has_any("lll", &GROAN) && has_any("l", &GROAN),
            "a groan that is a letter said more than once still is one"
        );
        let laughed = |text: &str| {
            track(
                &[Message {
                    at: 0.0,
                    text: text.into(),
                }],
                5,
            )
            .laugh[0]
                > 0.0
        };
        assert!(
            laughed("hahahahaha")
                && laughed("hahah")
                && laughed("ahahah")
                && laughed("so haha funny")
        );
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

    #[test]
    fn a_twitch_or_kick_replay_is_read_with_the_seconds_it_was_saved_with() {
        let file =
            std::env::temp_dir().join(format!("clipkit-chat-site-{}.json", std::process::id()));
        let lines = [
            r#"{"at": 12.0, "text": "KEKW  that was INSANE"}"#,
            r#"{"at": -1.0, "text": "before"}"#,
            r#"{"at": 30.5, "text": "w"}"#,
            r#"{"text": "no second"}"#,
            "not json",
        ];
        std::fs::write(&file, lines.join("\n")).unwrap();
        let messages = read(&file, &AtomicBool::new(false)).unwrap();
        std::fs::remove_file(&file).ok();
        assert_eq!(
            messages,
            vec![
                Message {
                    at: 12.0,
                    text: "kekw that was insane".into()
                },
                Message {
                    at: 30.5,
                    text: "w".into()
                }
            ]
        );
        // The emotes of those chats count: a wall of KEKW is a laugh and POGU a cheer.
        let track = track(&messages, 40);
        assert_eq!((track.laugh[12], track.cheer[30]), (1.0, 1.0));
        assert!(has_any("pogu", CHEER) && has_any("kekw", LAUGH) && has_any("sadge", GROAN));
    }

    #[test]
    fn the_sites_own_notices_are_no_crowd_and_a_thin_chat_can_still_have_a_moment() {
        assert!(
            is_notice("xviperist is gifting 5 Tier 1 subs to nickeh30's community!")
                && is_notice("a gifted a tier 1 sub to b!")
                && !is_notice("he gifted a sword to the guy")
        );
        // One message every ten seconds all through, a gift of subs at 100 s (six lines), and eight people writing at 300 s.
        let mut messages: Vec<Message> = (0..60)
            .map(|i| Message {
                at: f64::from(i * 10),
                text: "hi".into(),
            })
            .collect();
        messages.extend((0..6).map(|_| Message {
            at: 100.0,
            text: "x gifted a tier 1 sub to y!".into(),
        }));
        messages.extend((0..8).map(|i| Message {
            at: 300.0 + f64::from(i) * 0.4,
            text: "lul".into(),
        }));
        let found = track(&messages, 600);
        assert!(
            found.heat[100] < 0.05,
            "a gift of subs is no moment: {}",
            found.heat[100]
        );
        assert!(found.heat[301] > 0.3, "{}", found.heat[301]);
        assert_eq!(found.total, 68);
    }

    #[test]
    fn what_is_usual_is_read_over_play_only_and_the_welcome_back_is_no_moment() {
        // Play to 400 s with one message a second; a break from 400 to 700 with no chat; play again from 700 with one a second, and from 700 to 710 a flood.
        let mut messages: Vec<Message> = (0..400)
            .chain(700..1000)
            .map(|i| Message {
                at: f64::from(i),
                text: "hello".into(),
            })
            .collect();
        messages.extend((0..200).map(|i| Message {
            at: 700.0 + f64::from(i) / 20.0,
            text: "lmao 💀".into(),
        }));
        let play: Vec<bool> = (0..1000)
            .map(|second| !(400..700).contains(&second))
            .collect();
        let masked = track_in(&messages, 1000, Some(&play));
        assert!(
            masked.heat[705] == 0.0,
            "the welcome back is no moment: {}",
            masked.heat[705]
        );
        assert!(masked.heat[450] == 0.0, "nothing in a break");
        // The same flood 120 s after the return is a moment.
        let mut later: Vec<Message> = (0..400)
            .chain(700..1000)
            .map(|i| Message {
                at: f64::from(i),
                text: "hello".into(),
            })
            .collect();
        later.extend((0..200).map(|i| Message {
            at: 850.0 + f64::from(i) / 20.0,
            text: "lmao 💀".into(),
        }));
        let masked = track_in(&later, 1000, Some(&play));
        assert!(masked.heat[855] > 0.5, "{}", masked.heat[855]);
        // Without the mask the usual near the break is dragged down by its silence: the same flood just after it looks bigger.
        let plain = track(&messages, 1000);
        assert!(plain.speed[705] > 1.0);
    }

    #[test]
    fn the_biggest_bursts_are_kept_with_what_was_written_most_and_a_clip_is_told_what_the_chat_did()
    {
        let mut messages: Vec<Message> = (0..300)
            .map(|i| Message {
                at: f64::from(i),
                text: format!("chatter {i}"),
            })
            .collect();
        messages.extend((0..30).map(|i| Message {
            at: 150.0 + f64::from(i) / 10.0,
            text: if i % 3 == 0 {
                "W".to_lowercase()
            } else {
                format!("lmao {i}")
            },
        }));
        let found = track(&messages, 300);
        let kept = spikes(&messages, &found, 5);
        assert_eq!(kept.len(), 1, "{kept:?}");
        let spike = &kept[0];
        assert!((148..=156).contains(&spike.peak), "{}", spike.peak);
        assert!(
            spike.per_second > 4.0 * spike.usual_per_second,
            "{} against {}",
            spike.per_second,
            spike.usual_per_second
        );
        assert_eq!(spike.top[0], ("w".to_string(), 10));
        let said = describe_span(&found, &kept, 140, 175).unwrap();
        assert!(
            said.starts_with("chat: ")
                && said.contains("x the usual")
                && said.contains("\"w\" x10"),
            "{said}"
        );
        assert!(describe_span(&found, &kept, 10, 40)
            .unwrap()
            .contains("nothing above the usual"));
        assert_eq!(describe_span(&found, &kept, 50, 50), None);
    }
}
