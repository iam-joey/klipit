//! What `transcript` and `pick` hand on to each other, each on a machine of its own: what speech and AI were used (the
//! engine's files, kept under the job) and the answers a model has already given. The engine counts the job's spending
//! limit (`CLIPKIT_JOB_MAX_USD`) from those files, so each step is given the whole of it.
//!
//! The files are saved as the step goes, so that a step that is killed loses none of them. `billed.json` says how much of
//! what they hold the job has been told of: a later try, or `spent`, tells the rest.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Result;
use clipkit_engine::costs::{self, VideoCost};
use clipkit_engine::faceless::pictures::{self, Ledger};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::job::Job;
use crate::store::Store;
use crate::work::Work;

/// The engine's records of what a video has used.
pub const FILES: [&str; 4] = ["speech-usage.json", "pick-usage.json", "cost.json", pictures::LEDGER_FILE];
/// The saved answers of the models, all in one file.
pub const ANSWERS: &str = "answers.json";
/// What the job has been told it used.
pub const BILLED: &str = "billed.json";
/// How often the files are saved while a step runs.
const SAVE_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Billed {
    speech_minutes: f64,
    speech_usd: f64,
    tokens: u64,
    ai_usd: f64,
    #[serde(default)]
    pictures: usize,
    #[serde(default)]
    pictures_usd: f64,
}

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

/// What `used` and `drawn` hold and `billed` does not, put in the step's usage; returns what has then been told.
fn note(work: &Work, billed: &Billed, used: &VideoCost, drawn: Ledger) -> Billed {
    let mut told = billed.clone();
    if drawn.images > billed.pictures || drawn.usd > billed.pictures_usd {
        work.cost("pictures", "fal", drawn.images.saturating_sub(billed.pictures) as f64, (drawn.usd - billed.pictures_usd).max(0.0));
        (told.pictures, told.pictures_usd) = (drawn.images, drawn.usd);
    }
    if let Some(speech) = &used.speech {
        if speech.minutes > billed.speech_minutes || speech.usd > billed.speech_usd {
            work.cost("speech", speech.service.clone(), (speech.minutes - billed.speech_minutes).max(0.0), (speech.usd - billed.speech_usd).max(0.0));
            (told.speech_minutes, told.speech_usd) = (speech.minutes, speech.usd);
        }
    }
    if let Some(ai) = &used.ai {
        let (tokens, usd) = (ai.input_tokens + ai.output_tokens, ai.usd.unwrap_or(0.0));
        if tokens > billed.tokens || usd > billed.ai_usd {
            work.cost("ai", ai.models.join(", "), tokens.saturating_sub(billed.tokens) as f64, (usd - billed.ai_usd).max(0.0));
            (told.tokens, told.ai_usd) = (tokens, usd);
        }
    }
    told
}

fn billed(job: &Job, store: &Store, work: &Work) -> Result<Billed> {
    Ok(if store.exists(&job.key(BILLED))? { store.get_json(&job.key(BILLED), &work.scratch)? } else { Billed::default() })
}

/// Saves what the folder holds now: each usage file that is whole, and the answers.
fn save(job: &Job, store: &Store, scratch: &Path, folder: &Path, answers: &Path) -> Result<()> {
    for name in FILES {
        // Through a copy of our own: the engine may be writing the file while it is read.
        let Ok(bytes) = std::fs::read(folder.join(name)) else { continue };
        if serde_json::from_slice::<Value>(&bytes).is_ok() {
            let copy = scratch.join(format!("save-{name}"));
            std::fs::write(&copy, bytes)?;
            store.put(&job.key(name), &copy)?;
        }
    }
    let kept = gather(answers);
    if !kept.is_empty() {
        let copy = scratch.join("save-answers");
        std::fs::write(&copy, serde_json::to_vec(&kept)?)?;
        store.put(&job.key(ANSWERS), &copy)?;
    }
    Ok(())
}

/// Runs `run` (which may call speech and models) with what the job used so far in `folder` and its saved answers, and keeps
/// both as it goes, also when `run` fails or the machine is stopped.
pub fn around<T>(job: &Job, store: &Store, work: &Work, folder: &Path, run: impl FnOnce() -> Result<T>) -> Result<T> {
    for name in FILES {
        work.bring(job, store, name, folder)?;
    }
    let answers = work.home.join("answers");
    if store.exists(&job.key(ANSWERS))? {
        spread(&answers, &store.get_json(&job.key(ANSWERS), &work.scratch)?)?;
    }
    let told = billed(job, store, work)?;
    // Answers are shared only with the same person.
    std::env::set_var("CLIPKIT_ANSWER_CACHE", &answers);
    std::env::set_var("CLIPKIT_ANSWER_SCOPE", &job.user_id);

    let done = std::thread::scope(|scope| {
        let (stop, stopped) = mpsc::channel::<()>();
        let (scratch, answers) = (&work.scratch, &answers);
        scope.spawn(move || {
            while stopped.recv_timeout(SAVE_EVERY) == Err(mpsc::RecvTimeoutError::Timeout) {
                if let Err(error) = save(job, store, scratch, folder, answers) {
                    tracing::warn!("the usage could not be saved: {error:#}");
                }
            }
        });
        let done = run();
        drop(stop);
        done
    });

    save(job, store, &work.scratch, folder, &answers)?;
    // A step that failed gives no output: what it used stays untold, for the next try or for `spent`.
    if done.is_ok() {
        let told = note(work, &told, &costs::of_video(folder), pictures::ledger(folder));
        store.put_json(&job.key(BILLED), &told, &work.scratch)?;
    }
    done
}

/// What was used and never told, by steps that failed or were killed.
pub fn spent(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    let folder = work.scratch.join("spent");
    std::fs::create_dir_all(&folder)?;
    for name in FILES {
        work.bring(job, store, name, &folder)?;
    }
    let told = note(work, &billed(job, store, work)?, &costs::of_video(&folder), pictures::ledger(&folder));
    store.put_json(&job.key(BILLED), &told, &work.scratch)?;
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_answers_come_out_of_the_bundle() {
        let folder = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-answers-{}", std::process::id())));
        let good = format!("ab/{}.json", "0".repeat(64));
        let bundle = BTreeMap::from([(good.clone(), Value::from(1)), ("../x.json".into(), Value::from(2)), ("ab/../../x".into(), Value::from(3))]);
        spread(&folder, &bundle).unwrap();
        assert_eq!(gather(&folder), BTreeMap::from([(good, Value::from(1))]));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
