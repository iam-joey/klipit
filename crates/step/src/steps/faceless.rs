//! A video from a typed idea (`clipkit_engine::faceless`, `docs/phase3-faceless.md`): `script` for the script job; `say`, `speak` and `voice`
//! (what is read aloud, the voice itself, and the lines put together), `pictures` and `render` for the video. Each is told what the job has
//! spent so far and starts nothing that could take it past `maxUsd`, keeping back what the steps after it need.

use std::path::{Path, PathBuf};

use anyhow::Result;
use clipkit_engine::faceless::pictures::{self, USD_PER_PICTURE};
use clipkit_engine::faceless::voice::{self, Lines, Times};
use clipkit_engine::faceless::{self, render, script, Asker, Purse, Script, Spec, MOST_SCRIPT_BYTES, SCRIPT_FILE};
use clipkit_engine::model;
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::carry;
use crate::job::{Input, Job, SCRIPT_KIND, VIDEO_KIND};
use crate::store::Store;
use crate::work::Work;
use crate::Step;

/// Kept back for the machines of the voice and the render, and what is asked of speech to text.
const FOR_VOICE_USD: f64 = 0.03;
const FOR_RENDER_USD: f64 = 0.008;

/// The steps that only a job of a video from an idea has.
fn own(step: Step) -> bool {
    matches!(step, Step::Script | Step::Say | Step::Speak | Step::Voice | Step::Pictures)
}

/// Refuses a step that the job's kind does not have.
pub fn allowed(job: &Job, step: Step) -> Result<()> {
    let shared = matches!(step, Step::Spent | Step::Sweep | Step::Grant);
    let has = match job.kind.as_deref() {
        Some(SCRIPT_KIND) => shared || matches!(step, Step::Script),
        Some(VIDEO_KIND) => shared || matches!(step, Step::Say | Step::Speak | Step::Voice | Step::Pictures | Step::Render),
        _ => !own(step),
    };
    if has {
        Ok(())
    } else {
        Err(Problem::new(Code::BadInput, "This job has no such step.").into())
    }
}

fn spec(job: &Job) -> Result<&Spec> {
    job.faceless.as_ref().ok_or_else(|| Problem::new(Code::BadInput, "This job has no such step.").into())
}

/// What this step may spend: what the job may, less what it has and what the steps after this one need.
fn purse(input: &Input, kept_back: f64) -> Purse {
    let spent = input.spent_usd.filter(|usd| usd.is_finite()).unwrap_or(0.0).max(0.0);
    Purse::new(input.job.max_usd.unwrap_or(0.0) - spent - kept_back)
}

/// The job's script, as the API (or the script step) wrote it.
fn read_script(input: &Input, store: &Store, work: &Work) -> Result<Script> {
    let file = work.scratch.join("script-read.json");
    store.get(&input.job.key(SCRIPT_FILE), &file)?;
    if std::fs::metadata(&file)?.len() > MOST_SCRIPT_BYTES as u64 {
        return Err(Problem::new(Code::BadInput, "The script of this video cannot be used.").into());
    }
    Script::read(&std::fs::read(&file)?, spec(&input.job)?)
}

fn folder(work: &Work) -> Result<PathBuf> {
    let folder = work.scratch.join("faceless");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// Runs `ask` with a model to ask, and keeps what it used also when it fails.
fn asking<T>(folder: &Path, ask: impl FnOnce(&Asker) -> Result<T>) -> Result<T> {
    let asker = Asker::new(folder, model::default_provider)?;
    let done = ask(&asker);
    asker.save()?;
    done
}

pub fn script(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let spec = spec(job)?;
    let folder = folder(work)?;
    let mut purse = purse(input, 0.001);
    let made = carry::around(job, store, work, &folder, || {
        let made = work.time("model", || asking(&folder, |asker| script::write(spec, asker, &mut purse)))?;
        store.put_json(&job.key(SCRIPT_FILE), &made, &work.scratch)?;
        Ok(made)
    })?;
    Ok(json!({ "lines": made.lines.len() }))
}

pub fn say(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let spec = spec(job)?;
    let script = read_script(input, store, work)?;
    let folder = folder(work)?;
    let mut purse = purse(input, script.lines.len() as f64 * USD_PER_PICTURE + FOR_VOICE_USD);
    let lines = carry::around(job, store, work, &folder, || {
        let lines = work.time("model", || asking(&folder, |asker| voice::lines(&script, spec, asker, &mut purse)))?;
        store.put_json(&job.key(voice::LINES_FILE), &lines, &work.scratch)?;
        Ok(lines)
    })?;
    Ok(json!({ "lines": lines.lines.len(), "characters": lines.lines.iter().map(|line| line.chars().count()).sum::<usize>() }))
}

fn read_lines(job: &Job, store: &Store, work: &Work) -> Result<Lines> {
    let lines: Lines = store.get_json(&job.key(voice::LINES_FILE), &work.scratch)?;
    if !lines.sound() {
        return Err(Problem::new(Code::BadInput, "The lines to read aloud cannot be used.").into());
    }
    Ok(lines)
}

/// The test voice, in place of the machine that speaks (`deploy/modal/veena.py`): only where `CLIPKIT_FAKE_VOICE` says so.
pub fn speak(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    if !std::env::var("CLIPKIT_FAKE_VOICE").is_ok_and(|value| !value.is_empty() && value != "0") {
        return Err(Problem::new(Code::NotInstalled, "The voice runs on a machine of its own.").into());
    }
    let job = &input.job;
    let lines = read_lines(job, store, work)?;
    let folder = folder(work)?;
    voice::speak_fake(&lines, &folder)?;
    for n in 1..=lines.lines.len() {
        store.put(&job.key(&voice::line_file(n)), &folder.join(voice::line_file(n)))?;
    }
    Ok(json!({ "lines": lines.lines.len() }))
}

pub fn voice(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let spec = spec(job)?;
    let script = read_script(input, store, work)?;
    let lines = read_lines(job, store, work)?;
    if lines.lines.len() != script.lines.len() {
        return Err(Problem::new(Code::BadInput, "The lines to read aloud are not the script's.").into());
    }
    let folder = folder(work)?;
    let mut files = Vec::new();
    work.time("download_lines", || {
        for n in 1..=lines.lines.len() {
            let file = folder.join(voice::line_file(n));
            store.get(&job.key(&voice::line_file(n)), &file)?;
            files.push(file);
        }
        Ok(())
    })?;
    let mut purse = purse(input, script.lines.len() as f64 * USD_PER_PICTURE + FOR_RENDER_USD);
    let times = carry::around(job, store, work, &folder, || {
        let joined = work.time("join", || voice::join(&files, &folder.join("join"), job.max_seconds.unwrap_or(0.0)))?;
        let heard = work.time("word_times", || Ok(voice::hear(&joined.file, &spec.language, joined.seconds, &folder, &mut purse)))?;
        let times = voice::times(&script, &joined, heard.as_deref().unwrap_or_default());
        store.put(&job.key(voice::VOICE_FILE), &joined.file)?;
        store.put_json(&job.key(voice::TIMES_FILE), &times, &work.scratch)?;
        Ok(times)
    })?;
    Ok(json!({ "seconds": times.seconds, "words": times.words.len() }))
}

/// A number of the job's own, so that a second try draws as the first did.
fn seed(job: &Job) -> u64 {
    job.job_id.bytes().fold(1469598103934665603_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(1099511628211)) % 1_000_000_007
}

pub fn pictures(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let spec = spec(job)?;
    let script = read_script(input, store, work)?;
    let folder = folder(work)?;
    let painter = pictures::painter()?;
    // What an earlier try drew is not drawn again.
    for n in 1..=script.lines.len() {
        work.bring(job, store, &pictures::picture_file(n), &folder)?;
    }
    let mut purse = purse(input, FOR_RENDER_USD);
    let count = carry::around(job, store, work, &folder, || {
        let descriptions = work.time("model", || asking(&folder, |asker| pictures::describe(&script, spec, asker, &mut purse)))?;
        // The pictures of earlier tries are paid for, and in what the job has spent only once it was told.
        let files = work.time("pictures", || {
            pictures::draw(&folder, &descriptions, seed(job), spec.most_pictures(), painter.as_ref(), &mut purse, &mut |n, file| store.put(&job.key(&pictures::picture_file(n)), file))
        })?;
        Ok(files.len())
    })?;
    Ok(json!({ "pictures": count }))
}

pub fn render(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let spec = spec(job)?;
    let script = read_script(input, store, work)?;
    let folder = folder(work)?;
    let voice = folder.join(voice::VOICE_FILE);
    let mut drawn = Vec::new();
    work.time("download_parts", || {
        store.get(&job.key(voice::VOICE_FILE), &voice)?;
        for n in 1..=script.lines.len() {
            let file = folder.join(faceless::pictures::picture_file(n));
            store.get(&job.key(&faceless::pictures::picture_file(n)), &file)?;
            drawn.push(file);
        }
        Ok(())
    })?;
    let times: Times = store.get_json(&job.key(voice::TIMES_FILE), &work.scratch)?;
    let input = render::Input { script: &script, language: &spec.language, times: &times, pictures: &drawn, voice: &voice };
    let made = work.time("render", || render::render(&input, &work.home, &folder.join("video")))?;
    let (key, thumb) = (job.key("clips/1.mp4"), job.key("clips/1.jpg"));
    work.time("upload", || {
        store.put(&key, &made.video)?;
        store.put(&thumb, &made.thumb)?;
        store.put(&job.key("clips/1.json"), &made.clip)
    })?;
    Ok(json!({ "n": 1, "title": script.title, "seconds": made.seconds, "score": null, "key": key, "thumbKey": thumb, "post": null }))
}
