//! `render`: one clip from start to finish. Only that clip's part of the video is fetched, then the engine frames it, draws
//! its captions and exports it, exactly as `clipkit make` does with saved picks: no model is asked. An edit's render
//! (`edit.rs`) is the same with the edited clip file; a new clip's also leaves the editor's preview (`preview.rs`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{self, ClipFile, Cut, CutReason, OverlayKind, Shape, Span};
use clipkit_engine::export::batch::Exported;
use clipkit_engine::export::{overlays, Cancel, Mode, Size};
use clipkit_engine::intake::{self, Kind, Section, SECTION_PADDING};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{aiedit, cover, layouts, make, picks, speech, tighten};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::job::{Edit, Input, Job, Source};
use crate::steps::{broll, clean, pieces};
use crate::store::Store;
use crate::work::{Video, Work};
use crate::{checked, edit, media, parts, preview};

/// A fingerprint of what of a clip file a render draws from: two files with the same give the same video. The caption, the
/// scores (which shift a little with the clips they are weighed against) and where the video lies are no part of it.
pub fn cut_of(file: &Path) -> Result<String> {
    let mut clip: Value = serde_json::from_slice(&std::fs::read(file)?)?;
    if let Some(clip) = clip.as_object_mut() {
        for name in ["post", "scorecard", "video"] {
            clip.remove(name);
        }
    }
    Ok(Sha256::digest(clip.to_string()).iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The stretch of the source a clip is made from.
pub(super) fn span(clip: &ClipFile) -> Option<(f64, f64)> {
    let start = clip.kept.iter().map(|span| span.start).reduce(f64::min)?;
    let end = clip.kept.iter().map(|span| span.end).reduce(f64::max)?;
    Some((start, end))
}

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    if let Some(piece) = input.piece {
        return pieces::run(piece, input, store, work);
    }
    let job = &input.job;
    let n = input
        .clip
        .filter(|n| *n > 0)
        .filter(|n| job.edit.is_none() || *n == 1)
        .ok_or_else(|| Problem::new(Code::BadInput, "Which clip to render was not said."))?;
    let video = work.video(job, store)?;
    let folder = work.folder(&video, Vec::new())?;
    work.audio(job, store, &video, &folder)?;
    work.bring_source(job, store, speech::speakers::SPEAKERS_FILE, &folder)?;
    // Not there yet for a clip rendered while the picking goes on, which is a podcast's; the clip file is all that is needed.
    work.bring_source(job, store, picks::PICKS_FILE, &folder)?;
    let fetched = work.scratch.join("clip.json");
    // The cut of the clip file as this render found it in the store.
    let mut read = None;
    let mut clip = match &job.edit {
        Some(edit) => {
            let mut clip = edit::clip(job, edit, store, work, &video)?;
            if !clip.overlays.is_empty() {
                work.time("download_assets", || assets(edit, store, work, &folder, &mut clip))?;
            }
            clips::save(&fetched, &clip)?;
            clip
        }
        None => {
            store.get(&job.key(&format!("clips/{n}.json")), &fetched)?;
            read = Some(cut_of(&fetched)?);
            trusted_clip(&fetched, &video)?;
            clips::load(&fetched)?
        }
    };
    let file = folder
        .join(clips::CLIPS_FOLDER)
        .join(format!("{}.json", clip.id));
    std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER))?;
    std::fs::copy(&fetched, &file)?;

    let mut window = span(&clip).ok_or_else(|| anyhow!("the clip keeps nothing"))?;
    let picture_end = work.time("download_part", || {
        parts::restore(job, n, store, work, &folder);
        let end = part(job, store, work, &video, &folder, window)?;
        parts::keep(job, n, store, work, &folder);
        anyhow::Ok(end)
    })?;
    // What a whole recording's clip file kept before that, to be put back: see where the file is written.
    let mut uncut = None;
    if let Some(end) = picture_end {
        uncut = job.whole().then(|| (clip.kept.clone(), clip.cuts.clone()));
        clip = end_at(&file, end, window.1)?;
        window = span(&clip).ok_or_else(media::no_picture)?;
    }

    let content_type = picks::saved_kind(&folder);
    if job.edit.is_some() {
        work.time("framing", || edit::frame(&file, work, &folder, content_type.as_deref().unwrap_or("podcast")))?;
    }
    let id = clip.id.clone();
    // A whole recording's b-roll gets its footage on the way.
    let exported = if job.whole() {
        broll::export(job, store, work, &video, &folder, &file, content_type.as_deref(), false)?
    } else {
        make_one(work, &video, &clip, content_type.as_deref(), false)?
    };
    let (key, thumb) = (
        job.key(&format!("clips/{n}.mp4")),
        job.key(&format!("clips/{n}.jpg")),
    );
    let picture = cover::file_path(&exported.file);
    let thumb = work.time("upload", || {
        store.put(&key, &exported.file)?;
        if picture.is_file() {
            store.put(&thumb, &picture)?;
            return Ok(Some(thumb.clone()));
        }
        Ok(None)
    })?;
    // The clip is made: a preview that cannot be is only said.
    if job.edit.is_none() {
        // A render begun ahead, of a cut since replaced, leaves its own under these names: what this one does not make
        // anew must not be shown.
        if let Err(error) = unshow(job, n, store, work) {
            tracing::warn!("an earlier preview of clip {n} was not cleared: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
        }
        let budget = std::env::var("CLIPKIT_STEP_SECONDS").ok();
        match preview::time_for(budget.as_deref(), work.used_so_far()) {
            Some(limit) => {
                let made = work.time("preview", || preview::write(job, n, store, work, &video, &folder, window, picture_end, limit));
                if let Err(error) = made {
                    tracing::warn!("no preview of clip {n}: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
                }
            }
            None => tracing::warn!("no preview of clip {n}: the step has no time left for it"),
        }
        // The frames a thumbnail can be made from, likewise only if there is time.
        if preview::time_for(budget.as_deref(), work.used_so_far()).is_some() {
            if let Err(error) = work.time("thumbnail_frames", || thumbnails(job, n, store, work, &folder, &clip)) {
                tracing::warn!("no thumbnail frames of clip {n}: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
            }
        }
    }
    let mut inserts = 0;
    if job.whole() {
        inserts = work.time("upload", || framed(job, store, work, &file, picture_end.is_some()))?;
    }
    // The clip file as it was rendered (its layout, its post caption) is what a later change would start from. Written
    // last: a render that is stopped and run again reads the clip file the picker wrote.
    // A whole recording's keeps all it kept, so that this render run again finds the same and says the same of what is
    // to be paid. Its video is what its document says, which is cut.
    if let Some((kept, cuts)) = uncut {
        keep_all(&file, kept, cuts)?;
    }
    let key_of_clip = job.key(&format!("clips/{n}.json"));
    match &read {
        Some(cut) => write_back(store, &key_of_clip, &work.scratch.join("latest.json"), &file, cut)?,
        // An edit's clip file is its render's own.
        None => store.put(&key_of_clip, &file)?,
    }
    let rendered = clips::load(&file)?;
    let mut result = json!({
        "n": n,
        "id": id,
        // The words drawn on the video are in Roman letters; what is shown beside it is too, whatever the model wrote.
        "title": speech::roman::transliterate_text(&rendered.hook.lines.join(" ")),
        "seconds": (exported.report.seconds * 10.0).round() / 10.0,
        "score": rendered.scorecard.as_ref().map(|card| (card.total * 10.0).round() / 10.0),
        "key": key,
        "thumbKey": thumb,
        "post": rendered.post.as_deref().map(speech::roman::transliterate_text),
        "reason": rendered.scorecard.as_ref().and_then(|card| why(&card.reason)),
        "bytes": exported.report.bytes,
        "width": exported.report.width,
        "height": exported.report.height,
    });
    // A whole recording that was ended where its picture stops is paid for only up to there.
    if let Some(end) = picture_end.filter(|_| job.whole()) {
        result["recordingSeconds"] = json!(end);
    }
    // B-roll is paid for only when the video has it.
    if broll::asked(job) {
        result["broll"] = json!(inserts);
    }
    Ok(result)
}

/// Frames, captions and exports the one clip saved in the work folder, exactly as `clipkit make` does with saved picks, and holds
/// the video to its checks. `picture_only`: a piece of a long clip, which has no sound of its own.
pub(super) fn make_one(work: &Work, video: &Video, clip: &ClipFile, content_type: Option<&str>, picture_only: bool) -> Result<Exported> {
    let out = work.scratch.join("out");
    let only = [clip.id.clone()];
    let options = make::Options {
        saved_only: Some(&video.info.key),
        only: &only,
        content_type,
        mode: Mode::Final,
        // A 16:9 video has one size of its own.
        size: (clip.shape() == Shape::Wide).then_some(Size::Wide),
        out: Some(&out),
        picture_only,
        ..Default::default()
    };
    // How long each of the engine's phases took.
    let mut began = Instant::now();
    let made = make::run(
        &video.info.origin,
        &options,
        &Cancel::default(),
        &mut |event| match event {
            make::Event::Starting { .. } => began = Instant::now(),
            make::Event::Finished { number, .. } if number > 5 => {
                work.took(make::PHASES[number - 1], began.elapsed().as_secs_f64());
            }
            _ => {}
        },
    )?;
    let exported = made.exported.into_iter().next().ok_or_else(|| anyhow!("no video came out"))?;
    if !exported.report.passed() {
        return Err(Problem::new(Code::Unexpected, "The clip's video did not pass its checks.").detail(exported.report.problems.join("; ")).into());
    }
    Ok(exported)
}

/// Why a clip was picked, as it may be shown: in Roman letters, and not at all when it names an address of a place. The model that
/// wrote it had read a stranger's video.
pub fn why(reason: &str) -> Option<String> {
    let reason = speech::roman::transliterate_text(reason);
    (!aiedit::names_address(&reason)).then_some(reason)
}

/// Puts "none" where the preview, its cleaned sounds and the thumbnail frames of clip `n` go: a words file without words,
/// empty sounds, a list of no frames. The API shows none of them.
fn unshow(job: &Job, n: usize, store: &Store, work: &Work) -> Result<()> {
    store.put_json(&job.key(&format!("preview/{n}.json")), &json!({}), &work.scratch)?;
    store.put_json(&job.key(&format!("thumbs/{n}.json")), &json!({ "version": 1, "frames": [] }), &work.scratch)?;
    let none = work.scratch.join("none");
    std::fs::write(&none, b"")?;
    for name in ["light", "strong"] {
        store.put(&job.key(&format!("preview/{n}.voice-{name}.m4a")), &none)?;
    }
    Ok(())
}

/// Puts up `thumbs/<n>/<k>.jpg`, the frames of the clip a thumbnail can be made from, and `thumbs/<n>.json`, where the face is in each.
pub(super) fn thumbnails(job: &Job, n: usize, store: &Store, work: &Work, folder: &Path, clip: &ClipFile) -> Result<()> {
    let frames = cover::thumbnails(folder, &intake::open(folder)?, clip, &work.scratch.join("thumbs"))?;
    let mut faces = Vec::new();
    for (index, (file, moment)) in frames.iter().enumerate() {
        store.put(&job.key(&format!("thumbs/{n}/{}.jpg", index + 1)), file)?;
        faces.push(json!({ "across": moment.across, "top": moment.top }));
    }
    if !faces.is_empty() {
        store.put_json(&job.key(&format!("thumbs/{n}.json")), &json!({ "version": 1, "frames": faces }), &work.scratch)?;
    }
    Ok(())
}

/// Ends the clip file at `file` where the upload's picture stops, `end` in seconds of the source; `last` is where the
/// clip ended until now. A clip with next to nothing left is refused.
pub(super) fn end_at(file: &Path, end: f64, last: f64) -> Result<ClipFile> {
    let mut clip = clips::load(file)?;
    let steps = clip.steps.len();
    clip.cut_range(end, last, CutReason::Hand).map_err(|_| media::no_picture())?;
    if clip.seconds() < 1.0 {
        return Err(media::no_picture());
    }
    // Not a change of the user's, so there is nothing to undo.
    clip.steps.truncate(steps);
    clips::save(file, &clip)?;
    Ok(clip)
}

/// Gives the clip file at `file`, ended where the picture stops ([`end_at`]), back all it kept.
pub(super) fn keep_all(file: &Path, kept: Vec<Span>, cuts: Vec<Cut>) -> Result<()> {
    let mut whole = clips::load(file)?;
    (whole.kept, whole.cuts) = (kept, cuts);
    clips::save(file, &whole)?;
    Ok(())
}

/// Puts the framing the render planned into the whole recording's edit document (`clean` wrote it without), and its
/// new end where the render had to bring that in. The document keeps the b-roll the video was made with; returns how many
/// inserts that is.
pub(super) fn framed(job: &Job, store: &Store, work: &Work, file: &Path, shortened: bool) -> Result<usize> {
    let key = job.key(clean::DOC_FILE);
    let mut doc: Value = store.get_json(&key, &work.scratch)?;
    let clip = clips::load(file)?;
    (doc["framing"], doc["layouts"]) = tighten::framing(&clip);
    clean::for_editor(job, &mut doc);
    // Planning the framing sets the zooms too (and drops a punch-in of the clean look where the person is close already):
    // the document says what was drawn, so that the editor shows it.
    doc["zooms"] = tighten::punched_zooms(&clip);
    if shortened {
        doc["video"] = tighten::video(&clip);
    }
    let mut inserts = 0;
    if broll::asked(job) {
        let shown: Vec<_> = clip.overlays.iter().filter(|overlay| clip.kept.iter().any(|span| span.start <= overlay.start && overlay.start < span.end)).collect();
        inserts = shown.len();
        broll::unlay(&mut doc, |laid| shown.iter().any(|one| laid["asset"] == one.asset && laid["from"]["src"].as_f64().is_some_and(|start| (start - one.start).abs() < 0.002)));
    }
    store.put_json(&key, &doc, &work.scratch)?;
    Ok(inserts)
}

/// Puts the rendered clip file back over the picker's, only while that is still of the cut `read`, which this render was
/// made from: one begun before its clip was certain must not put its file over the one that took its place. The write is
/// on the condition that the file is still the one just looked at, so what lands in between is never written over. A
/// caption written meanwhile is kept. A file that cannot be had is left as it is.
fn write_back(store: &Store, key: &str, copy: &Path, file: &Path, read: &str) -> Result<()> {
    // More than once: the caption may land between the look and the write.
    for _ in 0..3 {
        let Ok(Some(version)) = store.get_versioned(key, copy) else { break };
        if cut_of(copy).ok().as_deref() != Some(read) {
            return Ok(());
        }
        keep_caption(copy, file);
        if store.put_if(key, file, &version)? {
            return Ok(());
        }
    }
    tracing::warn!("the clip file was not written back");
    Ok(())
}

/// Puts the caption of the clip file now in the store (`theirs`) into `file`, when that has none.
fn keep_caption(theirs: &Path, file: &Path) {
    let read = |path: &Path| std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let (Some(mut ours), Some(theirs)) = (read(file), read(theirs)) else { return };
    if ours["post"].is_null() && theirs["post"].is_string() && ours.is_object() {
        ours["post"] = theirs["post"].clone();
        if let Err(error) = std::fs::write(file, ours.to_string()) {
            tracing::warn!("the caption written meanwhile was not kept: {error:#}");
        }
    }
}

/// The clip file, held to this job's video: its own name is a plain one, it is about this video, it names no path, and
/// where the video came from is what the job says. Its history of changes is dropped: nothing here uses it, and it names the
/// fields that changed as `/recipe` and the like, which is not told apart from a path. A render writes its clip file back
/// with such a history, and the same render run again, or an edit of the clip, reads that file.
pub fn trusted_clip(file: &Path, video: &Video) -> Result<()> {
    let mut clip: Value = serde_json::from_slice(&std::fs::read(file)?)?;
    let bad = || {
        Problem::new(
            Code::BadFile,
            "A clip of this job is not what the picker writes.",
        )
        .about(clipkit_engine::problem::OWN_FILE)
    };
    if !clip["id"].as_str().is_some_and(checked::plain_name)
        || clip["video"]["key"].as_str() != Some(video.info.key.as_str())
    {
        return Err(bad().into());
    }
    clip["video"]["origin"] = json!(video.info.origin);
    if let Some(steps) = clip.get_mut("steps") {
        *steps = json!([]);
    }
    checked::no_paths(&clip)?;
    std::fs::write(file, clip.to_string())?;
    Ok(())
}

/// Brings the files of the clip's overlays and has the engine check them and put them where the export reads. A picture
/// (the logo) that cannot be had is left off; a video stops the render.
fn assets(edit: &Edit, store: &Store, work: &Work, folder: &Path, clip: &mut ClipFile) -> Result<()> {
    let mut files = BTreeMap::new();
    for overlay in &clip.overlays {
        let Some(key) = edit.assets.get(&overlay.asset).filter(|_| !files.contains_key(&overlay.asset)) else {
            continue;
        };
        let file = work.scratch.join("assets").join(&overlay.asset);
        match store.get(key, &file) {
            Ok(_) => {
                files.insert(overlay.asset.clone(), file);
            }
            Err(error) if overlay.kind == OverlayKind::Video => return Err(error),
            Err(error) => tracing::warn!("a picture of the clip could not be had: {error:#}"),
        }
    }
    overlays::prepare(folder, clip, &files)?;
    Ok(())
}

/// Puts the part of the video that holds `window` in the work folder, with room to spare on both sides. Where an
/// upload's picture stops well before the window does, says where (seconds of the source).
pub(super) fn part(
    job: &Job,
    store: &Store,
    work: &Work,
    video: &Video,
    folder: &Path,
    window: (f64, f64),
) -> Result<Option<f64>> {
    let mut picture_end = None;
    match &job.source {
        // yt-dlp takes only the stretch asked for, and the engine finds where it starts by its sound.
        Source::Youtube { .. } => {
            // As much as the framing will look at, so that it does not ask for a wider part of its own.
            let margin = layouts::run::render_margin(&work.home)?;
            let wide = ((window.0 - margin).max(0.0), window.1 + margin);
            intake::fetch_sections(folder, &[wide], 1080, &AtomicBool::new(false), &mut |_| {})?;
        }
        Source::Upload { key, .. } => {
            let format = video
                .format
                .as_deref()
                .ok_or_else(|| anyhow!("the upload's format is not known"))?;
            let start = (window.0 - SECTION_PADDING).max(0.0);
            let end = (window.1 + SECTION_PADDING).min(video.info.duration);
            let name = PathBuf::from("sections/part.mp4");
            std::fs::create_dir_all(folder.join("sections"))?;
            picture_end = media::cut(
                &store.link(key)?,
                format,
                (start, end - start, window.1.min(end) - start),
                (video.info.width, video.info.height),
                video.info.fps,
                &folder.join(&name),
            )?
            .map(|seconds| start + seconds);
            let mut manifest = intake::open(folder)?;
            manifest.info.kind = Kind::File;
            let (width, height) = media::part_size(video.info.width, video.info.height);
            manifest.sections = vec![Section {
                start,
                // The video's own end, which the picture can stop a frame short of.
                end,
                max_height: width.min(height),
                min_height: 0,
                file: name.display().to_string(),
                source_start: start,
                match_score: 1.0,
            }];
            std::fs::write(
                folder.join("video.json"),
                serde_json::to_string_pretty(&manifest)?,
            )?;
        }
        // A video from an idea has its own render (`faceless::render`).
        Source::Faceless => return Err(anyhow!("this job has no video")),
    }
    Ok(picture_end)
}

#[cfg(test)]
mod tests {
    use super::why;

    #[test]
    fn why_a_clip_was_picked_is_not_said_when_it_names_an_address() {
        assert_eq!(why("Opens on a surprise, e.g. the price of 3.5 years.").as_deref(), Some("Opens on a surprise, e.g. the price of 3.5 years."));
        for named in ["Follow it at example.com", "Write to me@example.org", "See https://x.y", "Files in /etc/passwd"] {
            assert_eq!(why(named), None, "{named}");
        }
    }
}
