//! The render of a whole recording made tight, done in pieces (`clipkit_engine::export::split`): the pictures of each
//! piece on a machine of their own, the sound of the whole video and the editor's preview beside them, and then the join.
//! Each run cuts the clip the same way, from the clip file `clean` wrote. Used only by `render`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{self, ClipFile, Shape};
use clipkit_engine::export::check::{self, Expected};
use clipkit_engine::export::{split, Settings, Size};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{cover, picks, speech};
use serde_json::{json, Value};

use crate::job::{Input, Job, Piece, Source};
use crate::steps::render;
use crate::store::Store;
use crate::work::{Video, Work};
use crate::{media, preview};

/// The longest the preview of a whole recording may take: it has a step of its own.
const PREVIEW_MOST: Duration = Duration::from_secs(600);

/// The sound of the whole video, mixed and levelled.
pub const SOUND_FILE: &str = "pieces/sound.m4a";

/// The picture and the clip file of piece `n`, as its run leaves them.
pub fn piece_files(n: usize) -> [String; 2] {
    [format!("pieces/{n}.mp4"), format!("pieces/{n}.json")]
}

/// The recording made tight, as `clean` wrote it, held to this job's video.
fn whole_clip(job: &Job, store: &Store, work: &Work, video: &Video) -> Result<ClipFile> {
    let file = work.scratch.join("whole.json");
    store.get(&job.key("clips/1.json"), &file)?;
    render::trusted_clip(&file, video)?;
    clips::load(&file)
}

/// How many pieces the recording's render is done in: 0 when it is done in one.
pub fn count(job: &Job, store: &Store, work: &Work) -> Result<usize> {
    let video = work.video(job, store)?;
    // A link's picture is fetched once, not once for each piece.
    if !job.whole() || !matches!(job.source, Source::Upload { .. }) {
        return Ok(0);
    }
    Ok(split::pieces(&whole_clip(job, store, work, &video)?, media::part_fps(video.info.fps)).len())
}

pub fn run(piece: Piece, input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    piece.check()?;
    let Source::Upload { key: upload, .. } = &job.source else {
        return Err(Problem::new(Code::BadInput, "Only an uploaded recording is rendered in pieces.").into());
    };
    if !job.whole() {
        return Err(Problem::new(Code::BadInput, "This job is not rendered in pieces.").into());
    }
    let video = work.video(job, store)?;
    let folder = work.folder(&video, Vec::new())?;
    let clip = whole_clip(job, store, work, &video)?;
    match piece {
        Piece::Picture { n, of } => picture((n, of), clip, job, store, work, &video, &folder),
        Piece::Sound => sound(&clip, job, store, work, &video, &folder),
        Piece::Preview => {
            work.audio(job, store, &video, &folder)?;
            let window = render::span(&clip).ok_or_else(|| anyhow!("the clip keeps nothing"))?;
            let budget = std::env::var("CLIPKIT_STEP_SECONDS").ok();
            let made = preview::time_within(budget.as_deref(), work.used_so_far(), PREVIEW_MOST)
                .ok_or_else(|| anyhow!("the step has no time left for it"))
                .and_then(|limit| work.time("preview", || preview::whole(job, 1, store, work, &video, &folder, window, &store.link(upload)?, limit)));
            // A video is not lost for its preview.
            if let Err(error) = &made {
                tracing::warn!("no preview: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
            }
            Ok(json!({ "preview": made.is_ok() }))
        }
        Piece::Join { of } => join(of, clip, job, store, work, &video),
    }
}

/// The pieces of `clip`, which must be as many as the run was told.
fn cut_up(clip: &ClipFile, fps: f64, of: usize) -> Result<Vec<ClipFile>> {
    let pieces = split::pieces(clip, fps);
    if pieces.len() != of {
        return Err(Problem::new(Code::Unexpected, "The recording is not cut up as it was.").detail(format!("{} pieces, not {of}", pieces.len())).into());
    }
    Ok(pieces)
}

fn picture((n, of): (usize, usize), clip: ClipFile, job: &Job, store: &Store, work: &Work, video: &Video, folder: &Path) -> Result<Value> {
    let piece = cut_up(&clip, media::part_fps(video.info.fps), of)?.swap_remove(n - 1);
    work.audio(job, store, video, folder)?;
    work.bring_source(job, store, speech::speakers::SPEAKERS_FILE, folder)?;
    work.bring_source(job, store, picks::PICKS_FILE, folder)?;
    let file = folder.join(clips::CLIPS_FOLDER).join(format!("{}.json", piece.id));
    std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER))?;
    clips::save(&file, &piece)?;
    let window = render::span(&piece).ok_or_else(|| anyhow!("the piece keeps nothing"))?;
    work.time("download_part", || render::part(job, store, work, video, folder, window))?;
    let content_type = picks::saved_kind(folder);
    let exported = render::make_one(work, video, &piece, content_type.as_deref(), true)?;
    let [video_key, clip_key] = piece_files(n);
    work.time("upload", || {
        store.put(&job.key(&video_key), &exported.file)?;
        store.put(&job.key(&clip_key), &file)
    })?;
    // The video's cover and the frames a thumbnail can be made from come from its first piece.
    if n == 1 {
        let picture = cover::file_path(&exported.file);
        if picture.is_file() {
            store.put(&job.key("clips/1.jpg"), &picture)?;
        }
        if let Err(error) = work.time("thumbnail_frames", || render::thumbnails(job, 1, store, work, folder, &piece)) {
            tracing::warn!("no thumbnail frames: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
        }
    }
    Ok(json!({ "n": n, "frames": exported.report.frames }))
}

fn sound(clip: &ClipFile, job: &Job, store: &Store, work: &Work, video: &Video, folder: &Path) -> Result<Value> {
    let audio = work.audio(job, store, video, folder)?;
    let fps = media::part_fps(video.info.fps);
    let out = work.scratch.join("sound.m4a");
    let settings = Settings::load(&work.home)?;
    work.time("mix", || split::sound(&work.home, clip, ((fps * 1000.0).round() as u32, 1000), (&audio, 0.0), &out, settings.finished.audio_kbps))?;
    work.time("upload", || store.put(&job.key(SOUND_FILE), &out))?;
    Ok(json!({ "bytes": std::fs::metadata(&out)?.len() }))
}

fn join(of: usize, clip: ClipFile, job: &Job, store: &Store, work: &Work, video: &Video) -> Result<Value> {
    let fps = media::part_fps(video.info.fps);
    let pieces = cut_up(&clip, fps, of)?;
    let (mut pictures, mut planned) = (Vec::with_capacity(of), Vec::with_capacity(of));
    work.time("download_pieces", || -> Result<()> {
        for n in 1..=of {
            let [video_key, clip_key] = piece_files(n);
            let (picture, file) = (work.scratch.join(format!("{n}.mp4")), work.scratch.join(format!("{n}.json")));
            store.get(&job.key(&video_key), &picture)?;
            store.get(&job.key(&clip_key), &file)?;
            // Written by a step that read the person's media: held to the job's video as every clip file is.
            render::trusted_clip(&file, video)?;
            pictures.push(picture);
            planned.push(clips::load(&file)?);
        }
        Ok(())
    })?;
    let sound = work.scratch.join("sound.m4a");
    store.get(&job.key(SOUND_FILE), &sound)?;
    let out = work.scratch.join("joined.mp4");
    let files: Vec<&Path> = pictures.iter().map(PathBuf::as_path).collect();
    work.time("join", || split::join(&files, &sound, &out))?;
    let frames: i64 = pieces.iter().map(|piece| split::frames(piece, fps)).sum();
    let expected = Expected {
        size: if clip.shape() == Shape::Wide { Size::Wide } else { Size::P1080 },
        shape: clip.shape(),
        fps,
        frames,
        seconds: frames as f64 / fps,
        sound: true,
    };
    let report = work.time("check", || check::check(&out, expected, &Settings::load(&work.home)?.checks))?;
    if !report.passed() {
        return Err(Problem::new(Code::Unexpected, "The clip's video did not pass its checks.").detail(report.problems.join("; ")).into());
    }
    let (key, thumb) = (job.key("clips/1.mp4"), job.key("clips/1.jpg"));
    let thumb = work.time("upload", || {
        store.put(&key, &out)?;
        Ok::<_, anyhow::Error>(store.exists(&thumb)?.then_some(thumb))
    })?;
    let merged = work.scratch.join("merged.json");
    clips::save(&merged, &put_together(clip, planned))?;
    render::framed(job, store, work, &merged, false)?;
    store.put(&job.key("clips/1.json"), &merged)?;
    // The pieces have served: what they held is not kept with the job.
    let none = work.scratch.join("none");
    std::fs::write(&none, b"")?;
    let used = (1..=of).flat_map(piece_files).chain([SOUND_FILE.to_string()]);
    for name in used {
        if let Err(error) = store.put(&job.key(&name), &none) {
            tracing::warn!("a piece was not cleared: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
        }
    }
    let clip = clips::load(&merged)?;
    Ok(json!({
        "n": 1,
        "id": clip.id,
        "title": speech::roman::transliterate_text(&clip.hook.lines.join(" ")),
        "seconds": (report.seconds * 10.0).round() / 10.0,
        "score": Value::Null,
        "key": key,
        "thumbKey": thumb,
        "post": Value::Null,
        "bytes": report.bytes,
        "width": report.width,
        "height": report.height,
    }))
}

/// The whole clip with the framing its pieces planned, each part of it from the piece it is in.
fn put_together(mut clip: ClipFile, planned: Vec<ClipFile>) -> ClipFile {
    let (mut parts, mut zooms) = (Vec::new(), Vec::new());
    for (n, piece) in planned.into_iter().enumerate() {
        if n == 0 {
            clip.planned_for = piece.planned_for;
        }
        parts.extend(piece.parts);
        zooms.extend(piece.zooms);
        for (layout, settings) in piece.layout_settings {
            let kept = clip.layout_settings.entry(layout).or_default();
            for (name, value) in settings {
                kept.entry(name).or_insert(value);
            }
        }
    }
    parts.dedup_by(|later, earlier| later.start <= earlier.start);
    if let Some(first) = parts.first_mut() {
        first.start = first.start.min(clip.kept.first().map_or(0.0, |span| span.start));
    }
    if !parts.is_empty() {
        clip.parts = parts;
    }
    clip.zooms = zooms;
    clip
}
