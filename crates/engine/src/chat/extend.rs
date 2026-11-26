//! Reaching past the clip's own edges in the chat editor: read what is said just before and after the clip in the source video, and
//! make the clip start earlier or end later. This is for "the ending is abrupt" (the payoff or the end of the thought lies a few
//! sentences after the cut) and "it needs more context at the start". `trim` can only shorten; this lengthens.
//!
//! An extension is one edit of the clip file (`ClipFile::extend`): the new stretch is cleaned like the rest, and the captions,
//! the title bar and the music are drawn from the clip file again, so the preview and the export have them for the new range. The
//! music's drop is lined up with the clip's peak again. It undoes with the rest of its turn.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::chips::{short, Chip};
use super::session::ClipChat;
use super::tools::Tool;
use crate::clips::{around, Cleanup, ClipFile, Rules, EXTEND_MOST};
use crate::music::{select, Library};
use crate::problem::{Code, Problem};
use crate::speech::{self, Transcript};

/// The most sentences `read_around` shows on a side.
const MOST_SENTENCES: usize = 10;
/// How many it shows when not asked.
const BEFORE: usize = 3;
const AFTER: usize = 5;
/// The most characters of a sentence it shows.
const SENTENCE_CHARS: usize = 160;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "read_around",
            description: "The source video's sentences just before and after the clip, each with the start_by/end_by extend needs to take it in. For an abrupt ending or missing context: find where the thought completes.",
            schema: json!({
                "type": "object",
                "properties": {
                    "before": {"type": "integer", "minimum": 0, "maximum": MOST_SENTENCES},
                    "after": {"type": "integer", "minimum": 0, "maximum": MOST_SENTENCES}
                },
                "required": [],
                "additionalProperties": false
            }),
            read_only: true,
            run: run_read_around,
            chip: chip_read_around,
            all_clips: None,
        },
        Tool {
            name: "extend",
            description: "Make the clip start earlier and/or end later in the source video: seconds to add (read_around gives them), snapped to whole sentences. Max 60 s an edge, 90 s in all. Captions and music are redone.",
            schema: json!({
                "type": "object",
                "properties": {
                    "start_by": {"type": "number", "minimum": 0, "maximum": EXTEND_MOST},
                    "end_by": {"type": "number", "minimum": 0, "maximum": EXTEND_MOST}
                },
                "required": [],
                "additionalProperties": false
            }),
            read_only: false,
            run: run_extend,
            chip: chip_extend,
            all_clips: None,
        },
    ]
}

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

fn count_arg(args: &Map<String, Value>, name: &str, usual: usize) -> Result<usize> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(usual),
        Some(value) => value
            .as_u64()
            .map(|count| (count as usize).min(MOST_SENTENCES))
            .ok_or_else(|| bad(format!("{name} must be a whole number of sentences."))),
    }
}

fn seconds_arg(args: &Map<String, Value>, name: &str) -> Result<f64> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(0.0),
        Some(value) => value
            .as_f64()
            .ok_or_else(|| bad(format!("{name} must be a number of seconds."))),
    }
}

/// The transcript of the video the clip is from.
fn transcript_of(chat: &ClipChat) -> Result<Transcript> {
    speech::saved(chat.folder())
}

fn run_read_around(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let (before, after) = (
        count_arg(args, "before", BEFORE)?,
        count_arg(args, "after", AFTER)?,
    );
    let transcript = transcript_of(chat)?;
    let clip = chat.clip();
    let found = around(clip, &transcript, before, after)?;
    let mut out = format!(
        "The clip is {:.1}-{:.1}s of the {:.0}s video. It starts on \u{201c}{}\u{201d} and ends on \u{201c}{}\u{201d}.\n",
        found.from,
        found.to,
        clip.video.duration,
        short(found.first.text.trim(), SENTENCE_CHARS),
        short(found.last.text.trim(), SENTENCE_CHARS),
    );
    out.push_str("Before the clip, nearest first (start_by takes that sentence in):\n");
    if found.before.is_empty() {
        out.push_str("  nothing: the clip starts where the video does.\n");
    }
    for near in &found.before {
        out.push_str(&format!(
            "  start_by {:.1}: {}\n",
            near.by,
            short(near.text.trim(), SENTENCE_CHARS)
        ));
    }
    out.push_str("After the clip (end_by ends the clip on that sentence):\n");
    if found.after.is_empty() {
        out.push_str("  nothing: the clip ends where the video does.\n");
    }
    for near in &found.after {
        out.push_str(&format!(
            "  end_by {:.1}: {}\n",
            near.by,
            short(near.text.trim(), SENTENCE_CHARS)
        ));
    }
    Ok(out.trim_end().to_string())
}

fn run_extend(chat: &mut ClipChat, args: &Map<String, Value>) -> Result<String> {
    let by = (seconds_arg(args, "start_by")?, seconds_arg(args, "end_by")?);
    let transcript = transcript_of(chat)?;
    let content_type = crate::effects::content_type_of(chat.folder());
    let home = chat.home().to_path_buf();
    let rules =
        Rules::load(&home, &transcript.language, &content_type)?.cleaned(Cleanup::Auto, &home)?;
    let note = match by {
        (start, end) if start > 0.0 && end > 0.0 => {
            format!("extended start +{start:.1}s, end +{end:.1}s")
        }
        (start, _) if start > 0.0 => format!("extended the start by {start:.1}s"),
        (_, end) => format!("extended the end by {end:.1}s"),
    };
    let made = chat.edited(note, |clip| {
        let made = clip.extend(&transcript, &rules, by)?;
        realign_music(&home, clip)?;
        Ok(made)
    })?;
    let mut said = format!(
        "Extended: start +{:.1}s, end +{:.1}s. The clip now starts on \u{201c}{}\u{201d} and ends on \u{201c}{}\u{201d}.",
        made.at_start,
        made.at_end,
        short(made.starts_on.trim(), SENTENCE_CHARS),
        short(made.ends_on.trim(), SENTENCE_CHARS),
    );
    if made.at_start > 0.05 {
        said.push_str(&format!(
            " Everything in the clip is now {:.1}s later on the clip's clock: call get_clip_state before placing effects or cuts.",
            made.at_start
        ));
    }
    Ok(chat.done(said, &[]))
}

/// Lines the music's drop up with the clip's peak again, now that the clip is another length: the song and its settings stay, only where in
/// the song the clip starts changes. Nothing to do for a clip without music, or a track that is not in the music folder.
fn realign_music(home: &std::path::Path, clip: &mut ClipFile) -> Result<()> {
    let Some(old) = clip.music.clone() else {
        return Ok(());
    };
    let Ok(library) = Library::open(home) else {
        return Ok(());
    };
    let Some(song) = library.mine().find(|listed| listed.track.id == old.track) else {
        return Ok(());
    };
    let mood = old.mood.unwrap_or_else(|| select::mood_of(clip));
    let fresh = select::bed_with(home, song, clip, mood);
    if (fresh.offset - old.offset).abs() < 1e-6 {
        return Ok(());
    }
    let mut music = old;
    music.offset = fresh.offset;
    clip.set_music(music)
}

fn chip_read_around(args: &Map<String, Value>, _: &str) -> Option<Chip> {
    let wants = |name: &str, usual: usize| {
        args.get(name)
            .and_then(Value::as_u64)
            .map_or(usual, |count| count as usize)
            > 0
    };
    Some(Chip::done(
        match (wants("before", BEFORE), wants("after", AFTER)) {
            (true, true) => "Read what comes before and after the clip",
            (true, false) => "Read what comes before the clip",
            _ => "Read what comes after the clip",
        },
    ))
}

/// "Extended: start +3.1s, end +6.4s." -> "Added 3.1 s at the start and 6.4 s at the end"
fn chip_extend(args: &Map<String, Value>, answer: &str) -> Option<Chip> {
    let found = |label: &str| {
        let rest = answer.split_once(label)?.1;
        let number: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        number.parse::<f64>().ok().filter(|seconds| *seconds > 0.04)
    };
    let (start, end) = if answer.starts_with("Extended:") {
        (found("start +"), found("end +"))
    } else {
        (
            args.get("start_by")
                .and_then(Value::as_f64)
                .filter(|s| *s > 0.0),
            args.get("end_by")
                .and_then(Value::as_f64)
                .filter(|s| *s > 0.0),
        )
    };
    Some(Chip::done(match (start, end) {
        (Some(start), Some(end)) => {
            format!("Added {start:.1} s at the start and {end:.1} s at the end")
        }
        (Some(start), None) => format!("Added {start:.1} s at the start"),
        (None, Some(end)) => format!("Added {end:.1} s at the end"),
        (None, None) => "Extended the clip".to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::super::session::tests::chat;
    use super::super::tools::{call, chip, list_size, LIST_BUDGET};
    use crate::speech::{Sentence, Transcript, Word, TRANSCRIPT_FILE};
    use serde_json::json;

    /// The test clip's two sentences (10-12.5 and 15-16 s), one sentence before them (5-6.5) and two after (17-19 and 19.4-21).
    fn video() -> Transcript {
        let mut words = Vec::new();
        let mut sentences = Vec::new();
        let mut say = |text: &str, from: f64, to: f64| {
            let parts: Vec<&str> = text.split_whitespace().collect();
            let step = (to - from) / parts.len() as f64;
            let first_word = words.len();
            for (at, part) in parts.iter().enumerate() {
                words.push(Word {
                    text: part.to_string(),
                    start: from + at as f64 * step,
                    end: from + (at + 1) as f64 * step,
                    confidence: 0.9,
                });
            }
            sentences.push(Sentence {
                text: text.into(),
                start: from,
                end: to,
                first_word,
                word_count: parts.len(),
            });
        };
        say("It started badly.", 5.0, 6.5);
        say("Honestly, um that was fucking wild.", 10.0, 12.5);
        say("Then it ended.", 15.0, 16.0);
        say("Because that is the point.", 17.0, 19.0);
        say("And it was great.", 19.4, 21.0);
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences,
        }
    }

    fn with_transcript(name: &str) -> crate::chat::session::ClipChat {
        let chat = chat(name);
        std::fs::write(
            chat.folder().join(TRANSCRIPT_FILE),
            serde_json::to_string(&video()).unwrap(),
        )
        .unwrap();
        chat
    }

    #[test]
    fn read_around_shows_what_comes_before_and_after_with_what_extend_needs() {
        let mut chat = with_transcript("chat-read-around");
        let said = call(&mut chat, "read_around", &json!({"before": 1, "after": 2}));
        assert!(!said.is_error, "{}", said.text);
        assert!(
            said.text.contains("It started badly.")
                && said.text.contains("end_by 2.9: Because that is the point."),
            "{}",
            said.text
        );
        assert!(said.text.contains("Then it ended."), "{}", said.text);
        // Only what was asked for, and it changes nothing.
        assert!(said.text.contains("And it was great."), "{}", said.text);
        assert!(
            !call(&mut chat, "read_around", &json!({"before": 0, "after": 1}))
                .text
                .contains("And it was great.")
        );
        assert_eq!(chat.rev(), 0);
        // A video with no transcript says so in plain words.
        let mut bare = super::super::session::tests::chat("chat-read-around-bare");
        let none = call(&mut bare, "read_around", &json!({}));
        assert!(
            none.is_error && none.text.contains("transcript"),
            "{}",
            none.text
        );
    }

    #[test]
    fn extend_adds_the_stretch_and_says_what_it_ends_on_and_undo_takes_it_back() {
        let mut chat = with_transcript("chat-extend");
        chat.begin_turn(1);
        let before = chat.clip().clone();
        let said = call(&mut chat, "extend", &json!({"end_by": 2.9}));
        assert!(!said.is_error, "{}", said.text);
        assert!(
            said.text.starts_with("Extended: start +0.0s, end +3.")
                && said
                    .text
                    .contains("ends on \u{201c}Because that is the point.\u{201d}"),
            "{}",
            said.text
        );
        assert_eq!(chat.clip().words.last().unwrap().text, "point.");
        assert!(chat.clip().seconds() > before.seconds() + 2.0);
        let chipped = chip("extend", &json!({"end_by": 2.9}), &said.text, false).unwrap();
        assert!(
            chipped.ok
                && chipped.text.starts_with("Added 3.")
                && chipped.text.ends_with("s at the end"),
            "{}",
            chipped.text
        );
        // The start too, which shifts the clip's clock, and says so.
        let start = call(&mut chat, "extend", &json!({"start_by": 3.5}));
        assert!(
            !start.is_error && start.text.contains("later on the clip's clock"),
            "{}",
            start.text
        );
        assert_eq!(chat.clip().words[0].text, "It");
        let undone = call(&mut chat, "undo", &json!({}));
        assert!(undone.text.starts_with("Undone"), "{}", undone.text);
        assert_eq!(chat.clip().kept, before.kept);
        assert_eq!(chat.clip().words, before.words);
    }

    #[test]
    fn extend_is_bounded_and_refuses_in_plain_words() {
        let mut chat = with_transcript("chat-extend-bounds");
        for (args, wanted) in [
            (json!({}), "Give start_by or end_by"),
            (json!({"end_by": 61}), "at most 60"),
            (json!({"end_by": 3, "typo": 1}), "no argument \"typo\""),
        ] {
            let said = call(&mut chat, "extend", &args);
            assert!(
                said.is_error && said.text.contains(wanted),
                "{args}: {}",
                said.text
            );
        }
        // trim still cannot lengthen, and its description points to extend.
        let trim = call(&mut chat, "trim", &json!({"start": 0.0, "end": 60.0}));
        assert!(trim.is_error, "{}", trim.text);
        assert!(super::super::tools::all()
            .iter()
            .find(|tool| tool.name == "trim")
            .unwrap()
            .description
            .contains("extend"));
        assert_eq!(chat.rev(), 0);
    }

    #[test]
    fn the_new_tools_fit_the_list_and_have_friendly_lines() {
        assert!(
            list_size() <= LIST_BUDGET,
            "{} over {LIST_BUDGET}",
            list_size()
        );
        let read = chip("read_around", &json!({}), "...", false).unwrap();
        assert_eq!(read.text, "Read what comes before and after the clip");
        assert_eq!(
            chip("read_around", &json!({"before": 0}), "", false)
                .unwrap()
                .text,
            "Read what comes after the clip"
        );
        let both = chip(
            "extend",
            &json!({}),
            "Extended: start +3.1s, end +6.4s. The clip now...",
            false,
        )
        .unwrap();
        assert_eq!(both.text, "Added 3.1 s at the start and 6.4 s at the end");
        assert_eq!(
            super::super::tools::activity("extend"),
            "Extending the clip"
        );
        assert_eq!(
            super::super::tools::activity("read_around"),
            "Reading what comes around the clip"
        );
    }
}
