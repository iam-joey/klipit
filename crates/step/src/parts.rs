//! A link's picture comes through a proxy, where every byte is paid for. So a clip's part of it is downloaded once for a
//! job and kept in the bucket, and a render run again, or the export of an edit of the clip, takes it from there.

use std::path::Path;

use anyhow::{bail, Result};
use clipkit_engine::intake::{self, Section};
use serde::{Deserialize, Serialize};

use crate::job::{Job, Source};
use crate::store::Store;
use crate::work::Work;

/// What is kept beside a part: where in the video it lies, and how large it is.
#[derive(Serialize, Deserialize)]
struct Kept {
    bytes: u64,
    section: Section,
}

fn names(n: usize) -> [String; 2] {
    [format!("parts/{n}.mp4"), format!("parts/{n}.json")]
}

/// The keys the render of clip `n` reads (first) and writes (second): its own part, and for an edit the one the job it is
/// an edit of kept. None for a video that was uploaded.
pub fn keys(job: &Job, n: usize) -> (Vec<String>, Vec<String>) {
    if !matches!(job.source, Source::Youtube { .. }) {
        return Default::default();
    }
    let own: Vec<String> = names(n).iter().map(|name| job.key(name)).collect();
    let mut reads = own.clone();
    if let Some(edit) = &job.edit {
        reads.extend(names(edit.clip).iter().map(|name| job.source_key(name)));
    }
    (reads, own)
}

/// Puts the parts kept for clip `n` into the work folder, so that only what they do not hold is downloaded. One that
/// cannot be had is downloaded again.
pub fn restore(job: &Job, n: usize, store: &Store, work: &Work, folder: &Path) {
    for (index, pair) in keys(job, n).0.chunks(2).enumerate() {
        if let Err(error) = take(&pair[0], &pair[1], index, store, work, folder) {
            tracing::warn!("a part of the video that was kept could not be had: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
        }
    }
}

fn take(video: &str, record: &str, index: usize, store: &Store, work: &Work, folder: &Path) -> Result<()> {
    if !store.exists(record)? {
        return Ok(());
    }
    let kept: Kept = store.get_json(record, &work.scratch)?;
    // Beside `sections`, which is where downloads land: the runner counts what is there after a step it stopped.
    let file = format!("cached/{index}.mp4");
    if store.get(video, &folder.join(&file))? != kept.bytes {
        bail!("the part is not the one that was recorded");
    }
    let mut manifest = intake::open(folder)?;
    manifest.sections.push(Section { file, ..kept.section });
    std::fs::write(folder.join("video.json"), serde_json::to_string_pretty(&manifest)?)?;
    Ok(())
}

/// Keeps the part just downloaded for clip `n`. A render is not lost for it.
pub fn keep(job: &Job, n: usize, store: &Store, work: &Work, folder: &Path) {
    let writes = keys(job, n).1;
    let [video, record] = writes.as_slice() else { return };
    let put = || -> Result<()> {
        let sections = intake::open(folder)?.sections;
        // What was restored lies in `cached`: only a download is in `sections`.
        let Some(section) = sections.into_iter().filter(|section| section.file.starts_with("sections/")).max_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start))) else { return Ok(()) };
        let file = folder.join(&section.file);
        let bytes = std::fs::metadata(&file)?.len();
        // The record last: with it there, the part is whole.
        store.put(video, &file)?;
        store.put_json(record, &Kept { bytes, section }, &work.scratch)
    };
    if let Err(error) = work.time("keep_part", put) {
        tracing::warn!("the part of the video was not kept: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
    }
}
