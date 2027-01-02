//! A model that is only for tests (the browser end-to-end suite): `CLIPKIT_FAKE_PICKER=1` puts it first, so no real model (and no
//! money) is used. It reads the same prompts the engine really sends and answers the two it needs for picking clips (what kind of
//! video, and the clips of each window, then their ranking). Every other question is refused, as a model that is busy would, and the
//! engine goes on without that step. It never runs unless the variable is set.

use anyhow::Result;
use serde_json::{json, Value};

use super::{AskOptions, ModelProvider, ProviderStatus};
use crate::problem::Problem;

pub const VARIABLE: &str = "CLIPKIT_FAKE_PICKER";
pub const ID: &str = "fake";

/// Whether the test model is switched on.
pub fn enabled() -> bool {
    std::env::var(VARIABLE).is_ok_and(|value| !value.is_empty() && value != "0")
}

pub struct FakePicker;

impl ModelProvider for FakePicker {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "Test model"
    }

    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }

    fn ask_json(&self, prompt: &str, schema: &Value, _options: &AskOptions) -> Result<Value> {
        // A slow model, for a test that looks at a job while it is running.
        if let Some(ms) = std::env::var("CLIPKIT_FAKE_SLOW_MS").ok().and_then(|ms| ms.parse::<u64>().ok()) {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        tracing::debug!(asked = prompt.chars().take(60).collect::<String>(), "test model asked");
        // An edit by instruction: always the same one, on the first words of the clip.
        if prompt.starts_with(crate::aiedit::ASKS) {
            return Ok(json!({"edits": [{"op": "zoom", "from": 1, "to": 3}, {"op": "title", "lines": ["A test title"]}], "note": ""}));
        }
        // B-roll: a few words now and then, from the seventh on, all asking for the same test footage.
        if prompt.starts_with(crate::broll::ASKS) {
            let moments: Vec<Value> = (0..16).map(|n| json!({"from": 7 + n * 16, "to": 8 + n * 16, "query": "test footage"})).collect();
            return Ok(json!({ "moments": moments }));
        }
        // Hooks and titles: the first words of the clip, and made-up lines.
        if prompt.starts_with(crate::hooks::ASKS) {
            return Ok(json!({
                "openings": [{"from": 1, "to": 3, "words": "Test hook one"}, {"from": 1, "to": 2, "words": "Test hook two"}, {"from": 2, "to": 3, "words": "Test hook three"}],
                "titles": ["A test title", "Another test title", "A third test title"],
                "thumbnails": ["test words", "more words", "last words"],
            }));
        }
        // A recording made tight: the model names nothing to cut, and its first words as a key line.
        if prompt.starts_with(crate::tighten::ASKS) {
            return Ok(json!({"cuts": [], "key_lines": [{"from": 1, "to": 3}]}));
        }
        if prompt.starts_with(crate::tighten::HOOK_ASKS) {
            return Ok(json!({"words": "Test opening words"}));
        }
        // Motion graphics: a keyword on the first words.
        if prompt.starts_with(crate::tighten::MOTION_ASKS) {
            return Ok(json!({"moments": [{"kind": "side_text", "from": 1, "to": 2, "mark": 9, "lines": ["Test words"]}]}));
        }
        // A video from an idea: judged by a word, written to the asked length, each line read as written and drawn as a plain scene.
        if prompt.starts_with(crate::faceless::safety::ASKS) {
            let refused: Vec<usize> = prompt.lines().filter_map(|line| line.contains("refuse me").then(|| line.split('.').next().and_then(|number| number.parse().ok())).flatten()).collect();
            return Ok(json!({"allowed": refused.is_empty(), "refused": refused}));
        }
        if prompt.starts_with(crate::faceless::script::ASKS) {
            let lines = ["Have you ever wondered why the sky looks blue?", "Sunlight carries every colour at the same time.", "Blue light scatters far more than red light.", "So blue reaches your eyes from every direction.", "At sunset the red finally gets its turn."];
            let most = schema.pointer("/properties/lines/maxItems").and_then(Value::as_u64).map_or(lines.len(), |most| most as usize);
            let spoken = schema.pointer("/properties/lines/items/required").and_then(Value::as_array).is_some_and(|required| required.contains(&json!("say")));
            let lines: Vec<Value> = lines.iter().take(most).map(|text| {
                let mut line = json!({"text": text, "picture": "a wide sky over green hills"});
                if spoken {
                    line["say"] = json!(format!("{text} जी"));
                }
                line
            }).collect();
            return Ok(json!({"title": "Why the sky is blue", "lines": lines}));
        }
        if prompt.starts_with(crate::faceless::voice::ASKS) || prompt.starts_with(crate::faceless::pictures::ASKS) {
            let pictures = prompt.starts_with(crate::faceless::pictures::ASKS);
            let name = if pictures { "pictures" } else { "lines" };
            let count = schema.pointer(&format!("/properties/{name}/minItems")).and_then(Value::as_u64).unwrap_or(1);
            let items: Vec<String> = (1..=count).map(|n| if pictures { format!("a quiet valley, view {n}") } else { format!("पंक्ति {n}") }).collect();
            return Ok(json!({ (name): items }));
        }
        if prompt.starts_with("What kind of video") {
            return Ok(json!({"content_type": "podcast"}));
        }
        if prompt.starts_with("Below are") {
            let ids = prompt.matches("\nid ").count();
            let clips: Vec<Value> = (1..=ids)
                .map(|id| {
                    let mut clip = json!({"id": id, "hook": 5 + id % 5, "moment": 6, "stands_alone": 7, "energy": 8, "share": 6});
                    if prompt.contains("\"on_topic\"") {
                        clip["on_topic"] = json!(2);
                    }
                    clip
                })
                .collect();
            return Ok(json!({"clips": clips}));
        }
        // The final picks of the two-model way: a clip for each proposal, as it was proposed.
        if prompt.contains("\nProposed: sentences ") {
            let Some(item) = schema.pointer("/properties/clips/items") else {
                return Err(Problem::busy("The test model", "fake").into());
            };
            let clips: Vec<Value> = prompt
                .lines()
                .filter_map(|line| {
                    let rest = line.strip_prefix("Proposed: sentences ")?;
                    let mut parts = rest.split_whitespace();
                    let first: usize = parts.next()?.parse().ok()?;
                    let last: usize = parts.nth(1)?.parse().ok()?;
                    Some(clip_of(item, first, last))
                })
                .collect();
            return Ok(json!({"clips": clips}));
        }
        // A window of the transcript: one clip of eight sentences just after its first, whatever the kind of video (the clip is built from
        // what the schema requires of it).
        // The window's lines are "<number> [h:mm:ss] <words>". The clip starts at the second line and goes on for about 40 seconds, or to
        // the window's last line, so that it is a length the engine keeps.
        let lines: Vec<(usize, f64)> = prompt
            .split("Transcript:\n")
            .nth(1)
            .into_iter()
            .flat_map(str::lines)
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let number = parts.next()?.parse::<usize>().ok()?;
                let clock = parts.next()?.strip_prefix('[')?.strip_suffix(']')?;
                let seconds = clock.split(':').try_fold(0.0, |total, part| part.parse::<f64>().ok().map(|part| total * 60.0 + part))?;
                Some((number, seconds))
            })
            .collect();
        let (Some(&(first, begins)), Some(item)) = (lines.get(1).or(lines.first()), schema.pointer("/properties/clips/items")) else {
            return Err(Problem::busy("The test model", "fake").into());
        };
        let last = lines.iter().rev().find(|(_, at)| *at <= begins + 36.0).map_or(first, |(number, _)| *number);
        Ok(json!({"clips": [clip_of(item, first, last)]}))
    }
}

/// A clip from sentence `first` to `last` with everything its schema requires.
fn clip_of(item: &Value, first: usize, last: usize) -> Value {
    let mut clip = filled(item);
    clip["first"] = json!(first);
    clip["last"] = json!(last);
    for (name, value) in [("title", format!("Test clip from sentence {first}")), ("reason", "A fixed test moment.".into()), ("share_reason", "For a test.".into())] {
        if item.pointer(&format!("/properties/{name}")).is_some() {
            clip[name] = json!(value);
        }
    }
    // The clip is about 40 seconds: a long one.
    if clip.get("length_kind").is_some() {
        clip["length_kind"] = json!("long");
    }
    if clip.get("story").is_some() {
        clip["story"]["payoff"] = json!(first);
    }
    if let Some(keywords) = clip.get_mut("keywords") {
        *keywords = json!([{"sentence": first, "words": ["test"]}]);
    }
    clip
}

/// A value that satisfies `schema` as far as the engine's schemas go: what is required, with the first choice of each list, the
/// least number, an empty text of one letter.
fn filled(schema: &Value) -> Value {
    if let Some(choices) = schema.get("enum").and_then(Value::as_array) {
        return choices.first().cloned().unwrap_or(Value::Null);
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("object") => {
            let properties = schema.get("properties").and_then(Value::as_object);
            let required = schema.get("required").and_then(Value::as_array);
            let mut object = serde_json::Map::new();
            for name in required.into_iter().flatten().filter_map(Value::as_str) {
                if let Some(property) = properties.and_then(|properties| properties.get(name)) {
                    object.insert(name.to_string(), filled(property));
                }
            }
            Value::Object(object)
        }
        Some("array") => {
            let wanted = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0) as usize;
            Value::Array((0..wanted).map(|_| schema.get("items").map_or(Value::Null, filled)).collect())
        }
        Some("integer") | Some("number") => {
            let low = schema.get("minimum").and_then(Value::as_i64).unwrap_or(0);
            let high = schema.get("maximum").and_then(Value::as_i64).unwrap_or(7);
            json!(7.clamp(low, high))
        }
        Some("boolean") => json!(false),
        _ => json!("test"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_is_built_from_what_the_schema_requires_and_unknown_questions_are_refused() {
        let schema = json!({"type": "object", "required": ["clips"], "properties": {"clips": {"type": "array", "items": {
            "type": "object", "required": ["first", "last", "title", "reason", "share_reason", "keywords", "scores", "mood"],
            "properties": {
                "first": {"type": "integer", "minimum": 1}, "last": {"type": "integer", "minimum": 1},
                "title": {"type": "string"}, "reason": {"type": "string"}, "share_reason": {"type": "string"},
                "keywords": {"type": "array", "items": {}}, "mood": {"enum": ["hype", "calm"]},
                "scores": {"type": "object", "required": ["hook"], "properties": {"hook": {"type": "integer", "minimum": 0, "maximum": 10}}}
            }}}}});
        let prompt = "You read this.\n\nTranscript:\n1 [0:00:01]    Hello.\n2 [0:00:05]    Second.\n3 [0:00:30]    Third.\n4 [0:00:44]    Fourth.\n5 [0:00:50]    Fifth.\n";
        let reply = FakePicker.ask_json(prompt, &schema, &AskOptions::default()).unwrap();
        let clip = &reply["clips"][0];
        // From the second line, to the last one that starts within 36 seconds of it.
        assert_eq!((clip["first"].as_u64(), clip["last"].as_u64()), (Some(2), Some(3)));
        assert_eq!((clip["mood"].as_str(), clip["scores"]["hook"].as_u64()), (Some("hype"), Some(7)));
        assert!(FakePicker.ask_json("Fix these names.", &json!({}), &AskOptions::default()).is_err());
        assert_eq!(FakePicker.ask_json("What kind of video is this?", &json!({}), &AskOptions::default()).unwrap(), json!({"content_type": "podcast"}));
    }
}
