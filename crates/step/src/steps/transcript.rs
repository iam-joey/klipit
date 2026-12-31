//! `transcript`: every word that is said, with its time, by the speech source the engine chooses.

use anyhow::Result;
use clipkit_engine::speech::{self, sources};
use clipkit_engine::intake;
use serde_json::{json, Value};

use crate::carry;
use crate::checked;
use crate::job::Job;
use crate::media;
use crate::store::Store;
use crate::work::Work;

pub fn run(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    let video = work.video(job, store)?;
    let folder = work.folder(&video, Vec::new())?;
    // Already there: taken from the shared cache, or made by an earlier try of this step.
    if work.bring(job, store, speech::TRANSCRIPT_FILE, &folder)? {
        let transcript = speech::saved(&folder)?;
        return Ok(json!({ "words": transcript.words.len(), "language": transcript.language, "reused": true }));
    }
    let audio = work.audio(job, store, &video, &folder)?;
    // Cut at what the job paid for, whatever is in the file: no more than that is sent to the speech service.
    work.time("prepare_audio", || media::speech_audio(&audio, checked::limit(job), &folder.join(intake::SPEECH_FILE)))?;
    let (_, transcript) = carry::around(job, store, work, &folder, || {
        work.time("speech", || {
            let model = speech::open(sources::default_source()?)?;
            speech::transcribe(&folder, model.as_ref(), job.language(), &mut |_| {})
        })
    })?;
    let file = folder.join(speech::TRANSCRIPT_FILE);
    let voices = folder.join(speech::speakers::SPEAKERS_FILE);
    work.time("upload", || {
        store.put(&job.key(speech::TRANSCRIPT_FILE), &file)?;
        if voices.is_file() {
            store.put(&job.key(speech::speakers::SPEAKERS_FILE), &voices)?;
        }
        Ok(())
    })?;
    Ok(json!({ "words": transcript.words.len(), "language": transcript.language, "reused": false }))
}
