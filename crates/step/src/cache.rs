//! The videos many people ask for (`cache/yt/<videoId>/`): their sound, their public facts and their words. Only this
//! writes there, on the orchestrator's machine, which opens no media: no step that does is given anything shared (security
//! I7). A record is written once and names each file by the SHA-256 of its bytes, which is checked again when it is taken.

use std::io::Read;
use std::path::Path;

use anyhow::Result;
use clipkit_engine::intake::VideoInfo;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::speech::{self, Transcript};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::checked;
use crate::job::{Input, Job};
use crate::steps::fetch::{within, AUDIO};
use crate::store::Store;
use crate::work::{Video, Work};

/// `video.json` of the shared folder: what is the same for everyone.
#[derive(Debug, Serialize, Deserialize)]
struct Sound {
    info: VideoInfo,
    audio: String,
}

/// `transcript.json` of the shared folder: the words heard in the sound named.
#[derive(Debug, Serialize, Deserialize)]
struct Words {
    audio: String,
    transcript: String,
    speakers: Option<String>,
}

fn record(youtube_id: &str, name: &str) -> String {
    format!("cache/yt/{youtube_id}/{name}")
}

fn blob(youtube_id: &str, sha: &str) -> Result<String> {
    let hex = sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit());
    anyhow::ensure!(hex, "not a file's name");
    Ok(record(youtube_id, &format!("blob/{sha}")))
}

fn digest(file: &Path) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(file)?;
    let mut piece = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut piece)?;
        if read == 0 {
            return Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect());
        }
        hasher.update(&piece[..read]);
    }
}

/// Brings the file named `sha` to `dest`, and refuses it unless that is what it is.
fn take_blob(store: &Store, youtube_id: &str, sha: &str, dest: &Path) -> Result<()> {
    store.get(&blob(youtube_id, sha)?, dest)?;
    anyhow::ensure!(digest(dest)? == sha, "a shared file is not the one its record names");
    Ok(())
}

/// Puts `file` in the shared folder under its own hash.
fn keep_blob(store: &Store, youtube_id: &str, file: &Path) -> Result<String> {
    let sha = digest(file)?;
    store.put_new(&blob(youtube_id, &sha)?, file)?;
    Ok(sha)
}

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let id = job.youtube_id().ok_or_else(|| Problem::new(Code::BadInput, "Only a link's video is shared."))?;
    match input.mode.as_deref() {
        Some("take") => take(job, &id, store, work),
        Some("keep") => keep(job, &id, store, work),
        _ => Err(Problem::new(Code::BadInput, "The cache is taken from or kept in.").into()),
    }
}

/// Puts what is shared of this video in the job, as `fetch` (and `transcript`) would have. `hit` says whether it did.
fn take(job: &Job, id: &str, store: &Store, work: &Work) -> Result<Value> {
    if !store.exists(&record(id, "video.json"))? {
        return Ok(json!({ "hit": false }));
    }
    let sound: Sound = store.get_json(&record(id, "video.json"), &work.scratch)?;
    let video = checked::video(Video { info: sound.info, audio: AUDIO.into(), format: None, picture_end: None, takes: Vec::new() }, job)?;
    within(job, video.info.duration)?;
    let file = work.scratch.join(AUDIO);
    take_blob(store, id, &sound.audio, &file)?;
    store.put(&job.key("audio"), &file)?;
    store.put_json(&job.key("video.json"), &video, &work.scratch)?;

    let mut transcript_cached = false;
    // Words found with the language left open are everyone's; a language someone chose gets its own.
    if job.language().is_none() && store.exists(&record(id, speech::TRANSCRIPT_FILE))? {
        let words: Words = store.get_json(&record(id, speech::TRANSCRIPT_FILE), &work.scratch)?;
        if words.audio == sound.audio {
            let file = work.scratch.join("words.json");
            take_blob(store, id, &words.transcript, &file)?;
            let transcript: Transcript = serde_json::from_slice(&std::fs::read(&file)?)?;
            if let Some(speakers) = &words.speakers {
                let file = work.scratch.join("voices.json");
                take_blob(store, id, speakers, &file)?;
                let voices: Value = serde_json::from_slice(&std::fs::read(&file)?)?;
                checked::no_paths(&voices)?;
                store.put_json(&job.key(speech::speakers::SPEAKERS_FILE), &voices, &work.scratch)?;
            }
            store.put_json(&job.key(speech::TRANSCRIPT_FILE), &transcript, &work.scratch)?;
            transcript_cached = true;
        }
    }
    Ok(json!({
        "hit": true,
        "video": { "title": video.info.title, "duration": video.info.duration, "width": video.info.width, "height": video.info.height, "fps": video.info.fps },
        "transcriptCached": transcript_cached,
    }))
}

/// Shares what this job fetched and heard, where nothing is shared yet.
fn keep(job: &Job, id: &str, store: &Store, work: &Work) -> Result<Value> {
    // Checked: the job's record is for this id and no other.
    let video = work.video(job, store)?;
    let has_sound = store.exists(&record(id, "video.json"))?;
    let wants_words = job.language().is_none() && !store.exists(&record(id, speech::TRANSCRIPT_FILE))? && store.exists(&job.key(speech::TRANSCRIPT_FILE))?;
    if has_sound && !wants_words {
        return Ok(json!({ "kept": false }));
    }
    let file = work.scratch.join(AUDIO);
    store.get(&job.key("audio"), &file)?;
    let audio = keep_blob(store, id, &file)?;
    if !has_sound {
        let file = work.scratch.join("record.json");
        std::fs::write(&file, serde_json::to_vec(&Sound { info: video.info, audio: audio.clone() })?)?;
        store.put_new(&record(id, "video.json"), &file)?;
    }
    if wants_words {
        // Written out again from what was understood of it, so that nothing else goes along.
        let transcript: Transcript = store.get_json(&job.key(speech::TRANSCRIPT_FILE), &work.scratch)?;
        let file = work.scratch.join("words.json");
        std::fs::write(&file, serde_json::to_vec(&transcript)?)?;
        let transcript = keep_blob(store, id, &file)?;
        let speakers = if store.exists(&job.key(speech::speakers::SPEAKERS_FILE))? {
            let voices: Value = store.get_json(&job.key(speech::speakers::SPEAKERS_FILE), &work.scratch)?;
            checked::no_paths(&voices)?;
            let file = work.scratch.join("voices.json");
            std::fs::write(&file, serde_json::to_vec(&voices)?)?;
            Some(keep_blob(store, id, &file)?)
        } else {
            None
        };
        let file = work.scratch.join("record.json");
        std::fs::write(&file, serde_json::to_vec(&Words { audio, transcript, speakers })?)?;
        store.put_new(&record(id, speech::TRANSCRIPT_FILE), &file)?;
    }
    Ok(json!({ "kept": true }))
}
