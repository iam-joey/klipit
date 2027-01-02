//! `clean` ("AI edit my video"): a whole recording made tight (`clipkit_engine::tighten`). From the transcript and what is
//! known of the video it writes the job's one clip file, which `render` then frames and exports like any other, and the
//! edit document with a record of every cut, which the API stores for the editor. Of the media it reads the sound alone, to
//! cut where it is quiet (and, in the
//! clean look, to highlight the words the speaker stresses).

use anyhow::Result;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{clips, model, speech, tighten};
use serde_json::{json, Value};

use crate::carry;
use crate::job::Job;
use crate::store::Store;
use crate::work::Work;

/// The edit document, for the API. `render` puts the framing it plans into it.
pub const DOC_FILE: &str = "doc.json";

pub fn run(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    let settings = job.auto_edit.unwrap_or_default();
    let video = work.video(job, store)?;
    let folder = work.folder(&video, Vec::new())?;
    if !work.bring(job, store, speech::TRANSCRIPT_FILE, &folder)? {
        return Err(Problem::new(Code::Unexpected, "The words of this video are missing.").into());
    }
    let transcript = speech::saved(&folder)?;
    let audio = work.audio(job, store, &video, &folder)?;
    // No more of it than is taken, whatever the file holds: a longer recording is refused just below.
    let sound = work.time("sound", || tighten::Sound::read(&audio, video.info.duration.min(tighten::longest_recording())))?;
    // Without a model the rules alone cut.
    let provider = model::default_provider().ok();
    // Saved in here: a step whose files are lost has told nothing, so what the model cost is told later.
    let summary = carry::around(job, store, work, &folder, || {
        let mut made = work.time("model", || tighten::run(&work.home, &folder, &video.info, &transcript, sound.as_ref(), settings, provider.as_deref()))?;
        tighten::stress(&work.home, &audio, &mut made);
        let file = work.scratch.join("clip.json");
        clips::save(&file, &made.clip)?;
        store.put(&job.key("clips/1.json"), &file)?;
        for_editor(job, &mut made.doc);
        // Where each of the joined files starts, kept for the editor (a later "best take" would read it here).
        if !video.takes.is_empty() {
            made.doc["takes"] = json!(video.takes);
        }
        store.put_json(&job.key(DOC_FILE), &made.doc, &work.scratch)?;
        Ok(made.summary)
    })?;
    let mut output = serde_json::to_value(summary)?;
    output["clips"] = json!(1);
    Ok(output)
}

/// Leaves out of the document what the API that asked for it does not read.
pub fn for_editor(job: &Job, doc: &mut Value) {
    if job.doc_faces {
        return;
    }
    for framed in doc.get_mut("framing").and_then(Value::as_object_mut).into_iter().flat_map(|all| all.values_mut()) {
        if let Some(framed) = framed.as_object_mut() {
            framed.remove("faces");
        }
    }
}
