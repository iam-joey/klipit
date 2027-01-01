//! The editor's preview of one clip (`docs/phase2-editing.md`, "the preview"): the source picture round the clip, small, and
//! the words said round it. Made by `render` from the part of the video it has already fetched.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{Clean, Voice};
use clipkit_engine::intake::{self, Section, SECTION_PADDING};
use clipkit_engine::{sounds, speech};
use serde_json::{json, Value};

use crate::job::Job;
use crate::media;
use crate::store::Store;
use crate::work::{Video, Work};

// The preview is made only with time the step has to spare: a clip that is made is never lost for it.
const LONGEST_TAKEN: Duration = Duration::from_secs(180);
const LEAST_WORTH: Duration = Duration::from_secs(20);
/// Kept for what comes after it: the clip file and the answer.
const KEPT_BACK: Duration = Duration::from_secs(60);

/// How long the preview may take in a step that is stopped after `budget` seconds (`CLIPKIT_STEP_SECONDS`, when the
/// runner says) and has used `used`. None when there is too little left to try.
pub fn time_for(budget: Option<&str>, used: Duration) -> Option<Duration> {
    time_within(budget, used, LONGEST_TAKEN)
}

/// [`time_for`] of a preview that may take up to `most`.
pub fn time_within(budget: Option<&str>, used: Duration, most: Duration) -> Option<Duration> {
    let Some(budget) = budget.and_then(|seconds| seconds.parse::<u64>().ok()) else {
        return Some(most);
    };
    let left = Duration::from_secs(budget).checked_sub(used + KEPT_BACK)?;
    (left >= LEAST_WORTH).then(|| left.min(most))
}

/// How far before and after the clip the words go.
const WORDS_AROUND: f64 = 30.0;
// What the API takes of the words file.
const MOST_WORDS: usize = 5000;
const MOST_LETTERS: usize = 100;
const MOST_BYTES: usize = 1_000_000;

/// Writes `preview/<n>.mp4` and `preview/<n>.json` for the clip that keeps the source from `clip.0` to `clip.1`, taking
/// no longer than `limit` to encode. With time to spare it also writes the same stretch's sound as "Clean voice" leaves it,
/// `preview/<n>.voice-light.m4a` and `preview/<n>.voice-strong.m4a`, both with its level evened.
#[allow(clippy::too_many_arguments)]
pub fn write(job: &Job, n: usize, store: &Store, work: &Work, video: &Video, folder: &Path, clip: (f64, f64), picture_end: Option<f64>, limit: Duration) -> Result<()> {
    let manifest = intake::open(folder)?;
    let held = |section: &Section| section.end.min(clip.1) - section.start.max(clip.0);
    let section = manifest
        .sections
        .iter()
        .max_by(|a, b| held(a).total_cmp(&held(b)))
        .filter(|section| held(section) > 0.0)
        .ok_or_else(|| anyhow!("the clip's part of the video is not there"))?;
    // The picture round the clip, as far as the part that was fetched goes, and as the upload has one (`picture_end`).
    let from = (clip.0 - SECTION_PADDING).max(section.start).max(section.source_start).max(0.0);
    let to = (clip.1 + SECTION_PADDING).min(section.end).min(video.info.duration).min(picture_end.unwrap_or(f64::MAX));
    let part = folder.join(&section.file);
    let part_path = part.display().to_string();
    put(job, n, store, work, folder, clip, (from, to), (&part_path, section.source_start), (&part, section.source_start), limit)
}

/// [`write`] of a recording made in pieces: the picture is read straight from the upload at `link`, and so is the sound of
/// the same stretch, at its full quality, so that it waits for no piece.
#[allow(clippy::too_many_arguments)]
pub fn whole(job: &Job, n: usize, store: &Store, work: &Work, video: &Video, folder: &Path, clip: (f64, f64), link: &str, limit: Duration) -> Result<()> {
    let from = (clip.0 - SECTION_PADDING).max(0.0);
    let to = (clip.1 + SECTION_PADDING).min(video.info.duration).min(video.picture_end.unwrap_or(f64::MAX));
    let format = video.format.as_deref().ok_or_else(|| anyhow!("the upload's format is not known"))?;
    let voice = work.scratch.join("preview-voice.m4a");
    media::voice(link, format, (from, to - from), &voice)?;
    put(job, n, store, work, folder, clip, (from, to), (link, 0.0), (&voice, from), limit)
}

/// Makes and puts up the preview of the source from `from` to `to`: the picture read from `picture`, which starts `origin`
/// seconds into the video, the cleaned sounds from the file `sound`, which starts `heard` seconds into it.
#[allow(clippy::too_many_arguments)]
fn put(job: &Job, n: usize, store: &Store, work: &Work, folder: &Path, clip: (f64, f64), (from, to): (f64, f64), (picture, origin): (&str, f64), (sound, heard): (&Path, f64), limit: Duration) -> Result<()> {
    let began = Instant::now();
    let small = work.scratch.join("preview.mp4");
    let made = media::preview(picture, (from - origin, to - from), &small, limit)?;

    work.bring(job, store, speech::TRANSCRIPT_FILE, folder)?;
    let said = speech::saved(folder).map(|transcript| transcript.words).unwrap_or_default();
    let words = said
        .iter()
        .filter(|word| word.end >= clip.0 - WORDS_AROUND && word.start <= clip.1 + WORDS_AROUND)
        .map(|word| (word.start.max(0.0), word.end.max(word.start).max(0.0), speech::roman::transliterate_text(&word.text)));
    let about = json!({ "version": 1, "start": thousandths(from), "end": thousandths(from + made.seconds), "width": made.width, "height": made.height });
    let about = about_with(about, words);

    store.put(&job.key(&format!("preview/{n}.mp4")), &small)?;
    store.put_json(&job.key(&format!("preview/{n}.json")), &about, &work.scratch)?;
    for (name, clean) in [("light", Clean::Light), ("strong", Clean::Strong)] {
        if began.elapsed() >= limit / 2 {
            break;
        }
        let file = work.scratch.join(format!("voice-{name}.m4a"));
        sounds::voice_proxy(Voice { clean, level: true }, sound, (from - heard, made.seconds), &file)?;
        store.put(&job.key(&format!("preview/{n}.voice-{name}.m4a")), &file)?;
    }
    Ok(())
}

fn thousandths(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// At most `most` UTF-16 units of `text`, which is how the API counts.
fn cut(text: &str, most: usize) -> String {
    let mut used = 0;
    text.chars().take_while(|c| {
        used += c.len_utf16();
        used <= most
    }).collect()
}

/// The words file: `about` with as many of `words` as the API takes.
fn about_with(mut about: Value, words: impl Iterator<Item = (f64, f64, String)>) -> Value {
    let mut bytes = about.to_string().len() + 16;
    let words: Vec<Value> = words
        .take(MOST_WORDS)
        .map(|(start, end, text)| json!({ "s": thousandths(start), "e": thousandths(end), "text": cut(&text, MOST_LETTERS) }))
        .take_while(|word| {
            bytes += word.to_string().len() + 1;
            bytes <= MOST_BYTES
        })
        .collect();
    about["words"] = json!(words);
    about
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_takes_only_the_time_the_step_has_to_spare() {
        let secs = Duration::from_secs;
        assert_eq!(time_for(None, secs(800)), Some(secs(180)));
        assert_eq!(time_for(Some("870"), secs(100)), Some(secs(180)));
        assert_eq!(time_for(Some("870"), secs(700)), Some(secs(110)));
        assert_eq!(time_for(Some("870"), secs(791)), None);
        assert_eq!(time_for(Some("870"), secs(1000)), None);
    }

    #[test]
    fn the_words_file_stays_within_what_the_api_reads() {
        let long = "\u{e9}".repeat(300);
        let about = about_with(json!({ "version": 1 }), (0..20_000).map(|n| (f64::from(n), f64::from(n) + 0.5, long.clone())));
        let words = about["words"].as_array().unwrap();
        assert!(!words.is_empty() && words.len() <= MOST_WORDS);
        assert_eq!(words[0]["text"].as_str().unwrap().chars().count(), MOST_LETTERS);
        assert!(serde_json::to_vec(&about).unwrap().len() <= MOST_BYTES);
        let short = about_with(json!({ "version": 1 }), (0..20_000).map(|n| (f64::from(n), f64::from(n), "a".into())));
        assert_eq!(short["words"].as_array().unwrap().len(), MOST_WORDS);
        assert_eq!(cut("ab\u{1F600}c", 3), "ab");
    }
}
