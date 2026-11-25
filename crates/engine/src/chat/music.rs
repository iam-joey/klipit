//! The music bed in the chat editor: put a track under the clip, take it away, see what the library has.
//! Each change is one edit of the clip file (`ClipFile::set_music`), so it undoes with the rest of its turn.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::chips::Chip;
use super::session::ClipChat;
use super::tools::Tool;
use crate::clips::Music;
use crate::music::{select, Library, Mood};
use crate::paths;
use crate::problem::{Code, Problem};

fn moods() -> Vec<&'static str> {
    Mood::ALL.iter().map(|mood| mood.name()).collect()
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "set_music",
            description: "Put music under the clip: a track (list_music id or sound file path), or a mood to have one chosen: hype (more energy), inspiring, emotional (sadder, softer), serious (darker), chill (calmer), funny (lighter). Neither: change the song (same mood). level: dB against the voice, -6 usual; omit for the mood's own.",
            schema: json!({
                "type": "object",
                "properties": {
                    "track": {"type": "string"},
                    "mood": {"enum": moods()},
                    "level": {"type": "number", "minimum": -40, "maximum": 6},
                    "offset": {"type": "number", "minimum": 0, "description": "seconds into the track where the clip starts"}
                },
                "required": [],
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
            description: "The tracks of the music library: id, kind, moods, tempo, licence. With a mood, only the tracks that fit it.",
            schema: json!({"type": "object", "properties": {"mood": {"enum": moods()}}, "required": [], "additionalProperties": false}),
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

fn mood_arg(args: &Map<String, Value>) -> Result<Option<Mood>> {
    args.get("mood")
        .and_then(Value::as_str)
        .map(|word| {
            Mood::parse(word).ok_or_else(|| {
                bad(format!(
                    "\"{word}\" is not a mood. Use one of: {}.",
                    moods().join(", ")
                ))
            })
        })
        .transpose()
}

/// The bed to put under the clip: the track asked for, else a track of the mood asked for (or of the mood the clip's music was chosen
/// for, which is "change the song"), started where its drop meets the clip's peak.
fn bed_to_set(chat: &ClipChat, args: &Map<String, Value>) -> Result<Music> {
    let home = paths::home();
    let library = Library::open(&home)?;
    let old = chat.clip().music.clone();
    if let Some(track) = args.get("track").and_then(Value::as_str) {
        let (kept, _) = library.resolve(track)?;
        // The same track again keeps the settings it had.
        return Ok(match old {
            Some(old) if old.track == kept => old,
            _ => Music::new(kept),
        });
    }
    let asked = mood_arg(args)?;
    let mood = asked
        .or(old.as_ref().and_then(|old| old.mood))
        .unwrap_or_else(|| select::mood_of(chat.clip()));
    let current: Vec<String> = old.iter().map(|old| old.track.clone()).collect();
    let mut music =
        select::bed_for(&home, &library, chat.clip(), mood, &current).ok_or_else(|| {
            bad(format!(
                "The music library has no track for the mood {}.",
                mood.name()
            ))
        })?;
    if current.contains(&music.track) {
        return Err(bad(format!(
            "{} is the only track for the mood {}: try another mood, or give a sound file.",
            music.track,
            mood.name()
        )));
    }
    // Changing the song keeps how loud the person has the bed; a new mood sets the mood's level.
    if let (None, Some(old)) = (asked, &old) {
        music.level = old.level;
    }
    Ok(music)
}

fn run_set_music(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let mut music = bed_to_set(chat, args)?;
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

fn run_list_music(_: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let mut library = Library::open(&paths::home())?;
    if let Some(mood) = mood_arg(args)? {
        library
            .tracks
            .retain(|listed| listed.track.moods.contains(&mood));
    }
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
                "{} ({}, {}, {} BPM, {}): {}",
                track.id,
                track.family,
                track
                    .moods
                    .iter()
                    .map(|mood| mood.name())
                    .collect::<Vec<_>>()
                    .join("/"),
                track.bpm.map_or("?".to_string(), |bpm| format!("{bpm:.0}")),
                track.licence,
                track.title
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn chip_set_music(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let Some(track) = args.get("track").and_then(Value::as_str) else {
        return Some(Chip::done(match args.get("mood").and_then(Value::as_str) {
            Some(mood) => format!("Music: {mood}"),
            None => "Music: another song".to_string(),
        }));
    };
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
        // Nothing is required: a track, a mood, or neither (change the song). The moods are the fixed set.
        assert_eq!(tools[0].schema["required"], json!([]));
        assert_eq!(
            tools[0].schema["properties"]["mood"]["enum"],
            json!([
                "hype",
                "inspiring",
                "emotional",
                "serious",
                "chill",
                "funny"
            ])
        );
        // A mood goes on to every other clip and each picks its own track; the offset still does not.
        let mood: Map<String, Value> =
            serde_json::from_value(json!({"mood": "emotional", "offset": 3.0})).unwrap();
        let all = (tools[0].all_clips.unwrap())(&mood).unwrap();
        assert!(all.contains_key("mood") && !all.contains_key("offset"));
    }

    #[test]
    fn a_mood_picks_a_track_of_it_at_its_level_and_changing_the_song_stays_in_the_mood_and_keeps_the_level(
    ) {
        use super::super::session::tests::chat;
        let mut chat = chat("music-mood");
        let mut set = |chat: &mut ClipChat, args: Value| {
            run_set_music(chat, args.as_object().unwrap()).unwrap();
            chat.clip().music.clone().unwrap()
        };
        let library = Library::open(&paths::home()).unwrap();
        let first = set(&mut chat, json!({"mood": "emotional"}));
        assert_eq!(
            (first.mood, first.level),
            (Some(Mood::Emotional), Mood::Emotional.level())
        );
        assert!(library
            .find(&first.track)
            .unwrap()
            .track
            .moods
            .contains(&Mood::Emotional));
        // "Change the song": another track of the same mood, at the level the clip has.
        let quieter = set(&mut chat, json!({"level": -14}));
        assert_eq!(quieter.level, -14.0);
        let second = set(&mut chat, json!({}));
        assert_ne!(second.track, quieter.track);
        assert_eq!((second.mood, second.level), (Some(Mood::Emotional), -14.0));
        // "More hype": a track of the new mood at the mood's level; a track named wins over a mood.
        let hype = set(&mut chat, json!({"mood": "hype"}));
        assert_eq!((hype.mood, hype.level), (Some(Mood::Hype), -6.0));
        assert!(library
            .find(&hype.track)
            .unwrap()
            .track
            .moods
            .contains(&Mood::Hype));
        let named = set(&mut chat, json!({"track": "sad-piano", "mood": "hype"}));
        assert_eq!((named.track.as_str(), named.mood), ("sad-piano", None));
    }

    #[test]
    fn a_mood_that_is_not_one_is_named_in_the_refusal() {
        let args: Map<String, Value> = serde_json::from_value(json!({"mood": "sad"})).unwrap();
        let problem = Problem::of(&mood_arg(&args).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.message.contains("hype") && problem.message.contains("funny"));
        assert_eq!(mood_arg(&Map::new()).unwrap(), None);
    }
}
