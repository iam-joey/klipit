//! How late a stream's chat answers the stream, measured, and how far its sound can be trusted to say where the chat reacts.
//!
//! The crowd types after it has seen the moment, and a YouTube viewer sees the stream several seconds behind the streamer, so a chat
//! spike lags what caused it. Round one assumed 4 s. Measured on two real streams (an English one with 394,000 messages, a Hindi one
//! with 28,000) the chat follows the sound by 12 to 13 s in both, and is nearly unrelated to it at 4. Every stream has its own
//! delay (the player's latency, how fast that chat types), so it is measured per stream by correlating the chat's rate with the sound's
//! events, and the same numbers say which sound detectors the chat bears out: the shout and the jump in level do, the laugh-like
//! pulse hardly does on either stream.

use serde::{Deserialize, Serialize};

use super::{audio, chat};

/// The delay used when a stream's own cannot be measured (no chat, or no clear peak): the middle of what two streams gave.
pub const DEFAULT: f64 = 12.0;
/// The delays looked at, in seconds.
const LEAST: usize = 2;
const MOST: usize = 30;
/// The rate of chat is read over this many seconds, against this many around it.
const NOW: usize = 5;
const USUAL: usize = 301;
/// A peak is a delay only when it stands this many deviations above what shifting the chat by an unrelated amount gives, and is at
/// least this correlation.
const CLEAR_Z: f64 = 2.5;
const CLEAR_R: f64 = 0.02;
/// The sound's signs are weighed by how well the chat bears each out, but never below this share.
const LEAST_TRUST: f32 = 0.4;

/// What the chat says about the sound of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lag {
    /// Seconds the chat comes after what it answers.
    pub seconds: f32,
    /// The correlation at that delay, and how many deviations above the null it is.
    pub r: f32,
    pub z: f32,
    /// Whether the peak was clear; when not, `seconds` is [`DEFAULT`].
    pub clear: bool,
    /// From 0.6 to 1: how far the sound as a whole is trusted against the chat (1 when the chat bears it out clearly).
    pub trust: f32,
    /// Trust in each sign of the sound, from [`LEAST_TRUST`] to 1: loud, scream, burst, laugh.
    pub signs: [f32; 4],
}

impl Default for Lag {
    fn default() -> Self {
        Self {
            seconds: DEFAULT as f32,
            r: 0.0,
            z: 0.0,
            clear: false,
            trust: 1.0,
            signs: [1.0; 4],
        }
    }
}

impl Lag {
    /// How much the chat counts against the sound for this stream: more when the sound is not borne out.
    pub fn chat_boost(&self) -> f32 {
        1.0 + (1.0 - self.trust)
    }

    /// And the face, the signal the chat does not depend on.
    pub fn face_boost(&self) -> f32 {
        1.0 + 2.0 * (1.0 - self.trust)
    }
}

fn smooth(values: &[f32], width: usize) -> Vec<f32> {
    let half = width / 2;
    let mut prefix = vec![0.0f64; values.len() + 1];
    for (at, value) in values.iter().enumerate() {
        prefix[at + 1] = prefix[at] + f64::from(*value);
    }
    (0..values.len())
        .map(|at| {
            let (from, to) = (at.saturating_sub(half), (at + half + 1).min(values.len()));
            ((prefix[to] - prefix[from]) / (to - from) as f64) as f32
        })
        .collect()
}

fn standard(values: &[f32]) -> Vec<f32> {
    let n = values.len().max(1) as f64;
    let mean = values.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
    let var = values
        .iter()
        .map(|v| (f64::from(*v) - mean).powi(2))
        .sum::<f64>()
        / n;
    let sd = var.sqrt().max(1e-9);
    values
        .iter()
        .map(|v| ((f64::from(*v) - mean) / sd) as f32)
        .collect()
}

/// The correlation of `sound` with `chat` that comes `lag` seconds later.
fn correlate(sound: &[f32], chat: &[f32], lag: usize) -> f64 {
    let n = sound.len().min(chat.len());
    if lag >= n {
        return 0.0;
    }
    let sum: f64 = (0..n - lag)
        .map(|at| f64::from(sound[at]) * f64::from(chat[at + lag]))
        .sum();
    sum / (n - lag) as f64
}

/// The chat's rate against its usual: how much faster it is than the minutes round it, in logs (so that a quiet chat and a busy one
/// weigh the same), standardised.
fn chat_signal(chat: &chat::Track) -> Vec<f32> {
    let now = smooth(&chat.messages, NOW);
    let usual = smooth(&chat.messages, USUAL);
    let rel: Vec<f32> = now
        .iter()
        .zip(&usual)
        .map(|(now, usual)| (now / (usual + 1e-3) + 0.05).ln())
        .collect();
    standard(&rel)
}

/// The events of the sound as one standardised series: the jump in level and the strongest of the signs.
fn sound_signal(sound: &audio::Track) -> Vec<f32> {
    let jump: Vec<f32> = sound.jump.iter().map(|j| j.max(0.0)).collect();
    let sign: Vec<f32> = (0..sound.seconds())
        .map(|at| sound.scream[at].max(sound.burst[at]).max(sound.laugh[at]))
        .collect();
    let (jump, sign) = (smooth(&jump, 3), smooth(&sign, 3));
    standard(
        &jump
            .iter()
            .zip(&sign)
            .map(|(j, s)| j + 5.0 * s)
            .collect::<Vec<_>>(),
    )
}

/// The best delay in `curve` (a correlation for each lag from [`LEAST`]) and its value.
fn peak(curve: &[f64]) -> (usize, f64) {
    curve
        .iter()
        .enumerate()
        .fold((LEAST, f64::MIN), |best, (at, r)| {
            if *r > best.1 {
                (LEAST + at, *r)
            } else {
                best
            }
        })
}

/// Measures the chat's delay after the sound, and how far each sign of the sound is borne out, from the two tracks of one stream.
/// A stream with little chat or sound gets the default delay and full trust.
pub fn measure(sound: &audio::Track, chat: &chat::Track) -> Lag {
    let n = sound.seconds().min(chat.seconds());
    if n < 1800 || chat.total < 500 {
        return Lag::default();
    }
    let (events, crowd) = (sound_signal(sound), chat_signal(chat));
    let curve: Vec<f64> = (LEAST..=MOST)
        .map(|lag| correlate(&events, &crowd, lag))
        .collect();
    let (lag, r) = peak(&curve);
    // The null: the same chat moved by an amount that has nothing to do with the stream, and the best of all its delays.
    let nulls: Vec<f64> = (1..=12)
        .map(|k| {
            let by = n * k / 13;
            let moved: Vec<f32> = (0..crowd.len())
                .map(|at| crowd[(at + by) % crowd.len()])
                .collect();
            peak(
                &(LEAST..=MOST)
                    .map(|lag| correlate(&events, &moved, lag))
                    .collect::<Vec<_>>(),
            )
            .1
        })
        .collect();
    let mean = nulls.iter().sum::<f64>() / nulls.len() as f64;
    let sd = (nulls.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / nulls.len() as f64)
        .sqrt()
        .max(1e-4);
    let z = (r - mean) / sd;
    let clear = r >= CLEAR_R && z >= CLEAR_Z;
    let seconds = if clear { lag as f64 } else { DEFAULT };
    // Each sign against the chat at that delay, relative to the best of them.
    let at = seconds.round() as usize;
    let by_sign: Vec<f64> = [&sound.loud, &sound.scream, &sound.burst, &sound.laugh]
        .iter()
        .map(|values| correlate(&standard(&smooth(values, 3)), &crowd, at).max(0.0))
        .collect();
    let best = by_sign.iter().copied().fold(1e-9, f64::max);
    let mut signs = [1.0f32; 4];
    if clear {
        for (slot, r) in signs.iter_mut().zip(&by_sign) {
            *slot = ((r / best) as f32).clamp(LEAST_TRUST, 1.0);
        }
    }
    let trust = if clear {
        (0.5 + z / 8.0).clamp(0.6, 1.0) as f32
    } else {
        0.7
    };
    Lag {
        seconds: seconds as f32,
        r: r as f32,
        z: z as f32,
        clear,
        trust,
        signs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream of `n` seconds with events at the given seconds and a chat that rushes `delay` seconds after them.
    fn stream(n: usize, events: &[usize], delay: usize) -> (audio::Track, chat::Track) {
        let mut sound = audio::Track {
            level: vec![-30.0; n],
            jump: vec![0.0; n],
            loud: vec![0.0; n],
            scream: vec![0.0; n],
            laugh: vec![0.0; n],
            burst: vec![0.0; n],
        };
        let mut chat = chat::Track {
            messages: (0..n).map(|s| 5.0 + (s % 7) as f32 * 0.2).collect(),
            laugh: vec![0.0; n],
            cheer: vec![0.0; n],
            groan: vec![0.0; n],
            speed: vec![1.0; n],
            heat: vec![0.0; n],
            total: 5000,
        };
        for &at in events {
            for d in 0..3 {
                sound.scream[at + d] = 0.9;
                sound.jump[at + d] = 12.0;
                sound.loud[at + d] = 0.8;
            }
            for d in 0..6 {
                chat.messages[at + delay + d] += 25.0;
            }
        }
        (sound, chat)
    }

    #[test]
    fn the_delay_of_the_chat_is_found_from_the_stream_and_is_not_assumed() {
        let events: Vec<usize> = (0..40).map(|i| 200 + i * 173).collect();
        for delay in [4usize, 12, 19] {
            let (sound, chat) = stream(8000, &events, delay);
            let lag = measure(&sound, &chat);
            assert!(lag.clear, "{lag:?}");
            assert!(
                (lag.seconds - (delay as f32 + 2.0)).abs() <= 2.0,
                "{delay}: {lag:?}"
            );
            assert!(lag.trust > 0.9, "{lag:?}");
        }
    }

    #[test]
    fn a_chat_that_has_nothing_to_do_with_the_sound_gets_the_default_delay_and_less_trust() {
        let events: Vec<usize> = (0..40).map(|i| 200 + i * 173).collect();
        let (sound, mut chat) = stream(8000, &events, 10);
        // The chat's rushes are somewhere else entirely.
        chat.messages = (0..8000)
            .map(|s| 5.0 + (s % 7) as f32 * 0.2 + if s % 331 < 5 { 25.0 } else { 0.0 })
            .collect();
        let lag = measure(&sound, &chat);
        assert!(!lag.clear, "{lag:?}");
        assert_eq!(lag.seconds as f64, DEFAULT);
        assert!(lag.trust < 0.8);
        assert!(lag.chat_boost() > 1.2 && lag.face_boost() > lag.chat_boost());
    }

    #[test]
    fn a_sign_the_chat_does_not_bear_out_is_weighed_less_than_one_it_does() {
        let events: Vec<usize> = (0..40).map(|i| 200 + i * 173).collect();
        let (mut sound, chat) = stream(8000, &events, 8);
        // Laugh-like pulses that come at other times than the chat's rushes.
        for at in (0..7800).step_by(97) {
            sound.laugh[at] = 0.9;
        }
        let lag = measure(&sound, &chat);
        assert!(lag.clear);
        assert!(lag.signs[3] < lag.signs[1], "{lag:?}");
        assert!(lag.signs.iter().all(|s| *s >= LEAST_TRUST && *s <= 1.0));
    }

    #[test]
    fn a_stream_with_no_chat_to_speak_of_is_left_alone() {
        let (sound, mut chat) = stream(8000, &[500], 6);
        chat.total = 10;
        assert_eq!(measure(&sound, &chat), Lag::default());
    }
}
