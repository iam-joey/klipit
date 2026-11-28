//! The tools the chat editor's model is given: their names, their descriptions and schemas, what each one calls, and the
//! friendly line the screen shows for it.
//!
//! Few, strict and terse: the model sees this list on every request, so it is held to a size by a test. Every time is
//! seconds into the clip. A mistake does not stop the chat: the tool answers with a plain sentence that says what to do.
//!
//! **Adding a tool** (a feature that wants the chat to do something new): write one `fn tool() -> Tool` in a file of your own
//! next to this one (name, terse description, strict schema, a `run` that calls a method of [`ClipChat`], a `chip` for the
//! screen) and add it to the list in `more.rs`. Nothing else here changes: the server, the schema checks, the chips and the
//! evals read the list. An edit goes through `ClipChat::edited`, so that it is saved and undone with the rest of its turn.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::chips::{clock, Chip};
use super::session::ClipChat;
use crate::clips::{EffectKind, LOOKS};
use crate::problem::Problem;

/// The most characters the tool list may take (about 4 a token; 100 more than it was for the names of the two layouts of the gaming frames). A test holds the list to it.
pub const LIST_BUDGET: usize = 7700;

/// What a tool does with the arguments it was called with (already checked against its schema).
pub type Run = fn(&mut ClipChat, &Map<String, Value>) -> Result<String>;
/// The friendly line for a call: the arguments, and what the tool answered. `None`: nothing to show (a look at the clip).
pub type ChipFn = fn(&Map<String, Value>, &str) -> Option<Chip>;

/// See [`Tool::all_clips`].
pub type AllClips = fn(&Map<String, Value>) -> Option<Map<String, Value>>;

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// The tool only reads, so it may run beside others.
    pub read_only: bool,
    pub run: Run,
    pub chip: ChipFn,
    /// For "apply to all clips": what the same call is on another clip, or `None` when it is only meant for this one (a
    /// cut at 0:12 means nothing to another clip). Only changes that mean the same on any clip say yes.
    pub all_clips: Option<AllClips>,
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

/// Every tool: the ones of the editor, then those other features add (`more.rs`).
pub fn all() -> Vec<Tool> {
    let mut tools = core();
    tools.extend(super::more::tools());
    tools
}

fn core() -> Vec<Tool> {
    let kinds: Vec<&str> = EffectKind::ALL.iter().map(|kind| kind.name()).collect();
    let mut looks: Vec<&str> = LOOKS.to_vec();
    looks.push("none");
    vec![
        Tool {
            name: "get_clip_state",
            description: "The clip as it is now: length, hook title, captions, layout, cuts, numbered effects, and the transcript with times. Call it first, and again after undo/redo.",
            schema: object(json!({}), &[]),
            read_only: true,
            run: run_get_clip_state,
            chip: nothing,
            all_clips: None,
        },
        Tool {
            name: "get_transcript",
            description: "The words said between two times, each as word@seconds. Use it to find exact word times before cutting.",
            schema: object(
                json!({"from": number("seconds into the clip"), "to": number("seconds into the clip"), "max_words": {"type": "integer", "minimum": 1, "maximum": 400}}),
                &[],
            ),
            read_only: true,
            run: run_get_transcript,
            chip: nothing,
            all_clips: None,
        },
        Tool {
            name: "get_moments",
            description: "What happens in the clip: laugh, loud, expression (smile, surprise), emphasis (stressed words and punchlines: use it for \"the best part\"), dead_air (pauses, fillers). Speaker is left out unless asked for.",
            schema: object(
                json!({"kinds": {"type": "array", "items": {"type": "string", "enum": crate::moments::clip::KINDS}}}),
                &[],
            ),
            read_only: true,
            run: run_get_moments,
            chip: nothing,
            all_clips: None,
        },
        Tool {
            name: "list_options",
            description: "The looks, effect kinds and their settings, stickers, caption styles, layouts and swear modes there are.",
            schema: object(
                json!({"what": {"type": "string", "enum": ["looks", "effects", "stickers", "caption_styles", "layouts", "swears"]}}),
                &[],
            ),
            read_only: true,
            run: run_list_options,
            chip: nothing,
            all_clips: None,
        },
        Tool {
            name: "trim",
            description: "Keep only the stretch from start to end; everything outside it is cut. It can only shorten the clip: to lengthen it use extend.",
            schema: object(json!({"start": number("seconds into the clip"), "end": number("seconds into the clip")}), &["start", "end"]),
            read_only: false,
            run: run_trim,
            chip: chip_trim,
            all_clips: None,
        },
        Tool {
            name: "cut_range",
            description: "Cut a stretch out of the clip (a pause, a mistake). Everything after it moves up, with its captions and effects. Cut between words.",
            schema: object(json!({"start": number("seconds into the clip"), "end": number("seconds into the clip")}), &["start", "end"]),
            read_only: false,
            run: run_cut_range,
            chip: chip_cut_range,
            all_clips: None,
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
            run: run_add_effect,
            chip: chip_add_effect,
            all_clips: Some(whole_clip_effect),
        },
        Tool {
            name: "remove_effect",
            description: "Take away the effect with this number, as get_clip_state shows it. Numbers change after a removal.",
            schema: object(json!({"number": {"type": "integer", "minimum": 1}}), &["number"]),
            read_only: false,
            run: run_remove_effect,
            chip: chip_remove_effect,
            all_clips: None,
        },
        Tool {
            name: "set_look",
            description: "Give the whole clip a colour look, replacing the one it had.",
            schema: object(json!({"name": {"type": "string", "enum": looks}}), &["name"]),
            read_only: false,
            run: run_set_look,
            chip: chip_set_look,
            all_clips: Some(same_call),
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
            run: run_set_captions,
            chip: chip_set_captions,
            all_clips: Some(captions_for_all),
        },
        Tool {
            name: "set_layout",
            description: "Lay the whole clip out in one of the layouts and plan the crops again. Slow (a few seconds).",
            schema: object(
                json!({"layout": {"type": "string", "enum": crate::layouts::slot::all().iter().map(|layout| layout.name()).filter(|name| !crate::layouts::kinds::boxes::STUDIO_ONLY.contains(name)).collect::<Vec<_>>()}}),
                &["layout"],
            ),
            read_only: false,
            run: run_set_layout,
            chip: chip_set_layout,
            all_clips: Some(same_call),
        },
        Tool {
            name: "set_hook",
            description: "Set the title shown over the start of the clip, one string for each line, and which of its words (counted from 0) are highlighted.",
            schema: object(
                json!({"lines": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "highlight": {"type": "array", "items": {"type": "integer", "minimum": 0}}}),
                &["lines"],
            ),
            read_only: false,
            run: run_set_hook,
            chip: chip_set_hook,
            all_clips: None,
        },
        Tool {
            name: "render_preview",
            description: "Make a short preview video of the clip as it is now and say where it is. The app already makes one after every turn that changed the clip: call this only when asked to.",
            schema: object(json!({}), &[]),
            read_only: true,
            run: run_render_preview,
            chip: chip_render_preview,
            all_clips: None,
        },
        Tool {
            name: "undo",
            description: "Take back everything done in this turn so far, or when nothing was done yet, everything the last turn that changed the clip did.",
            schema: object(json!({}), &[]),
            read_only: false,
            run: run_undo,
            chip: chip_undo,
            all_clips: None,
        },
        Tool {
            name: "redo",
            description: "Make the turn that was last undone again.",
            schema: object(json!({}), &[]),
            read_only: false,
            run: run_redo,
            chip: chip_redo,
            all_clips: None,
        },
        Tool {
            name: "request_export",
            description: "Ask the person to export the finished video. It does not export: they are asked and decide.",
            schema: object(json!({}), &[]),
            read_only: false,
            run: run_request_export,
            chip: chip_request_export,
            all_clips: None,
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
    (tool.run)(chat, args)
}

/// The friendly line the screen shows for a call that was made: `None` for a tool that only looks, or one that is not known.
pub fn chip(name: &str, input: &Value, answer: &str, is_error: bool) -> Option<Chip> {
    let tool = all().into_iter().find(|tool| tool.name == name)?;
    let args = input.as_object().cloned().unwrap_or_default();
    if is_error {
        return Some(Chip::failed(answer));
    }
    (tool.chip)(&args, answer)
}

/// What the screen says while a tool runs.
pub fn activity(name: &str) -> &'static str {
    match name {
        "get_clip_state" => "Looking at the clip",
        "get_transcript" => "Reading the transcript",
        "get_moments" => "Finding the moments",
        "list_options" => "Checking what is available",
        "read_around" => "Reading what comes around the clip",
        "extend" => "Extending the clip",
        "render_preview" => "Making a preview",
        "set_layout" => "Laying the clip out",
        _ => "Editing",
    }
}

// ---------------------------------------------------------------------- what carries over to other clips

fn same_call(args: &Map<String, Value>) -> Option<Map<String, Value>> {
    Some(args.clone())
}

/// The style and the swear mode carry over; the keywords are words of this clip.
fn captions_for_all(args: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut args = args.clone();
    args.remove("keywords");
    (!args.is_empty()).then_some(args)
}

/// An effect that has no time (a look over the whole clip, a progress bar) carries over; one at a moment does not.
fn whole_clip_effect(args: &Map<String, Value>) -> Option<Map<String, Value>> {
    (!args.contains_key("start") && !args.contains_key("end")).then(|| args.clone())
}

/// The calls of a turn that mean the same on any clip, as `(tool, arguments)`, for the ones that worked.
pub fn for_all_clips(calls: &[(String, Value, bool)]) -> Vec<(String, Value)> {
    let tools = all();
    calls
        .iter()
        .filter(|(_, _, is_error)| !is_error)
        .filter_map(|(name, input, _)| {
            let carry = tools.iter().find(|tool| tool.name == name)?.all_clips?;
            let args = carry(input.as_object()?)?;
            Some((name.clone(), Value::Object(args)))
        })
        .collect()
}

// ---------------------------------------------------------------------- what each tool does

fn run_get_clip_state(chat: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    Ok(chat.state())
}

fn run_get_transcript(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    Ok(chat.transcript(
        num_arg(args, "from")?,
        num_arg(args, "to")?,
        num_arg(args, "max_words")?.map(|count| count as usize),
    ))
}

fn run_get_moments(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let kinds: Vec<String> = strings(args, "kinds").unwrap_or_default();
    chat.moments(&kinds)
}

fn run_list_options(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.options(str_arg(args, "what"))
}

fn run_trim(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.trim(need_num(args, "start")?, need_num(args, "end")?)
}

fn run_cut_range(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.cut_range(need_num(args, "start")?, need_num(args, "end")?)
}

fn run_add_effect(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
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

fn run_remove_effect(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.remove_effect(
        args.get("number")
            .and_then(Value::as_u64)
            .ok_or_else(|| bad("number must be a whole number from 1.".into()))? as usize,
    )
}

fn run_set_look(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.set_look(str_arg(args, "name").unwrap_or_default())
}

fn run_set_captions(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.set_captions(
        str_arg(args, "style"),
        strings(args, "keywords").as_deref(),
        str_arg(args, "swears"),
    )
}

fn run_set_layout(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    chat.set_layout(str_arg(args, "layout").unwrap_or_default())
}

fn run_set_hook(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let lines = strings(args, "lines").unwrap_or_default();
    let highlight: Option<Vec<usize>> =
        args.get("highlight").and_then(Value::as_array).map(|list| {
            list.iter()
                .filter_map(|number| number.as_u64().map(|number| number as usize))
                .collect()
        });
    chat.set_hook(&lines, highlight.as_deref())
}

fn run_render_preview(chat: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    let preview = chat.render_preview()?;
    Ok(format!(
        "A preview of rev {} ({:.1}s) is at {}. The person sees it in the app; you cannot watch it.",
        chat.rev(),
        chat.clip().seconds(),
        preview.file.display()
    ))
}

fn run_undo(chat: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    chat.undo()
}

fn run_redo(chat: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    chat.redo()
}

fn run_request_export(chat: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    Ok(chat.request_export())
}

fn strings(args: &Map<String, Value>, name: &str) -> Option<Vec<String>> {
    args.get(name).and_then(Value::as_array).map(|list| {
        list.iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

// ---------------------------------------------------------------------- the friendly line for each

fn nothing(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    None
}

fn seconds_of(args: &Map<String, Value>, name: &str) -> Option<f64> {
    args.get(name).and_then(Value::as_f64)
}

/// "kind" as a person says it: `progress_bar` is a progress bar.
fn words(name: &str) -> String {
    name.replace('_', " ")
}

fn chip_trim(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let (start, end) = (seconds_of(args, "start")?, seconds_of(args, "end")?);
    Some(Chip::cut(format!(
        "Trimmed to {} to {}",
        clock(start),
        clock(end)
    )))
}

fn chip_cut_range(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let (start, end) = (seconds_of(args, "start")?, seconds_of(args, "end")?);
    Some(Chip::cut(format!(
        "Cut {:.1} s at {}",
        (end - start).max(0.0),
        clock(start)
    )))
}

fn chip_add_effect(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let kind = words(str_arg(args, "kind")?);
    Some(Chip::done(match seconds_of(args, "start") {
        Some(start) => format!("Added {kind} at {}", clock(start)),
        None => format!("Added {kind}"),
    }))
}

fn chip_remove_effect(_: &Map<String, Value>, answer: &str) -> Option<Chip> {
    // "Removed effect 2 (a zoom)."
    let kind = answer
        .split_once("(a ")
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(kind, _)| words(kind));
    Some(Chip::done(match kind {
        Some(kind) => format!("Removed the {kind}"),
        None => "Removed an effect".to_string(),
    }))
}

fn chip_set_look(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let name = str_arg(args, "name")?;
    Some(Chip::done(if name == "none" {
        "Took the look off".to_string()
    } else {
        format!("Look: {name}")
    }))
}

fn chip_set_captions(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let mut parts = Vec::new();
    if let Some(style) = str_arg(args, "style") {
        parts.push(format!("{} style", words(style)));
    }
    if args.contains_key("keywords") {
        parts.push("highlighted words".to_string());
    }
    if let Some(swears) = str_arg(args, "swears") {
        parts.push(format!("swears {}", words(swears)));
    }
    Some(Chip::done(format!("Captions: {}", parts.join(", "))))
}

fn chip_set_layout(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    Some(Chip::done(format!(
        "Layout: {}",
        words(str_arg(args, "layout")?)
    )))
}

fn chip_set_hook(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let lines = strings(args, "lines")?.join(" ");
    let shown: String = lines.chars().take(40).collect();
    Some(Chip::done(format!(
        "Title: \u{201c}{shown}{}\u{201d}",
        if lines.chars().count() > 40 {
            "..."
        } else {
            ""
        }
    )))
}

fn chip_render_preview(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    Some(Chip::play("Made a preview"))
}

fn chip_undo(_: &Map<String, Value>, answer: &str) -> Option<Chip> {
    let said = answer
        .strip_prefix("Undone: ")
        .unwrap_or("your last change");
    let said = said
        .split(" Now rev")
        .next()
        .unwrap_or(said)
        .trim_end_matches('.');
    Some(Chip::undo(format!(
        "Undid: {}",
        crate::chat::chips::short(said, 60)
    )))
}

fn chip_redo(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    Some(Chip::redo("Made that change again"))
}

fn chip_request_export(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    Some(Chip::done("Asked you to export"))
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
