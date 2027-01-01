//! `sweep`: what a job has in the store, held to what its paid length can need. A signed address cannot limit what is put
//! there, so a step taken over could leave gigabytes: after each step the orchestrator has this look, where the bucket's
//! keys are and no file is opened. What is too large is removed, and the job fails.

use anyhow::Result;
use serde_json::{json, Value};

use crate::checked;
use crate::job::{Job, MOST_CLIPS};
use crate::store::{most_bytes, Store};

const MIB: u64 = 1024 * 1024;

/// The most one file of the job may be: what it may be when read, and for the sound, what its paid length can fill.
fn most_of(key: &str, seconds: u64) -> u64 {
    let most = most_bytes(key);
    if key.ends_with("/audio") {
        // 64 kbit/s is written; twice that and room to spare.
        most.min(32 * MIB + seconds * 16 * 1024)
    } else {
        most
    }
}

/// The most all of a job's files may be together: the sound and the words by the paid length, and the clips by their
/// number, which a short video cannot fill either.
fn most_in_all(seconds: u64, clips: u64) -> u64 {
    512 * MIB + seconds * 64 * 1024 + (clips * 300 * MIB).min(600 * MIB + seconds * 4 * MIB)
}

/// The files to remove, the largest first, so that each is within its own limit and all of them within the job's.
fn too_much(mut files: Vec<(String, u64)>, seconds: u64, clips: u64) -> Vec<(String, u64)> {
    files.sort_by_key(|file| std::cmp::Reverse(file.1));
    let mut total: u64 = files.iter().map(|file| file.1).sum();
    files.retain(|(key, bytes)| {
        let over = *bytes > most_of(key, seconds) || total > most_in_all(seconds, clips);
        if over {
            total -= bytes;
        }
        over
    });
    files
}

/// The paid length and the number of clips the job's room goes by. An edit, a whole recording made tight and a video from an idea hold one video
/// of at most their own length, which is given the room of a clip for each of its minutes and two more.
fn needs(job: &Job) -> (u64, u64) {
    match (job.edit.is_some() || job.whole() || job.faceless.is_some(), job.max_seconds) {
        (true, Some(most)) => {
            let seconds = most.min(checked::LONGEST).ceil() as u64;
            (seconds, 2 + seconds / 60)
        }
        _ => (checked::limit(job).ceil() as u64, job.options.max_clips.unwrap_or(MOST_CLIPS) as u64),
    }
}

pub fn run(job: &Job, store: &Store) -> Result<Value> {
    let files = store.sizes(&job.key(""))?;
    let bytes: u64 = files.iter().map(|file| file.1).sum();
    let (seconds, clips) = needs(job);
    let removed = too_much(files, seconds, clips);
    for (key, size) in &removed {
        tracing::error!("{key} is {size} bytes, more than this job can need: removed");
        store.remove(key)?;
    }
    Ok(json!({ "bytes": bytes, "removed": removed.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(files: &[(&str, u64)]) -> Vec<String> {
        let files = files.iter().map(|(key, size)| (format!("u/u1/j/j1/{key}"), size * MIB)).collect();
        too_much(files, 600, 8).into_iter().map(|file| file.0.replace("u/u1/j/j1/", "")).collect()
    }

    #[test]
    fn a_job_keeps_what_it_can_need_and_no_more() {
        assert!(over(&[("audio", 5), ("transcript.json", 2), ("clips/1.mp4", 200), ("clips/2.mp4", 300)]).is_empty());
        // One file too large for what it is.
        assert_eq!(over(&[("audio", 200), ("video.json", 100), ("clips/1.mp4", 90)]), ["audio", "video.json"]);
        // All of them together: the largest go until the rest fit.
        assert_eq!(over(&[("clips/1.mp4", 1900), ("clips/2.mp4", 1800), ("clips/3.mp4", 90)]), ["clips/1.mp4"]);
    }
}
