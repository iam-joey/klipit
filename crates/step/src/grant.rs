//! `grant`: the addresses one step of one job may use, and nothing else. Run on a machine that holds the bucket's keys and
//! opens no one's video; the step gets the answer as `grant` in its input.

use std::collections::BTreeMap;

use anyhow::{anyhow, Result};
use clipkit_engine::{picks, speech};
use serde_json::{json, Value};

use crate::carry;
use crate::job::{Input, Source, MOST_CLIPS};
use crate::store::Store;
use crate::Step;

/// The files `step` reads (first) and writes (second).
fn files(step: Step, input: &Input) -> Result<(Vec<String>, Vec<String>)> {
    let job = &input.job;
    let own = |name: &str| job.key(name);
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    match step {
        Step::Fetch => {
            writes.extend([own("video.json"), own("audio")]);
            if let Source::Upload { key } = &job.source {
                reads.push(key.clone());
            }
        }
        Step::Transcript => {
            reads.extend([own("video.json"), own("audio"), own(speech::TRANSCRIPT_FILE)]);
            writes.extend([own(speech::TRANSCRIPT_FILE), own(speech::speakers::SPEAKERS_FILE)]);
        }
        Step::Pick => {
            reads.extend([own("video.json"), own("audio"), own(speech::TRANSCRIPT_FILE)]);
            // The clips an earlier try told, which only this step may write.
            reads.push(own(picks::ANSWERS_FILE));
            // A clip it handed on may have been rendered by the time its caption is added to its file.
            reads.extend((1..=MOST_CLIPS).map(|n| own(&format!("clips/{n}.json"))));
            writes.extend([own(picks::PICKS_FILE), own(picks::ANSWERS_FILE)]);
            writes.extend((1..=MOST_CLIPS).map(|n| own(&format!("clips/{n}.json"))));
        }
        Step::Render => {
            let n = input.clip.filter(|n| (1..=MOST_CLIPS).contains(n)).ok_or_else(|| anyhow!("which clip was not said"))?;
            reads.extend([own("video.json"), own("audio"), own(speech::speakers::SPEAKERS_FILE), own(picks::PICKS_FILE), own(&format!("clips/{n}.json"))]);
            if let Source::Upload { key } = &job.source {
                reads.push(key.clone());
            }
            writes.extend(["json", "mp4", "jpg"].map(|kind| own(&format!("clips/{n}.{kind}"))));
        }
        Step::Finish => {
            reads.push(own("video.json"));
            reads.extend(input.clips.iter().filter_map(|clip| clip["n"].as_u64()).filter(|n| (1..=MOST_CLIPS as u64).contains(n)).map(|n| own(&format!("clips/{n}.mp4"))));
            writes.push(own("result.json"));
        }
        Step::Probe | Step::Grant | Step::Cache | Step::Spent | Step::Sweep => return Err(anyhow!("a grant for that is not made from a job")),
    }
    // What the steps that pay for speech and AI hand on to each other: what was used, and the answers already had.
    if matches!(step, Step::Transcript | Step::Pick) {
        for name in carry::FILES.iter().chain([&carry::ANSWERS, &carry::BILLED]) {
            reads.push(own(name));
            writes.push(own(name));
        }
    }
    Ok((reads, writes))
}

/// `probe` reads the upload it is asked about, and writes nothing.
pub fn probe(source: &Source, store: &Store) -> Result<Value> {
    let reads = match source {
        Source::Upload { key } => vec![key.clone()],
        Source::Youtube { .. } => Vec::new(),
    };
    addresses(reads, Vec::new(), store)
}

pub fn run(step: Step, input: &Input, store: &Store) -> Result<Value> {
    let (reads, writes) = files(step, input)?;
    addresses(reads, writes, store)
}

fn addresses(reads: Vec<String>, writes: Vec<String>, store: &Store) -> Result<Value> {
    let mut wanted: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    for key in reads {
        wanted.entry(key).or_default().0 = true;
    }
    for key in writes {
        wanted.entry(key).or_default().1 = true;
    }
    let mut grant = BTreeMap::new();
    for (key, (get, put)) in wanted {
        let access = store.grant(&key, get, put)?;
        grant.insert(key, access);
    }
    Ok(json!({ "grant": grant }))
}

#[cfg(test)]
mod tests {
    use serde_json::from_value;

    use super::*;

    fn input(source: Value) -> Input {
        from_value(json!({
            "job": { "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": source },
            "clip": 2,
            "clips": [{ "n": 1 }, { "n": 999999 }],
        }))
        .unwrap()
    }

    const STEPS: [Step; 5] = [Step::Fetch, Step::Transcript, Step::Pick, Step::Render, Step::Finish];

    #[test]
    fn no_step_is_given_anything_of_another_job_or_user() {
        let upload = input(json!({ "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" }));
        for step in STEPS {
            let (reads, writes) = files(step, &upload).unwrap();
            for key in reads.iter().chain(&writes) {
                assert!(key.starts_with("u/u1/j/j1/") || key == "u/u1/uploads/a1/talk.mp4", "{step:?} {key}");
            }
            // The person's file is never written over.
            assert!(!writes.iter().any(|key| key.contains("/uploads/")));
        }
        assert!(!files(Step::Transcript, &upload).unwrap().0.iter().any(|key| key.contains("/uploads/")));
        assert!(!files(Step::Finish, &upload).unwrap().0.iter().any(|key| key.contains("999999")));
    }

    /// The saved clips a retry tells again go straight into the picks: no step but `pick` may write them.
    #[test]
    fn only_pick_is_given_its_saved_answers() {
        let link = input(json!({ "type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ" }));
        for step in STEPS {
            let (reads, writes) = files(step, &link).unwrap();
            let given = reads.iter().chain(&writes).any(|key| key.ends_with(picks::ANSWERS_FILE));
            assert_eq!(given, matches!(step, Step::Pick), "{step:?}");
        }
    }

    /// What many users share is written by `cache`, on the orchestrator's machine, and by no step that opens a video.
    #[test]
    fn no_step_is_given_anything_shared() {
        let link = input(json!({ "type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ" }));
        for step in STEPS {
            let (reads, writes) = files(step, &link).unwrap();
            assert!(reads.iter().chain(&writes).all(|key| key.starts_with("u/u1/j/j1/")), "{step:?}");
        }
    }
}
