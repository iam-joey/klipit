//! The render of a whole recording made tight, done in pieces (`clipkit_engine::export::split`): the pictures of each
//! piece on a machine of their own, the sound of the whole video and the editor's preview beside them, and then the join.
//! Each run cuts the clip the same way, from the clip file `clean` wrote. Used only by `render`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{self, ClipFile, Cut, Shape, Span, Zoom};
use clipkit_engine::export::check::{self, Expected};
use clipkit_engine::export::{size, split, Settings, Size};
use clipkit_engine::intake::SECTION_PADDING;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{cover, picks, speech};
use serde_json::{json, Value};

use crate::job::{Input, Job, Piece, Source};
use crate::steps::{broll, render};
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

/// A recording ended where its picture stops: where that is, and what its clip file kept before.
type CutShort = Option<(f64, Vec<Span>, Vec<Cut>)>;

/// The recording made tight, as `clean` wrote it, held to this job's video, and ended where the upload's picture stops
/// when that is well before the clip does, as a render made in one ends it (`render::part`). Every run does this the same
/// way, before the clip is cut up.
fn whole_clip(job: &Job, store: &Store, work: &Work, video: &Video) -> Result<(ClipFile, CutShort)> {
    let file = work.scratch.join("whole.json");
    store.get(&job.key("clips/1.json"), &file)?;
    render::trusted_clip(&file, video)?;
    let clip = clips::load(&file)?;
    let last = render::span(&clip).ok_or_else(|| anyhow!("the clip keeps nothing"))?.1;
    match video.picture_end.filter(|end| media::falls_short(last, *end, video.info.fps)) {
        Some(end) => {
            let short = (end, clip.kept, clip.cuts);
            Ok((render::end_at(&file, end, last)?, Some(short)))
        }
        None => Ok((clip, None)),
    }
}

/// How many pieces the recording's render is done in: 0 when it is done in one.
pub fn count(job: &Job, store: &Store, work: &Work) -> Result<usize> {
    let video = work.video(job, store)?;
    // A link's picture is fetched once, not once for each piece. Where the picture stops has to be known.
    if !job.whole() || !matches!(job.source, Source::Upload { .. }) || video.picture_end.is_none() {
        return Ok(0);
    }
    Ok(split::pieces(&whole_clip(job, store, work, &video)?.0, media::part_fps(video.info.fps)).len())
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
    let (clip, short) = whole_clip(job, store, work, &video)?;
    match piece {
        Piece::Picture { n, of } => picture((n, of), clip, job, store, work, &video, &folder),
        Piece::Sound => sound(&clip, upload, job, store, work, &video),
        Piece::Preview => {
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
        Piece::Join { of } => join(of, (clip, short), job, store, work, &video),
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
    // The clip already ends where the picture does. A picture still short here has a gap at the end of this piece: it is
    // read on to the clip's end, so that the frames before the gap are held over it, as in a render made in one.
    if work.time("download_part", || render::part(job, store, work, video, folder, window))?.is_some() {
        let end = render::span(&clip).ok_or_else(media::no_picture)?.1;
        if work.time("download_part", || render::part(job, store, work, video, folder, (window.0, end)))?.is_some() {
            return Err(media::no_picture());
        }
    }
    let content_type = picks::saved_kind(folder);
    let exported = broll::export(job, store, work, video, folder, &file, content_type.as_deref(), true)?;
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

/// The voice is read from the upload itself, at its full quality, as the parts of the picture are: never from the small
/// copy made for speech to text.
fn sound(clip: &ClipFile, upload: &str, job: &Job, store: &Store, work: &Work, video: &Video) -> Result<Value> {
    let (first, last) = render::span(clip).ok_or_else(|| anyhow!("the clip keeps nothing"))?;
    let (from, to) = ((first - SECTION_PADDING).max(0.0), (last + SECTION_PADDING).min(video.info.duration));
    let format = video.format.as_deref().ok_or_else(|| anyhow!("the upload's format is not known"))?;
    let voice = work.scratch.join("voice.m4a");
    work.time("download_audio", || media::voice(&store.link(upload)?, format, (from, to - from), &voice))?;
    let fps = media::part_fps(video.info.fps);
    let out = work.scratch.join("sound.m4a");
    let settings = Settings::load(&work.home)?;
    work.time("mix", || split::sound(&work.home, clip, ((fps * 1000.0).round() as u32, 1000), (&voice, from), &out, settings.finished.audio_kbps))?;
    work.time("upload", || store.put(&job.key(SOUND_FILE), &out))?;
    Ok(json!({ "bytes": std::fs::metadata(&out)?.len() }))
}

fn join(of: usize, (clip, short): (ClipFile, CutShort), job: &Job, store: &Store, work: &Work, video: &Video) -> Result<Value> {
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
        // The size each piece was made at, as a render made in one picks it: 720p for a picture that does not fill 1080.
        size: size::choose(&video.info, (clip.shape() == Shape::Wide).then_some(Size::Wide))?,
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
    let inserts = render::framed(job, store, work, &merged, short.is_some())?;
    // The clip file keeps all it kept, as a render made in one leaves it: run again, the join finds and says the same.
    let mut recorded = None;
    if let Some((end, kept, cuts)) = short {
        render::keep_all(&merged, kept, cuts)?;
        recorded = Some(end);
    }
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
    let mut result = json!({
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
    });
    // A recording that was ended where its picture stops is paid for only up to there.
    if let Some(end) = recorded {
        result["recordingSeconds"] = json!(end);
    }
    // B-roll is paid for only when the video has it.
    if broll::asked(job) {
        result["broll"] = json!(inserts);
    }
    Ok(result)
}

/// The zoom of the whole video from what its pieces planned. Each piece says how close the picture is over its own
/// stretch of the source: what it wrote down past that stretch is the next piece's to say, and where the next piece starts
/// closer or further than the one before it ended, that is a step of its own.
/// `planned` is each piece's start and the zoom it planned.
fn zooms_together(planned: &[(f64, &[Zoom])]) -> Vec<Zoom> {
    let (mut zooms, mut now): (Vec<Zoom>, f64) = (Vec::new(), 1.0);
    for (n, &(start, steps)) in planned.iter().enumerate() {
        let from = if n == 0 { f64::NEG_INFINITY } else { start + 1e-6 };
        let to = planned.get(n + 1).map_or(f64::INFINITY, |next| next.0 - 1e-6);
        if n > 0 {
            let opens = steps.iter().rfind(|step| step.at <= from).map_or(1.0, |step| step.zoom);
            if (opens - now).abs() > 1e-9 {
                zooms.push(Zoom { at: start, zoom: opens });
                now = opens;
            }
        }
        for step in steps.iter().filter(|step| step.at > from && step.at < to) {
            zooms.push(step.clone());
            now = step.zoom;
        }
    }
    zooms
}

/// The whole clip with the framing its pieces planned, each part of it from the piece it is in.
fn put_together(mut clip: ClipFile, planned: Vec<ClipFile>) -> ClipFile {
    let mut parts = Vec::new();
    let zooms: Vec<(f64, &[Zoom])> = planned.iter().map(|piece| (piece.kept.first().map_or(0.0, |span| span.start), &piece.zooms[..])).collect();
    clip.zooms = zooms_together(&zooms);
    // The inserts the pieces were made with: one whose footage failed is on none of them.
    clip.overlays = planned.iter().flat_map(|piece| piece.overlays.iter().cloned()).collect();
    clip.overlays.dedup_by(|later, earlier| later.asset == earlier.asset && later.start == earlier.start);
    for (n, piece) in planned.into_iter().enumerate() {
        if n == 0 {
            clip.planned_for = piece.planned_for;
        }
        parts.extend(piece.parts);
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
    clip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zoom_of_the_whole_video_is_each_pieces_own_over_its_stretch() {
        let steps = |list: &[(f64, f64)]| list.iter().map(|&(at, zoom)| Zoom { at, zoom }).collect::<Vec<_>>();
        // Held across a join: the second piece says so at its start, which is no change there.
        let (first, second) = (steps(&[(40.0, 1.12), (60.0, 1.0)]), steps(&[(50.0, 1.12), (60.0, 1.0), (90.0, 1.12)]));
        assert_eq!(zooms_together(&[(0.0, &first), (50.0, &second)]), steps(&[(40.0, 1.12), (60.0, 1.0), (90.0, 1.12)]));
        // The second piece cannot take it (no face there): the zoom is let go at the join.
        let without = steps(&[(90.0, 1.12)]);
        assert_eq!(zooms_together(&[(0.0, &first), (50.0, &without)]), steps(&[(40.0, 1.12), (50.0, 1.0), (90.0, 1.12)]));
    }
}
