//! What `transcript` and `pick` hand on to each other, each on a machine of its own: what speech and AI were used (the
//! engine's files, kept under the job) and the answers a model has already given. The engine counts the job's spending
//! limit (`CLIPKIT_JOB_MAX_USD`) from those files, so each step is given the whole of it.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use clipkit_engine::costs::{self, VideoCost};
use serde_json::Value;

use crate::job::Job;
use crate::store::Store;
use crate::work::Work;

/// The engine's records of what a video has used.
pub const FILES: [&str; 3] = ["speech-usage.json", "pick-usage.json", "cost.json"];
/// The saved answers of the models, all in one file.
pub const ANSWERS: &str = "answers.json";

/// A saved answer's place in the engine's folder: `ab/<64 hex>.json`. Nothing else is written from the bundle.
fn is_answer(name: &str) -> bool {
    name.split_once('/').is_some_and(|(shard, file)| {
        let hex = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit());
        shard.len() == 2 && hex(shard) && file.strip_suffix(".json").is_some_and(|key| key.len() == 64 && hex(key))
    })
}

fn gather(folder: &Path) -> BTreeMap<String, Value> {
    let mut answers = BTreeMap::new();
    for shard in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(shard.path()).into_iter().flatten().flatten() {
            let name = format!("{}/{}", shard.file_name().to_string_lossy(), file.file_name().to_string_lossy());
            if let Some(answer) = std::fs::read(file.path()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).filter(|_| is_answer(&name)) {
                answers.insert(name, answer);
            }
        }
    }
    answers
}

fn spread(folder: &Path, answers: &BTreeMap<String, Value>) -> Result<()> {
    for (name, answer) in answers.iter().filter(|(name, _)| is_answer(name)) {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().expect("a shard folder"))?;
        std::fs::write(file, answer.to_string())?;
    }
    Ok(())
}

/// What the run added on top of `before`.
fn note(work: &Work, before: &VideoCost, after: &VideoCost) {
    let was = before.speech.as_ref().map_or((0.0, 0.0), |speech| (speech.minutes, speech.usd));
    if let Some(speech) = after.speech.as_ref().filter(|speech| speech.minutes > was.0 || speech.usd > was.1) {
        work.cost("speech", speech.service.clone(), speech.minutes - was.0, speech.usd - was.1);
    }
    let tokens = |cost: &VideoCost| cost.ai.as_ref().map_or(0, |ai| ai.input_tokens + ai.output_tokens);
    let usd = |cost: &VideoCost| cost.ai.as_ref().and_then(|ai| ai.usd).unwrap_or(0.0);
    if let Some(ai) = after.ai.as_ref().filter(|_| tokens(after) > tokens(before) || usd(after) > usd(before)) {
        work.cost("ai", ai.models.join(", "), (tokens(after) - tokens(before)) as f64, usd(after) - usd(before));
    }
}

/// Runs `run` (which may call speech and models) with what the job used so far in `folder` and its saved answers, and keeps
/// both for the next step, also when `run` fails.
pub fn around<T>(job: &Job, store: &Store, work: &Work, folder: &Path, run: impl FnOnce() -> Result<T>) -> Result<T> {
    for name in FILES {
        work.bring(job, store, name, folder)?;
    }
    let answers = work.home.join("answers");
    if store.exists(&job.key(ANSWERS))? {
        spread(&answers, &store.get_json(&job.key(ANSWERS), &work.scratch)?)?;
    }
    let before = costs::of_video(folder);
    // Answers are shared only with the same person.
    std::env::set_var("CLIPKIT_ANSWER_CACHE", &answers);
    std::env::set_var("CLIPKIT_ANSWER_SCOPE", &job.user_id);

    let done = run();

    note(work, &before, &costs::of_video(folder));
    for name in FILES {
        let file = folder.join(name);
        if file.is_file() {
            store.put(&job.key(name), &file)?;
        }
    }
    let kept = gather(&answers);
    if !kept.is_empty() {
        store.put_json(&job.key(ANSWERS), &kept, &work.scratch)?;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_answers_come_out_of_the_bundle() {
        let folder = std::env::temp_dir().join(format!("clipkit-step-answers-{}", std::process::id()));
        let good = format!("ab/{}.json", "0".repeat(64));
        let bundle = BTreeMap::from([(good.clone(), Value::from(1)), ("../x.json".into(), Value::from(2)), ("ab/../../x".into(), Value::from(3))]);
        spread(&folder, &bundle).unwrap();
        assert_eq!(gather(&folder), BTreeMap::from([(good, Value::from(1))]));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
