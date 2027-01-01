//! `pick`: the best moments of the video, each made into a clip file that a `render` works from.
//!
//! The strongest clips are handed on while the picking goes on: each is uploaded at once and named in a line of its own on
//! stdout, `{"told":{"n":1,...}}`, so that its render can start. Its Instagram caption is written meanwhile and told in a
//! second line, `{"told":{"n":1,"post":...}}`. The step's result is still the last line, and lists every clip, those too.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{self, Cleanup, Summary};
use clipkit_engine::export::Cancel;
use clipkit_engine::intake::VideoInfo;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::speech::Transcript;
use clipkit_engine::{intake, model, picks, post, speech};
use serde_json::{json, Value};

use crate::carry;
use crate::checked;
use crate::job::{Job, MOST_CLIPS};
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
    // What an earlier try had told is told again, under the same numbers. A file that cannot be had is done without.
    if let Err(error) = work.bring(job, store, picks::ANSWERS_FILE, &folder) {
        tracing::warn!("what an earlier try had picked is not used: {error:#}");
    }
    let most = job.options.max_clips.unwrap_or(MOST_CLIPS);
    // The clips handed on early, by number: each is uploaded, and what was said of it stands.
    let mut told: BTreeMap<usize, Value> = BTreeMap::new();
    let (done, content_type, listing) = carry::around(job, store, work, &folder, || {
        let done = work.time("model", || {
            let provider = model::default_provider()?;
            let mut number = 0;
            picks::pick_streaming(&folder, &video.info, &transcript, provider.as_ref(), &options, &Cancel::default(), &mut |progress| {
                let picks::Progress::Clip(pick) = progress else { return };
                number += 1;
                if number > most {
                    return;
                }
                // Only a podcast's clips are told early.
                match tell(job, store, work, &video.info, &folder, &transcript, pick, number) {
                    Ok(clip) => {
                        told.insert(number, clip);
                    }
                    // It is made with the others, under the same number.
                    Err(error) => tracing::warn!("clip {number} could not be handed on early: {error:#}"),
                }
            })
        })?;
        let content_type = done.picks.content_type().to_string();
        let mut best = done.picks.best();
        // A clip handed on that the final ranking left out of the places comes on top of them.
        best = &best[..(most + told.len()).min(MOST_CLIPS).min(best.len())];
        if best.is_empty() {
            return Err(Problem::new(Code::NoPicks, "No moment worth a clip was found in this video.").into());
        }
        let made = work.time("clips", || {
            let mut made = Vec::new();
            for (at, pick) in best.iter().enumerate().filter(|(at, _)| !told.contains_key(&(at + 1))) {
                let one = clips::make_ranked(&work.home, &folder, &video.info, &transcript, std::slice::from_ref(pick), at + 1, &content_type, Cleanup::Auto)?;
                made.extend(one.clips.into_iter().map(|summary| (at + 1, summary)));
            }
            // The Instagram captions of all these clips, in one request; the clips are made all the same without them.
            if !made.is_empty() {
                post::fill_quietly(&folder, &video.info);
            }
            Ok(made)
        })?;
        let listing = work.time("upload", || {
            let mut listing = told.clone();
            for (n, summary) in &made {
                listing.insert(*n, upload(job, store, summary, *n)?);
            }
            store.put(&job.key(picks::PICKS_FILE), &folder.join(picks::PICKS_FILE))?;
            Ok(listing.into_values().collect::<Vec<_>>())
        })?;
        Ok((done, content_type, listing))
    })?;
    Ok(json!({ "contentType": content_type, "language": transcript.language, "modelCalls": done.calls, "clips": listing }))
}

/// Makes clip `n` while the picking goes on, and puts in the store what its render and a later try need.
#[allow(clippy::too_many_arguments)]
fn tell(job: &Job, store: &Store, work: &Work, info: &VideoInfo, folder: &Path, transcript: &Transcript, pick: &picks::Pick, n: usize) -> Result<Value> {
    let made = clips::make_ranked(&work.home, folder, info, transcript, std::slice::from_ref(pick), n, "podcast", Cleanup::Auto)?;
    let summary = made.clips.first().ok_or_else(|| anyhow!("no clip was made"))?;
    // The answers first: whoever has heard of a clip must hear of the same one again.
    store.put(&job.key(picks::ANSWERS_FILE), &folder.join(picks::ANSWERS_FILE))?;
    let mut clip = upload(job, store, summary, n)?;
    println!("{}", json!({ "told": clip }));
    // The caption does not hold up the render: it is written once the render can start, and follows.
    post::fill_quietly(folder, info);
    match caption(job, store, work, summary, n) {
        Ok(Some(post)) => {
            println!("{}", json!({ "told": { "n": n, "post": post } }));
            clip["post"] = json!(post);
        }
        Ok(None) => {}
        // The clip is out; only its caption is missing.
        Err(error) => tracing::warn!("the caption of clip {n} was not saved: {error:#}"),
    }
    Ok(clip)
}

/// Adds the caption of clip `n` to its file in the store, and gives it as it is shown. The file there may be the one its
/// render has written meanwhile: only the caption is put in it.
fn caption(job: &Job, store: &Store, work: &Work, summary: &Summary, n: usize) -> Result<Option<String>> {
    let Some(post) = clips::load(&summary.file)?.post else { return Ok(None) };
    let (key, copy) = (job.key(&format!("clips/{n}.json")), work.scratch.join(format!("caption-{n}.json")));
    store.get(&key, &copy)?;
    let mut stored: Value = serde_json::from_slice(&std::fs::read(&copy)?)?;
    stored.as_object_mut().ok_or_else(|| anyhow!("the clip's file is not one"))?.insert("post".into(), json!(post));
    std::fs::write(&copy, stored.to_string())?;
    store.put(&key, &copy)?;
    Ok(Some(shown(&post)))
}

/// The words drawn on the video are in Roman letters; what is shown beside it is too, whatever the model wrote.
fn shown(text: &str) -> String {
    speech::roman::transliterate_text(text)
}

/// Uploads the clip file of clip `n` and gives what the step says of it.
fn upload(job: &Job, store: &Store, summary: &Summary, n: usize) -> Result<Value> {
    let clip = clips::load(&summary.file)?;
    store.put(&job.key(&format!("clips/{n}.json")), &summary.file)?;
    let card = clip.scorecard.as_ref().ok_or_else(|| anyhow!("a clip without its scores"))?;
    Ok(json!({
        "n": n,
        "title": shown(&summary.title),
        "seconds": (summary.after * 10.0).round() / 10.0,
        "score": (card.total * 10.0).round() / 10.0,
        "reason": card.reason,
        "post": clip.post.as_deref().map(shown),
    }))
}
