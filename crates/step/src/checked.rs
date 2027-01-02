//! What a step reads from the store may have been written by a step that had opened a stranger's file, and been taken over by
//! it. Nothing there is trusted: `video.json` is checked and made again from what the job itself says, and no file the engine
//! is given may name a place on this machine.

use std::path::{Component, Path};

use clipkit_engine::intake::{self, Chapter, Kind, VideoInfo};
use clipkit_engine::{picks, speech};
use clipkit_engine::problem::{Code, Problem, OWN_FILE};
use serde_json::Value;

use crate::job::{Job, Source};
use crate::work::Video;

/// The longest video taken, in seconds.
pub const LONGEST: f64 = 4.0 * 3600.0;
/// How far past a limit a measured length may be: encoders pad, and a site rounds to whole seconds.
pub const SPARE: f64 = 2.0;
pub const MOST_SIDE: u32 = 8192;

/// The fields of a clip file that hold what people said, typed or what a model wrote, which may look like anything
/// ("~2x faster", "/etc/passwd"). Every other string is looked at. A new field of words goes here, or its words stop the
/// render: `packages/editdoc/test/lower.test.ts` holds this to the fields a person can type in.
pub const PROSE: [&str; 19] = [
    "text", "title", "lines", "short", "post", "reason", "description", "channel", "keywords", "highlight", "sub", "speaker", "words", "punchline", "line", "why",
    "on_screen", "opening_note", "share_reason",
];

/// The files of a job that hold words and numbers only. The engine opens nothing they name, and what they hold is what was
/// said, what the person asked for, and what a video or a model called things, so they are not looked through for paths.
pub const WORDS_ONLY: [&str; 4] = [speech::TRANSCRIPT_FILE, speech::speakers::SPEAKERS_FILE, picks::PICKS_FILE, picks::ANSWERS_FILE];

fn refused(what: &str) -> anyhow::Error {
    Problem::new(Code::BadFile, "A file of this job is not what the step before writes.").detail(what).about(OWN_FILE).into()
}

/// The longest sound this job may have, in seconds. An edit's `max_seconds` is how long the finished video may be, not the
/// video it is made from, which the earlier job already took.
pub fn limit(job: &Job) -> f64 {
    job.max_seconds.filter(|_| job.edit.is_none()).map_or(LONGEST, |most| most.min(LONGEST))
}

/// The name of the engine's work folder for this job's video.
pub fn video_key(job: &Job) -> String {
    match job.youtube_id() {
        Some(id) => intake::link_key("youtube", &id),
        None => {
            let mut name = format!("upload-{}", job.video_job());
            name.truncate(100);
            name
        }
    }
}

/// A name that is one file in a folder and nothing else.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn names_a_place(text: &str) -> bool {
    text.starts_with('/') || text.starts_with('\\') || text.starts_with('~') || text.starts_with("file:") || Path::new(text).components().any(|part| part == Component::ParentDir)
}

/// Refuses a file that names a path anywhere but in what people said or wrote.
pub fn no_paths(value: &Value) -> anyhow::Result<()> {
    fn walk(value: &Value, field: &str) -> bool {
        match value {
            Value::String(text) => PROSE.contains(&field) || !names_a_place(text),
            Value::Array(items) => items.iter().all(|item| walk(item, field)),
            Value::Object(fields) => fields.iter().all(|(name, item)| !names_a_place(name) && walk(item, name)),
            _ => true,
        }
    }
    if walk(value, "") {
        Ok(())
    } else {
        Err(refused("it names a path"))
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// `video.json` as this job may have it: its names checked, its numbers in range, and where it came from taken from the
/// job, never from the file.
pub fn video(video: Video, job: &Job) -> anyhow::Result<Video> {
    let info = video.info;
    if info.key != video_key(job) {
        return Err(refused("it is another video's record"));
    }
    let sound = video.audio.strip_prefix("audio.").is_some_and(|ending| ending.len() <= 8 && !ending.is_empty() && ending.chars().all(|c| c.is_ascii_alphanumeric()));
    if !sound {
        return Err(refused("the sound has no plain name"));
    }
    if !(info.duration > 0.0 && info.duration <= LONGEST + SPARE) || info.width > MOST_SIDE || info.height > MOST_SIDE || !(0.0..=1000.0).contains(&info.fps) {
        return Err(refused("a number is out of range"));
    }
    if video.format.as_deref().is_some_and(|format| format != "mov" && format != "matroska") {
        return Err(refused("an unknown container"));
    }
    if video.picture_end.is_some_and(|end| !(end > 0.0 && end <= LONGEST + SPARE)) {
        return Err(refused("a number is out of range"));
    }
    // Where the joined files start: the first at the start, each after the one before.
    let takes = &video.takes;
    let in_order = takes.first().is_none_or(|first| *first == 0.0) && takes.windows(2).all(|pair| pair[1] > pair[0]) && takes.iter().all(|start| start.is_finite() && *start < info.duration);
    if takes.len() > clipkit_engine::tighten::most_takes() || !in_order {
        return Err(refused("the files that were joined are not ones"));
    }
    let (kind, origin) = match (&job.source, job.youtube_id()) {
        (Source::Youtube { .. }, Some(id)) => (Kind::Link, format!("https://www.youtube.com/watch?v={id}")),
        _ => (Kind::File, "upload".to_string()),
    };
    let chapters = info
        .chapters
        .iter()
        .take(500)
        .filter(|chapter| chapter.start.is_finite() && chapter.end.is_finite())
        .map(|chapter| Chapter { start: chapter.start, end: chapter.end, title: cut(&chapter.title, 300) })
        .collect();
    let info = VideoInfo {
        key: video_key(job),
        kind,
        origin,
        title: cut(&info.title, 300),
        channel: info.channel.map(|channel| cut(&channel, 200)),
        duration: info.duration,
        width: info.width,
        height: info.height,
        fps: info.fps,
        chapters,
        has_captions: info.has_captions,
        language: info.language.filter(|code| (1..=12).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
        description: info.description.map(|said| cut(&said, 5000)),
    };
    Ok(Video { info, audio: video.audio, format: video.format, picture_end: video.picture_end, takes: video.takes })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_path_is_refused_everywhere_but_in_what_people_said() {
        assert!(no_paths(&json!({ "words": [{ "text": "/r/all and ../" }], "title": "/me", "n": 3, "video": { "origin": "upload" } })).is_ok());
        for bad in [
            json!({ "recipe": { "ending": { "logo": { "image": "/etc/passwd" } } } }),
            json!({ "music": { "track": "../../x.mp3" } }),
            json!({ "layout_settings": { "a": { "file": "file:///x" } } }),
            json!({ "list": [{ "name": "~/x" }] }),
            json!({ "../x": 1 }),
        ] {
            assert!(no_paths(&bad).is_err(), "{bad}");
        }
    }
}
