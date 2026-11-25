//! "Apply to all clips": the style-like changes a chat made on one clip, made on the other clips of the video.
//!
//! Nothing here asks the model. The calls of the turn that mean the same on any clip (`Tool::all_clips`: a look, the caption
//! style, a layout, a whole-clip effect) are made again on each other clip's own chat, as a turn of its own, so that each clip can
//! take it back from its chat and its history says what happened. What is clip-specific (a cut at 0:12) is left alone.
//! Only one chat is open in the app at a time, so the other clips are not held open by anyone while this runs.

use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use super::driver::{Driver, Event, Options, Spread, TurnRecord};
use super::tools;
use crate::layouts;

/// The calls of `turn` that can be made on any clip, from the calls of the chat's record.
pub fn replayable(turn: &TurnRecord) -> Vec<(String, Value)> {
    let calls: Vec<(String, Value, bool)> = turn
        .tools
        .iter()
        .map(|tool| (tool.name.clone(), tool.input.clone(), tool.is_error))
        .collect();
    tools::for_all_clips(&calls)
}

/// The ids of the video's clips other than `except`.
pub fn others(folder: &Path, except: &str) -> Result<Vec<String>> {
    Ok(layouts::run::clip_files(folder)?
        .iter()
        .filter_map(|file| {
            file.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .filter(|id| id != except)
        .collect())
}

/// Makes `calls` on every other clip of the video. One entry for each clip, whether it worked or not.
pub fn apply(
    home: &Path,
    folder: &Path,
    model: &str,
    from: &str,
    label: &str,
    calls: &[(String, Value)],
) -> Result<Vec<Spread>> {
    let mut done = Vec::new();
    for id in others(folder, from)? {
        let made = Driver::open(home, folder, &format!("{id}.json"), Options::new(model))
            .and_then(|mut driver| driver.apply_calls(label, calls, &mut |_: Event| {}));
        done.push(match made {
            Ok(turn) => Spread {
                clip: id,
                turn: turn.n,
                ok: turn.edits.is_some(),
                problem: turn.error,
            },
            Err(error) => Spread {
                clip: id,
                turn: 0,
                ok: false,
                problem: Some(crate::problem::Problem::of(&error).message),
            },
        });
    }
    tracing::info!(
        clips = done.len(),
        worked = done.iter().filter(|one| one.ok).count(),
        calls = calls.len(),
        "applied to the other clips"
    );
    Ok(done)
}

/// Takes the spread back: on each clip, the turn it made, when it is still the last thing done there. Says how many clips it
/// undid it on.
pub fn undo(home: &Path, folder: &Path, model: &str, spread: &[Spread]) -> Result<usize> {
    let mut undone = 0;
    for one in spread.iter().filter(|one| one.ok) {
        let Ok(mut driver) = Driver::open(
            home,
            folder,
            &format!("{}.json", one.clip),
            Options::new(model),
        ) else {
            continue;
        };
        let last = driver
            .chat()
            .lock()
            .ok()
            .and_then(|chat| chat.applied().last().map(|turn| turn.turn));
        if last == Some(one.turn) {
            driver.direct("/undo", &mut |_| {})?;
            undone += 1;
        }
    }
    tracing::info!(clips = undone, "took back the change on the other clips");
    Ok(undone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::driver::ToolRecord;
    use crate::chat::session::tests::manifest;
    use crate::clips::{self, tests::made};
    use serde_json::json;

    fn video(name: &str, clips_count: usize) -> std::path::PathBuf {
        let folder = crate::process::scratch(name);
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        for number in 1..=clips_count {
            let mut clip = made();
            clip.id = format!("{number}-test");
            clips::save(
                &folder
                    .join(clips::CLIPS_FOLDER)
                    .join(format!("{number}-test.json")),
                &clip,
            )
            .unwrap();
        }
        std::fs::write(
            folder.join("video.json"),
            serde_json::to_string(&manifest()).unwrap(),
        )
        .unwrap();
        folder
    }

    fn record(calls: &[(&str, Value, bool)]) -> TurnRecord {
        let mut record = TurnRecord::new(1, "x", 0);
        record.tools = calls
            .iter()
            .map(|(name, input, is_error)| ToolRecord {
                name: name.to_string(),
                input: input.clone(),
                is_error: *is_error,
                answer: String::new(),
                answer_chars: 0,
            })
            .collect();
        record
    }

    #[test]
    fn only_what_means_the_same_on_any_clip_is_carried_over() {
        let turn = record(&[
            ("set_look", json!({"name": "warm"}), false),
            (
                "set_captions",
                json!({"style": "bold", "keywords": ["money"]}),
                false,
            ),
            ("set_captions", json!({"keywords": ["money"]}), false),
            ("cut_range", json!({"start": 4.0, "end": 4.8}), false),
            ("add_effect", json!({"kind": "zoom", "start": 3.0}), false),
            ("add_effect", json!({"kind": "progress_bar"}), false),
            ("set_look", json!({"name": "film"}), true),
            ("get_clip_state", json!({}), false),
            ("undo", json!({}), false),
        ]);
        let calls = replayable(&turn);
        let names: Vec<(&str, &Value)> = calls
            .iter()
            .map(|(name, args)| (name.as_str(), args))
            .collect();
        assert_eq!(
            names,
            [
                ("set_look", &json!({"name": "warm"})),
                // The keywords are words of the first clip: the style goes, they do not.
                ("set_captions", &json!({"style": "bold"})),
                ("add_effect", &json!({"kind": "progress_bar"})),
            ]
        );
    }

    #[test]
    fn a_change_is_made_on_every_other_clip_as_a_turn_of_its_own_and_can_be_taken_back() {
        let folder = video("chat-spread", 3);
        let home = folder.join("home");
        let calls = vec![("set_look".to_string(), json!({"name": "warm"}))];
        let done = apply(
            &home,
            &folder,
            "m",
            "1-test",
            "Applied from another clip: look warm",
            &calls,
        )
        .unwrap();
        assert_eq!(
            done.iter().map(|one| one.clip.as_str()).collect::<Vec<_>>(),
            ["2-test", "3-test"]
        );
        assert!(done.iter().all(|one| one.ok && one.turn == 1), "{done:?}");
        // Each clip's file has the look, and its own history and ledger say so.
        for one in &done {
            let clip = clips::load(
                &folder
                    .join(clips::CLIPS_FOLDER)
                    .join(format!("{}.json", one.clip)),
            )
            .unwrap();
            assert_eq!(clip.effects.len(), 1, "{}", one.clip);
            let driver = Driver::open(
                &home,
                &folder,
                &format!("{}.json", one.clip),
                Options::new("m"),
            )
            .unwrap();
            assert_eq!(driver.history.turns.len(), 1);
            assert!(driver.chat().lock().unwrap().can_undo());
        }
        // The clip the change came from is untouched.
        let first = clips::load(&folder.join(clips::CLIPS_FOLDER).join("1-test.json")).unwrap();
        assert!(first.effects.is_empty());
        // Taken back: on a clip where something else was done since, it is left alone.
        let mut other = Driver::open(&home, &folder, "3-test.json", Options::new("m")).unwrap();
        {
            let mut chat = other.chat().lock().unwrap();
            chat.begin_turn(2);
            chat.set_captions(Some("bold"), None, None).ok();
            chat.set_look("cool").unwrap();
            chat.end_turn().unwrap();
        }
        other.close();
        drop(other);
        assert_eq!(undo(&home, &folder, "m", &done).unwrap(), 1);
        let second = clips::load(&folder.join(clips::CLIPS_FOLDER).join("2-test.json")).unwrap();
        assert!(second.effects.is_empty());
        let third = clips::load(&folder.join(clips::CLIPS_FOLDER).join("3-test.json")).unwrap();
        assert!(!third.effects.is_empty());
    }
}
