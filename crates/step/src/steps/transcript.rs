//! `transcript`: every word that is said, with its time, by the speech source the engine chooses.

use anyhow::Result;
use clipkit_engine::speech::{self, sources};
use clipkit_engine::{costs, intake};
use serde_json::{json, Value};

use super::fetch::cache_key;
use crate::job::Job;
use crate::store::Store;
use crate::work::Work;

pub fn run(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    let video = work.video(job, store)?;
    let folder = work.folder(&video, Vec::new())?;
    // Already there: copied from the shared cache by `fetch`, or made by an earlier try of this step.
    if work.bring(job, store, speech::TRANSCRIPT_FILE, &folder)? {
        let transcript = speech::saved(&folder)?;
        return Ok(json!({ "words": transcript.words.len(), "language": transcript.language, "reused": true }));
    }
    let audio = work.audio(job, store, &video, &folder)?;
    work.time("prepare_audio", || intake::media::speech_copy(&audio, &folder.join(intake::SPEECH_FILE)))?;
    let (_, transcript) = work.time("speech", || {
        let model = speech::open(sources::default_source()?)?;
        speech::transcribe(&folder, model.as_ref(), job.language(), &mut |_| {})
    })?;
    let file = folder.join(speech::TRANSCRIPT_FILE);
    let voices = folder.join(speech::speakers::SPEAKERS_FILE);
    work.time("upload", || {
        store.put(&job.key(speech::TRANSCRIPT_FILE), &file)?;
        if voices.is_file() {
            store.put(&job.key(speech::speakers::SPEAKERS_FILE), &voices)?;
        }
        // Shared only when the language was found, not asked for: another user's choice must not become this video's words.
        if let Some(id) = job.youtube_id().filter(|_| job.language().is_none()) {
            store.put(&cache_key(&id, speech::TRANSCRIPT_FILE), &file)?;
            if voices.is_file() {
                store.put(&cache_key(&id, speech::speakers::SPEAKERS_FILE), &voices)?;
            }
        }
        Ok(())
    })?;
    let cost = costs::of_video(&folder);
    if let Some(used) = cost.speech {
        work.cost("speech", used.service, used.minutes, used.usd);
    }
    if let Some(used) = cost.ai {
        work.cost("ai", used.models.join(", "), (used.input_tokens + used.output_tokens) as f64, used.usd.unwrap_or(0.0));
    }
    Ok(json!({ "words": transcript.words.len(), "language": transcript.language, "reused": false }))
}
