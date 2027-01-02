//! `clipkit-step`: one step of making clips, run on its own small machine. JSON comes in (a file or stdin), JSON goes out on
//! stdout, and files are read and written only in the object store (R2), under the keys of `docs/phase1-plan.md`. The engine's
//! log goes to stderr. See `deploy/modal/README.md` for how the steps are put together.

mod cache;
mod carry;
mod checked;
mod edit;
mod env;
mod grant;
mod hdr;
mod job;
mod media;
mod parts;
mod preview;
mod steps;
mod store;
mod sweep;
mod work;

use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use clipkit_engine::intake::OverLimit;
use clipkit_engine::logging::redact;
use clipkit_engine::problem::{Code, Problem, OWN_FILE};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Step {
    /// The sound of the video and what is known of it.
    Fetch,
    /// Every word that is said, with its time.
    Transcript,
    /// The best moments, as clip files.
    Pick,
    /// A whole recording made tight ("AI edit my video"): the clip file and the edit document. Opens no media.
    Clean,
    /// One clip: its part of the video, framing, cut, captions, export.
    Render,
    /// The job's result.
    Finish,
    /// One change of a clip's edit document, from the person's instruction. Opens no media.
    #[value(name = "aiedit")]
    AiEdit,
    /// Stock footage for a finished clip: videos from the gallery or a service, and the change that shows them. Opens no
    /// video of the person's.
    Broll,
    /// Opening lines, titles and thumbnail words for a clip. Opens no media.
    Hooks,
    /// The script of a video from an idea.
    Script,
    /// What the voice of a video from an idea reads, every text judged first.
    Say,
    /// The test voice (`CLIPKIT_FAKE_VOICE`); the real one runs on a machine of its own.
    Speak,
    /// The spoken lines put together, and when each word is said.
    Voice,
    /// The picture of each line of a video from an idea.
    Pictures,
    /// Before a job: a video's length, title and size, without downloading it.
    Probe,
    /// The videos many people ask for: taken before `fetch`, kept after `transcript`. Opens no media.
    Cache,
    /// What a `transcript` or `pick` that failed or was killed had used and not said. Opens no media.
    Spent,
    /// How much the job has in the store, held to what its paid length can need: run after each step. Opens no media.
    Sweep,
    /// How much work an edit's render is, for the choice of its machine. Opens no media.
    Weigh,
    /// The addresses another step (`"for"` in the input) may use. The only one that holds the bucket's keys.
    Grant,
}

#[derive(Parser)]
#[command(name = "clipkit-step", version, about = "One step of making clips, for Clipkit Cloud.")]
struct Args {
    step: Step,
    /// The step's input as JSON; `-` (the default) reads it from stdin.
    #[arg(long, default_value = "-")]
    input: PathBuf,
}

/// `spent` is left with what a step that fails had already paid the proxy.
fn run(args: &Args, spent: &mut Vec<work::Usage>) -> Result<Value> {
    let text = if args.input.as_os_str() == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        text
    } else {
        std::fs::read_to_string(&args.input).with_context(|| format!("could not read {}", args.input.display()))?
    };
    let value: Value = usable(serde_json::from_str(&text))?;
    // `probe` is asked about a video there is no job for yet.
    if matches!(args.step, Step::Probe) || (matches!(args.step, Step::Grant) && value["for"] == "probe") {
        return probe(args.step, usable(serde_json::from_value(value))?);
    }
    let input: job::Input = usable(serde_json::from_value(value))?;
    input.job.check()?;
    steps::faceless::allowed(&input.job, args.step)?;
    // An edit is one render of what an earlier job made: nothing is fetched whole, listened to or picked for it.
    if input.job.edit.is_some() && matches!(args.step, Step::Fetch | Step::Transcript | Step::Pick | Step::Cache | Step::AiEdit | Step::Broll | Step::Hooks) {
        return Err(Problem::new(Code::BadInput, "An edit has no such step.").into());
    }
    // A whole recording is cut by `clean`, never picked from; and only it is.
    let whole = input.job.whole();
    if (whole && matches!(args.step, Step::Pick | Step::Cache | Step::AiEdit)) || (!whole && matches!(args.step, Step::Clean)) {
        return Err(Problem::new(Code::BadInput, "This job has no such step.").into());
    }
    // Run where the bucket's keys are, on the orchestrator's machine: they take no grant.
    if matches!(args.step, Step::Cache | Step::Spent | Step::Sweep | Step::Weigh) {
        let store = store::Store::from_env()?;
        env::scrub(args.step);
        let work = work::Work::new()?;
        let result = match args.step {
            Step::Cache => cache::run(&input, &store, &work),
            Step::Sweep => sweep::run(&input.job, input.ended, &store),
            Step::Weigh => edit::weigh(&input.job, &store, &work),
            _ => carry::spent(&input.job, &store, &work),
        };
        return result.map(|output| work.report(output));
    }
    if matches!(args.step, Step::Grant) {
        let step = input.grant_for.as_deref().and_then(|name| Step::from_str(name, false).ok()).ok_or_else(|| Problem::new(Code::BadInput, "Which step the grant is for was not said."))?;
        return grant::run(step, &input, &store::Store::from_env()?);
    }
    let store = store::Store::open(input.grant.as_ref())?;
    // Before the engine or any program of it starts: nothing it runs sees a key this step has no use for.
    env::scrub(args.step);
    // Every run has a folder of its own, which is also the engine's home, and is removed when the run ends.
    let work = work::Work::new()?;
    let result = match args.step {
        Step::Fetch => steps::fetch::run(&input.job, &store, &work),
        Step::Transcript => steps::transcript::run(&input.job, &store, &work),
        Step::Pick => steps::pick::run(&input.job, &store, &work),
        Step::Clean => steps::clean::run(&input.job, &store, &work),
        Step::Render if input.job.faceless.is_some() => steps::faceless::render(&input, &store, &work),
        Step::Render => steps::render::run(&input, &store, &work),
        Step::Script => steps::faceless::script(&input, &store, &work),
        Step::Say => steps::faceless::say(&input, &store, &work),
        Step::Speak => steps::faceless::speak(&input, &store, &work),
        Step::Voice => steps::faceless::voice(&input, &store, &work),
        Step::Pictures => steps::faceless::pictures(&input, &store, &work),
        Step::Finish => steps::finish::run(&input, &store, &work),
        Step::AiEdit => steps::aiedit::run(&input, &store, &work),
        Step::Broll => steps::broll::run(&input, &store, &work),
        Step::Hooks => steps::hooks::run(&input, &store, &work),
        Step::Probe | Step::Grant | Step::Cache | Step::Spent | Step::Sweep | Step::Weigh => unreachable!("answered above"),
    };
    work.count_proxied();
    if result.is_err() {
        *spent = work.used("proxy");
    }
    result.map(|output| work.report(output))
}

fn usable<T>(read: serde_json::Result<T>) -> Result<T> {
    read.map_err(|error| Problem::new(Code::BadInput, format!("The step's input is not usable: {error}")).into())
}

/// `probe`, and the grant for it.
fn probe(step: Step, input: job::ProbeInput) -> Result<Value> {
    input.source.check(input.user_id.as_deref())?;
    if matches!(input.source, job::Source::Faceless) {
        return Err(Problem::new(Code::BadInput, "There is no video to look at.").into());
    }
    if matches!(step, Step::Grant) {
        return grant::probe(&input.source, &store::Store::from_env()?);
    }
    // A link needs no store at all. The store is opened before the environment is scrubbed, as for the other steps.
    let store = match &input.source {
        job::Source::Upload { .. } => Some(store::Store::open(input.grant.as_ref())?),
        job::Source::Youtube { .. } | job::Source::Faceless => None,
    };
    env::scrub(step);
    let work = work::Work::new()?;
    let result = steps::probe::run(&input.source, input.silent_ok, store.as_ref(), &work);
    work.count_proxied();
    result.map(|output| work.report(output))
}

/// An error as the API knows it: the engine's `Problem`, and the one code of the API's own.
fn describe(error: &anyhow::Error) -> Value {
    if let Some(over) = error.downcast_ref::<OverLimit>() {
        return json!({ "code": "too_long_for_credits", "message": over.to_string(), "fix": "Use a shorter video, or add credits." });
    }
    if let Some(over) = error.downcast_ref::<edit::OverHeld>() {
        return json!({ "code": "too_long_for_credits", "message": over.to_string(), "fix": "Make the edit shorter, and export it again." });
    }
    let problem = Problem::of(error);
    // A file the engine itself wrote that is not right says nothing against the person's video.
    let ours = problem.code == Code::BadFile && problem.subject.as_deref() == Some(OWN_FILE);
    let code = if ours { json!("our_fault") } else { json!(problem.code) };
    json!({ "code": code, "message": redact(&problem.message), "fix": problem.fix })
}

/// The log on stderr, with the engine's own rules: keys and the signed part of addresses never reach it.
#[derive(Default)]
struct Redacted(Vec<u8>);

impl Write for Redacted {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Redacted {
    fn drop(&mut self) {
        let _ = std::io::stderr().write_all(redact(&String::from_utf8_lossy(&self.0)).as_bytes());
    }
}

/// Another program of the same user (an ffmpeg taken over by the file it reads) cannot read this one's memory or the
/// environment it was started with, which holds the speech and AI keys in two of the steps.
fn close_to_others() {
    #[cfg(target_os = "linux")]
    // SAFETY: a flag of this process, set before anything else is started.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

fn main() {
    close_to_others();
    clipkit_engine::process::pass_only(env::PASSED_ON);
    // However it is started, a step is the cloud's engine, and its yt-dlp is the image's, for YouTube and nothing else.
    std::env::set_var("CLIPKIT_MODE", "cloud");
    std::env::set_var("CLIPKIT_YTDLP_EXTRACTORS", "youtube");
    let args = Args::parse();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("CLIPKIT_LOG").unwrap_or_else(|_| "warn,clipkit_engine=info,clipkit_step=info".into()))
        .with_writer(Redacted::default)
        .with_ansi(false)
        .init();
    let mut spent = Vec::new();
    match run(&args, &mut spent) {
        Ok(output) => println!("{output}"),
        Err(error) => {
            println!("{}", json!({ "error": describe(&error), "usage": spent }));
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_over_the_paid_length_has_the_apis_code() {
        let error = anyhow::Error::from(OverLimit { seconds: 3725.0 });
        assert_eq!(describe(&error)["code"], "too_long_for_credits");
        assert!(describe(&error)["message"].as_str().unwrap().contains("63 minutes"));
    }

    #[test]
    fn a_broken_file_of_ours_is_not_put_on_the_persons_video() {
        let folder = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-ours-{}", std::process::id())));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("1.json"), "not a clip").unwrap();
        let error = clipkit_engine::clips::load(&folder.join("1.json")).unwrap_err();
        assert_eq!(describe(&error)["code"], "our_fault");
        std::fs::remove_dir_all(&folder).unwrap();
        let theirs = anyhow::Error::from(Problem::new(Code::BadFile, "This file is not a video Clipkit can read."));
        assert_eq!(describe(&theirs)["code"], "bad_file");
    }
}
