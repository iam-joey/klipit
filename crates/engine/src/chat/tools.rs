//! The tools the chat editor's model is given: their names, their descriptions and schemas, and what each one calls.
//!
//! Few, strict and terse: the model sees this list on every request, so it is held to a size by a test. Every time is
//! seconds into the clip. A mistake does not stop the chat: the tool answers with a plain sentence that says what to do.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::session::ClipChat;
use crate::clips::{EffectKind, LOOKS};
use crate::problem::Problem;

/// The most characters the tool list may take (about 4 a token). A test holds the list to it.
pub const LIST_BUDGET: usize = 6500;

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// The tool only reads, so it may run beside others.
    pub read_only: bool,
}

/// What a call answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub text: String,
    pub is_error: bool,
}

fn number(description: &str) -> Value {
    json!({"type": "number", "minimum": 0, "description": description})
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

pub fn all() -> Vec<Tool> {
    let kinds: Vec<&str> = EffectKind::ALL.iter().map(|kind| kind.name()).collect();
    let mut looks: Vec<&str> = LOOKS.to_vec();
    looks.push("none");
    vec![
        Tool {
            name: "get_clip_state",
            description: "The clip as it is now: length, hook title, captions, layout, cuts, numbered effects, and the transcript with times. Call it first, and again after undo/redo.",
            schema: object(json!({}), &[]),
            read_only: true,
        },
        Tool {
            name: "get_transcript",
            description: "The words said between two times, each as word@seconds. Use it to find exact word times before cutting.",
            schema: object(
                json!({"from": number("seconds into the clip"), "to": number("seconds into the clip"), "max_words": {"type": "integer", "minimum": 1, "maximum": 400}}),
                &[],
            ),
            read_only: true,
        },
        Tool {
            name: "get_moments",
            description: "What happens in the clip: laugh, loud, expression (smile, surprise), emphasis (stressed words and punchlines: use it for \"the best part\"), dead_air (pauses, fillers). Speaker is left out unless asked for.",
            schema: object(
                json!({"kinds": {"type": "array", "items": {"type": "string", "enum": crate::moments::clip::KINDS}}}),
                &[],
            ),
            read_only: true,
        },
        Tool {
            name: "list_options",
            description: "The looks, effect kinds and their settings, stickers, caption styles, layouts and swear modes there are.",
            schema: object(
                json!({"what": {"type": "string", "enum": ["looks", "effects", "stickers", "caption_styles", "layouts", "swears"]}}),
                &[],
            ),
            read_only: true,
        },
        Tool {
            name: "trim",
            description: "Keep only the stretch from start to end; everything outside it is cut. It can only shorten the clip.",
            schema: object(json!({"start": number("seconds into the clip"), "end": number("seconds into the clip")}), &["start", "end"]),
            read_only: false,
        },
        Tool {
            name: "cut_range",
            description: "Cut a stretch out of the clip (a pause, a mistake). Everything after it moves up, with its captions and effects. Cut between words.",
            schema: object(json!({"start": number("seconds into the clip"), "end": number("seconds into the clip")}), &["start", "end"]),
            read_only: false,
        },
        Tool {
            name: "add_effect",
            description: "Add an effect. start is needed unless the kind covers the whole clip (look, progress_bar); end defaults to the kind's usual length. Two zooms may not overlap.",
            schema: object(
                json!({
                    "kind": {"type": "string", "enum": kinds},
                    "start": number("seconds into the clip"),
                    "end": number("seconds into the clip"),
                    "strength": {"type": "number", "minimum": 0.05, "maximum": 1, "description": "how much; 0.5 is usual"},
                    "params": {"type": "object", "description": "the kind's settings; see list_options effects"},
                    "sfx": {"type": "string", "description": "a sound that plays with it, such as whoosh or pop"}
                }),
                &["kind"],
            ),
            read_only: false,
        },
        Tool {
            name: "remove_effect",
            description: "Take away the effect with this number, as get_clip_state shows it. Numbers change after a removal.",
            schema: object(json!({"number": {"type": "integer", "minimum": 1}}), &["number"]),
            read_only: false,
        },
        Tool {
            name: "set_look",
            description: "Give the whole clip a colour look, replacing the one it had.",
            schema: object(json!({"name": {"type": "string", "enum": looks}}), &["name"]),
            read_only: false,
        },
        Tool {
            name: "set_captions",
            description: "Change the caption style, the keywords it highlights (replaces the list) or how swear words are shown. Caption size is part of the style: there is no size setting.",
            schema: object(
                json!({
                    "style": {"type": "string", "description": "a name from list_options caption_styles"},
                    "keywords": {"type": "array", "items": {"type": "string"}},
                    "swears": {"type": "string", "enum": ["show", "star", "star_mute", "star_bleep"]}
                }),
                &[],
            ),
            read_only: false,
        },
        Tool {
            name: "set_layout",
            description: "Lay the whole clip out in one of the layouts and plan the crops again. Slow (a few seconds).",
            schema: object(
                json!({"layout": {"type": "string", "enum": crate::layouts::slot::all().iter().map(|layout| layout.name()).collect::<Vec<_>>()}}),
                &["layout"],
            ),
            read_only: false,
        },
        Tool {
            name: "set_hook",
            description: "Set the title shown over the start of the clip, one string for each line, and which of its words (counted from 0) are highlighted.",
            schema: object(
                json!({"lines": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "highlight": {"type": "array", "items": {"type": "integer", "minimum": 0}}}),
                &["lines"],
            ),
            read_only: false,
        },
        Tool {
            name: "render_preview",
            description: "Make a short preview video of the clip as it is now and say where it is. The app already makes one after every turn that changed the clip: call this only when asked to.",
            schema: object(json!({}), &[]),
            read_only: true,
        },
        Tool {
            name: "undo",
            description: "Take back everything done in this turn so far, or when nothing was done yet, everything the last turn that changed the clip did.",
            schema: object(json!({}), &[]),
            read_only: false,
        },
        Tool {
            name: "redo",
            description: "Make the turn that was last undone again.",
            schema: object(json!({}), &[]),
            read_only: false,
        },
        Tool {
            name: "request_export",
            description: "Ask the person to export the finished video. It does not export: they are asked and decide.",
            schema: object(json!({}), &[]),
            read_only: false,
        },
    ]
}

/// The size of the list as the model gets it, in characters.
pub fn list_size() -> usize {
    all()
        .iter()
        .map(|tool| tool.name.len() + tool.description.len() + tool.schema.to_string().len())
        .sum()
}

fn str_arg<'a>(args: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

fn num_arg(args: &Map<String, Value>, name: &str) -> Result<Option<f64>> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| bad(format!("{name} must be a number of seconds."))),
    }
}

fn need_num(args: &Map<String, Value>, name: &str) -> Result<f64> {
    num_arg(args, name)?.ok_or_else(|| bad(format!("{name} is needed.")))
}

fn bad(message: String) -> anyhow::Error {
    crate::problem::Problem::new(crate::problem::Code::BadInput, message).into()
}

/// Refuses an argument the schema does not have: a typo does not pass silently.
fn known(tool: &Tool, args: &Map<String, Value>) -> Result<()> {
    let properties = tool.schema["properties"].as_object();
    if let Some(name) = args
        .keys()
        .find(|name| !properties.is_some_and(|known| known.contains_key(*name)))
    {
        let names: Vec<&String> = properties
            .map(|known| known.keys().collect())
            .unwrap_or_default();
        return Err(bad(format!(
            "{} has no argument \"{name}\". It takes: {}.",
            tool.name,
            if names.is_empty() {
                "none".to_string()
            } else {
                names
                    .iter()
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        )));
    }
    for name in tool.schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !args.contains_key(name) {
            return Err(bad(format!("{} needs {name}.", tool.name)));
        }
    }
    Ok(())
}

/// Calls the tool `name` with `args` on the chat. A mistake is an answer with `is_error` set, not a failure of the call.
pub fn call(chat: &mut ClipChat, name: &str, args: &Value) -> Answer {
    let result = run(chat, name, args);
    match result {
        Ok(text) => Answer {
            text,
            is_error: false,
        },
        Err(error) => {
            let problem = Problem::of(&error);
            Answer {
                text: format!("{problem}"),
                is_error: true,
            }
        }
    }
}

fn run(chat: &mut ClipChat, name: &str, args: &Value) -> Result<String> {
    let tools = all();
    let tool = tools.iter().find(|tool| tool.name == name).ok_or_else(|| {
        bad(format!(
            "There is no tool {name}. The tools are {}.",
            tools
                .iter()
                .map(|tool| tool.name)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    let empty = Map::new();
    let args = match args {
        Value::Null => &empty,
        Value::Object(args) => args,
        _ => return Err(bad("The arguments must be an object.".into())),
    };
    known(tool, args)?;
    match name {
        "get_clip_state" => Ok(chat.state()),
        "get_transcript" => Ok(chat.transcript(
            num_arg(args, "from")?,
            num_arg(args, "to")?,
            num_arg(args, "max_words")?.map(|count| count as usize),
        )),
        "get_moments" => {
            let kinds: Vec<String> = args
                .get("kinds")
                .and_then(Value::as_array)
                .map(|kinds| {
                    kinds
                        .iter()
                        .filter_map(|kind| kind.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            chat.moments(&kinds)
        }
        "list_options" => chat.options(str_arg(args, "what")),
        "trim" => chat.trim(need_num(args, "start")?, need_num(args, "end")?),
        "cut_range" => chat.cut_range(need_num(args, "start")?, need_num(args, "end")?),
        "add_effect" => {
            let params = match args.get("params") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(params)) => params.clone(),
                Some(_) => {
                    return Err(bad(
                        "params must be an object such as {\"emoji\": \"fire\"}.".into(),
                    ))
                }
            };
            chat.add_effect(
                str_arg(args, "kind").unwrap_or_default(),
                num_arg(args, "start")?,
                num_arg(args, "end")?,
                num_arg(args, "strength")?,
                &params,
                str_arg(args, "sfx"),
            )
        }
        "remove_effect" => chat.remove_effect(
            args.get("number")
                .and_then(Value::as_u64)
                .ok_or_else(|| bad("number must be a whole number from 1.".into()))?
                as usize,
        ),
        "set_look" => chat.set_look(str_arg(args, "name").unwrap_or_default()),
        "set_captions" => {
            let keywords: Option<Vec<String>> =
                args.get("keywords").and_then(Value::as_array).map(|list| {
                    list.iter()
                        .filter_map(|word| word.as_str().map(str::to_string))
                        .collect()
                });
            chat.set_captions(
                str_arg(args, "style"),
                keywords.as_deref(),
                str_arg(args, "swears"),
            )
        }
        "set_layout" => chat.set_layout(str_arg(args, "layout").unwrap_or_default()),
        "set_hook" => {
            let lines: Vec<String> = args
                .get("lines")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|line| line.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let highlight: Option<Vec<usize>> =
                args.get("highlight").and_then(Value::as_array).map(|list| {
                    list.iter()
                        .filter_map(|number| number.as_u64().map(|number| number as usize))
                        .collect()
                });
            chat.set_hook(&lines, highlight.as_deref())
        }
        "render_preview" => {
            let file = chat.render_preview()?;
            Ok(format!(
                "A preview of rev {} ({:.1}s) is at {}. The person sees it in the app; you cannot watch it.",
                chat.rev(),
                chat.clip().seconds(),
                file.display()
            ))
        }
        "undo" => chat.undo(),
        "redo" => chat.redo(),
        "request_export" => Ok(chat.request_export()),
        _ => unreachable!("every tool of the list is handled"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::session::tests::chat;
    use super::*;

    #[test]
    fn the_tool_list_is_small_and_every_schema_is_strict() {
        let size = list_size();
        assert!(
            size <= LIST_BUDGET,
            "the tool list is {size} characters, over {LIST_BUDGET}"
        );
        let tools = all();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name).collect();
        for wanted in [
            "get_clip_state",
            "get_transcript",
            "get_moments",
            "list_options",
            "trim",
            "cut_range",
            "add_effect",
            "remove_effect",
            "set_look",
            "set_captions",
            "set_layout",
            "set_hook",
            "render_preview",
            "undo",
            "redo",
            "request_export",
        ] {
            assert!(names.contains(&wanted), "{wanted} is missing");
        }
        for tool in &tools {
            assert_eq!(tool.schema["type"], "object", "{}", tool.name);
            assert_eq!(tool.schema["additionalProperties"], false, "{}", tool.name);
            assert!(
                tool.description.len() < 330,
                "{}: {} characters",
                tool.name,
                tool.description.len()
            );
            let properties = tool.schema["properties"].as_object().unwrap();
            for required in tool.schema["required"].as_array().unwrap() {
                assert!(
                    properties.contains_key(required.as_str().unwrap()),
                    "{}",
                    tool.name
                );
            }
        }
        // No tool of the list reaches outside the clip: nothing takes a path or a command.
        assert!(!names
            .iter()
            .any(|name| name.contains("file") || name.contains("run") || name.contains("shell")));
    }

    #[test]
    fn the_effects_in_the_schema_are_those_the_engine_has() {
        let add = all()
            .into_iter()
            .find(|tool| tool.name == "add_effect")
            .unwrap();
        let listed: Vec<&str> = add.schema["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|kind| kind.as_str().unwrap())
            .collect();
        assert_eq!(listed, EffectKind::ALL.map(EffectKind::name));
    }

    #[test]
    fn calls_make_the_edits_and_answer_mistakes_in_plain_words() {
        let mut chat = chat("chat-tools-call");
        chat.begin_turn(1);
        let zoom = call(
            &mut chat,
            "add_effect",
            &json!({"kind": "zoom", "start": 2.4, "end": 3.0, "strength": 0.8}),
        );
        assert!(
            !zoom.is_error && zoom.text.contains("Added a zoom") && zoom.text.contains("rev 1"),
            "{}",
            zoom.text
        );
        let state = call(&mut chat, "get_clip_state", &Value::Null);
        assert!(state.text.contains("1. zoom"), "{}", state.text);
        // A name the schema does not have, a missing argument, a value that is not allowed.
        let typo = call(
            &mut chat,
            "add_effect",
            &json!({"kind": "zoom", "start": 1.0, "strenght": 1}),
        );
        assert!(
            typo.is_error && typo.text.contains("no argument \"strenght\""),
            "{}",
            typo.text
        );
        let missing = call(&mut chat, "cut_range", &json!({"start": 1.0}));
        assert!(
            missing.is_error && missing.text.contains("needs end"),
            "{}",
            missing.text
        );
        let overlap = call(
            &mut chat,
            "add_effect",
            &json!({"kind": "zoom", "start": 2.5}),
        );
        assert!(
            overlap.is_error && overlap.text.contains("zooms overlap"),
            "{}",
            overlap.text
        );
        let unknown = call(&mut chat, "format_disk", &json!({}));
        assert!(
            unknown.is_error && unknown.text.contains("There is no tool"),
            "{}",
            unknown.text
        );
        let text = call(&mut chat, "cut_range", &json!({"start": "one", "end": 2}));
        assert!(text.is_error, "{}", text.text);
        let params = call(
            &mut chat,
            "add_effect",
            &json!({"kind": "sticker", "start": 1.0, "params": {"emoji": "fire", "colour": "red"}}),
        );
        assert!(
            params.is_error && params.text.contains("does not know"),
            "{}",
            params.text
        );
        let removed = call(&mut chat, "remove_effect", &json!({"number": 1}));
        assert!(
            removed.text.contains("Removed effect 1"),
            "{}",
            removed.text
        );
        let undone = call(&mut chat, "undo", &Value::Null);
        assert!(undone.text.starts_with("Undone"), "{}", undone.text);
        // The turn's own edits (the zoom, and its removal) are one undo: the clip is as it was.
        assert!(chat.clip().effects.is_empty() && chat.clip().steps.is_empty());
    }
}
