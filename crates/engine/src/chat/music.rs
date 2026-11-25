//! The music bed in the chat editor: put a track under the clip, take it away, see what the library has.
//! Each change is one edit of the clip file (`ClipFile::set_music`), so it undoes with the rest of its turn.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::chips::Chip;
use super::session::ClipChat;
use super::tools::Tool;
use crate::clips::Music;
use crate::music::Library;
use crate::paths;
use crate::problem::{Code, Problem};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "set_music",
            description: "Put a music bed under the clip (one of list_music, or the full path of a sound file the person gave). level is dB against the voice while it speaks: -6 is the usual (clearly under it), 0 as loud. The voice ducks it; it swells in pauses and at the end. Off until set.",
            schema: json!({
                "type": "object",
                "properties": {
                    "track": {"type": "string"},
                    "level": {"type": "number", "minimum": -40, "maximum": 6},
                    "offset": {"type": "number", "minimum": 0, "description": "seconds into the track where the clip starts"}
                },
                "required": ["track"],
                "additionalProperties": false
            }),
            read_only: false,
            run: run_set_music,
            chip: chip_set_music,
            all_clips: Some(without_offset),
        },
        Tool {
            name: "clear_music",
            description: "Take the music bed off the clip.",
            schema: json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}),
            read_only: false,
            run: run_clear_music,
            chip: chip_clear_music,
            all_clips: Some(same_call),
        },
        Tool {
            name: "list_music",
            description: "The tracks of the music library: id, mood, tempo, licence.",
            schema: json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}),
            read_only: true,
            run: run_list_music,
            chip: no_chip,
            all_clips: None,
        },
    ]
}

fn same_call(args: &Map<String, Value>) -> Option<Map<String, Value>> {
    Some(args.clone())
}

/// The track and the level carry over to another clip; where in the track this clip starts does not.
fn without_offset(args: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut args = args.clone();
    args.remove("offset");
    Some(args)
}

fn no_chip(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    None
}

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

fn run_set_music(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let track = args
        .get("track")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let (kept, _) = Library::open(&paths::home())?.resolve(track)?;
    // The same track again keeps the settings it had.
    let mut music = match &chat.clip().music {
        Some(old) if old.track == kept => old.clone(),
        _ => Music::new(kept),
    };
    for (name, field) in [("level", &mut music.level), ("offset", &mut music.offset)] {
        if let Some(value) = args.get(name) {
            *field = value
                .as_f64()
                .ok_or_else(|| bad(format!("{name} must be a number.")))?;
        }
    }
    let said = format!(
        "Music {} at {:+} dB against the voice.",
        music.track, music.level
    );
    chat.edited(format!("music {}", music.track), |clip| {
        clip.set_music(music)
    })?;
    Ok(chat.done(said, &[]))
}

fn run_clear_music(chat: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    if chat.clip().music.is_none() {
        return Ok(chat.done("The clip has no music.".into(), &[]));
    }
    chat.edited("music off", |clip| clip.clear_music().map(|_| ()))?;
    Ok(chat.done("Took the music off.".into(), &[]))
}

fn run_list_music(_: &mut ClipChat, _: &Map<String, Value>) -> Result<String> {
    let library = Library::open(&paths::home())?;
    if library.tracks.is_empty() {
        return Ok(
            "The music library is empty. set_music also takes the full path of a sound file."
                .into(),
        );
    }
    Ok(library
        .tracks
        .iter()
        .map(|listed| {
            let track = &listed.track;
            format!(
                "{} ({}, {} BPM, {}): {}",
                track.id,
                track.mood,
                track.bpm.map_or("?".to_string(), |bpm| format!("{bpm:.0}")),
                track.licence,
                track.title
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn chip_set_music(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let track = args.get("track")?.as_str()?;
    let name = std::path::Path::new(track)
        .file_name()
        .map_or(track.to_string(), |name| {
            name.to_string_lossy().into_owned()
        });
    Some(Chip::done(
        match args.get("level").and_then(Value::as_f64) {
            Some(level) => format!("Music: {name} at {level:+} dB"),
            None => format!("Music: {name}"),
        },
    ))
}

fn chip_clear_music(_: &Map<String, Value>, _: &str) -> Option<Chip> {
    Some(Chip::done("Took the music off"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_music_tools_are_strict_and_the_track_carries_to_all_clips_but_not_the_offset() {
        let tools = tools();
        assert_eq!(
            tools.iter().map(|tool| tool.name).collect::<Vec<_>>(),
            ["set_music", "clear_music", "list_music"]
        );
        assert!(tools
            .iter()
            .all(|tool| tool.schema["additionalProperties"] == json!(false)));
        let args: Map<String, Value> =
            serde_json::from_value(json!({"track": "x", "level": -6, "offset": 12.0})).unwrap();
        let all = (tools[0].all_clips.unwrap())(&args).unwrap();
        assert!(
            all.contains_key("track") && all.contains_key("level") && !all.contains_key("offset")
        );
        assert!(tools[2].read_only && tools[2].all_clips.is_none());
    }
}
