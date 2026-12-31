//! `pick`: the best moments of the video, each made into a clip file that a `render` works from.

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{self, Cleanup};
use clipkit_engine::export::Cancel;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{intake, model, picks, post, speech};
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
    if !work.bring(job, store, speech::TRANSCRIPT_FILE, &folder)? {
        return Err(Problem::new(Code::NoTranscript, "This job has no transcript yet.").into());
    }
    let transcript = speech::saved(&folder)?;
    // The loudness of the sound is one of the things moments are found by.
    let audio = work.audio(job, store, &video, &folder)?;
    work.time("prepare_audio", || media::speech_audio(&audio, checked::limit(job), &folder.join(intake::SPEECH_FILE)))?;
    let options = picks::Options { content_type: job.content_type().map(str::to_string), count: job.options.max_clips, ..Default::default() };
    let (done, content_type, made) = carry::around(job, store, work, &folder, || {
        let done = work.time("model", || {
            let provider = model::default_provider()?;
            picks::pick_reporting(&folder, &video.info, &transcript, provider.as_ref(), &options, &Cancel::default(), &mut |_| {})
        })?;
        let content_type = done.picks.content_type().to_string();
        let mut best = done.picks.best();
        if let Some(most) = job.options.max_clips {
            best = &best[..most.min(best.len())];
        }
        if best.is_empty() {
            return Err(Problem::new(Code::NoPicks, "No moment worth a clip was found in this video.").into());
        }
        let made = work.time("clips", || {
            let made = clips::make_ranked(&work.home, &folder, &video.info, &transcript, best, 1, &content_type, Cleanup::Auto)?;
            // The Instagram captions of all the clips, in one request; the clips are made all the same without them.
            post::fill_quietly(&folder, &video.info);
            Ok(made)
        })?;
        Ok((done, content_type, made))
    })?;
    let mut listed = Vec::new();
    work.time("upload", || {
        for (at, summary) in made.clips.iter().enumerate() {
            let n = at + 1;
            let clip = clips::load(&summary.file)?;
            store.put(&job.key(&format!("clips/{n}.json")), &summary.file)?;
            let card = clip.scorecard.as_ref().ok_or_else(|| anyhow!("a clip without its scores"))?;
            listed.push(json!({
                "n": n,
                "title": summary.title,
                "seconds": (summary.after * 10.0).round() / 10.0,
                "score": (card.total * 10.0).round() / 10.0,
                "reason": card.reason,
                "post": clip.post,
            }));
        }
        store.put(&job.key(picks::PICKS_FILE), &folder.join(picks::PICKS_FILE))
    })?;
    Ok(json!({ "contentType": content_type, "language": transcript.language, "modelCalls": done.calls, "clips": listed }))
}
