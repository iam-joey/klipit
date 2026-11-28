//! What the autopilot asks of the clip-making engine, in the few words it needs. The real one drives the engine's own job runner (the same
//! one the Mac app uses, as a library: it has the download, transcript, picking and rendering lines and carries on after a restart); tests
//! use a stand-in.

use std::path::PathBuf;

use anyhow::Result;
use clipkit_engine::library::JobState;
use clipkit_engine::results;
use clipkit_engine::runner::{FindOptions, JobView, Request, Runner, StepId, StepState};

/// What to make clips of.
#[derive(Debug, Clone, PartialEq)]
pub struct FindRequest {
    pub url: String,
    /// `podcast` or `gaming`.
    pub kind: String,
    /// `short`, `long` or `both`.
    pub lengths: String,
    pub count: Option<i64>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Waiting,
    Running,
    Done,
    Failed(String),
    Cancelled,
}

/// How a job stands, in words the founder can read.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub phase: Phase,
    pub text: String,
    pub title: Option<String>,
    pub video_key: Option<String>,
}

/// A clip that is made and ready to look at.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipInfo {
    pub clip_id: String,
    pub title: String,
    /// Out of 10.
    pub score: f64,
    /// "Banger", "Strong", "Good" or "Weak".
    pub label: String,
    pub seconds: f64,
    /// The Instagram caption, when the engine wrote one.
    pub caption: String,
    /// The finished video (1080p when the original allows, with its song), when it is exported.
    pub file: Option<PathBuf>,
    pub cover: Option<PathBuf>,
}

pub trait Engine: Send + Sync {
    /// Starts finding and making the clips of a video. Returns the job's number, which stays good after a restart.
    fn find(&self, request: &FindRequest) -> Result<i64>;
    fn progress(&self, job: i64) -> Progress;
    /// Makes the finished videos of these clips.
    fn export(&self, video_key: &str, clip_ids: &[String]) -> Result<i64>;
    fn clips(&self, video_key: &str) -> Result<Vec<ClipInfo>>;
    fn cancel(&self, job: i64);
}

/// The engine, as the Mac app runs it.
pub struct RunnerEngine {
    runner: Runner,
}

impl RunnerEngine {
    /// Starts the runner (jobs left unfinished by an earlier run carry on by themselves). `CLIPKIT_HOME` must be set first.
    pub fn start() -> Result<Self> {
        let runner = Runner::start(|_event| {})?;
        Ok(Self { runner })
    }
}

fn plain(view: &JobView) -> String {
    if let Some(waiting) = &view.waiting {
        return format!("waiting for its turn (number {} in line)", waiting.place);
    }
    let Some(step) = view.steps.iter().find(|step| step.state == StepState::Running) else {
        return "starting".into();
    };
    let percent = step.fraction.map(|fraction| format!(" ({}%)", (fraction * 100.0).round() as u32)).unwrap_or_default();
    match step.id {
        StepId::Download => format!("downloading the video{percent}"),
        StepId::Transcript => format!("writing down what is said{percent}"),
        StepId::Picking => "choosing the best moments".into(),
        StepId::Rendering => match view.clips_total {
            Some(total) if total > 0 => format!("making clip {} of {total}", (view.clips_done + 1).min(total)),
            _ => format!("making the clips{percent}"),
        },
    }
}

impl Engine for RunnerEngine {
    fn find(&self, request: &FindRequest) -> Result<i64> {
        let options = FindOptions {
            input: request.url.clone(),
            content_type: request.kind.clone(),
            count: request.count.map_or_else(|| "auto".to_string(), |count| count.to_string()),
            length: None,
            lengths: request.lengths.clone(),
            edit_style: "mix".into(),
            from: None,
            to: None,
            instruction: None,
            layout: None,
            style: None,
            cleanup: Default::default(),
            sounds_on: false,
            sounds_volume: 1.0,
            swears: Default::default(),
            language: request.language.clone(),
            studio: None,
            subtitles: None,
        };
        Ok(self.runner.submit(Request::Find(options))?.id)
    }

    fn progress(&self, job: i64) -> Progress {
        let Some(view) = self.runner.job(job) else {
            return Progress { phase: Phase::Failed("The engine has no record of this job.".into()), text: String::new(), title: None, video_key: None };
        };
        let phase = match view.state {
            JobState::Queued => Phase::Waiting,
            JobState::Running => Phase::Running,
            JobState::Done => Phase::Done,
            JobState::Cancelled => Phase::Cancelled,
            JobState::Failed => Phase::Failed(view.problem.as_ref().map_or_else(|| "Something went wrong while making the clips.".into(), |problem| problem.to_string())),
        };
        Progress { text: plain(&view), phase, title: view.title.clone(), video_key: view.video_key.clone() }
    }

    fn export(&self, video_key: &str, clip_ids: &[String]) -> Result<i64> {
        // The engine's own choice: 1080p, or the biggest the original has when it is smaller (a 720p video cannot be made 1080p).
        let sizes = results::open(video_key, None)?.sizes;
        let size = sizes.iter().find(|size| size.is_default).or(sizes.last()).map_or_else(|| "1080".to_string(), |size| size.id.clone());
        Ok(self.runner.submit(Request::Export { video: video_key.to_string(), ids: clip_ids.to_vec(), size })?.id)
    }

    fn clips(&self, video_key: &str) -> Result<Vec<ClipInfo>> {
        let opened = results::open(video_key, None)?;
        Ok(opened
            .clips
            .into_iter()
            .map(|card| {
                let file = card
                    .exported
                    .iter()
                    .find(|file| file.size == "1080p")
                    .or_else(|| card.exported.last())
                    .map(|file| file.path.clone());
                ClipInfo {
                    clip_id: card.id,
                    title: card.title,
                    score: card.shown,
                    label: card.label,
                    seconds: card.seconds,
                    caption: card.post.unwrap_or_default(),
                    file,
                    cover: card.cover,
                }
            })
            .collect())
    }

    fn cancel(&self, job: i64) {
        self.runner.cancel(job);
    }
}
