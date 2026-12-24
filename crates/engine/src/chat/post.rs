//! The Instagram post caption in the chat editor: change the text that goes under the reel (shorter, more hashtags, another call to action).
//! The caption is on the clip (`post`), shown in the clip state, and written next to the export; a change is one edit that undoes with
//! the rest of its turn.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::chips::Chip;
use super::session::ClipChat;
use super::tools::Tool;
use crate::clips::POST_MOST;
use crate::problem::{Code, Problem};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "set_post",
        description: "Set the Instagram post caption (the text under the reel: hook line, what it says, a call to action, credit line, hashtags). Give the whole new text, changed as asked (shorter, more hashtags...). The current one is in the clip state.",
        schema: json!({
            "type": "object",
            "properties": {"text": {"type": "string", "minLength": 1, "maxLength": POST_MOST}},
            "required": ["text"],
            "additionalProperties": false
        }),
        read_only: false,
        run: run_set_post,
        chip: chip_set_post,
        all_clips: None,
    }]
}

fn run_set_post(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if text.is_empty() {
        return Err(Problem::new(Code::BadInput, "The caption has no text.").into());
    }
    let changed = chat.edited("post caption", |clip| clip.set_post(&text))?;
    let said = if changed {
        "The post caption is changed."
    } else {
        "The post caption is already that."
    };
    Ok(chat.done(said.into(), &[]))
}

fn chip_set_post(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    Some(Chip::done("Post caption changed"))
}

#[cfg(test)]
mod tests {
    use super::super::session::tests::chat;
    use super::super::tools::call;
    use serde_json::json;

    #[test]
    fn the_caption_is_changed_by_the_chat_shown_in_the_state_and_undone_with_the_turn() {
        let mut chat = chat("chat-post");
        chat.begin_turn(1);
        assert!(!call(&mut chat, "get_clip_state", &json!({}))
            .text
            .contains("post caption"));
        let said = call(
            &mut chat,
            "set_post",
            &json!({"text": "  Short one. 😴\n\n#sleep #podcastclips  "}),
        );
        assert!(
            !said.is_error && said.text.contains("changed"),
            "{}",
            said.text
        );
        assert_eq!(
            chat.clip().post.as_deref(),
            Some("Short one. 😴\n\n#sleep #podcastclips")
        );
        let state = call(&mut chat, "get_clip_state", &json!({})).text;
        assert!(
            state.contains("post caption") && state.contains("Short one. 😴 |  | #sleep"),
            "{state}"
        );
        // The same text again is no change; a caption over Instagram's limit or an empty one is refused in plain words.
        assert!(call(
            &mut chat,
            "set_post",
            &json!({"text": "Short one. 😴\n\n#sleep #podcastclips"})
        )
        .text
        .contains("already"));
        assert!(call(&mut chat, "set_post", &json!({"text": "   "})).is_error);
        assert!(call(&mut chat, "set_post", &json!({"text": "x".repeat(2300)})).is_error);
        assert!(call(&mut chat, "undo", &json!({}))
            .text
            .starts_with("Undone"));
        assert!(chat.clip().post.is_none());
    }
}
