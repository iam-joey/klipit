//! `fetch`: the sound of the video (all the transcript and the picker need) and what is known of it. The picture is not
//! fetched here: each `render` gets only its clip's part of it. The sound is decoded and written again here, and its real
//! length, not the one the file or the site claims, is what the limits are applied to.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use clipkit_engine::intake::{self, media, ytdlp, Kind, VideoInfo};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::tighten;
use serde_json::{json, Value};

use crate::checked::{self, LONGEST, MOST_SIDE, SPARE};
use crate::job::{Job, Source};
use crate::media as ffmpeg;
use crate::store::Store;
use crate::work::{Video, Work};

/// The most streams a real video has.
const MOST_STREAMS: u32 = 16;
/// The name of the job's sound in a work folder.
pub const AUDIO: &str = "audio.m4a";
/// About what reading a video's page takes through a proxy.
pub const PAGE_BYTES: u64 = 1_500_000;

/// What the job paid for through a proxy, in gigabytes (the orchestrator puts the price on it).
pub fn proxied(work: &Work, bytes: u64) {
    if std::env::var_os("CLIPKIT_YTDLP_PROXY").is_some_and(|proxy| !proxy.is_empty()) {
        work.cost("proxy", "proxy", bytes as f64 / 1e9, 0.0);
    }
}

/// The bytes of every file under `folder`: what a download that broke off had brought.
pub fn bytes_under(folder: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(found) if found.is_dir() => bytes_under(&entry.path()),
            Ok(found) => found.len(),
            Err(_) => 0,
        })
        .sum()
}

pub fn run(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    let video = match &job.source {
        Source::Youtube { .. } => youtube(job, store, work)?,
        Source::Upload { key, name } => upload(job, key, name.as_deref(), store, work)?,
        Source::Faceless => return Err(Problem::new(Code::BadInput, "There is no video to fetch.").into()),
    };
    store.put_json(&job.key("video.json"), &video, &work.scratch)?;
    Ok(json!({
        "video": { "title": video.info.title, "duration": video.info.duration, "width": video.info.width, "height": video.info.height, "fps": video.info.fps },
    }))
}

/// Refuses a length over 4 hours, or over what the person can pay for.
pub fn within(job: &Job, seconds: f64) -> Result<()> {
    if seconds > LONGEST + SPARE {
        return Err(Problem::new(Code::NotAVideo, "That video is more than 4 hours long, which is more than Clipkit takes.").into());
    }
    if job.whole() && seconds > tighten::MOST_RECORDING + SPARE {
        return Err(Problem::new(Code::TooLong, "The recording is over 15 minutes long, which is more than can be edited for now.").fix("Record it in shorter parts, and edit each.").into());
    }
    if job.max_seconds.is_some_and(|most| seconds > most + SPARE) {
        return Err(intake::OverLimit { seconds }.into());
    }
    Ok(())
}

/// Writes the job's sound from `file`, and returns the video's length: the one `claimed`, unless what came out is longer.
fn sound(job: &Job, store: &Store, work: &Work, file: &Path, format: &str, claimed: f64) -> Result<f64> {
    let dest = work.scratch.join(AUDIO);
    let real = work.time("audio", || ffmpeg::extract_audio(file, format, checked::limit(job), &dest))?;
    within(job, real)?;
    // A file whose sound goes on long after the length it gives was made to be priced as something it is not.
    if real > claimed + (claimed * 0.05).max(10.0) {
        return Err(Problem::new(Code::BadFile, "This file is longer than it says it is.").fix("Save the video again as an MP4 and upload that.").into());
    }
    work.time("upload", || store.put(&job.key("audio"), &dest))?;
    Ok(real.max(claimed))
}

fn youtube(job: &Job, store: &Store, work: &Work) -> Result<Video> {
    let id = job.youtube_id().ok_or_else(|| anyhow!("not a YouTube link"))?;
    // The link is rebuilt from the id, so that yt-dlp is never handed anything else a person typed.
    let url = format!("https://www.youtube.com/watch?v={id}");
    // What the site says is asked first (and kept for the download): a video with no length, or too long a one, is not fetched.
    let said = work.time("lookup", || ytdlp::details(&url))?;
    let claimed = said["duration"].as_f64().filter(|seconds| *seconds > 0.0);
    let claimed = claimed.ok_or_else(|| Problem::new(Code::LiveStream, "This video has no length yet: it is live, or has not started."))?;
    within(job, claimed)?;
    let most = checked::limit(job) + SPARE;
    let fetched = work.time("download", || intake::fetch_within(&url, Some(most), &mut |_| {}));
    let (folder, manifest) = fetched.inspect_err(|_| proxied(work, bytes_under(&clipkit_engine::paths::videos_dir()) + PAGE_BYTES))?;
    // Counted before anything is made of it: it is paid for whatever it turns out to be.
    let audio = manifest.audio.clone().ok_or_else(|| anyhow!("the sound was not saved"))?;
    let file: PathBuf = folder.join(audio);
    proxied(work, std::fs::metadata(&file)?.len() + PAGE_BYTES);
    if manifest.info.key != checked::video_key(job) {
        return Err(Problem::new(Code::Unexpected, "What was downloaded is not the video that was asked for.").into());
    }
    let (format, _) = ffmpeg::container(&file)?;
    let mut info = manifest.info;
    info.duration = sound(job, store, work, &file, format, info.duration)?;
    Ok(Video { info, audio: AUDIO.into(), format: None, picture_end: None })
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

/// The title of an upload: the person's name for the file without its ending, else the stored file's.
fn title_of(key: &str, name: Option<&str>) -> String {
    stem_of(name.filter(|name| !name.trim().is_empty()).unwrap_or(key)).0
}

fn upload(job: &Job, key: &str, name: Option<&str>, store: &Store, work: &Work) -> Result<Video> {
    let extension = stem_of(key).1;
    let title = title_of(key, name);
    let file = work.scratch.join(format!("upload.{extension}"));
    work.time("download", || store.get(key, &file))?;
    // The container is looked at before anything else is made of the file.
    let (format, streams) = ffmpeg::container(&file)?;
    let probe = media::probe(&file)?;
    acceptable(streams, (probe.has_audio, probe.has_video), (probe.width, probe.height))?;
    work.time("decode", || ffmpeg::decodes(&file.to_string_lossy(), Duration::from_secs(120)))?;
    // What the file claims is enough to refuse it; only what comes out of it is enough to take it.
    within(job, probe.duration)?;
    let duration = sound(job, store, work, &file, format, probe.duration)?;
    // A whole recording may be rendered in pieces, and a piece sees only its own stretch: where the picture stops is looked
    // for while the whole file is here.
    let picture_end = if job.whole() { work.time("picture_end", || Ok(ffmpeg::picture_end(&file)))? } else { None };
    let info = VideoInfo {
        key: checked::video_key(job),
        kind: Kind::File,
        origin: "upload".into(),
        title,
        channel: None,
        duration,
        width: probe.width,
        height: probe.height,
        fps: probe.fps,
        chapters: Vec::new(),
        has_captions: false,
        description: None,
        language: None,
    };
    Ok(Video { info, audio: AUDIO.into(), format: Some(format.to_string()), picture_end })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_is_titled_by_the_persons_name_for_it_not_the_stores() {
        let source: Source = serde_json::from_str(r#"{"type":"upload","key":"u/u1/uploads/a1/video.mp4","name":"My talk.mov"}"#).unwrap();
        let Source::Upload { key, name } = source else { panic!("an upload") };
        assert_eq!(title_of(&key, name.as_deref()), "My talk");
        assert_eq!((title_of(&key, None), title_of(&key, Some(" "))), ("video".to_string(), "video".to_string()));
        // The stored file's ending is what the file is, whatever it was called.
        assert_eq!(stem_of(&key).1, "mp4");
    }
}
