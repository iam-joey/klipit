//! `fetch`: the sound of the video (all the transcript and the picker need) and what is known of it. The picture is not
//! fetched here: each `render` gets only its clip's part of it.

use std::path::Path;

use anyhow::{anyhow, Result};
use clipkit_engine::intake::{self, media, Kind, VideoInfo};
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::job::{Job, Source};
use crate::media as ffmpeg;
use crate::store::Store;
use crate::work::{Video, Work};

/// The longest video taken, in seconds, and the most of anything a real one has.
const MOST_SECONDS: f64 = 4.0 * 3600.0;
const MOST_SIDE: u32 = 8192;
const MOST_STREAMS: u32 = 16;

/// Where the videos many users ask for are kept, one folder for each YouTube video.
pub fn cache_key(youtube_id: &str, name: &str) -> String {
    format!("cache/yt/{youtube_id}/{name}")
}

pub fn run(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    let (video, cached) = match &job.source {
        Source::Youtube { .. } => youtube(job, store, work)?,
        Source::Upload { key } => (upload(job, key, store, work)?, false),
    };
    within(job, video.info.duration)?;
    if video.info.duration > MOST_SECONDS {
        return Err(Problem::new(Code::NotAVideo, "That video is more than 4 hours long, which is more than Clipkit takes.").into());
    }
    store.put_json(&job.key("video.json"), &video, &work.scratch)?;
    // A transcript of this video made for someone else (with the language left to be found) is this one's too.
    let mut transcript_cached = false;
    if let Some(id) = job.youtube_id().filter(|_| job.language().is_none()) {
        transcript_cached = store.copy_if_there(&cache_key(&id, "transcript.json"), &job.key("transcript.json"), &work.scratch)?;
        if transcript_cached {
            store.copy_if_there(&cache_key(&id, "speakers.json"), &job.key("speakers.json"), &work.scratch)?;
        }
    }
    Ok(json!({
        "video": { "title": video.info.title, "duration": video.info.duration, "width": video.info.width, "height": video.info.height, "fps": video.info.fps },
        "cached": cached,
        "transcriptCached": transcript_cached,
    }))
}

fn youtube(job: &Job, store: &Store, work: &Work) -> Result<(Video, bool)> {
    let id = job.youtube_id().ok_or_else(|| anyhow!("not a YouTube link"))?;
    let (record, sound) = (cache_key(&id, "video.json"), cache_key(&id, "audio"));
    if store.exists(&record)? && store.exists(&sound)? {
        let video: Video = store.get_json(&record, &work.scratch)?;
        within(job, video.info.duration)?;
        work.time("copy_cached", || store.copy_if_there(&sound, &job.key("audio"), &work.scratch))?;
        return Ok((video, true));
    }
    // The link is rebuilt from the id, so that yt-dlp is never handed anything else a person typed.
    let url = format!("https://www.youtube.com/watch?v={id}");
    let (folder, manifest) = work.time("download", || intake::fetch_within(&url, job.max_seconds, &mut |_| {}))?;
    let audio = manifest.audio.clone().ok_or_else(|| anyhow!("the sound was not saved"))?;
    let file = folder.join(&audio);
    let video = Video { info: manifest.info, audio, format: None };
    let same = is_that_video(&video.info, &id);
    work.time("upload", || {
        store.put(&job.key("audio"), &file)?;
        if same {
            store.put(&sound, &file)?;
            store.put_json(&record, &video, &work.scratch)?;
        }
        Ok(())
    })?;
    Ok((video, false))
}

/// Refuses a video longer than the person can pay for.
fn within(job: &Job, seconds: f64) -> Result<()> {
    if job.max_seconds.is_some_and(|most| seconds > most) {
        return Err(intake::OverLimit { seconds }.into());
    }
    Ok(())
}

/// Whether what was downloaded for `youtube_id` says it is that video. Others are given what is filed under the id, so
/// nothing is filed there otherwise.
pub(crate) fn is_that_video(info: &VideoInfo, youtube_id: &str) -> bool {
    info.key == intake::link_key("youtube", youtube_id)
}

/// Refuses an upload that cannot be clipped, or is like no real video.
pub(crate) fn acceptable(streams: u32, (has_audio, has_video): (bool, bool), (width, height): (u32, u32)) -> Result<()> {
    if streams > MOST_STREAMS || width > MOST_SIDE || height > MOST_SIDE {
        return Err(Problem::new(Code::BadFile, "This file is not a video Clipkit can read.").fix("Upload an MP4 or MOV file.").into());
    }
    if !has_audio {
        return Err(Problem::no_speech("This video has no sound.").into());
    }
    if !has_video || width == 0 || height == 0 {
        return Err(Problem::new(Code::BadFile, "This file has no picture.").fix("Upload a video file.").into());
    }
    Ok(())
}

/// The file's name without its ending, for the title.
pub(crate) fn stem_of(key: &str) -> (String, String) {
    let name = Path::new(key);
    let stem = name.file_stem().map_or_else(|| "video".to_string(), |stem| stem.to_string_lossy().into_owned());
    let extension = name.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase()).filter(|extension| extension.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or_else(|| "mp4".into());
    (stem, extension)
}

fn upload(job: &Job, key: &str, store: &Store, work: &Work) -> Result<Video> {
    let (title, extension) = stem_of(key);
    let file = work.scratch.join(format!("upload.{extension}"));
    work.time("download", || store.get(key, &file))?;
    // The container is looked at before anything else is made of the file.
    let (format, streams) = ffmpeg::container(&file)?;
    let probe = media::probe(&file)?;
    acceptable(streams, (probe.has_audio, probe.has_video), (probe.width, probe.height))?;
    within(job, probe.duration)?;
    let audio = "audio.m4a".to_string();
    let sound = work.scratch.join(&audio);
    work.time("audio", || ffmpeg::extract_audio(&file, &sound))?;
    work.time("upload", || store.put(&job.key("audio"), &sound))?;
    let mut name = format!("upload-{}", job.job_id);
    name.truncate(100);
    let info = VideoInfo {
        key: name,
        kind: Kind::File,
        origin: "upload".into(),
        title,
        channel: None,
        duration: probe.duration,
        width: probe.width,
        height: probe.height,
        fps: probe.fps,
        chapters: Vec::new(),
        has_captions: false,
        description: None,
        language: None,
    };
    Ok(Video { info, audio, format: Some(format.to_string()) })
}
