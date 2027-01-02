//! `grant`: the addresses one step of one job may use, and nothing else. Run on a machine that holds the bucket's keys and
//! opens no one's video; the step gets the answer as `grant` in its input.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{anyhow, Result};
use clipkit_engine::faceless::{pictures, voice, MOST_LINES, SCRIPT_FILE};
use clipkit_engine::{broll as stock, cover, paths, picks, speech};
use serde_json::{json, Value};

use crate::{carry, parts};
use crate::job::{Input, Piece, Source, MOST_CLIPS};
use crate::steps::{aiedit, broll, clean, faceless, hooks, pieces};
use crate::store::{Store, GRANT_TTL};
use crate::Step;

/// How long the addresses of a piece of a render are good for: every piece is given its own at the start, and may wait for
/// a machine as long as the orchestrator runs (`ORCHESTRATOR_TIMEOUT`, 4 h), then run as long as a step may.
const PIECE_TTL: Duration = Duration::from_secs(5 * 3600);

/// The files `step` reads (first) and writes (second).
fn files(step: Step, input: &Input) -> Result<(Vec<String>, Vec<String>)> {
    let job = &input.job;
    let own = |name: &str| job.key(name);
    // What was made of the video: the earlier job's for an edit, which is read and never written.
    let made = |name: &str| job.source_key(name);
    if matches!(step, Step::Clean) && !job.whole() {
        return Err(anyhow!("this job has no such step"));
    }
    if job.whole() && (matches!(step, Step::Pick | Step::AiEdit) || (matches!(step, Step::Broll) && !broll::asked(job))) {
        return Err(anyhow!("this job has no such step"));
    }
    if job.edit.is_some() && !matches!(step, Step::Render | Step::Finish) {
        return Err(anyhow!("an edit has no such step"));
    }
    faceless::allowed(job, step)?;
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    // The files there is one of for each line of a video from an idea.
    let lines = |file: fn(usize) -> String| (1..=MOST_LINES).map(move |n| own(&file(n)));
    match step {
        Step::Script => writes.push(own(SCRIPT_FILE)),
        Step::Say => {
            reads.push(own(SCRIPT_FILE));
            writes.push(own(voice::LINES_FILE));
        }
        Step::Speak => {
            reads.push(own(voice::LINES_FILE));
            writes.extend(lines(voice::line_file));
        }
        Step::Voice => {
            reads.extend([own(SCRIPT_FILE), own(voice::LINES_FILE)]);
            reads.extend(lines(voice::line_file));
            writes.extend([own(voice::VOICE_FILE), own(voice::TIMES_FILE)]);
        }
        Step::Pictures => {
            reads.push(own(SCRIPT_FILE));
            reads.extend(lines(pictures::picture_file));
            writes.extend(lines(pictures::picture_file));
        }
        Step::Render if job.faceless.is_some() => {
            reads.extend([own(SCRIPT_FILE), own(voice::VOICE_FILE), own(voice::TIMES_FILE)]);
            reads.extend(lines(pictures::picture_file));
            writes.extend(["json", "mp4", "jpg"].map(|kind| own(&format!("clips/1.{kind}"))));
        }
        Step::Fetch => {
            writes.extend([own("video.json"), own("audio")]);
            if let Source::Upload { key, takes, .. } = &job.source {
                if takes.is_empty() {
                    reads.push(key.clone());
                } else {
                    // The recording is made here, from the files it is joined from.
                    reads.extend(takes.iter().cloned());
                    writes.push(key.clone());
                }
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
        Step::Clean => {
            reads.extend([own("video.json"), own("audio"), own(speech::TRANSCRIPT_FILE)]);
            writes.extend([own("clips/1.json"), own(clean::DOC_FILE)]);
        }
        // A whole recording rendered in pieces: each run is given what its piece reads and writes, and no more.
        Step::Render if input.piece.is_some() => {
            let piece = input.piece.ok_or_else(|| anyhow!("which piece was not said"))?;
            piece.check()?;
            if !job.whole() {
                return Err(anyhow!("this job is not rendered in pieces"));
            }
            let Source::Upload { key, .. } = &job.source else {
                return Err(anyhow!("only an upload is rendered in pieces"));
            };
            reads.extend([own("video.json"), own("clips/1.json")]);
            match piece {
                Piece::Picture { n, .. } => {
                    reads.extend([key.clone(), own("audio"), own(speech::speakers::SPEAKERS_FILE), own(picks::PICKS_FILE)]);
                    writes.extend(pieces::piece_files(n).map(|name| own(&name)));
                    if n == 1 {
                        writes.extend([own("clips/1.jpg"), own("thumbs/1.json")]);
                        writes.extend((1..=cover::THUMBNAIL_FRAMES).map(|k| own(&format!("thumbs/1/{k}.jpg"))));
                    }
                }
                Piece::Sound => {
                    reads.push(key.clone());
                    writes.push(own(pieces::SOUND_FILE));
                }
                Piece::Preview => {
                    reads.extend([key.clone(), own(speech::TRANSCRIPT_FILE)]);
                    writes.extend(["json", "mp4", "voice-light.m4a", "voice-strong.m4a"].map(|kind| own(&format!("preview/1.{kind}"))));
                }
                Piece::Join { of } => {
                    let used: Vec<String> = (1..=of).flat_map(pieces::piece_files).chain([pieces::SOUND_FILE.to_string()]).map(|name| own(&name)).collect();
                    reads.extend(used.iter().cloned().chain([own("clips/1.jpg"), own(clean::DOC_FILE)]));
                    writes.extend(used.into_iter().chain([own("clips/1.mp4"), own("clips/1.json"), own(clean::DOC_FILE)]));
                }
            }
        }
        Step::Render => {
            let n = input.clip.filter(|n| (1..=MOST_CLIPS).contains(n)).ok_or_else(|| anyhow!("which clip was not said"))?;
            reads.extend([made("video.json"), made("audio"), made(speech::speakers::SPEAKERS_FILE), made(picks::PICKS_FILE)]);
            if let Source::Upload { key, .. } = &job.source {
                reads.push(key.clone());
            }
            // A link's part of the video, kept so that it is downloaded once.
            let (kept, keeps) = parts::keys(job, n);
            reads.extend(kept);
            writes.extend(keeps);
            writes.extend(["json", "mp4", "jpg"].map(|kind| own(&format!("clips/{n}.{kind}"))));
            match &job.edit {
                // An edit is one clip, read from the edited file and from the clip it is an edit of.
                Some(edit) => {
                    if n != 1 {
                        return Err(anyhow!("an edit is one clip"));
                    }
                    reads.extend([made(&format!("clips/{}.json", edit.clip)), edit.clip_key.clone()]);
                    // The files of its overlays (`check_edit` has held each to this user's own).
                    reads.extend(edit.assets.values().cloned());
                }
                // A new clip also gets the editor's small preview, its cleaned sound and the words round it.
                None => {
                    reads.extend([own(&format!("clips/{n}.json")), own(speech::TRANSCRIPT_FILE)]);
                    writes.extend(["json", "mp4", "voice-light.m4a", "voice-strong.m4a"].map(|kind| own(&format!("preview/{n}.{kind}"))));
                    writes.push(own(&format!("thumbs/{n}.json")));
                    writes.extend((1..=cover::THUMBNAIL_FRAMES).map(|k| own(&format!("thumbs/{n}/{k}.jpg"))));
                    // A whole recording's document is given the framing its render plans.
                    if job.whole() {
                        reads.push(own(clean::DOC_FILE));
                        writes.push(own(clean::DOC_FILE));
                    }
                }
            }
        }
        Step::Finish => {
            reads.push(made("video.json"));
            reads.extend(input.clips.iter().filter_map(|clip| clip["n"].as_u64()).filter(|n| (1..=MOST_CLIPS as u64).contains(n)).map(|n| own(&format!("clips/{n}.mp4"))));
            writes.push(own("result.json"));
        }
        Step::AiEdit => {
            reads.push(own(aiedit::DOC_FILE));
            writes.push(own(aiedit::PATCH_FILE));
        }
        Step::Broll => {
            reads.push(own(broll::GALLERY_FILE));
            // A whole recording's inserts go into its document and its clip file.
            if job.whole() {
                let laid = [own(clean::DOC_FILE), own("clips/1.json")];
                reads.extend(laid.clone());
                writes.extend(laid);
            } else {
                reads.push(own(aiedit::DOC_FILE));
            }
            writes.push(own(aiedit::PATCH_FILE));
            writes.extend((1..=stock::MOST_INSERTS).map(|n| own(&broll::slot(n))));
        }
        Step::Hooks => {
            reads.push(own(aiedit::DOC_FILE));
            writes.push(own(hooks::HOOKS_FILE));
        }
        Step::Probe | Step::Grant | Step::Cache | Step::Spent | Step::Sweep | Step::Weigh => return Err(anyhow!("a grant for that is not made from a job")),
    }
    // What the steps that pay for speech and AI hand on to each other: what was used, and the answers already had.
    if matches!(step, Step::Transcript | Step::Pick | Step::Clean | Step::AiEdit | Step::Broll | Step::Hooks | Step::Script | Step::Say | Step::Voice | Step::Pictures) {
        for name in carry::FILES.iter().chain([&carry::ANSWERS, &carry::BILLED]) {
            reads.push(own(name));
            writes.push(own(name));
        }
    }
    // The footage of a whole recording's inserts, for the runs that draw them.
    if matches!(step, Step::Render) && broll::asked(job) && matches!(input.piece, None | Some(Piece::Picture { .. })) {
        reads.push(own(aiedit::PATCH_FILE));
        reads.extend((1..=stock::MOST_INSERTS).map(|n| own(&broll::slot(n))));
    }
    Ok((reads, writes))
}

/// `probe` reads the upload it is asked about, and writes nothing.
pub fn probe(source: &Source, store: &Store) -> Result<Value> {
    let reads = match source {
        Source::Upload { key, .. } => vec![key.clone()],
        Source::Youtube { .. } | Source::Faceless => Vec::new(),
    };
    addresses(reads, Vec::new(), store, GRANT_TTL)
}

/// The videos of the gallery a whole recording's inserts are drawn from, as the `broll` step named them.
fn gallery_footage(step: Step, input: &Input, store: &Store) -> Result<Vec<String>> {
    let key = input.job.key(aiedit::PATCH_FILE);
    if !matches!(step, Step::Render) || !broll::asked(&input.job) || !matches!(input.piece, None | Some(Piece::Picture { .. })) || !store.exists(&key)? {
        return Ok(Vec::new());
    }
    let found: Result<Value> = paths::in_scratch_dir("grant", |scratch| store.get_json(&key, scratch));
    Ok(match found {
        Ok(patch) => broll::footage(&patch).into_values().filter_map(Result::err).collect(),
        // A list that cannot be read costs the inserts, not the video.
        Err(error) => {
            tracing::warn!("the b-roll of the job could not be read: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
            Vec::new()
        }
    })
}

pub fn run(step: Step, input: &Input, store: &Store) -> Result<Value> {
    let (mut reads, writes) = files(step, input)?;
    reads.extend(gallery_footage(step, input, store)?);
    addresses(reads, writes, store, if input.piece.is_some() { PIECE_TTL } else { GRANT_TTL })
}

fn addresses(reads: Vec<String>, writes: Vec<String>, store: &Store, lasting: Duration) -> Result<Value> {
    let mut wanted: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    for key in reads {
        wanted.entry(key).or_default().0 = true;
    }
    for key in writes {
        wanted.entry(key).or_default().1 = true;
    }
    let mut grant = BTreeMap::new();
    for (key, (get, put)) in wanted {
        let access = store.grant_lasting(&key, get, put, lasting)?;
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

    #[test]
    fn an_edit_reads_the_earlier_job_and_writes_only_its_own_clip() {
        let edit: Input = from_value(json!({
            "job": { "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" },
                     "maxSeconds": 60, "kind": "edit", "edit": { "sourcePrefix": "u/u1/j/j0/", "clip": 3, "clipKey": "u/u1/j/j1/edit.json" } },
            "clip": 1,
            "clips": [{ "n": 1 }],
        }))
        .unwrap();
        edit.job.check().unwrap();
        let (mut reads, writes) = files(Step::Render, &edit).unwrap();
        reads.sort();
        assert_eq!(
            reads,
            ["u/u1/j/j0/audio", "u/u1/j/j0/clips/3.json", "u/u1/j/j0/picks.json", "u/u1/j/j0/speakers.json", "u/u1/j/j0/video.json", "u/u1/j/j1/edit.json", "u/u1/uploads/a1/talk.mp4"]
        );
        assert_eq!(writes, ["u/u1/j/j1/clips/1.json", "u/u1/j/j1/clips/1.mp4", "u/u1/j/j1/clips/1.jpg"]);
        // The files of its overlays are read, and only by the render.
        let mut with_logo = edit.clone();
        with_logo.job.edit.as_mut().unwrap().assets.insert("brand_logo".into(), "u/u1/brand/logo-0123456789abcdef.png".into());
        with_logo.job.check().unwrap();
        assert!(files(Step::Render, &with_logo).unwrap().0.contains(&"u/u1/brand/logo-0123456789abcdef.png".to_string()));
        assert!(!files(Step::Finish, &with_logo).unwrap().0.iter().any(|key| key.contains("/brand/")));
        let (reads, writes) = files(Step::Finish, &edit).unwrap();
        assert_eq!((reads, writes), (vec!["u/u1/j/j0/video.json".to_string(), "u/u1/j/j1/clips/1.mp4".into()], vec!["u/u1/j/j1/result.json".to_string()]));
        for step in [Step::Fetch, Step::Transcript, Step::Pick, Step::AiEdit, Step::Broll, Step::Hooks] {
            assert!(files(step, &edit).is_err(), "{step:?}");
        }
    }

    const STEPS: [Step; 8] = [Step::Fetch, Step::Transcript, Step::Pick, Step::Render, Step::Finish, Step::AiEdit, Step::Broll, Step::Hooks];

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
