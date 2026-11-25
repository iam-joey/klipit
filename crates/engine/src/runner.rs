//! The job runner: runs one video at a time, reports how it is going, can be stopped, and carries on after the app has been
//! closed and opened again.
//!
//! Everything the app does that takes time is a job: finding the clips of a video (all nine phases), giving every clip a new
//! look, showing more clips, setting a gaming video's camera, and exporting the ticked clips. A job is written to the library
//! when it is asked for and again when it ends, so one that was running when the app was closed is run again on the next
//! start, and `make::run` carries on from the step it had got to (everything finished is kept). Jobs wait in a line and run
//! on one thread, one at a time. The runner knows nothing of windows: it tells whoever started it with [`Event`]s.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::adjust::{self, Restyle};
use crate::clips::{Cleanup, Rect, SwearMode};
use crate::eta::{Eta, Pace};
use crate::export::batch;
use crate::export::size::Size;
use crate::export::{Cancel, Mode};
use crate::intake;
use crate::library::{now, JobRow, JobState, Library, VideoState};
use crate::make;
use crate::paths;
use crate::picks::{self, LengthKind};
use crate::problem::{Code, Problem};
use crate::recipes::EditStyle;
use crate::results::{self, Results};
use crate::speech;

/// Progress is sent at most this often, except when something changes.
const SEND_EVERY: Duration = Duration::from_millis(250);
/// A minutes-left estimate needs this long and this much of the step to go on.
const ETA_AFTER: Duration = Duration::from_secs(3);
const ETA_FROM: f64 = 0.03;
/// How long picking takes, as the model has been seen to take: a start-up and so much for each minute of video.
const PICKING_FIXED: f64 = 20.0;
const PICKING_PER_MINUTE: f64 = 5.5;
/// The results can be opened once this many of the best clips (or all of them, when there are fewer) have their preview; the
/// rest are made in the background, best first.
pub const EARLY_RESULTS: usize = 5;
/// The transcript goes to the window in pieces of this many sentences.
const TRANSCRIPT_PIECE: usize = 20;
/// The part of the rendering step the phases before the export take; the export takes the rest.
const BEFORE_EXPORT: f64 = 0.4;
/// Where each of phases 5 to 8 starts inside that part, and where the last ends. Phase 6 downloads the video at full
/// quality for the clips, which on a long video is most of the wait, so it takes most of the room.
const BEFORE_EXPORT_STARTS: [f64; 5] = [0.0, 0.05, 0.85, 0.95, 1.0];

/// How far the rendering step has got when phase `number` (5 to 8) is `fraction` done.
fn before_export(number: usize, fraction: f64) -> f64 {
    let at = number.clamp(5, 8) - 5;
    let (start, end) = (BEFORE_EXPORT_STARTS[at], BEFORE_EXPORT_STARTS[at + 1]);
    BEFORE_EXPORT * (start + (end - start) * fraction.clamp(0.0, 1.0))
}

/// The part of the export that downloading a bigger picture takes, when the export has to download one first (a preview is
/// made from the parts the layouts phase downloaded; a finished video at a bigger size may need more).
const FETCH_SHARE: f64 = 0.3;

/// What the Home screen sends with "Find clips".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindOptions {
    /// A video link, or the full path of a video file.
    pub input: String,
    pub content_type: String,
    /// "auto", "3", "5", "10" or "all".
    #[serde(default = "auto")]
    pub count: String,
    #[serde(default)]
    pub length: Option<(f64, f64)>,
    /// The clips to look for in a podcast: "short", "long" or "both". Ignored when `length` is given.
    #[serde(default = "both")]
    pub lengths: String,
    /// The edit style of the clips: "mix", "punch", "title_bar" or "dark_one_word". Ignored when a layout or caption style is chosen.
    #[serde(default = "mix")]
    pub edit_style: String,
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    #[serde(default)]
    pub instruction: Option<String>,
    /// A layout; the engine chooses for each clip when not given.
    #[serde(default)]
    pub layout: Option<String>,
    /// A caption style; the kind of video's own when not given.
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub cleanup: Cleanup,
    #[serde(default)]
    pub sounds_on: bool,
    #[serde(default = "full")]
    pub sounds_volume: f64,
    /// What to do about swear words: as said unless the person chooses otherwise.
    #[serde(default)]
    pub swears: SwearMode,
}

fn auto() -> String {
    "auto".into()
}

fn both() -> String {
    "both".into()
}

fn mix() -> String {
    "mix".into()
}

fn full() -> f64 {
    1.0
}

/// What can be asked of the runner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    Find(FindOptions),
    Restyle {
        video: String,
        #[serde(flatten)]
        change: Restyle,
    },
    More {
        video: String,
    },
    Camera {
        video: String,
        rect: Option<Rect>,
    },
    Export {
        video: String,
        ids: Vec<String>,
        /// "720", "1080" or "2160".
        size: String,
    },
}

impl Request {
    /// What the log says of a request: its kind, and the numbers and choices in it. Never the instruction typed for the model, a
    /// link's path or a file's name.
    fn for_log(&self) -> String {
        match self {
            Request::Find(options) => format!(
                "find source={} content_type={} count={} instruction_chars={} sounds_on={}",
                if options.input.contains("://") {
                    crate::logging::host_of(&options.input)
                } else {
                    "a file".into()
                },
                options.content_type,
                options.count,
                options
                    .instruction
                    .as_deref()
                    .map_or(0, |text| text.chars().count()),
                options.sounds_on
            ),
            Request::Export { ids, size, .. } => format!("export clips={} size={size}", ids.len()),
            other => other.kind().name().to_string(),
        }
    }

    fn kind(&self) -> JobKind {
        match self {
            Request::Find(_) => JobKind::Find,
            Request::Restyle { .. } => JobKind::Restyle,
            Request::More { .. } => JobKind::More,
            Request::Camera { .. } => JobKind::Camera,
            Request::Export { .. } => JobKind::Export,
        }
    }

    fn video(&self) -> Option<&str> {
        match self {
            Request::Find(_) => None,
            Request::Restyle { video, .. }
            | Request::More { video }
            | Request::Camera { video, .. }
            | Request::Export { video, .. } => Some(video),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Find,
    Restyle,
    More,
    Camera,
    Export,
}

impl JobKind {
    fn name(self) -> &'static str {
        match self {
            JobKind::Find => "find",
            JobKind::Restyle => "restyle",
            JobKind::More => "more",
            JobKind::Camera => "camera",
            JobKind::Export => "export",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepId {
    Download,
    Transcript,
    Picking,
    Rendering,
}

const STEPS: [(StepId, &str); 4] = [
    (StepId::Download, "Download"),
    (StepId::Transcript, "Transcript"),
    (StepId::Picking, "Picking clips"),
    (StepId::Rendering, "Rendering"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Waiting,
    Running,
    Done,
}

/// One of the four steps shown while clips are made.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepView {
    pub id: StepId,
    pub label: &'static str,
    pub state: StepState,
    pub fraction: Option<f64>,
    pub minutes_left: Option<u32>,
    pub note: Option<String>,
}

/// How a job stands, as the window shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobView {
    pub id: i64,
    pub kind: JobKind,
    pub video_key: Option<String>,
    pub title: Option<String>,
    pub state: JobState,
    pub steps: Vec<StepView>,
    pub note: Option<String>,
    pub problem: Option<Problem>,
    pub clips_done: usize,
    pub clips_total: Option<usize>,
    /// Whether the clips can be looked at: for a find, once the best [`EARLY_RESULTS`] have their preview (the others follow while
    /// the job goes on); always for the other jobs, whose clips are there already.
    pub results_ready: bool,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

impl JobView {
    fn new(
        id: i64,
        kind: JobKind,
        video_key: Option<String>,
        state: JobState,
        started_at: i64,
    ) -> Self {
        let steps = STEPS
            .iter()
            .map(|(id, label)| StepView {
                id: *id,
                label,
                state: StepState::Waiting,
                fraction: None,
                minutes_left: None,
                note: None,
            })
            .collect();
        Self {
            id,
            kind,
            video_key,
            title: None,
            state,
            steps,
            note: None,
            problem: None,
            clips_done: 0,
            clips_total: None,
            results_ready: kind != JobKind::Find,
            started_at,
            finished_at: None,
        }
    }
}

/// What the runner tells whoever started it.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A job's whole state, whenever it changes.
    Job { job: JobView },
    /// A clip's preview is ready.
    Clip { video_key: String, clip_id: String },
    /// More of the transcript (new words only).
    Transcript { video_key: String, text: String },
    /// The camera picture of a gaming video is ready, or the box changed.
    Camera { video_key: String },
}

type Sink = Arc<dyn Fn(Event) + Send + Sync>;

struct State {
    queue: VecDeque<i64>,
    requests: HashMap<i64, Request>,
    views: HashMap<i64, JobView>,
    running: Option<(i64, Cancel)>,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    sink: Sink,
}

/// A handle on the runner. Clones share it.
#[derive(Clone)]
pub struct Runner(Arc<Shared>);

fn bad(message: impl Into<String>, fix: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).fix(fix).into()
}

impl Runner {
    /// Starts the runner and puts back in the line every job that was waiting or running when the app was last closed.
    pub fn start(sink: impl Fn(Event) + Send + Sync + 'static) -> Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                requests: HashMap::new(),
                views: HashMap::new(),
                running: None,
            }),
            wake: Condvar::new(),
            sink: Arc::new(sink),
        });
        let runner = Runner(shared);
        let library = Library::open()?;
        for row in library.unfinished_jobs()? {
            match serde_json::from_str::<Request>(&row.request) {
                Ok(request) => {
                    tracing::info!(
                        id = row.id,
                        kind = request.kind().name(),
                        "job picked up again from the last run"
                    );
                    library.set_job(row.id, JobState::Queued, None, None)?;
                    let mut state = runner.lock();
                    let mut view = JobView::new(
                        row.id,
                        request.kind(),
                        row.video_key
                            .clone()
                            .or_else(|| request.video().map(str::to_string)),
                        JobState::Queued,
                        row.started_at,
                    );
                    view.title = row
                        .video_key
                        .as_deref()
                        .and_then(|key| library.video(key).ok().flatten())
                        .map(|video| video.title);
                    state.views.insert(row.id, view);
                    state.requests.insert(row.id, request);
                    state.queue.push_back(row.id);
                }
                Err(error) => library.set_job(
                    row.id,
                    JobState::Failed,
                    None,
                    Some(
                        &Problem::new(
                            Code::Unexpected,
                            "A job from before could not be carried on.",
                        )
                        .detail(error.to_string()),
                    ),
                )?,
            }
        }
        let worker = runner.clone();
        std::thread::Builder::new()
            .name("job-runner".into())
            .spawn(move || worker.work())?;
        Ok(runner)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn send(&self, event: Event) {
        (self.0.sink)(event);
    }

    /// Asks for a job. It runs when the ones before it are done; the view says where it stands.
    pub fn submit(&self, request: Request) -> Result<JobView> {
        let library = Library::open()?;
        self.check(&request, &library)?;
        let video = request.video().map(str::to_string);
        let id = library.add_job(
            request.kind().name(),
            video.as_deref(),
            &serde_json::to_string(&request)?,
        )?;
        let mut view = JobView::new(id, request.kind(), video.clone(), JobState::Queued, now());
        view.title = video
            .as_deref()
            .and_then(|key| library.video(key).ok().flatten())
            .map(|video| video.title);
        tracing::info!(id, video, request = request.for_log(), "job queued");
        {
            let mut state = self.lock();
            state.views.insert(id, view.clone());
            state.requests.insert(id, request);
            state.queue.push_back(id);
        }
        self.0.wake.notify_all();
        self.send(Event::Job { job: view.clone() });
        Ok(view)
    }

    /// Refuses what cannot be done before it takes a place in the line.
    fn check(&self, request: &Request, library: &Library) -> Result<()> {
        if let Request::Find(options) = request {
            if options.input.trim().is_empty() {
                return Err(bad(
                    "There is no video link yet.",
                    "Paste a video link, or choose a video file.",
                ));
            }
        }
        let state = self.lock();
        let waiting = state
            .queue
            .iter()
            .copied()
            .chain(state.running.as_ref().map(|(id, _)| *id));
        for id in waiting {
            let same = match (state.requests.get(&id), request) {
                (Some(Request::Find(had)), Request::Find(asked)) => {
                    had.input.trim() == asked.input.trim()
                }
                (Some(had), asked) => {
                    matches!((had.video(), asked.video()), (Some(had), Some(asked)) if had == asked)
                }
                _ => false,
            };
            if same {
                return Err(bad(
                    "That video is already being worked on.",
                    "Wait for it to finish, or stop it first.",
                ));
            }
        }
        if let Some(key) = request.video() {
            if library.video(key)?.is_none() {
                return Err(bad(
                    "That video is not in the library.",
                    "Go back to Home and find clips again.",
                ));
            }
        }
        Ok(())
    }

    /// Stops a job: one waiting is taken out of the line, one running is stopped at the next safe moment.
    pub fn cancel(&self, id: i64) -> bool {
        tracing::info!(id, "job stop asked for");
        let waiting = {
            let mut state = self.lock();
            if let Some((running, cancel)) = &state.running {
                if *running == id {
                    cancel.cancel();
                    return true;
                }
            }
            let before = state.queue.len();
            state.queue.retain(|queued| *queued != id);
            state.queue.len() != before
        };
        if waiting {
            if let Ok(library) = Library::open() {
                let _ = library.set_job(id, JobState::Cancelled, None, None);
            }
            self.finish_view(id, |view| view.state = JobState::Cancelled);
        }
        waiting
    }

    fn finish_view(&self, id: i64, change: impl FnOnce(&mut JobView)) {
        let view = {
            let mut state = self.lock();
            let Some(view) = state.views.get_mut(&id) else {
                return;
            };
            change(view);
            view.finished_at = Some(now());
            view.clone()
        };
        self.send(Event::Job { job: view });
    }

    /// The job running now, or else the next in the line.
    pub fn current(&self) -> Option<JobView> {
        let state = self.lock();
        let id = state
            .running
            .as_ref()
            .map(|(id, _)| *id)
            .or_else(|| state.queue.front().copied())?;
        state.views.get(&id).cloned()
    }

    /// One job by its number: the one in memory, else what the library remembers of it.
    pub fn job(&self, id: i64) -> Option<JobView> {
        let live = self.lock().views.get(&id).cloned();
        live.or_else(|| {
            Library::open()
                .ok()?
                .job(id)
                .ok()
                .flatten()
                .map(|row| view_of(&row))
        })
    }

    /// The job last run for a video: the one in memory, else what the library remembers of it.
    pub fn job_for(&self, key: &str) -> Option<JobView> {
        let live = self
            .lock()
            .views
            .values()
            .filter(|view| view.video_key.as_deref() == Some(key))
            .max_by_key(|view| view.id)
            .cloned();
        live.or_else(|| {
            let row = Library::open().ok()?.last_job_of(key).ok().flatten()?;
            Some(view_of(&row))
        })
    }

    /// Everything the Results screen draws for a video.
    pub fn results(&self, key: &str) -> Result<Results> {
        results::open(key, self.job_for(key))
    }

    fn work(&self) {
        loop {
            let (id, request, cancel) = {
                let mut state = self.lock();
                let id = loop {
                    if let Some(id) = state.queue.pop_front() {
                        break id;
                    }
                    state = self
                        .0
                        .wake
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                };
                let cancel = Cancel::default();
                state.running = Some((id, cancel.clone()));
                (id, state.requests.get(&id).cloned(), cancel)
            };
            if let Some(request) = request {
                self.run_job(id, &request, &cancel);
            }
            let mut state = self.lock();
            state.running = None;
            state.requests.remove(&id);
        }
    }

    fn run_job(&self, id: i64, request: &Request, cancel: &Cancel) {
        // Every line logged while the job runs carries its number, and its video once that is known.
        let _span = tracing::info_span!(
            "job",
            id,
            kind = request.kind().name(),
            video = request.video()
        )
        .entered();
        let began = Instant::now();
        tracing::info!(request = request.for_log(), "job started");
        let library = match Library::open() {
            Ok(library) => library,
            Err(error) => return self.finish(id, request, Err(error), None, began),
        };
        let _ = library.set_job(id, JobState::Running, None, None);
        let view = {
            let mut state = self.lock();
            let view = state.views.entry(id).or_insert_with(|| {
                JobView::new(
                    id,
                    request.kind(),
                    request.video().map(str::to_string),
                    JobState::Running,
                    now(),
                )
            });
            view.state = JobState::Running;
            view.clone()
        };
        let mut tracker = Tracker::new(self.clone(), view, request.kind() == JobKind::Find);
        tracker.send(true);
        let result = self.execute(request, cancel, &mut tracker);
        self.finish(id, request, result, Some(tracker), began);
    }

    fn finish(
        &self,
        id: i64,
        request: &Request,
        result: Result<()>,
        tracker: Option<Tracker>,
        began: Instant,
    ) {
        let library = Library::open().ok();
        let key = tracker
            .as_ref()
            .and_then(|tracker| tracker.view.video_key.clone())
            .or_else(|| request.video().map(str::to_string));
        let problem = result.err().map(|error| Problem::of(&error));
        let state = match &problem {
            None => JobState::Done,
            Some(problem) if problem.code == Code::Cancelled => JobState::Cancelled,
            Some(_) => JobState::Failed,
        };
        let secs = crate::logging::secs(began.elapsed());
        match &problem {
            None => tracing::info!(secs, "job done"),
            Some(problem) if state == JobState::Cancelled => {
                tracing::info!(secs, "job stopped: {}", problem.message)
            }
            // The error's whole chain was logged when it became this problem.
            Some(problem) => {
                tracing::error!(secs, code = ?problem.code, "job failed: {}", problem.message)
            }
        }
        if let (Some(library), Some(key)) = (&library, &key) {
            if let Some(tracker) = &tracker {
                let _ = results::sync_clips(
                    key,
                    &tracker
                        .folder
                        .clone()
                        .unwrap_or_else(|| results::folder_of(key)),
                );
            }
            // A video that has clips stays ready even when a later job on it failed or was stopped.
            let has_clips = library.clips(key).is_ok_and(|clips| !clips.is_empty());
            let video_state = match (&problem, has_clips) {
                (None, _) | (Some(_), true) => VideoState::Ready,
                (Some(problem), false) if problem.code == Code::Cancelled => VideoState::Cancelled,
                (Some(_), false) => VideoState::Failed,
            };
            let _ =
                library.set_video_state(key, video_state, problem.as_ref().filter(|_| !has_clips));
            if request.kind() == JobKind::Find && problem.is_none() {
                let _ = library.set_took(key, began.elapsed().as_secs());
            }
        }
        if let Some(library) = &library {
            let _ = library.set_job(id, state, key.as_deref(), problem.as_ref());
        }
        self.finish_view(id, |view| {
            view.state = state;
            view.problem = problem.clone();
            if state == JobState::Done {
                view.results_ready = true;
                for step in &mut view.steps {
                    step.state = StepState::Done;
                    step.fraction = Some(1.0);
                    step.minutes_left = None;
                }
                view.note = None;
            }
        });
    }

    fn execute(&self, request: &Request, cancel: &Cancel, tracker: &mut Tracker) -> Result<()> {
        let home = paths::home();
        match request {
            Request::Find(options) => self.find(options, cancel, tracker),
            Request::Restyle { video, change } => {
                let folder = results::folder_of(video);
                let layout = adjust::restyle(&folder, &home, change)?;
                let look = Look {
                    layout,
                    sounds_on: change.sounds_on,
                    sounds_volume: change.sounds_volume,
                    ..Look::default()
                };
                self.remake(video, &look, &[], cancel, tracker)
            }
            Request::More { video } => {
                let folder = results::folder_of(video);
                let remembered: Option<FindOptions> = adjust::remembered_find(&folder);
                // New clips follow the clips there are already about swear words, even after they were changed for all of them.
                let look = Look {
                    swears: Some(adjust::swears_of(&folder)?),
                    ..remembered.as_ref().map_or_else(Look::default, Look::of)
                };
                let shown = results::shown_ids(video)?;
                let chosen = adjust::more(&home, &folder, &shown, look.cleanup)?;
                // Only the clips chosen are made: the ones shown already are left as they are.
                self.remake(video, &look, &chosen, cancel, tracker)
            }
            Request::Camera { video, rect } => {
                let layout =
                    adjust::set_camera(&results::folder_of(video), *rect)?.map(str::to_string);
                self.remake(
                    video,
                    &Look {
                        layout,
                        ..Look::default()
                    },
                    &[],
                    cancel,
                    tracker,
                )?;
                self.send(Event::Camera {
                    video_key: video.clone(),
                });
                Ok(())
            }
            Request::Export { video, ids, size } => self.export(video, ids, size, cancel, tracker),
        }
    }

    /// Finds the clips of a video: every phase, from the link to the previews.
    fn find(&self, options: &FindOptions, cancel: &Cancel, tracker: &mut Tracker) -> Result<()> {
        let count = match options.count.as_str() {
            "auto" | "all" | "" => None,
            number => Some(number.parse::<usize>().map_err(|_| {
                bad(
                    format!("\"{number}\" is not a number of clips."),
                    "Pick Auto, 3, 5, 10 or All.",
                )
            })?),
        };
        // A style that is not one there is refused now, not after the video is fetched.
        EditStyle::parse(&options.edit_style)?;
        let pick = picks::Options {
            instruction: options
                .instruction
                .clone()
                .filter(|text| !text.trim().is_empty()),
            length: options.length,
            // Always named, also for both, so that a video found again with another choice is picked again.
            lengths: match options.lengths.as_str() {
                "short" | "long" => vec![LengthKind::parse(&options.lengths)?],
                _ => LengthKind::ALL.to_vec(),
            },
            count,
            all: options.count == "all",
            from: options.from,
            to: options.to,
            ..Default::default()
        };
        tracker.on_video = Some(Box::new({
            let options = options.clone();
            move |folder| {
                // A video found again with other choices starts its clips afresh: the ones of the last time are not its clips now.
                if adjust::remembered_find::<FindOptions>(folder)
                    .is_some_and(|before| picks_differ(&before, &options))
                {
                    adjust::drop_clips_except(folder, &[]);
                    if let Some(key) = folder.file_name().and_then(|name| name.to_str()) {
                        let _ = Library::open().and_then(|library| library.forget_clips(key));
                    }
                }
                let _ = adjust::remember_find(folder, &options);
            }
        }));
        self.run_make(
            &options.input,
            pick,
            Some(&options.content_type),
            &Look::of(options),
            &[],
            cancel,
            tracker,
        )
    }

    /// Plans, draws and renders again what a change touches, for a video already found. The model is not asked. `only` are the
    /// clips to make, by their ids; all of them when there are none.
    fn remake(
        &self,
        key: &str,
        look: &Look,
        only: &[String],
        cancel: &Cancel,
        tracker: &mut Tracker,
    ) -> Result<()> {
        let video = Library::open()?.video(key)?.ok_or_else(|| {
            bad(
                "That video is not in the library.",
                "Go back to Home and find clips again.",
            )
        })?;
        // The saved picks are found again as they are: nothing is asked for, so nothing is picked again.
        self.run_make(
            &video.origin,
            picks::Options::default(),
            None,
            look,
            only,
            cancel,
            tracker,
        )
    }

    fn run_make(
        &self,
        input: &str,
        pick: picks::Options,
        content_type: Option<&str>,
        look: &Look,
        only: &[String],
        cancel: &Cancel,
        tracker: &mut Tracker,
    ) -> Result<()> {
        let options = make::Options {
            pick,
            content_type,
            layout: look.layout.as_deref(),
            style: look.style.as_deref(),
            edit_style: look.edit_style,
            keep_style: true,
            sounds_on: look.sounds_on,
            sounds_volume: look.sounds_volume,
            swears: look.swears,
            cleanup: look.cleanup,
            only,
            mode: Mode::Preview,
            out_in_work_folder: Some(results::PREVIEWS_FOLDER),
            ..Default::default()
        };
        make::run(input, &options, cancel, &mut |event| {
            tracker.on_make(&event)
        })
        .map(|_| ())
    }

    /// Makes the finished files of the ticked clips, at one size, in the export folder.
    fn export(
        &self,
        key: &str,
        ids: &[String],
        size: &str,
        cancel: &Cancel,
        tracker: &mut Tracker,
    ) -> Result<()> {
        if ids.is_empty() {
            return Err(bad("No clips are ticked.", "Tick the clips to export."));
        }
        let size = Size::parse(size)?;
        let folder = results::folder_of(key);
        let manifest = intake::open(&folder)?;
        tracker.export_span = (0.0, 1.0);
        tracker.final_size = Some(size);
        tracker.folder = Some(folder.clone());
        let options = batch::Options {
            mode: Mode::Final,
            songs: crate::settings::load().export_songs,
            size: Some(size),
            out: None,
            clip: None,
            only: ids,
            force: false,
        };
        batch::run(
            &paths::home(),
            &folder,
            &manifest,
            &options,
            cancel,
            &mut |event| tracker.on_export(&event),
        )?;
        Ok(())
    }
}

/// Whether two finds ask the model for different picks (anything else about them only changes the look).
fn picks_differ(before: &FindOptions, now: &FindOptions) -> bool {
    (
        &before.instruction,
        &before.length,
        &before.lengths,
        &before.count,
        &before.from,
        &before.to,
        &before.content_type,
    ) != (
        &now.instruction,
        &now.length,
        &now.lengths,
        &now.count,
        &now.from,
        &now.to,
        &now.content_type,
    )
}

/// How the clips are made and look, apart from which are picked.
#[derive(Default)]
struct Look {
    layout: Option<String>,
    style: Option<String>,
    edit_style: EditStyle,
    sounds_on: Option<bool>,
    sounds_volume: Option<f64>,
    swears: Option<SwearMode>,
    cleanup: Cleanup,
}

impl Look {
    fn of(options: &FindOptions) -> Self {
        Self {
            layout: options
                .layout
                .clone()
                .filter(|layout| layout != adjust::AUTO),
            style: options.style.clone(),
            edit_style: EditStyle::parse(&options.edit_style).unwrap_or_default(),
            sounds_on: Some(options.sounds_on),
            sounds_volume: Some(options.sounds_volume),
            swears: Some(options.swears),
            cleanup: options.cleanup,
        }
    }
}

/// A job as the library remembers it, for one that is not in memory.
fn view_of(row: &JobRow) -> JobView {
    let kind = match row.kind.as_str() {
        "restyle" => JobKind::Restyle,
        "more" => JobKind::More,
        "camera" => JobKind::Camera,
        "export" => JobKind::Export,
        _ => JobKind::Find,
    };
    let mut view = JobView::new(
        row.id,
        kind,
        row.video_key.clone(),
        row.state,
        row.started_at,
    );
    view.problem = row.problem.clone();
    view.finished_at = row.finished_at;
    view.results_ready |= !matches!(row.state, JobState::Queued | JobState::Running);
    if row.state == JobState::Done {
        for step in &mut view.steps {
            step.state = StepState::Done;
            step.fraction = Some(1.0);
        }
    }
    view
}

/// Turns what `make::run` and the export report into the job's four steps.
struct Tracker {
    runner: Runner,
    view: JobView,
    folder: Option<PathBuf>,
    /// Only a find shows the steps before the rendering one; the other jobs start with them done.
    quiet_early: bool,
    /// Where in the rendering step the export falls: from this fraction, this much of it.
    export_span: (f64, f64),
    /// Set for the export of finished files: the size they are made at.
    final_size: Option<Size>,
    /// Where in the rendering step the download of a bigger picture falls (from, how much), once the export has said it has one.
    fetch_span: Option<(f64, f64)>,
    step_began: Instant,
    /// When the export of the clips began: the rendering step's time left is judged from it, since the phases before it
    /// (planning and downloading for clips that are new) say nothing of how fast the renders go.
    export_began: Option<Instant>,
    /// When the clip being made began, and how long a clip usually takes to make (judged from the ones made so far).
    clip_began: Option<Instant>,
    clip_pace: Pace,
    /// The time left that is shown: it holds still against the wobble of the estimate.
    eta: Eta,
    last_sent: Instant,
    span_minutes: f64,
    /// The transcript is made by a cloud service: how long it takes is not told by how much has been sent so far.
    cloud_speech: bool,
    /// Called once the video's folder is known.
    on_video: Option<Box<dyn Fn(&std::path::Path) + Send>>,
}

impl Tracker {
    fn new(runner: Runner, view: JobView, find: bool) -> Self {
        let mut tracker = Self {
            runner,
            view,
            folder: None,
            quiet_early: !find,
            export_span: (BEFORE_EXPORT, 1.0 - BEFORE_EXPORT),
            final_size: None,
            fetch_span: None,
            step_began: Instant::now(),
            export_began: None,
            clip_began: None,
            clip_pace: Pace::default(),
            eta: Eta::default(),
            last_sent: Instant::now() - SEND_EVERY,
            span_minutes: 0.0,
            cloud_speech: false,
            on_video: None,
        };
        if !find {
            tracker.begin_step(3);
        }
        tracker
    }

    fn send(&mut self, force: bool) {
        if !force && self.last_sent.elapsed() < SEND_EVERY {
            return;
        }
        self.last_sent = Instant::now();
        self.refresh_eta();
        let view = self.view.clone();
        self.runner.lock().views.insert(view.id, view.clone());
        self.runner.send(Event::Job { job: view });
    }

    /// Makes step `at` the one being worked on and the ones before it done.
    fn begin_step(&mut self, at: usize) {
        for (index, step) in self.view.steps.iter_mut().enumerate() {
            if index < at {
                step.state = StepState::Done;
                step.fraction = Some(1.0);
                step.minutes_left = None;
            } else if index == at && step.state != StepState::Running {
                step.state = StepState::Running;
                self.step_began = Instant::now();
            }
        }
    }

    fn running(&mut self) -> Option<(usize, &mut StepView)> {
        self.view
            .steps
            .iter_mut()
            .enumerate()
            .find(|(_, step)| step.state == StepState::Running)
    }

    /// Moves the running step's bar on to `fraction`. A bar never goes back, whatever order the parts of the work report in.
    fn set_fraction(&mut self, fraction: f64) {
        if let Some((_, step)) = self.running() {
            step.fraction = Some(fraction.clamp(0.0, 1.0).max(step.fraction.unwrap_or(0.0)));
        }
    }

    /// Says where the job stands, in the log: the step, how far along the bar is, and what just happened.
    fn log_progress(&mut self, what: &str) {
        let kind = self.view.kind.name();
        if let Some((_, step)) = self.running() {
            tracing::info!(
                kind,
                step = step.label,
                percent = (step.fraction.unwrap_or(0.0) * 100.0).round(),
                note = step.note.as_deref().unwrap_or(""),
                "job progress: {what}"
            );
        }
    }

    /// A cloud service's transcript is the sound going up (a percentage) and then the service listening (no percentage: it
    /// says nothing until the reply is there).
    fn cloud_transcript_progress(&mut self, fraction: f64) {
        let uploading = fraction < speech::CLOUD_UPLOAD_END - 1e-9;
        if let Some((_, step)) = self.running() {
            step.fraction =
                uploading.then(|| (fraction / speech::CLOUD_UPLOAD_END).clamp(0.0, 1.0));
            step.note = Some(
                if uploading {
                    "Sending the sound"
                } else {
                    "The speech service is listening"
                }
                .into(),
            );
        }
    }

    fn refresh_eta(&mut self) {
        let elapsed = self.step_began.elapsed().as_secs_f64();
        let (export_from, export_span) = self.export_span;
        let export_elapsed = self.export_began.map(|began| began.elapsed().as_secs_f64());
        let clip_seconds = self.clip_pace.seconds();
        let estimate_picking = PICKING_FIXED + PICKING_PER_MINUTE * self.span_minutes;
        let cloud_speech = self.cloud_speech;
        let clips_total = self.view.clips_total;
        let Some((index, fraction)) = self.running().map(|(index, step)| (index, step.fraction))
        else {
            return;
        };
        let left = match (index, fraction) {
            // Sending the sound is the first part of the progress and the service's listening the rest, which does not
            // move until the reply is there: judged by the clock, it would read minutes for what takes seconds.
            (1, _) if cloud_speech => None,
            (2, _) if estimate_picking > PICKING_FIXED => {
                Some(estimate_picking - elapsed).filter(|left| *left > 0.0)
            }
            (3, Some(fraction)) => {
                let done = fraction - export_from;
                export_elapsed
                    .filter(|elapsed| {
                        done >= ETA_FROM && *elapsed >= ETA_AFTER.as_secs_f64() && fraction < 1.0
                    })
                    .map(|elapsed| match (clip_seconds, clips_total) {
                        // What clips have taken so far, for the clips (and part of a clip) to go: steadier than the time
                        // since the start scaled up, which moves with every clip that is longer or shorter than the last.
                        (Some(per_clip), Some(clips)) => {
                            let clips_left = (1.0 - done / export_span).max(0.0) * clips as f64;
                            per_clip * clips_left
                        }
                        _ => elapsed * (1.0 - fraction) / done,
                    })
            }
            (_, Some(fraction))
                if fraction >= ETA_FROM && elapsed >= ETA_AFTER.as_secs_f64() && fraction < 1.0 =>
            {
                Some(elapsed * (1.0 - fraction) / fraction)
            }
            _ => None,
        };
        let shown = left.map(|seconds| self.eta.show(index, seconds, Instant::now()));
        if let Some((_, step)) = self.running() {
            step.minutes_left = shown;
        }
    }

    fn note(&mut self, note: impl Into<String>) {
        let note = note.into();
        if let Some((_, step)) = self.running() {
            step.note = Some(note);
        }
    }

    fn on_make(&mut self, event: &make::Event) {
        match event {
            make::Event::Starting { number } => {
                let at = match number {
                    1 => 0,
                    2 => 1,
                    3 | 4 => 2,
                    _ => 3,
                };
                if !(self.quiet_early && at < 3) {
                    self.begin_step(at);
                    self.note(match number {
                        1 => "Getting the video",
                        2 => "Writing down what is said",
                        3 | 4 => "Finding the best moments",
                        5 => "Getting the clips ready",
                        6 => "Planning how each clip fills the screen",
                        7 => "Adding captions to the clips",
                        8 => "Choosing the sounds",
                        _ => "Making a preview of each clip",
                    });
                    if *number >= 5 {
                        self.set_fraction(before_export(*number, 0.0));
                    }
                    self.log_progress("phase started");
                }
                self.send(true);
            }
            make::Event::Progress { number, fraction } => {
                // The phases from 5 on are the rendering step, which every job has, so their progress always counts; the
                // steps before it are only shown by a find (the other jobs start with them done).
                if *number >= 5 {
                    self.set_fraction(before_export(*number, *fraction));
                } else if !self.quiet_early {
                    if *number == 2 && self.cloud_speech {
                        self.cloud_transcript_progress(*fraction);
                    } else {
                        self.set_fraction(*fraction);
                    }
                }
                self.send(false);
            }
            make::Event::Working(note) => {
                self.note(note.clone());
                self.send(false);
            }
            make::Event::Video { folder, info } => {
                tracing::Span::current().record("video", info.key.as_str());
                self.folder = Some(folder.to_path_buf());
                self.view.video_key = Some(info.key.clone());
                self.view.title = Some(info.title.clone());
                self.span_minutes = info.duration / 60.0;
                if let Ok(library) = Library::open() {
                    let _ = library.upsert_video(
                        &info.key,
                        &info.origin,
                        &info.title,
                        info.channel.as_deref(),
                        (info.duration, info.width, info.height),
                    );
                    if !self.quiet_early {
                        let _ = library.set_video_state(&info.key, VideoState::Working, None);
                    }
                    let _ = library.set_job(self.view.id, JobState::Running, Some(&info.key), None);
                }
                if let Some(on_video) = &self.on_video {
                    on_video(folder);
                }
                self.send(true);
            }
            make::Event::Transcribing { cloud } => self.cloud_speech = *cloud,
            make::Event::Transcript(transcript) => {
                if let (Some(key), false) = (self.view.video_key.clone(), self.quiet_early) {
                    send_transcript(&self.runner, &key, transcript);
                }
            }
            make::Event::Picked { content_type } => {
                if let (Some(key), Ok(library)) = (&self.view.video_key, Library::open()) {
                    let _ = library.set_content_type(key, content_type);
                }
            }
            make::Event::Finished { number, .. } => {
                // A phase that had little or nothing to do still leaves the bar at its end.
                if (5..=8).contains(number) {
                    self.set_fraction(before_export(*number, 1.0));
                }
                self.log_progress(&format!("phase {number} finished"));
                if let Some(key) = self.view.video_key.clone() {
                    match number {
                        5 => {
                            let _ = results::sync_clips(
                                &key,
                                self.folder.as_deref().unwrap_or(&results::folder_of(&key)),
                            );
                        }
                        6 => self.runner.send(Event::Camera { video_key: key }),
                        _ => {}
                    }
                }
            }
            make::Event::Export(event) => self.on_export(event),
        }
    }

    fn on_export(&mut self, event: &batch::Event) {
        match event {
            batch::Event::Fetching(progress) => {
                // The first word of a download carves its share out of the export's part of the bar, so that the bar moves
                // while the picture comes down and the clips take the rest.
                if self.fetch_span.is_none() {
                    let (from, span) = self.export_span;
                    self.fetch_span = Some((from, span * FETCH_SHARE));
                    self.export_span = (from + span * FETCH_SHARE, span * (1.0 - FETCH_SHARE));
                    self.note("Downloading the video at full quality");
                    self.log_progress("downloading the picture the clips need");
                }
                if let (Some((from, share)), Some(fraction)) =
                    (self.fetch_span, progress.fraction())
                {
                    self.set_fraction(from + share * fraction);
                }
                if let Some(note) = progress.parts_note() {
                    self.note(note);
                }
                self.send(false);
            }
            batch::Event::Starting { number, of, .. } => {
                self.export_began.get_or_insert_with(Instant::now);
                self.clip_began = Some(Instant::now());
                if self.view.steps[3].state != StepState::Running {
                    self.begin_step(3);
                }
                self.view.clips_total = Some(*of);
                self.view.clips_done = number - 1;
                let (from, span) = self.export_span;
                self.set_fraction(from + span * (*number as f64 - 1.0) / *of as f64);
                self.note(format!(
                    "{} {number} of {of}",
                    if self.final_size.is_some() {
                        "Making the finished video"
                    } else {
                        "Making the preview"
                    }
                ));
                self.log_progress("clip started");
                self.send(true);
            }
            batch::Event::Mixing => {}
            batch::Event::Rendering(progress) => {
                let (from, span) = self.export_span;
                let (done, of) = (
                    self.view.clips_done as f64,
                    self.view.clips_total.unwrap_or(1).max(1) as f64,
                );
                self.set_fraction(from + span * (done + progress.fraction()) / of);
                self.send(false);
            }
            batch::Event::Finished(done) => {
                if let Some(warning) = &done.warning {
                    self.note(warning.clone());
                }
                self.view.clips_done += 1;
                // The previews are made best first, so these are the best clips.
                if self.view.clips_done >= EARLY_RESULTS.min(self.view.clips_total.unwrap_or(0)) {
                    self.view.results_ready = true;
                }
                // Only a clip that was really made says how long one takes: one found as it was is done in no time.
                if let (batch::Status::Rendered, Some(began)) =
                    (done.status, self.clip_began.take())
                {
                    self.clip_pace.add(began.elapsed().as_secs_f64());
                }
                if let (Some(key), Ok(library)) = (self.view.video_key.clone(), Library::open()) {
                    match self.final_size {
                        Some(size) => {
                            let _ = library.set_exported(&key, &done.id, size.label(), &done.file);
                        }
                        None => {
                            let folder = self
                                .folder
                                .clone()
                                .unwrap_or_else(|| results::folder_of(&key));
                            let poster = results::make_poster(&folder, &done.id, &done.file).ok();
                            let _ =
                                library.set_preview(&key, &done.id, &done.file, poster.as_deref());
                        }
                    }
                    self.runner.send(Event::Clip {
                        video_key: key,
                        clip_id: done.id.clone(),
                    });
                }
                self.send(true);
            }
        }
    }
}

/// Sends the transcript to the window in pieces, as it would arrive if it were being written now.
fn send_transcript(runner: &Runner, key: &str, transcript: &speech::Transcript) {
    for piece in transcript.sentences.chunks(TRANSCRIPT_PIECE) {
        let text = piece
            .iter()
            .map(|sentence| sentence.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        runner.send(Event::Transcript {
            video_key: key.to_string(),
            text: format!("{text} "),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;

    fn collect() -> (
        Arc<Mutex<Vec<Event>>>,
        impl Fn(Event) + Send + Sync + 'static,
    ) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        (seen, move |event| sink.lock().unwrap().push(event))
    }

    fn find(input: &str) -> Request {
        Request::Find(FindOptions {
            input: input.into(),
            content_type: "podcast".into(),
            count: "auto".into(),
            length: None,
            lengths: "both".into(),
            edit_style: "mix".into(),
            from: None,
            to: None,
            instruction: None,
            layout: None,
            style: None,
            cleanup: Cleanup::Auto,
            sounds_on: false,
            sounds_volume: 1.0,
            swears: SwearMode::Show,
        })
    }

    #[test]
    fn a_request_is_written_and_read_back_as_it_was_asked() {
        let request = Request::Restyle {
            video: "youtube-abc".into(),
            change: Restyle {
                style: Some("glow".into()),
                sounds_on: Some(false),
                ..Default::default()
            },
        };
        let text = serde_json::to_string(&request).unwrap();
        assert!(text.contains(r#""kind":"restyle""#), "{text}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        let asked: Request = serde_json::from_str(
            r#"{"kind":"find","input":"https://youtu.be/x","content_type":"gaming"}"#,
        )
        .unwrap();
        assert!(
            matches!(asked, Request::Find(options) if options.count == "auto" && options.sounds_volume == 1.0 && options.swears == SwearMode::Show)
        );
        let star = Request::Restyle {
            video: "youtube-abc".into(),
            change: Restyle {
                swears: Some(SwearMode::StarMute),
                ..Default::default()
            },
        };
        assert!(serde_json::to_string(&star)
            .unwrap()
            .contains(r#""swears":"star_mute""#));
    }

    #[test]
    fn the_nine_phases_show_as_four_steps_and_the_rendering_step_counts_clips() {
        with_home("runner-steps", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let view = JobView::new(1, JobKind::Find, None, JobState::Running, now());
            let mut tracker = Tracker::new(runner, view, true);
            let states = |tracker: &Tracker| {
                tracker
                    .view
                    .steps
                    .iter()
                    .map(|step| step.state)
                    .collect::<Vec<_>>()
            };
            tracker.on_make(&make::Event::Starting { number: 2 });
            assert_eq!(
                states(&tracker),
                [
                    StepState::Done,
                    StepState::Running,
                    StepState::Waiting,
                    StepState::Waiting
                ]
            );
            tracker.on_make(&make::Event::Progress {
                number: 2,
                fraction: 0.5,
            });
            assert_eq!(tracker.view.steps[1].fraction, Some(0.5));
            tracker.on_make(&make::Event::Starting { number: 4 });
            assert_eq!(states(&tracker)[2], StepState::Running);
            tracker.on_make(&make::Event::Starting { number: 9 });
            assert_eq!(states(&tracker)[3], StepState::Running);
            let progress = crate::export::Progress {
                frames: 50,
                of: 100,
                speed: 4.0,
            };
            tracker.on_export(&batch::Event::Starting {
                number: 2,
                of: 4,
                id: "b",
                file: std::path::Path::new("b.mp4"),
            });
            tracker.on_export(&batch::Event::Rendering(progress));
            // Phases 5 to 8 take the first part; the export the rest, shared by four clips (one done, half of the second).
            let expected = BEFORE_EXPORT + (1.0 - BEFORE_EXPORT) * 1.5 / 4.0;
            assert!((tracker.view.steps[3].fraction.unwrap() - expected).abs() < 1e-9);
            assert_eq!(
                (tracker.view.clips_done, tracker.view.clips_total),
                (1, Some(4))
            );
        });
    }

    #[test]
    fn the_time_left_while_making_28_clips_only_counts_down_however_unevenly_the_clips_go() {
        with_home("runner-export-eta", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(8, JobKind::Export, None, JobState::Running, now()),
                false,
            );
            tracker.export_began = Some(Instant::now() - Duration::from_secs(10));
            let made = |id: &str| batch::Exported {
                id: id.into(),
                file: "x.mp4".into(),
                status: batch::Status::Rendered,
                mix_took: Duration::ZERO,
                render_took: Duration::ZERO,
                report: crate::export::check::Report {
                    width: 1080,
                    height: 1920,
                    fps: 25.0,
                    frames: 25,
                    seconds: 1.0,
                    has_audio: true,
                    lufs: -14.0,
                    peak: -1.0,
                    bytes: 1,
                    problems: vec![],
                },
                warning: None,
            };
            // Clips that take 5 to 13 s, short and long ones in turn.
            let took = [7.0, 5.0, 12.0, 6.0, 13.0, 5.5, 9.0, 11.0, 6.5, 12.5];
            let mut shown = Vec::new();
            for number in 1..=28 {
                tracker.on_export(&batch::Event::Starting {
                    number,
                    of: 28,
                    id: "c",
                    file: std::path::Path::new("c.mp4"),
                });
                tracker.on_export(&batch::Event::Rendering(crate::export::Progress {
                    frames: 12,
                    of: 25,
                    speed: 7.0,
                }));
                tracker.send(true);
                shown.push(tracker.view.steps[3].minutes_left);
                tracker.clip_began =
                    Some(Instant::now() - Duration::from_secs_f64(took[(number - 1) % took.len()]));
                tracker.on_export(&batch::Event::Finished(&made("c")));
                tracker.send(true);
                shown.push(tracker.view.steps[3].minutes_left);
            }
            let minutes: Vec<u32> = shown.iter().flatten().copied().collect();
            assert!(minutes.len() > 40, "{shown:?}");
            // About 8 s a clip and 24 left at the start of the fifth: a few minutes, and never more later.
            assert!(minutes[0] <= 5, "{minutes:?}");
            assert!(
                minutes.windows(2).all(|pair| pair[1] <= pair[0]),
                "the number went up: {minutes:?}"
            );
            assert_eq!(*minutes.last().unwrap(), 0, "{minutes:?}");
        });
    }

    #[test]
    fn the_full_quality_download_moves_the_rendering_percentage() {
        with_home("runner-render-download", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(6, JobKind::Find, None, JobState::Running, now()),
                true,
            );
            tracker.on_make(&make::Event::Starting { number: 6 });
            let start = tracker.view.steps[3].fraction.unwrap();
            tracker.on_make(&make::Event::Progress {
                number: 6,
                fraction: 0.5,
            });
            let half = tracker.view.steps[3].fraction.unwrap();
            tracker.on_make(&make::Event::Progress {
                number: 6,
                fraction: 1.0,
            });
            let done = tracker.view.steps[3].fraction.unwrap();
            assert!(start < half && half < done && done <= BEFORE_EXPORT);
            assert!(
                (done - start) > BEFORE_EXPORT / 2.0,
                "the download is most of the wait before the export"
            );
        });
    }

    #[test]
    fn a_cloud_transcript_shows_no_minutes_left_but_a_local_one_does() {
        with_home("runner-cloud-eta", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(3, JobKind::Find, None, JobState::Running, now()),
                true,
            );
            tracker.on_make(&make::Event::Starting { number: 2 });
            // Sending has got to 45% a while after starting, and then waits for the reply: judged by the clock that reads minutes.
            tracker.step_began = Instant::now() - Duration::from_secs(100);
            tracker.on_make(&make::Event::Progress {
                number: 2,
                fraction: 0.45,
            });
            tracker.send(true);
            assert_eq!(tracker.view.steps[1].minutes_left, Some(2));
            tracker.on_make(&make::Event::Transcribing { cloud: true });
            tracker.send(true);
            assert_eq!(tracker.view.steps[1].minutes_left, None);
            tracker.on_make(&make::Event::Transcribing { cloud: false });
            tracker.send(true);
            assert_eq!(tracker.view.steps[1].minutes_left, Some(2));
        });
    }

    #[test]
    fn a_cloud_transcript_shows_the_upload_as_a_percentage_and_then_that_the_service_is_listening()
    {
        with_home("runner-cloud-percent", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(4, JobKind::Find, None, JobState::Running, now()),
                true,
            );
            tracker.on_make(&make::Event::Starting { number: 2 });
            tracker.on_make(&make::Event::Transcribing { cloud: true });
            tracker.on_make(&make::Event::Progress {
                number: 2,
                fraction: speech::CLOUD_UPLOAD_END / 4.0,
            });
            let step = &tracker.view.steps[1];
            assert!((step.fraction.unwrap() - 0.25).abs() < 1e-9);
            assert_eq!(step.note.as_deref(), Some("Sending the sound"));
            tracker.on_make(&make::Event::Progress {
                number: 2,
                fraction: speech::CLOUD_UPLOAD_END,
            });
            let step = &tracker.view.steps[1];
            assert_eq!(
                (step.fraction, step.note.as_deref()),
                (None, Some("The speech service is listening"))
            );
        });
    }

    #[test]
    fn picking_shows_how_many_parts_of_the_video_are_read() {
        with_home("runner-picking-percent", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(5, JobKind::Find, None, JobState::Running, now()),
                true,
            );
            tracker.on_make(&make::Event::Starting { number: 4 });
            tracker.on_make(&make::Event::Progress {
                number: 4,
                fraction: 0.75,
            });
            let step = &tracker.view.steps[2];
            assert_eq!(
                (step.state, step.fraction),
                (StepState::Running, Some(0.75))
            );
        });
    }

    #[test]
    fn a_job_that_only_renders_starts_with_the_other_steps_done() {
        with_home("runner-quiet", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(
                    2,
                    JobKind::Restyle,
                    Some("k".into()),
                    JobState::Running,
                    now(),
                ),
                false,
            );
            // The fetch and the reused phases of a re-render do not bring the earlier steps back.
            tracker.on_make(&make::Event::Starting { number: 1 });
            tracker.on_make(&make::Event::Starting { number: 3 });
            let states: Vec<_> = tracker.view.steps.iter().map(|step| step.state).collect();
            assert_eq!(
                states,
                [
                    StepState::Done,
                    StepState::Done,
                    StepState::Done,
                    StepState::Running
                ]
            );
        });
    }

    #[test]
    fn nothing_to_find_and_a_video_that_is_not_there_are_refused_at_once() {
        with_home("runner-refuse", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            assert_eq!(
                Problem::of(&runner.submit(find("   ")).unwrap_err()).code,
                Code::BadInput
            );
            let problem = Problem::of(
                &runner
                    .submit(Request::More {
                        video: "youtube-nope".into(),
                    })
                    .unwrap_err(),
            );
            assert_eq!(problem.code, Code::BadInput);
        });
    }

    #[test]
    fn a_blocked_download_ends_the_job_with_the_plain_message() {
        with_home("runner-blocked", || {
            std::env::set_var("CLIPKIT_SIMULATE_DOWNLOAD", "blocked");
            let (seen, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let view = runner
                .submit(find("https://www.youtube.com/watch?v=abc"))
                .unwrap();
            assert_eq!(view.state, JobState::Queued);
            let ended = (0..200).find_map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                seen.lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .find_map(|event| match event {
                        Event::Job { job } if job.state.is_finished() => Some(job.clone()),
                        _ => None,
                    })
            });
            std::env::remove_var("CLIPKIT_SIMULATE_DOWNLOAD");
            let ended = ended.expect("the job ends");
            assert_eq!(ended.state, JobState::Failed);
            assert_eq!(
                ended.problem.as_ref().map(|problem| problem.code),
                Some(Code::Blocked)
            );
            assert_eq!(
                ended.problem.unwrap().message,
                "YouTube blocked this download."
            );
            // It is remembered, and does not come back as work to carry on.
            assert!(Library::open()
                .unwrap()
                .unfinished_jobs()
                .unwrap()
                .is_empty());
        });
    }

    #[test]
    fn a_job_that_was_running_when_the_app_closed_is_back_in_the_line_when_it_opens() {
        with_home("runner-resume", || {
            let library = Library::open().unwrap();
            let id = library
                .add_job(
                    "find",
                    None,
                    &serde_json::to_string(&find("/no/such/video.mp4")).unwrap(),
                )
                .unwrap();
            library.set_job(id, JobState::Running, None, None).unwrap();
            let (seen, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            // It is the current job as soon as the runner starts (or already over: the file is not there, so it fails at once).
            let ended = (0..200).find_map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                runner.job_for("none");
                let after = Library::open().unwrap().job(id).unwrap().unwrap();
                after.state.is_finished().then_some(after)
            });
            let ended = ended.expect("it was run again");
            assert_eq!(
                ended.state,
                JobState::Failed,
                "{:?}",
                seen.lock().unwrap().len()
            );
            assert_eq!(
                ended.problem.map(|problem| problem.code),
                Some(Code::NotFound)
            );
        });
    }

    fn exported(id: &str) -> batch::Exported {
        batch::Exported {
            id: id.into(),
            file: "x.mp4".into(),
            status: batch::Status::Rendered,
            mix_took: Duration::ZERO,
            render_took: Duration::ZERO,
            report: crate::export::check::Report {
                width: 1080,
                height: 1920,
                fps: 25.0,
                frames: 25,
                seconds: 1.0,
                has_audio: true,
                lufs: -14.0,
                peak: -1.0,
                bytes: 1,
                problems: vec![],
            },
            warning: None,
        }
    }

    /// Renders `count` previews of `of` clips, one after another, and says after each whether the results can be opened.
    fn results_ready_after_each(kind: JobKind, of: usize, count: usize) -> Vec<bool> {
        let (_, sink) = collect();
        let runner = Runner::start(sink).unwrap();
        let mut tracker = Tracker::new(
            runner,
            JobView::new(9, kind, None, JobState::Running, now()),
            kind == JobKind::Find,
        );
        (1..=count)
            .map(|number| {
                tracker.on_export(&batch::Event::Starting {
                    number,
                    of,
                    id: "c",
                    file: std::path::Path::new("c.mp4"),
                });
                let before = tracker.view.results_ready;
                tracker.on_export(&batch::Event::Finished(&exported("c")));
                let _ = before;
                tracker.view.results_ready
            })
            .collect()
    }

    #[test]
    fn the_results_open_when_the_best_five_previews_are_made_and_the_rest_follow_in_the_background()
    {
        with_home("runner-early-results", || {
            let ready = results_ready_after_each(JobKind::Find, 24, 6);
            assert_eq!(ready, [false, false, false, false, true, true]);
            // With fewer clips than that, all of them are the best.
            assert_eq!(
                results_ready_after_each(JobKind::Find, 3, 3),
                [false, false, true]
            );
            // A job on clips that are there already has nothing to wait for.
            let view = JobView::new(1, JobKind::Restyle, None, JobState::Queued, now());
            assert!(view.results_ready);
            assert!(!JobView::new(2, JobKind::Find, None, JobState::Queued, now()).results_ready);
        });
    }

    #[test]
    fn a_finished_find_is_ready_and_how_long_it_took_is_kept_with_the_video() {
        with_home("runner-took", || {
            let library = Library::open().unwrap();
            library
                .upsert_video("youtube-took", "https://x", "T", None, (60.0, 1920, 1080))
                .unwrap();
            assert_eq!(
                library.video("youtube-took").unwrap().unwrap().took_secs,
                None
            );
            library.set_took("youtube-took", 754).unwrap();
            assert_eq!(
                library.video("youtube-took").unwrap().unwrap().took_secs,
                Some(754)
            );
            let row = JobRow {
                id: 4,
                kind: "find".into(),
                video_key: Some("youtube-took".into()),
                request: "{}".into(),
                state: JobState::Done,
                problem: None,
                started_at: 1,
                finished_at: Some(2),
            };
            assert!(view_of(&row).results_ready);
        });
    }

    fn made(id: &str) -> batch::Exported {
        batch::Exported {
            id: id.into(),
            file: "x.mp4".into(),
            status: batch::Status::Rendered,
            mix_took: Duration::ZERO,
            render_took: Duration::ZERO,
            report: crate::export::check::Report {
                width: 1080,
                height: 1920,
                fps: 25.0,
                frames: 25,
                seconds: 1.0,
                has_audio: true,
                lufs: -14.0,
                peak: -1.0,
                bytes: 1,
                problems: vec![],
            },
            warning: None,
        }
    }

    /// Feeds a job the events of `clips` clips being rendered and returns the bar after each.
    fn render_clips(tracker: &mut Tracker, clips: usize) -> Vec<f64> {
        let mut bar = Vec::new();
        for number in 1..=clips {
            tracker.on_export(&batch::Event::Starting {
                number,
                of: clips,
                id: "c",
                file: std::path::Path::new("c.mp4"),
            });
            // The next clip starts where the last one's final frame left the bar.
            if number == 1 {
                bar.push(tracker.view.steps[3].fraction.unwrap());
            }
            tracker.on_export(&batch::Event::Mixing);
            for frames in [5, 10, 15, 20, 25] {
                tracker.on_export(&batch::Event::Rendering(crate::export::Progress {
                    frames,
                    of: 25,
                    speed: 2.0,
                }));
                bar.push(tracker.view.steps[3].fraction.unwrap());
            }
            tracker.on_export(&batch::Event::Finished(&made("c")));
        }
        bar
    }

    /// No stretch of the bar is flat while work is reported, and it never goes back.
    fn assert_steady(bar: &[f64], what: &str) {
        assert!(
            bar.windows(2).all(|pair| pair[1] >= pair[0]),
            "{what} went back: {bar:?}"
        );
        assert!(
            bar.windows(2).all(|pair| pair[1] > pair[0]),
            "{what} stood still while work was reported: {bar:?}"
        );
    }

    #[test]
    fn a_show_more_job_moves_the_bar_from_nothing_to_all_through_the_download_the_captions_and_the_renders(
    ) {
        with_home("runner-more-bar", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(9, JobKind::More, Some("k".into()), JobState::Running, now()),
                false,
            );
            let bar = |tracker: &Tracker| tracker.view.steps[3].fraction.unwrap_or(0.0);
            let mut all = vec![bar(&tracker)];
            // The phases before the clips are reused: they say so and the bar stays at its start.
            for number in 1..=5 {
                tracker.on_make(&make::Event::Starting { number });
                tracker.on_make(&make::Event::Finished {
                    number,
                    reused: true,
                    note: String::new(),
                });
            }
            tracker.on_make(&make::Event::Starting { number: 6 });
            // 14 parts come down three at a time; the clips are planned as their parts arrive.
            let mut layouts = make::LayoutProgress::new(5);
            let mut downloading = Vec::new();
            for part in 0..14 {
                for percent in [0.0, 0.25, 0.5, 0.75] {
                    layouts.downloaded((f64::from(part) + percent) / 14.0);
                    tracker.on_make(&make::Event::Progress {
                        number: 6,
                        fraction: layouts.fraction(),
                    });
                    downloading.push(bar(&tracker));
                }
                if part % 3 == 2 && layouts.planned < 5 {
                    layouts.planned += 1;
                    tracker.on_make(&make::Event::Progress {
                        number: 6,
                        fraction: layouts.fraction(),
                    });
                    downloading.push(bar(&tracker));
                }
            }
            assert_steady(&downloading, "the download");
            assert!(
                downloading[0] > 0.0 && *downloading.last().unwrap() < before_export(7, 0.0),
                "{downloading:?}"
            );
            all.extend(downloading);
            tracker.on_make(&make::Event::Finished {
                number: 6,
                reused: false,
                note: String::new(),
            });
            // Captions, one clip at a time.
            tracker.on_make(&make::Event::Starting { number: 7 });
            let mut captions = vec![bar(&tracker)];
            for done in 1..=5 {
                tracker.on_make(&make::Event::Progress {
                    number: 7,
                    fraction: f64::from(done) / 5.0,
                });
                captions.push(bar(&tracker));
            }
            assert_steady(&captions, "the captions");
            all.extend(captions);
            for number in 7..=8 {
                tracker.on_make(&make::Event::Finished {
                    number,
                    reused: false,
                    note: String::new(),
                });
            }
            tracker.on_make(&make::Event::Starting { number: 9 });
            let rendering = render_clips(&mut tracker, 5);
            assert_steady(&rendering, "the renders");
            all.extend(rendering);
            assert!(all.windows(2).all(|pair| pair[1] >= pair[0]), "{all:?}");
            // The last clip's last frame is the end of the bar, and the job's end shows the whole of it.
            assert!(*all.last().unwrap() > 0.95, "{all:?}");
            // No single step of the bar is a jump of more than a tenth: it moves as the work does.
            let widest = all
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .fold(0.0, f64::max);
            assert!(widest < 0.1, "a jump of {widest}: {all:?}");
        });
    }

    #[test]
    fn a_job_that_only_renders_counts_the_download_of_its_clips_and_the_phases_after_it_even_though_the_earlier_steps_are_hidden(
    ) {
        with_home("runner-restyle-bar", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(
                    5,
                    JobKind::Restyle,
                    Some("k".into()),
                    JobState::Running,
                    now(),
                ),
                false,
            );
            tracker.on_make(&make::Event::Starting { number: 6 });
            let at = tracker.view.steps[3].fraction.unwrap();
            tracker.on_make(&make::Event::Progress {
                number: 6,
                fraction: 0.5,
            });
            assert!(tracker.view.steps[3].fraction.unwrap() > at);
            // Progress of an earlier phase (a reused one) does not move the rendering step.
            let before = tracker.view.steps[3].fraction;
            tracker.on_make(&make::Event::Progress {
                number: 2,
                fraction: 0.9,
            });
            assert_eq!(tracker.view.steps[3].fraction, before);
            // A phase that did nothing still leaves the bar at its end, and a late report from a smaller part never goes back.
            tracker.on_make(&make::Event::Finished {
                number: 7,
                reused: true,
                note: String::new(),
            });
            let after_captions = tracker.view.steps[3].fraction.unwrap();
            assert!((after_captions - before_export(7, 1.0)).abs() < 1e-9);
            tracker.on_make(&make::Event::Progress {
                number: 6,
                fraction: 0.6,
            });
            assert_eq!(tracker.view.steps[3].fraction, Some(after_captions));
        });
    }

    #[test]
    fn a_picture_downloaded_before_an_export_takes_its_own_part_of_the_bar_and_the_clips_the_rest()
    {
        with_home("runner-export-fetch", || {
            let (_, sink) = collect();
            let runner = Runner::start(sink).unwrap();
            let mut tracker = Tracker::new(
                runner,
                JobView::new(
                    7,
                    JobKind::Export,
                    Some("k".into()),
                    JobState::Running,
                    now(),
                ),
                false,
            );
            tracker.export_span = (0.0, 1.0);
            tracker.final_size = Some(Size::P2160);
            let mut bar = Vec::new();
            for part in 1..=3 {
                for percent in [0.0, 50.0] {
                    tracker.on_export(&batch::Event::Fetching(intake::Progress {
                        part: Some((part, 3)),
                        percent: Some(percent),
                        ..intake::Progress::step(intake::Step::Download)
                    }));
                    bar.push(tracker.view.steps[3].fraction.unwrap());
                }
            }
            assert_steady(&bar, "the download");
            let downloaded = tracker.view.steps[3].fraction.unwrap();
            assert!(
                downloaded > FETCH_SHARE * 0.8 && downloaded <= FETCH_SHARE,
                "{downloaded}"
            );
            let mut rendering = vec![downloaded];
            rendering.extend(render_clips(&mut tracker, 4));
            assert_steady(&rendering, "the clips");
            assert!(*rendering.last().unwrap() > 0.95, "{rendering:?}");
        });
    }
}
