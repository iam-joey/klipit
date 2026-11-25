//! The short friendly lines the chat shows for what the model did: "Added zoom at 0:12", "Cut 0.8 s at 0:04". Made here, from
//! the tool's arguments and answer, so that the screen only draws them and a test can read them.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chip {
    /// A glyph for the front: a tick, scissors, an arrow.
    pub icon: String,
    pub text: String,
    /// False for a call that did not work (shown quietly: the model usually tries again another way).
    pub ok: bool,
}

impl Chip {
    fn new(icon: &str, text: impl Into<String>, ok: bool) -> Self {
        Self {
            icon: icon.to_string(),
            text: text.into(),
            ok,
        }
    }

    pub fn done(text: impl Into<String>) -> Self {
        Self::new("\u{2713}", text, true)
    }

    pub fn cut(text: impl Into<String>) -> Self {
        Self::new("\u{2702}", text, true)
    }

    pub fn play(text: impl Into<String>) -> Self {
        Self::new("\u{25b6}", text, true)
    }

    pub fn undo(text: impl Into<String>) -> Self {
        Self::new("\u{21b6}", text, true)
    }

    pub fn redo(text: impl Into<String>) -> Self {
        Self::new("\u{21b7}", text, true)
    }

    /// A tool refused: its own sentence (they are plain), cut to one line.
    pub fn failed(message: &str) -> Self {
        let first = message.split(". ").next().unwrap_or(message);
        Self::new("!", short(first.trim_end_matches('.'), 90), false)
    }
}

/// Seconds as a clock: `0:12`, `1:05`.
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// `text` cut to `most` characters, with dots when it was cut.
pub fn short(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        text.to_string()
    } else {
        format!(
            "{}...",
            text.chars().take(most).collect::<String>().trim_end()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::tools::chip;
    use serde_json::json;

    fn text(name: &str, input: serde_json::Value, answer: &str) -> String {
        chip(name, &input, answer, false)
            .map(|chip| chip.text)
            .unwrap_or_default()
    }

    #[test]
    fn a_clock_is_minutes_and_seconds() {
        assert_eq!(
            (clock(12.4), clock(65.0), clock(-1.0)),
            ("0:12".into(), "1:05".into(), "0:00".into())
        );
    }

    #[test]
    fn what_the_model_did_is_said_in_friendly_words() {
        assert_eq!(
            text("add_effect", json!({"kind": "zoom", "start": 12.2}), ""),
            "Added zoom at 0:12"
        );
        assert_eq!(
            text("add_effect", json!({"kind": "progress_bar"}), ""),
            "Added progress bar"
        );
        assert_eq!(
            text("cut_range", json!({"start": 4.1, "end": 4.9}), ""),
            "Cut 0.8 s at 0:04"
        );
        assert_eq!(
            text("trim", json!({"start": 2.0, "end": 31.0}), ""),
            "Trimmed to 0:02 to 0:31"
        );
        assert_eq!(text("set_look", json!({"name": "warm"}), ""), "Look: warm");
        assert_eq!(
            text("set_look", json!({"name": "none"}), ""),
            "Took the look off"
        );
        assert_eq!(
            text("set_captions", json!({"style": "bold"}), ""),
            "Captions: bold style"
        );
        assert_eq!(
            text("set_hook", json!({"lines": ["Stop doing this"]}), ""),
            "Title: \u{201c}Stop doing this\u{201d}"
        );
        assert_eq!(
            text(
                "remove_effect",
                json!({"number": 1}),
                "Removed effect 1 (a zoom). Now rev 3, 40.0s."
            ),
            "Removed the zoom"
        );
        assert_eq!(
            text(
                "undo",
                json!({}),
                "Undone: added zoom 2.4-3.0s. Now rev 4, 40.0s."
            ),
            "Undid: added zoom 2.4-3.0s"
        );
        // What only looks has no line.
        assert!(chip("get_clip_state", &json!({}), "...", false).is_none());
        assert!(chip("get_moments", &json!({}), "...", false).is_none());
    }

    #[test]
    fn a_refusal_is_one_quiet_line() {
        let chip = chip(
            "set_look",
            &json!({"name": "sepia"}),
            "\"sepia\" is not a look. The looks are warm, cool, punchy, bw, film, or none.",
            true,
        )
        .unwrap();
        assert!(!chip.ok);
        assert_eq!(chip.text, "\"sepia\" is not a look");
    }
}
