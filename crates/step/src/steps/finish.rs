//! `finish`: the job's result, written once all the clips are made.

use anyhow::Result;
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::job::Input;
use crate::store::Store;
use crate::work::Work;

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let video = work.video(job, store)?;
    // Only what was really uploaded is listed.
    let mut clips = Vec::new();
    for clip in &input.clips {
        let n = clip["n"].as_u64().unwrap_or(0);
        let key = job.key(&format!("clips/{n}.mp4"));
        if n > 0 && store.exists(&key)? {
            let mut clip = clip.clone();
            if let Some(fields) = clip.as_object_mut() {
                fields.remove("timings");
                fields.remove("usage");
            }
            clips.push(clip);
        }
    }
    clips.sort_by_key(|clip| clip["n"].as_u64());
    if clips.is_empty() {
        return Err(Problem::new(Code::Unexpected, "No clip could be made from this video.").fix("Try again.").into());
    }
    let result = json!({
        "jobId": job.job_id,
        "title": video.info.title,
        "duration": video.info.duration,
        "clips": clips,
        "failed": input.failed,
    });
    let key = job.key("result.json");
    store.put_json(&key, &result, &work.scratch)?;
    Ok(json!({ "key": key, "count": result["clips"].as_array().map_or(0, Vec::len), "failed": input.failed }))
}
