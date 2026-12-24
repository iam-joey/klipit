//! The music in the chat editor: choose a song of the person's music folder for the clip, take it away, see what the folder has.
//! An export has the song under the voice, or the voice alone with a card that names the song to add in Instagram (the card says which,
//! where to start it and how loud). Each change is one edit of the clip file (`ClipFile::set_music`), so it undoes with the rest of its turn.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::chips::Chip;
use super::session::ClipChat;
use super::tools::Tool;
use crate::clips::Music;
use crate::music::{card, select, Library, Mood};
use crate::paths;
use crate::problem::{Code, Problem};

fn moods() -> Vec<&'static str> {
    Mood::ALL.iter().map(|mood| mood.name()).collect()
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "set_music",
            description: "Choose the clip's music from the person's music folder (there is none when no folder is set). song (a list_music id) or mood: hype, inspiring, emotional (sadder), serious (darker), chill (calmer), funny (lighter); neither changes the song. level: dB vs the voice; omit for the mood's.",
            schema: json!({
                "type": "object",
                "properties": {
                    "song": {"type": "string"},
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
            description: "The songs of the person's music folder, which music is chosen from (id, title, artist, moods). With a mood, only those that fit it.",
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

/// The bed to put under the clip: the song asked for, else the track asked for (a bed or a sound file, named by the person), else a song of the
/// mood asked for (or of the mood the clip's music was chosen for, which is "change the song"), started where its drop meets the clip's peak.
fn bed_to_set(chat: &ClipChat, args: &Map<String, Value>) -> Result<Music> {
    let home = paths::home();
    let library = Library::open(&home)?;
    let old = chat.clip().music.clone();
    let asked = mood_arg(args)?;
    let current: Vec<String> = old.iter().flat_map(Music::used).collect();
    if let Some(id) = args.get("song").and_then(Value::as_str) {
        let song = library
            .mine()
            .find(|listed| listed.track.id == id)
            .ok_or_else(|| {
                bad(format!(
                    "\"{id}\" is not one of the songs. list_music has them."
                ))
            })?;
        // The same song again keeps the settings it had.
        if let Some(old) = old.as_ref().filter(|old| old.track == id) {
            return Ok(old.clone());
        }
        let mood = asked
            .or(old.as_ref().and_then(|old| old.mood))
            .filter(|mood| song.track.moods.contains(mood))
            .or_else(|| song.track.moods.first().copied())
            .unwrap_or_else(|| select::mood_of(chat.clip()));
        return Ok(select::bed_with(&home, song, chat.clip(), mood));
    }
    if let Some(track) = args.get("track").and_then(Value::as_str) {
        let (kept, _) = library.resolve(track)?;
        // The same track again keeps the settings it had.
        return Ok(match old {
            Some(old) if old.track == kept => old,
            _ => Music::new(kept),
        });
    }
    let mood = asked
        .or(old.as_ref().and_then(|old| old.mood))
        .unwrap_or_else(|| select::mood_of(chat.clip()));
    let mut music = select::bed_for(&home, &library, chat.clip(), mood, &current)
        .ok_or_else(select::no_song)?;
    if current.iter().any(|used| *used == music.track) {
        return Err(bad(format!(
            "That is the only song for the mood {}: try another mood, or name a song.",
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
    let (track, level) = (music.track.clone(), music.level);
    chat.edited(format!("music {}", music.track), |clip| {
        clip.set_music(music)
    })?;
    let said = match card::for_clip(&paths::home(), chat.clip()) {
        Some(card) => format!(
            "The card now says (the song is under the voice in the export, or the person adds it in Instagram from the card):\n{}",
            card.text
        ),
        None => format!("Music {track} at {level:+} dB against the voice."),
    };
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
    let library = Library::open(&paths::home())?;
    let mood = mood_arg(args)?;
    let songs: Vec<String> = library
        .mine()
        .filter(|listed| mood.is_none_or(|mood| listed.track.moods.contains(&mood)))
        .map(|listed| {
            let track = &listed.track;
            format!(
                "{}: {}{} ({})",
                track.id,
                track.title,
                track
                    .artist
                    .as_ref()
                    .map_or(String::new(), |artist| format!(" - {artist}")),
                track
                    .moods
                    .iter()
                    .map(|mood| mood.name())
                    .collect::<Vec<_>>()
                    .join("/")
            )
        })
        .collect();
    Ok(if songs.is_empty() {
        "There are no songs: no music folder is set in Settings, or none of its songs fits that mood. set_music also takes the full path of a sound file.".to_string()
    } else {
        format!("Songs of the music folder:\n{}", songs.join("\n"))
    })
}

fn chip_set_music(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    if let Some(song) = args.get("song").and_then(Value::as_str) {
        let name = Library::open(&paths::home())
            .ok()
            .and_then(|library| library.find(song).map(|listed| listed.track.title.clone()))
            .unwrap_or_else(|| song.to_string());
        return Some(Chip::done(format!("Song: {name}")));
    }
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
    fn a_mood_picks_a_song_of_it_at_its_level_and_changing_the_song_stays_in_the_mood_and_keeps_the_level(
    ) {
        use super::super::session::tests::chat;
        crate::process::with_home("music-mood", || {
            crate::music::testing::own_songs(
                &paths::home(),
                "music-mood-songs",
                &[
                    ("sad-1", "Sad One", Some("Ann"), "emotional"),
                    ("sad-2", "Sad Two", Some("Bo"), "emotional"),
                    ("fast-1", "Fast One", Some("Cy"), "hype"),
                    ("dark", "Dark", Some("Di"), "serious"),
                    ("dark-2", "Dark Two", Some("Ed"), "serious"),
                ],
            );
            let mut chat = chat("music-mood");
            let set = |chat: &mut ClipChat, args: Value| {
                run_set_music(chat, args.as_object().unwrap()).unwrap();
                chat.clip().music.clone().unwrap()
            };
            let first = set(&mut chat, json!({"mood": "emotional"}));
            assert_eq!(
                (first.mood, first.level),
                (Some(Mood::Emotional), Mood::Emotional.level())
            );
            assert!(first.track.starts_with("sad-"));
            // "Change the song": another song of the same mood, at the level the clip has.
            let quieter = set(&mut chat, json!({"level": -14}));
            assert_eq!(quieter.level, -14.0);
            let second = set(&mut chat, json!({}));
            assert_ne!(second.track, quieter.track);
            assert_eq!((second.mood, second.level), (Some(Mood::Emotional), -14.0));
            // "More hype": the song of the new mood at the mood's level; a track named wins over a mood.
            let hype = set(&mut chat, json!({"mood": "hype"}));
            assert_eq!(
                (hype.mood, hype.level, hype.track.as_str()),
                (Some(Mood::Hype), -6.0, "fast-1")
            );
            let named = set(&mut chat, json!({"track": "dance-floor", "mood": "hype"}));
            assert_eq!((named.track.as_str(), named.mood), ("dance-floor", None));
            // The card follows: another song of the mood is another card, a song named is that card, and no music is no card.
            let song_of = |chat: &ClipChat| {
                card::for_clip(&paths::home(), chat.clip()).map(|card| card.song.title)
            };
            assert!(
                song_of(&chat).is_none(),
                "a bed named by id is not a song to name"
            );
            set(&mut chat, json!({"mood": "serious"}));
            let first = song_of(&chat).unwrap();
            set(&mut chat, json!({}));
            assert_ne!(song_of(&chat).unwrap(), first);
            let named = set(&mut chat, json!({"song": "sad-1"}));
            assert_eq!(song_of(&chat).as_deref(), Some("Sad One"));
            assert_eq!(
                (named.track.as_str(), named.mood),
                ("sad-1", Some(Mood::Emotional))
            );
            let said =
                run_set_music(&mut chat, json!({"song": "sad-1"}).as_object().unwrap()).unwrap();
            assert!(said.contains("Song: Sad One - Ann") && said.contains("Music volume"));
            assert!(
                run_set_music(&mut chat, json!({"song": "nope"}).as_object().unwrap()).is_err()
            );
            let listed =
                run_list_music(&mut chat, json!({"mood": "serious"}).as_object().unwrap()).unwrap();
            assert!(listed.contains("dark: Dark - Di") && !listed.contains("sad-1"));
            run_clear_music(&mut chat, &Map::new()).unwrap();
            assert!(song_of(&chat).is_none());
        });
    }

    #[test]
    fn with_no_music_folder_a_mood_gives_no_music_and_says_why() {
        use super::super::session::tests::chat;
        crate::process::with_home("music-none", || {
            let mut chat = chat("music-none");
            let problem = Problem::of(
                &run_set_music(&mut chat, json!({"mood": "hype"}).as_object().unwrap())
                    .unwrap_err(),
            );
            assert!(
                problem.message.contains("no music folder"),
                "{}",
                problem.message
            );
            assert!(chat.clip().music.is_none());
            assert!(run_list_music(&mut chat, &Map::new())
                .unwrap()
                .contains("no music folder"));
        });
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
