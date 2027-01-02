//! The job runner: makes the clips of a few videos at once without doing the same kind of work twice at a time, reports how
//! each is going, can stop any of them, and carries on after the app has been closed and opened again.
//!
//! Everything the app does that takes time is a job: finding the clips of a video (all nine phases), giving every clip a new
//! look, showing more clips, setting a gaming video's camera, and exporting the ticked clips. A job is written to the library
//! when it is asked for and again when it ends, so one that was running when the app was closed is run again on the next
//! start, and `make::run` carries on from the step it had got to (everything finished is kept).
//!
//! There are two lines, each worked by its own thread, one job at a time. The *fetch* line gets a video and writes down what is
//! said (the download and the transcript: network and speech, no model); the *make* line does the rest (picking, layouts,
//! rendering, and every job on a video that is already there). A find goes through the fetch line and then joins the make
//! line, so while one video is being made the next is already being fetched, and when the first is done the next goes straight
//! to picking. Two downloads, two transcripts or two renders never run together. The runner knows nothing of windows: it tells
//! whoever started it with [`Event`]s.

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
use crate::machine;
use crate::make;
use crate::paths;
use crate::picks::{self, LengthKind};
use crate::problem::{Code, Problem};
use crate::recipes::EditStyle;
use crate::studio::{self, StyleChoice};
use crate::results::{self, Results};
use crate::slot;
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
    /// The edit style of the clips: "punch", "title_bar" or "dark_one_word". `None`: the person did not choose one, and the clips are a mix of them (a
    /// short clip's and a long clip's own), or have the person's saved style. Ignored when a layout or caption style is chosen. A find saved before this said
    /// "mix" for none, and is read as none.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "chosen_edit_style")]
    pub edit_style: Option<String>,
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
    /// The language spoken, as a two-letter code ("en", "hi" for Hindi and Hinglish). Found from the sound when not given or "auto".
    #[serde(default)]
    pub language: Option<String>,
    /// The full path of a subtitle file (.srt or .vtt) of the person's own, read as the words of the video instead of listening to it.
    #[serde(default)]
    pub subtitles: Option<String>,
    /// A look from Style Studio for the new clips (see `studio`). Ignored when a layout or caption style is chosen. When it is not given
    /// and the person has saved a style of their own, new clips get that one, unless an edit style other than "mix" was asked for.
    #[serde(default)]
    pub studio: Option<StyleChoice>,
}

impl FindOptions {
    /// The look from Style Studio the new clips get: the one asked for, else (when nothing about the look was chosen here) the person's
    /// own saved style. `None` leaves the clips to the edit style, as they always were.
    fn studio_look(&self, home: &std::path::Path) -> Option<StyleChoice> {
        if self.layout.as_deref().is_some_and(|layout| layout != adjust::AUTO) || self.style.is_some() {
            return None;
        }
        self.studio.clone().or_else(|| {
            let untouched = self.edit_style.is_none() && self.content_type == "podcast";
            untouched.then(|| studio::my_style(home)).flatten()
        })
    }

    /// The language to hear the video in as a lower-case code, or `None` to find it from the sound ("auto", empty or not given).
    fn spoken_language(&self) -> Option<String> {
        self.language
            .as_deref()
            .map(|language| language.trim().to_lowercase())
            .filter(|language| !language.is_empty() && language != "auto")
    }
}

fn auto() -> String {
    "auto".into()
}

fn both() -> String {
    "both".into()
}

/// Reads the edit style asked for, with the "mix" that finds saved before there was an absent value wrote for "not chosen" as none.
fn chosen_edit_style<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.filter(|style| style != "mix"))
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
    /// Set while the job waits for its turn in a line (a find that has been fetched waits for the make line with its first two
    /// steps done).
    pub waiting: Option<Waiting>,
    /// Cloud only: set while the job is next to be rendered but every slot of the machine is taken (see `slot`); it is working again once this is gone.
    pub slot_wait: Option<SlotWait>,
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
            waiting: None,
            slot_wait: None,
        }
    }
}

/// Where a job that waits for a free slot of the machine (Clipkit Cloud) stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlotWait {
    /// 1 is next to get a slot.
    pub position: usize,
}

/// Where a job that is waiting for its turn stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waiting {
    /// Counting the job being worked on as 1st: the first to wait is 2nd.
    pub place: usize,
    /// The job just ahead: its title, or its link while the title is not known.
    pub behind: String,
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
    /// A phase (`make::PHASES`, counting from 1) of a job began or ended: for the stats, which time and measure it.
    Phase { job_id: i64, number: usize, running: bool },
}

type Sink = Arc<dyn Fn(Event) + Send + Sync>;

/// The three lines a find goes through, each worked by its own threads. A job on a video that is already there (a new look, more
/// clips, the camera, an export) joins the last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The download and the transcript: network and speech, no model.
    Fetch,
    /// Picking the clips with the thinking model (Claude): a cloud wait, limited so that the person's usage is not burned fast.
    Pick,
    /// Everything after: the clips, layouts, captions, sounds and renders. The heavy work on this Mac.
    Make,
}

/// At most this many videos pick their clips at once.
const PICKS_AT_ONCE: usize = 2;
/// A line that cannot take a job (full, or the setting changed) looks again this often.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

impl Stage {
    const ALL: [Stage; 3] = [Stage::Fetch, Stage::Pick, Stage::Make];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Fetch => "fetch",
            Stage::Pick => "pick",
            Stage::Make => "make",
        }
    }

    /// How many jobs the line works on at once. The make line follows the "Videos made at the same time" setting.
    fn capacity(self) -> usize {
        match self {
            Stage::Fetch => 1,
            Stage::Pick => PICKS_AT_ONCE,
            Stage::Make => machine::videos_at_once(),
        }
    }

    /// The line a find joins when this one is done with it.
    fn next(self) -> Option<Stage> {
        match self {
            Stage::Fetch => Some(Stage::Pick),
            Stage::Pick => Some(Stage::Make),
            Stage::Make => None,
        }
    }

    /// How many of the four steps a find has finished when it leaves this line.
    fn steps_done(self) -> usize {
        match self {
            Stage::Fetch => 2,
            Stage::Pick => 3,
            Stage::Make => 4,
        }
    }

    /// The last phase of `make::PHASES` (counting from 1) this line runs for a find; none for the last line.
    fn stops_after(self) -> Option<usize> {
        match self {
            Stage::Fetch => Some(2),
            Stage::Pick => Some(4),
            Stage::Make => None,
        }
    }
}

/// One line: the jobs waiting, and the ones being worked on.
#[derive(Default)]
struct Lane {
    queue: VecDeque<i64>,
    running: Vec<(i64, Cancel)>,
}

#[derive(Default)]
struct State {
    lanes: [Lane; 3],
    /// Every job that has not ended, in any line.
    requests: HashMap<i64, Request>,
    views: HashMap<i64, JobView>,
    /// How long a find has been worked on in the lines it has left, for the time its whole making took.
    worked: HashMap<i64, Duration>,
    /// Whether picking really asked the model (the clips are then made afresh), for a find that has left the pick line.
    picked_now: HashMap<i64, bool>,
    /// The videos whose files are being removed or freed (key and link or file), so that no job starts on one meanwhile.
    removing: Vec<(String, String)>,
}

impl State {
    fn lane(&mut self, stage: Stage) -> &mut Lane {
        &mut self.lanes[stage as usize]
    }
}

/// What the tests run in place of the real work of a job: see [`Runner::start_with`].
#[cfg(test)]
type Fake = Arc<dyn Fn(i64, &Request, Stage, &Cancel) -> Result<()> + Send + Sync>;

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    sink: Sink,
    #[cfg(test)]
    fake: Option<Fake>,
}

/// A handle on the runner. Clones share it.
#[derive(Clone)]
pub struct Runner(Arc<Shared>);

/// Whether `key` (whose link or file is `origin`, when the library knows it) has a job that has not ended, or is being removed.
fn busy_with(state: &State, library: &Library, key: &str, origin: Option<&str>) -> bool {
    state.removing.iter().any(|(removing, _)| removing == key)
        || state.requests.values().any(|had| {
            had.video() == Some(key)
                || origin.is_some_and(|origin| source_of(had, library).as_deref() == Some(origin))
        })
}

fn bad(message: impl Into<String>, fix: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).fix(fix).into()
}

impl Runner {
    /// Starts the runner and puts back in the line every job that was waiting or running when the app was last closed.
    pub fn start(sink: impl Fn(Event) + Send + Sync + 'static) -> Result<Self> {
        Self::start_shared(Arc::new(sink), #[cfg(test)] None)
    }

    /// Starts a runner whose jobs run `fake` instead of the real work (the tests of the lines).
    #[cfg(test)]
    fn start_with(sink: impl Fn(Event) + Send + Sync + 'static, fake: Fake) -> Result<Self> {
        Self::start_shared(Arc::new(sink), Some(fake))
    }

    fn start_shared(sink: Sink, #[cfg(test)] fake: Option<Fake>) -> Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            sink,
            #[cfg(test)]
            fake,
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
                        .map(|video| video.title)
                        .or_else(|| placeholder_title(&request));
                    // A find starts again from the first line: the phases it had finished are found done there, in no time.
                    runner.enqueue(row.id, request, view);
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
        runner.refresh_line();
        // A thread for every place in a line; a line with fewer places for the moment leaves the others waiting.
        for stage in Stage::ALL {
            let places = match stage {
                Stage::Fetch => 1,
                Stage::Pick => PICKS_AT_ONCE,
                Stage::Make => machine::MOST_AT_ONCE,
            };
            for place in 1..=places {
                let worker = runner.clone();
                std::thread::Builder::new()
                    .name(format!("job-{}-{place}", stage.name()))
                    .spawn(move || worker.work(stage))?;
            }
        }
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

    /// Puts a job at the end of its first line: a find starts by being fetched, every other job is made.
    fn enqueue(&self, id: i64, request: Request, view: JobView) {
        let mut state = self.lock();
        let stage = match request {
            Request::Find(_) => Stage::Fetch,
            _ => Stage::Make,
        };
        state.lane(stage).queue.push_back(id);
        state.views.insert(id, view);
        state.requests.insert(id, request);
    }

    /// Asks for a job. It runs when its turn comes in each line it goes through; the view says where it stands.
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
            .map(|video| video.title)
            .or_else(|| placeholder_title(&request));
        // Clipkit Cloud: what the job is expected to cost is set aside first; an account that cannot cover it does not start one.
        if let Err(problem) = crate::credits::hold(id, &request) {
            let _ = library.set_job(id, JobState::Failed, None, Some(&problem));
            return Err(problem.into());
        }
        tracing::info!(id, video, request = request.for_log(), "job queued");
        self.enqueue(id, request.clone(), view);
        self.0.wake.notify_all();
        self.refresh_line();
        let view = self.lock().views.get(&id).cloned().expect("just added");
        self.send(Event::Job { job: view.clone() });
        // A link that has to wait shows its title as soon as the site says it, not only once its turn comes.
        if let (Request::Find(options), Some(_)) = (&request, &view.waiting) {
            self.peek_title(id, options.input.trim().to_string());
        }
        Ok(view)
    }

    /// Looks up a waiting link's title in the background and puts it on the job's view, unless the job has found it by itself.
    fn peek_title(&self, id: i64, input: String) {
        if !input.contains("://") {
            return;
        }
        let runner = self.clone();
        let _ = std::thread::Builder::new()
            .name("peek-title".into())
            .spawn(move || {
                let Some(title) = intake::peek_title(&input) else {
                    return;
                };
                let view = {
                    let mut state = runner.lock();
                    state.views.get_mut(&id).and_then(|view| {
                        (view.title.as_deref() == Some(input.as_str()) && !view.state.is_finished())
                            .then(|| {
                                view.title = Some(title);
                                view.clone()
                            })
                    })
                };
                if let Some(view) = view {
                    runner.send(Event::Job { job: view });
                    runner.refresh_line();
                }
            });
    }

    /// Works out where every waiting job stands in its line, and tells the window about those that moved. A job waits when every
    /// place in its line is taken: it starts when the job `capacity` places ahead of it is done.
    fn refresh_line(&self) {
        let capacity = Stage::ALL.map(Stage::capacity);
        let changed: Vec<JobView> = {
            let mut state = self.lock();
            let mut waiting: HashMap<i64, Waiting> = HashMap::new();
            for stage in Stage::ALL {
                let lane = &state.lanes[stage as usize];
                let ahead: Vec<i64> = lane
                    .running
                    .iter()
                    .map(|(id, _)| *id)
                    .chain(lane.queue.iter().copied())
                    .collect();
                for index in capacity[stage as usize]..ahead.len() {
                    let behind = state
                        .views
                        .get(&ahead[index - capacity[stage as usize]])
                        .and_then(|view| view.title.clone())
                        .unwrap_or_else(|| "another video".into());
                    waiting.insert(
                        ahead[index],
                        Waiting {
                            place: index + 1,
                            behind,
                        },
                    );
                }
            }
            let queued: Vec<i64> = state
                .lanes
                .iter()
                .flat_map(|lane| lane.queue.iter().copied())
                .collect();
            let mut changed = Vec::new();
            for id in queued {
                let now = waiting.remove(&id);
                if let Some(view) = state.views.get_mut(&id) {
                    if view.waiting != now {
                        view.waiting = now;
                        changed.push(view.clone());
                    }
                }
            }
            changed
        };
        for job in changed {
            self.send(Event::Job { job });
        }
    }

    /// Refuses what cannot be done before it takes a place in the line. Two jobs never work on one video together: a video that
    /// is being fetched, picked or made is refused (whatever the job) until that is over.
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
        let asked = source_of(request, library);
        let being_removed = state.removing.iter().any(|(key, origin)| {
            request.video() == Some(key.as_str()) || asked.as_deref() == Some(origin.as_str())
        });
        if being_removed {
            return Err(bad(
                "That video is being deleted.",
                "Wait a moment, then try again.",
            ));
        }
        for had in state.requests.values() {
            let same_key = matches!((had.video(), request.video()), (Some(had), Some(asked)) if had == asked);
            let same_source = asked.is_some() && source_of(had, library) == asked;
            if same_key || same_source {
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

    /// Whether a job is waiting for or working on the video (in any line), or its files are being removed.
    pub fn is_busy_with(&self, key: &str) -> bool {
        let Ok(library) = Library::open() else {
            return true; // when it cannot be told, leave the video alone
        };
        let origin = library.video(key).ok().flatten().map(|video| video.origin);
        busy_with(&self.lock(), &library, key, origin.as_deref())
    }

    /// Does `work` on a video's files with no job working on it and none allowed to start: a video that is waiting in a line or
    /// being worked on is refused (stop it first).
    fn alone_with<T>(&self, key: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let library = Library::open()?;
        let origin = library.video(key)?.map(|video| video.origin);
        {
            // Checked and marked under one hold of the lock, so that a job cannot slip in between.
            let mut state = self.lock();
            if busy_with(&state, &library, key, origin.as_deref()) {
                return Err(crate::storage::still_working().into());
            }
            state
                .removing
                .push((key.to_string(), origin.unwrap_or_default()));
        }
        let done = work();
        self.lock().removing.retain(|(removing, _)| removing != key);
        done
    }

    /// Deletes a video: its folder, its clips and its place in the library. Finished clips in the export folder stay. Refused
    /// while the video is in a line (see [`Runner::cancel`]).
    pub fn delete_video(&self, key: &str) -> Result<crate::storage::Freed> {
        tracing::info!(video = key, "delete video asked for");
        self.alone_with(key, || crate::storage::delete_video(key))
    }

    /// Frees the big downloaded picture and the temporary pieces of a video and keeps its clips and previews. Refused while the
    /// video is in a line.
    pub fn free_up_video(&self, key: &str) -> Result<crate::storage::Freed> {
        tracing::info!(video = key, "free up video asked for");
        self.alone_with(key, || crate::storage::free_up(key))
    }

    /// Deletes every video that was last worked on more than `days` days ago, except any that is in a line (those are counted
    /// as skipped, not an error).
    pub fn delete_videos_older_than(&self, days: u32) -> Result<crate::storage::Freed> {
        let old = crate::storage::older_than(days, now())?;
        self.delete_each(old.into_iter().map(|video| video.key))
    }

    fn delete_each(&self, keys: impl IntoIterator<Item = String>) -> Result<crate::storage::Freed> {
        let mut all = crate::storage::Freed::default();
        for key in keys {
            match self.delete_video(&key) {
                Ok(freed) => all.add(freed),
                Err(error) if Problem::of(&error).code == Code::Busy => all.skipped += 1,
                Err(error) => return Err(error),
            }
        }
        Ok(all)
    }

    /// Stops a job, in whichever line it is: one waiting is taken out of the line, one being worked on is stopped at the next
    /// safe moment.
    pub fn cancel(&self, id: i64) -> bool {
        tracing::info!(id, "job stop asked for");
        let waiting = {
            let mut state = self.lock();
            if let Some((_, cancel)) = state
                .lanes
                .iter()
                .flat_map(|lane| lane.running.iter())
                .find(|(running, _)| *running == id)
            {
                cancel.cancel();
                return true;
            }
            let removed = state.lanes.iter_mut().any(|lane| {
                let before = lane.queue.len();
                lane.queue.retain(|queued| *queued != id);
                lane.queue.len() != before
            });
            removed.then(|| state.requests.get(&id).cloned()).flatten()
        };
        let Some(request) = waiting else {
            return false;
        };
        self.finish(
            id,
            &request,
            Err(Problem::cancelled().into()),
            None,
            Instant::now(),
        );
        self.refresh_line();
        true
    }

    fn finish_view(&self, id: i64, change: impl FnOnce(&mut JobView)) {
        let view = {
            let mut state = self.lock();
            let Some(view) = state.views.get_mut(&id) else {
                return;
            };
            change(view);
            view.waiting = None;
            view.finished_at = Some(now());
            view.clone()
        };
        self.send(Event::Job { job: view });
    }

    /// The job being worked on now (the last line first), or else the next waiting in a line.
    pub fn current(&self) -> Option<JobView> {
        let state = self.lock();
        let id = [Stage::Make, Stage::Pick, Stage::Fetch]
            .iter()
            .find_map(|stage| state.lanes[*stage as usize].running.first().map(|(id, _)| *id))
            .or_else(|| {
                [Stage::Make, Stage::Pick, Stage::Fetch]
                    .iter()
                    .find_map(|stage| state.lanes[*stage as usize].queue.front().copied())
            })?;
        state.views.get(&id).cloned()
    }

    /// Every job that has not ended (being worked on or waiting), oldest first.
    pub fn line(&self) -> Vec<JobView> {
        let state = self.lock();
        let mut views: Vec<JobView> = state
            .views
            .values()
            .filter(|view| !view.state.is_finished())
            .cloned()
            .collect();
        views.sort_by_key(|view| view.id);
        views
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

    /// One place in one line: takes the next job when the line has a place free, works on it, and looks again. A find leaves the
    /// fetch and pick lines for the next one; every other job ends in the make line.
    fn work(&self, stage: Stage) {
        loop {
            let capacity = stage.capacity();
            let taken = {
                let mut state = self.lock();
                let lane = state.lane(stage);
                let id = if lane.running.len() < capacity {
                    lane.queue.pop_front()
                } else {
                    None
                };
                match id {
                    Some(id) => {
                        let cancel = Cancel::default();
                        state.lane(stage).running.push((id, cancel.clone()));
                        Some((id, state.requests.get(&id).cloned(), cancel))
                    }
                    None => {
                        drop(
                            self.0
                                .wake
                                .wait_timeout(state, LOOK_AGAIN)
                                .unwrap_or_else(|poisoned| poisoned.into_inner()),
                        );
                        None
                    }
                }
            };
            let Some((id, request, cancel)) = taken else {
                continue;
            };
            self.refresh_line();
            if let Some(request) = request {
                self.run_job(id, &request, &cancel, stage);
            }
            self.lock()
                .lane(stage)
                .running
                .retain(|(running, _)| *running != id);
            // A place is free: the jobs waiting for it, here and in the line behind, move up.
            self.0.wake.notify_all();
            self.refresh_line();
        }
    }

    /// Runs a job in a line. A find runs only the phases of that line and goes on to the next line when they are done.
    fn run_job(&self, id: i64, request: &Request, cancel: &Cancel, stage: Stage) {
        // Every line logged while the job runs carries its number, and its video once that is known.
        let _span = tracing::info_span!(
            "job",
            id,
            kind = request.kind().name(),
            video = request.video()
        )
        .entered();
        let earlier = self.lock().worked.get(&id).copied().unwrap_or_default();
        let began = Instant::now()
            .checked_sub(earlier)
            .unwrap_or_else(Instant::now);
        tracing::info!(request = request.for_log(), line = stage.name(), "job started");
        // What the job uses from here on is charged to it, and an account that runs dry stops it (see `credits`).
        let _credits = crate::credits::enter(id);
        crate::credits::register(id, cancel);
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
            view.waiting = None;
            view.clone()
        };
        let find = request.kind() == JobKind::Find;
        let mut tracker = Tracker::new(self.clone(), view, find);
        if find && stage != Stage::Fetch {
            // The steps the earlier lines did are done and stay as they are.
            tracker.resume_at(match stage {
                Stage::Pick => 2,
                _ => 3,
            });
        }
        tracker.send(true);
        // Cloud: the heavy line takes a slot of the machine first, and gives it back however the job ends (it is given back when dropped).
        let _slot = if stage == Stage::Make {
            match self.take_slot(id, cancel, &mut tracker) {
                Ok(slot) => slot,
                Err(error) => return self.finish(id, request, Err(error), Some(tracker), began),
            }
        } else {
            None
        };
        #[cfg(test)]
        let result = match &self.0.fake {
            Some(fake) => fake(id, request, stage, cancel),
            None => self.execute(request, cancel, &mut tracker, stage),
        };
        #[cfg(not(test))]
        let result = self.execute(request, cancel, &mut tracker, stage);
        let result = match result {
            Ok(()) if cancel.is_cancelled() => Err(Problem::cancelled().into()),
            other => other,
        };
        if find && result.is_ok() && stage.next().is_some() {
            if let Err(tracker) = self.hand_on(id, tracker, cancel, began, stage) {
                self.finish(
                    id,
                    request,
                    Err(Problem::cancelled().into()),
                    Some(tracker),
                    began,
                );
            }
            return;
        }
        self.finish(id, request, result, Some(tracker), began);
    }

    /// With a gateway (`CLIPKIT_GATEWAY_URL`), waits for a free slot and shows the place in line meanwhile. No gateway: no slot, no waiting.
    fn take_slot(&self, id: i64, cancel: &Cancel, tracker: &mut Tracker) -> Result<Option<slot::Slot>> {
        let Some(gateway) = slot::from_env() else { return Ok(None) };
        let slot = gateway.take(id, cancel, slot::ASK_AGAIN, &mut |position| {
            let now = Some(SlotWait { position });
            if tracker.view.slot_wait != now {
                tracker.view.slot_wait = now;
                tracker.send(true);
            }
        })?;
        if tracker.view.slot_wait.take().is_some() {
            tracker.send(true);
        }
        Ok(Some(slot))
    }

    /// A find is done with a line: it takes its place at the end of the next one. Gives the tracker back when the job was stopped
    /// just now and must end instead.
    fn hand_on(
        &self,
        id: i64,
        mut tracker: Tracker,
        cancel: &Cancel,
        began: Instant,
        from: Stage,
    ) -> std::result::Result<(), Tracker> {
        tracker.done_before(from.steps_done());
        tracker.send(true);
        let next = from.next().expect("a line follows");
        {
            let mut state = self.lock();
            if cancel.is_cancelled() {
                return Err(tracker);
            }
            // In one go, so that a stop asked for now finds the job in a line or being worked on.
            state.lane(from).running.retain(|(running, _)| *running != id);
            state.worked.insert(id, began.elapsed());
            if let Some(now) = tracker.picked_now.take() {
                state.picked_now.insert(id, now);
            }
            state.lane(next).queue.push_back(id);
        }
        tracing::info!(line = next.name(), "done here; waiting for the next line");
        self.0.wake.notify_all();
        self.refresh_line();
        Ok(())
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
            .or_else(|| {
                self.lock()
                    .views
                    .get(&id)
                    .and_then(|view| view.video_key.clone())
            })
            .or_else(|| request.video().map(str::to_string));
        let problem = result.err().map(|error| Problem::of(&error));
        // A job stopped because the account ran out of credits says so, and keeps what was finished like any other that ends early.
        let problem = match problem {
            Some(stopped) if stopped.code == Code::Cancelled => Some(crate::credits::stopped(id).unwrap_or(stopped)),
            other => other,
        };
        crate::credits::end(id);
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
        {
            let mut state = self.lock();
            state.requests.remove(&id);
            state.worked.remove(&id);
            state.picked_now.remove(&id);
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
        // With object storage: the video's files go to the bucket and the big sources leave the disk (the screen already has its answer).
        if let Some(key) = &key {
            crate::objects::after_job(key);
        }
    }

    fn execute(
        &self,
        request: &Request,
        cancel: &Cancel,
        tracker: &mut Tracker,
        stage: Stage,
    ) -> Result<()> {
        let home = paths::home();
        // With object storage (Clipkit Cloud) the video's files may be in the bucket only: bring back what the job reads.
        crate::objects::before_job(request.video())?;
        if let Request::Find(options) = request {
            if !crate::mode::is_link(&options.input) {
                crate::objects::ensure_path(&options.input)?;
            }
        }
        match request {
            Request::Find(options) => self.find(options, cancel, tracker, stage),
            Request::Restyle { video, change } => {
                let folder = results::folder_of(video);
                let kind = Library::open()?
                    .video(video)?
                    .and_then(|found| found.content_type)
                    .unwrap_or_else(|| "podcast".into());
                let layout = adjust::restyle(&folder, &home, change, &kind)?;
                let look = Look {
                    layout,
                    sounds_on: change.sounds_on,
                    sounds_volume: change.sounds_volume,
                    ..Look::default()
                };
                let only: Vec<String> = change.clip.iter().cloned().collect();
                self.remake(video, &look, &only, true, cancel, tracker)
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
                self.remake(video, &look, &chosen, false, cancel, tracker)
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
                    true,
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

    /// Finds the clips of a video: the phases of one line (all of them in the last), from the link to the previews.
    fn find(
        &self,
        options: &FindOptions,
        cancel: &Cancel,
        tracker: &mut Tracker,
        stage: Stage,
    ) -> Result<()> {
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
        if let Some(style) = &options.edit_style {
            EditStyle::parse(style)?;
        }
        if let Some(choice) = &options.studio {
            choice.check(&options.content_type)?;
        }
        // The look is settled once and kept with the find, so that "Show more clips" later gives the same look even if the saved style changed.
        let resolved;
        let options = match options.studio_look(&paths::home()) {
            Some(look) if options.studio.is_none() => {
                resolved = FindOptions { studio: Some(look), ..options.clone() };
                &resolved
            }
            _ => options,
        };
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
        // The last line takes the saved picks as they are (the pick line made them), and is the one that touches the clips: the
        // earlier lines only write what the video itself needs.
        let part = Part {
            stop_after: stage.stops_after(),
            picked: (stage == Stage::Make)
                .then(|| self.lock().picked_now.remove(&tracker.view.id).unwrap_or(false)),
        };
        if stage == Stage::Make {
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
        }
        self.run_make(
            &options.input,
            if stage == Stage::Make {
                picks::Options::default()
            } else {
                pick
            },
            (stage != Stage::Make).then_some(options.content_type.as_str()),
            &Look::of(options),
            &[],
            None,
            part,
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
        saved_only: bool,
        cancel: &Cancel,
        tracker: &mut Tracker,
    ) -> Result<()> {
        let video = Library::open()?.video(key)?.ok_or_else(|| {
            bad(
                "That video is not in the library.",
                "Go back to Home and find clips again.",
            )
        })?;
        // The saved picks are found again as they are: nothing is asked for, so nothing is picked again. A look is put on the clip files as they are
        // (their words, titles and captions are in them), whatever kind the picks were saved in.
        self.run_make(
            &video.origin,
            picks::Options::default(),
            video.content_type.as_deref().filter(|_| saved_only),
            look,
            only,
            saved_only.then_some(key),
            Part::default(),
            cancel,
            tracker,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_make(
        &self,
        input: &str,
        pick: picks::Options,
        content_type: Option<&str>,
        look: &Look,
        only: &[String],
        saved_only: Option<&str>,
        part: Part,
        cancel: &Cancel,
        tracker: &mut Tracker,
    ) -> Result<()> {
        let options = make::Options {
            saved_only,
            stop_after: part.stop_after,
            picked: part.picked,
            pick,
            content_type,
            layout: look.layout.as_deref(),
            style: look.style.as_deref(),
            edit_style: look.edit_style,
            studio: look.studio.as_ref(),
            keep_style: true,
            sounds_on: look.sounds_on,
            sounds_volume: look.sounds_volume,
            swears: look.swears,
            cleanup: look.cleanup,
            language: look.language.as_deref(),
            subtitles: look.subtitles.as_deref().map(std::path::Path::new),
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
            picture_only: false,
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

/// Which of the phases a run covers: where it stops, and whether the picks are already made (see `make::Options`).
#[derive(Default)]
struct Part {
    stop_after: Option<usize>,
    picked: Option<bool>,
}

/// What a request is about, as a link or a full path: a find's own, and the origin of the video of every other job.
fn source_of(request: &Request, library: &Library) -> Option<String> {
    match request {
        Request::Find(options) => Some(match intake::parse_source(&options.input) {
            Ok(intake::Source::Link(url)) => url,
            Ok(intake::Source::File(path)) => path.display().to_string(),
            Err(_) => options.input.trim().to_string(),
        }),
        other => other
            .video()
            .and_then(|key| library.video(key).ok().flatten())
            .map(|video| video.origin),
    }
}

/// What a find is called until its title is known: the link, or the file's name.
fn placeholder_title(request: &Request) -> Option<String> {
    let Request::Find(options) = request else {
        return None;
    };
    let input = options.input.trim();
    if input.contains("://") {
        return Some(input.to_string());
    }
    Some(
        std::path::Path::new(input)
            .file_stem()
            .map_or_else(|| input.to_string(), |stem| stem.to_string_lossy().into_owned()),
    )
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
        &before.spoken_language(),
        &before.subtitles,
    ) != (
        &now.instruction,
        &now.length,
        &now.lengths,
        &now.count,
        &now.from,
        &now.to,
        &now.content_type,
        &now.spoken_language(),
        &now.subtitles,
    )
}

/// How the clips are made and look, apart from which are picked.
#[derive(Default)]
struct Look {
    layout: Option<String>,
    style: Option<String>,
    edit_style: EditStyle,
    /// A look from Style Studio for the clips made now; its layout is `layout`.
    studio: Option<StyleChoice>,
    sounds_on: Option<bool>,
    sounds_volume: Option<f64>,
    swears: Option<SwearMode>,
    cleanup: Cleanup,
    /// The language to hear the video in; found from the sound when `None`.
    language: Option<String>,
    /// The person's own subtitle file, taken as the words of the video.
    subtitles: Option<String>,
}

impl Look {
    fn of(options: &FindOptions) -> Self {
        // Checked when the find was asked for, so a choice that cannot be built here is simply left out.
        let studio = options.studio.clone().filter(|_| options.layout.is_none() && options.style.is_none());
        let studio_layout = studio.as_ref().and_then(|choice| choice.layout(&options.content_type));
        Self {
            studio,
            layout: studio_layout.or_else(|| {
                options
                    .layout
                    .clone()
                    .filter(|layout| layout != adjust::AUTO)
            }),
            style: options.style.clone(),
            edit_style: options.edit_style.as_deref().and_then(|style| EditStyle::parse(style).ok()).unwrap_or_default(),
            sounds_on: Some(options.sounds_on),
            sounds_volume: Some(options.sounds_volume),
            swears: Some(options.swears),
            cleanup: options.cleanup,
            language: options.spoken_language(),
            subtitles: options.subtitles.clone().filter(|file| !file.trim().is_empty()),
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
    find: bool,
    /// The steps before this one are not drawn: a find shows all four in the fetch line, and carries on from where the earlier lines
    /// left it in the later ones; the other jobs start with the first three done.
    quiet_steps: usize,
    /// Set once picking has ended: whether it asked the model (the clips are then made afresh).
    picked_now: Option<bool>,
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
            find,
            quiet_steps: if find { 0 } else { 3 },
            picked_now: None,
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

    /// A find carries on from step `at`: the ones before it were done by an earlier line and are not drawn again.
    fn resume_at(&mut self, at: usize) {
        self.quiet_steps = at;
        self.begin_step(at);
    }

    /// Marks the steps before `at` done, and leaves the rest as they are.
    fn done_before(&mut self, at: usize) {
        for step in self.view.steps.iter_mut().take(at) {
            step.state = StepState::Done;
            step.fraction = Some(1.0);
            step.minutes_left = None;
            step.note = None;
        }
        self.view.note = None;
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
                self.runner.send(Event::Phase {
                    job_id: self.view.id,
                    number: *number,
                    running: true,
                });
                let at = step_of(*number);
                if at >= self.quiet_steps {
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
                } else if step_of(*number) >= self.quiet_steps {
                    if *number == 2 && self.cloud_speech {
                        self.cloud_transcript_progress(*fraction);
                    } else {
                        self.set_fraction(*fraction);
                    }
                }
                self.send(false);
            }
            make::Event::Working(note) => {
                // A new line is something that changed, and is shown at once: a step that then says nothing for minutes (a chat replay coming
                // down) would otherwise go on showing the line before it.
                let new = self.running().is_some_and(|(_, step)| step.note.as_deref() != Some(note.as_str()));
                self.note(note.clone());
                self.send(new);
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
                    if self.find {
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
                // Only the fetch line writes it down, and it is shown once.
                if let (Some(key), true) = (self.view.video_key.clone(), self.find && self.quiet_steps <= 1) {
                    send_transcript(&self.runner, &key, transcript);
                }
            }
            make::Event::Picked { content_type } => {
                if let (Some(key), Ok(library)) = (&self.view.video_key, Library::open()) {
                    let _ = library.set_content_type(key, content_type);
                }
            }
            make::Event::Finished { number, reused, .. } => {
                self.runner.send(Event::Phase {
                    job_id: self.view.id,
                    number: *number,
                    running: false,
                });
                if *number == 4 {
                    self.picked_now = Some(!reused);
                }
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
                            let clip = crate::clips::load(&folder.join(crate::clips::CLIPS_FOLDER).join(format!("{}.json", done.id))).ok();
                            let poster = results::make_poster(&folder, &done.id, &done.file, clip.as_ref()).ok();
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

/// The step (counting from 0) that phase `number` (from 1) of `make::PHASES` belongs to.
fn step_of(number: usize) -> usize {
    match number {
        1 => 0,
        2 => 1,
        3 | 4 => 2,
        _ => 3,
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
            edit_style: None,
            from: None,
            to: None,
            instruction: None,
            layout: None,
            style: None,
            cleanup: Cleanup::Auto,
            sounds_on: false,
            sounds_volume: 1.0,
            swears: SwearMode::Show,
            language: None,
            studio: None,
            subtitles: None,
        })
    }

    #[test]
    fn the_persons_own_subtitles_make_new_picks_and_a_find_from_before_has_none() {
        let Request::Find(options) = find("/v/talk.mp4") else { unreachable!() };
        assert_eq!(Look::of(&options).subtitles, None);
        let with = FindOptions { subtitles: Some("/s/talk.srt".into()), ..options.clone() };
        assert_eq!(Look::of(&with).subtitles.as_deref(), Some("/s/talk.srt"));
        // A blank path is no subtitles. Words from a file are not the words that were heard, so the picks are made again; the same file is the same picks.
        assert_eq!(Look::of(&FindOptions { subtitles: Some("  ".into()), ..options.clone() }).subtitles, None);
        assert!(picks_differ(&options, &with));
        assert!(!picks_differ(&with, &FindOptions { sounds_on: true, ..with.clone() }));
        let mut old = serde_json::to_value(&options).unwrap();
        old.as_object_mut().unwrap().remove("subtitles");
        assert_eq!(serde_json::from_value::<FindOptions>(old).unwrap().subtitles, None);
    }

    #[test]
    fn the_language_is_found_from_the_sound_unless_one_is_chosen_and_a_new_one_makes_new_picks() {
        let Request::Find(options) = find("https://youtu.be/a") else { unreachable!() };
        assert_eq!(Look::of(&options).language, None);
        for said in [Some("auto"), Some(" Auto "), Some("")] {
            let asked = FindOptions { language: said.map(String::from), ..options.clone() };
            assert_eq!(Look::of(&asked).language, None, "{said:?}");
            assert!(!picks_differ(&options, &asked), "{said:?}");
        }
        let hindi = FindOptions { language: Some(" HI ".into()), ..options.clone() };
        assert_eq!(Look::of(&hindi).language.as_deref(), Some("hi"));
        // The transcript is made again in another language, so the picks and clips of the last time do not stand.
        assert!(picks_differ(&options, &hindi));
        assert!(!picks_differ(&hindi, &FindOptions { language: Some("hi".into()), sounds_on: true, ..hindi.clone() }));
        // A find saved before there was a language is read as Auto.
        let mut old = serde_json::to_value(&options).unwrap();
        old.as_object_mut().unwrap().remove("language");
        assert_eq!(serde_json::from_value::<FindOptions>(old).unwrap().language, None);
    }

    #[test]
    fn new_clips_get_the_studio_look_asked_for_else_the_saved_style_and_never_over_a_layout_or_style_the_person_chose() {
        let home = crate::process::scratch("runner-studio-home");
        let Request::Find(options) = find("https://youtu.be/a") else { unreachable!() };
        // Nobody has opened the studio: the clips are as they always were.
        assert_eq!(options.studio_look(&home), None);
        let mut mine = StyleChoice::default();
        mine.set("look", "warm");
        studio::save_my_style(&home, &mine).unwrap();
        assert_eq!(options.studio_look(&home), Some(mine.clone()));
        let own = |patch: fn(&mut FindOptions)| {
            let mut changed = options.clone();
            patch(&mut changed);
            changed
        };
        // A layout or caption style chosen on the Home screen, an edit style other than the usual, or another kind of video, leaves the saved style out.
        assert_eq!(own(|o| o.layout = Some("speaker_focus".into())).studio_look(&home), None);
        assert_eq!(own(|o| o.style = Some("glow".into())).studio_look(&home), None);
        assert_eq!(own(|o| o.edit_style = Some("punch".into())).studio_look(&home), None);
        assert_eq!(own(|o| o.content_type = "gaming".into()).studio_look(&home), None);
        // "Automatic" is not a choice of layout.
        assert_eq!(own(|o| o.layout = Some(adjust::AUTO.into())).studio_look(&home), Some(mine));
        // A look asked for with this find wins over the saved one, and its layout is the one the clips are planned with.
        let mut asked = StyleChoice::default();
        asked.set("frame", "solo");
        let find = own(|o| o.studio = Some(StyleChoice::default()));
        assert_eq!(find.studio_look(&home), Some(StyleChoice::default()));
        let look = Look::of(&FindOptions { studio: Some(asked), ..find.clone() });
        assert_eq!(look.layout.as_deref(), Some("speaker_focus"));
        assert!(look.studio.is_some());
        assert_eq!(Look::of(&options).layout, None);
        // A find saved before there was an absent edit style said "mix" for it: it is read as not chosen, and a style that was chosen is kept.
        let mut saved = serde_json::to_value(&options).unwrap();
        assert!(!saved.as_object().unwrap().contains_key("edit_style"), "none is not written");
        for (written, expected) in [(serde_json::json!("mix"), None), (serde_json::json!(null), None), (serde_json::json!("punch"), Some("punch"))] {
            saved["edit_style"] = written;
            assert_eq!(serde_json::from_value::<FindOptions>(saved.clone()).unwrap().edit_style.as_deref(), expected);
        }
        saved.as_object_mut().unwrap().remove("edit_style");
        assert_eq!(serde_json::from_value::<FindOptions>(saved).unwrap().edit_style, None);
        // A find saved before the studio is read as having no look.
        let mut old = serde_json::to_value(&options).unwrap();
        old.as_object_mut().unwrap().remove("studio");
        assert_eq!(serde_json::from_value::<FindOptions>(old).unwrap().studio, None);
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
            // What `submit` says of the job is not looked at: on a busy machine it may have run, and failed, by then.
            runner
                .submit(find("https://www.youtube.com/watch?v=abc"))
                .unwrap();
            let mut over = None;
            wait_until("the job to end", || {
                over = seen.lock().unwrap().iter().rev().find_map(|event| match event {
                    Event::Job { job } if job.state.is_finished() => Some(job.clone()),
                    _ => None,
                });
                over.is_some()
            });
            std::env::remove_var("CLIPKIT_SIMULATE_DOWNLOAD");
            let ended = over.expect("the job ends");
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
            let mut ended = None;
            wait_until("it to be run again", || {
                runner.job_for("none");
                ended = Some(Library::open().unwrap().job(id).unwrap().unwrap()).filter(|after| after.state.is_finished());
                ended.is_some()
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

    // ---- The lines: fetch (1), pick (2) and make (the setting), with a fake in place of the work.

    use crate::machine::VideosAtOnce;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Condvar;

    fn at_once(setting: VideosAtOnce) {
        crate::settings::save(&crate::settings::Settings {
            videos_at_once: setting,
            ..Default::default()
        })
        .unwrap();
    }

    /// Stands in for the work and holds each job in its line until the test lets it go, so that what runs together is for the
    /// test to say and not for the clock.
    #[derive(Default)]
    struct Gate {
        seen: Mutex<Seen>,
        moved: Condvar,
    }

    #[derive(Default)]
    struct Seen {
        /// The jobs in a line now, and every time one came into a line, in order.
        inside: Vec<(i64, Stage)>,
        came: Vec<(i64, Stage)>,
        /// The most that were in each line at once.
        most: [usize; 3],
        let_go: Vec<(i64, Stage)>,
        open: bool,
    }

    impl Gate {
        fn work(&self, id: i64, stage: Stage, cancel: &Cancel) -> Result<()> {
            let mut seen = self.seen.lock().unwrap();
            seen.inside.push((id, stage));
            seen.came.push((id, stage));
            let here = seen.inside.iter().filter(|job| job.1 == stage).count();
            seen.most[stage as usize] = seen.most[stage as usize].max(here);
            while !seen.open && !seen.let_go.contains(&(id, stage)) {
                cancel.check()?;
                // Woken when a job is let go; the timeout is only to hear of a cancel.
                seen = self.moved.wait_timeout(seen, Duration::from_millis(5)).unwrap().0;
            }
            seen.inside.retain(|job| *job != (id, stage));
            Ok(())
        }

        fn let_go(&self, id: i64, stage: Stage) {
            self.seen.lock().unwrap().let_go.push((id, stage));
            self.moved.notify_all();
        }

        /// Lets every job through from here on.
        fn open(&self) {
            self.seen.lock().unwrap().open = true;
            self.moved.notify_all();
        }

        fn wait_inside(&self, id: i64, stage: Stage) {
            wait_until(&format!("job {id} to be in the {} line", stage.name()), || self.seen.lock().unwrap().inside.contains(&(id, stage)));
        }

        fn wait_full(&self, stage: Stage, jobs: usize) {
            wait_until(&format!("{jobs} in the {} line", stage.name()), || self.seen.lock().unwrap().inside.iter().filter(|job| job.1 == stage).count() >= jobs);
        }

        fn came(&self) -> Vec<(i64, Stage)> {
            self.seen.lock().unwrap().came.clone()
        }

        fn most(&self, stage: Stage) -> usize {
            self.seen.lock().unwrap().most[stage as usize]
        }
    }

    /// A runner whose work is held at a [`Gate`].
    fn gated() -> (Runner, Arc<Gate>) {
        let (_, sink) = collect();
        let gate: Arc<Gate> = Arc::default();
        let held = gate.clone();
        let runner = Runner::start_with(sink, Arc::new(move |id, _, stage, cancel| held.work(id, stage, cancel))).unwrap();
        (runner, gate)
    }

    /// Waits for `done`. The limit is only so that a broken test ends: a busy machine must not reach it.
    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(300), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ended(runner: &Runner, id: i64) -> bool {
        runner.job(id).is_some_and(|view| view.state.is_finished())
    }

    /// Whether the job has picked its clips and waits for the make line.
    fn waits_to_make(runner: &Runner, id: i64) -> bool {
        runner.job(id).is_some_and(|view| view.steps[2].state == StepState::Done && view.waiting.is_some())
    }

    #[test]
    fn the_next_video_is_fetched_and_picked_while_the_one_before_is_made_and_goes_straight_on_when_it_is_done() {
        with_home("runner-overlap", || {
            at_once(VideosAtOnce::One);
            let (runner, gate) = gated();
            let first = runner.submit(find("https://a.example/1")).unwrap().id;
            let second = runner.submit(find("https://a.example/2")).unwrap().id;
            gate.let_go(first, Stage::Fetch);
            gate.let_go(first, Stage::Pick);
            gate.wait_inside(first, Stage::Make);
            // The second is fetched and picked while the first is being made, and then waits: one is made at a time.
            gate.let_go(second, Stage::Fetch);
            gate.let_go(second, Stage::Pick);
            wait_until("the second to wait for the make line", || waits_to_make(&runner, second));
            assert!(!gate.came().contains(&(second, Stage::Make)));
            // Its making begins when the first one's ends, with nothing else to set it off.
            gate.let_go(first, Stage::Make);
            gate.wait_inside(second, Stage::Make);
            gate.let_go(second, Stage::Make);
            wait_until("both to end", || ended(&runner, first) && ended(&runner, second));
            for id in [first, second] {
                assert_eq!(runner.job(id).unwrap().state, JobState::Done);
            }
            assert_eq!(gate.most(Stage::Make), 1);
        });
    }

    #[test]
    fn at_most_one_fetch_two_picks_and_the_chosen_number_of_makes_run_together() {
        with_home("runner-caps", || {
            at_once(VideosAtOnce::Two);
            let (runner, gate) = gated();
            let ids: Vec<i64> = (1..=5)
                .map(|n| runner.submit(find(&format!("https://a.example/{n}"))).unwrap().id)
                .collect();
            for &id in &ids {
                gate.wait_inside(id, Stage::Fetch);
                gate.let_go(id, Stage::Fetch);
            }
            gate.wait_full(Stage::Pick, 2);
            // The first two go on to be made, and the next two are picked meanwhile.
            for &id in &ids[..2] {
                gate.let_go(id, Stage::Pick);
            }
            gate.wait_full(Stage::Make, 2);
            gate.wait_full(Stage::Pick, 2);
            for &id in &ids[2..4] {
                gate.let_go(id, Stage::Pick);
            }
            wait_until("two to wait for the make line", || ids[2..4].iter().all(|&id| waits_to_make(&runner, id)));
            gate.open();
            wait_until("all to end", || ids.iter().all(|id| ended(&runner, *id)));
            assert_eq!(gate.most(Stage::Fetch), 1);
            assert_eq!(gate.most(Stage::Pick), 2);
            assert_eq!(gate.most(Stage::Make), 2, "two at once was chosen");
        });
        with_home("runner-caps-one", || {
            at_once(VideosAtOnce::One);
            let (runner, gate) = gated();
            let ids: Vec<i64> = (1..=3)
                .map(|n| runner.submit(find(&format!("https://a.example/{n}"))).unwrap().id)
                .collect();
            for &id in &ids {
                gate.let_go(id, Stage::Fetch);
                gate.let_go(id, Stage::Pick);
            }
            gate.wait_full(Stage::Make, 1);
            wait_until("the others to wait for the make line", || ids.iter().filter(|&&id| waits_to_make(&runner, id)).count() == 2);
            gate.open();
            wait_until("all to end", || ids.iter().all(|id| ended(&runner, *id)));
            assert_eq!(gate.most(Stage::Make), 1);
        });
    }

    /// A video in the library with a work folder holding a file, for the tests of deleting.
    fn stored_video(key: &str) -> PathBuf {
        let folder = paths::videos_dir().join(key);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("transcript.json"), "{}").unwrap();
        let library = Library::open().unwrap();
        library
            .upsert_video(key, &format!("https://a.example/{key}"), key, None, (60.0, 1920, 1080))
            .unwrap();
        library.upsert_clip(key, "c1", "A clip", 8.0, None, true).unwrap();
        folder
    }

    #[test]
    fn a_video_in_a_line_is_not_deleted_or_freed_until_it_is_stopped_and_one_being_deleted_takes_no_new_job() {
        with_home("runner-delete", || {
            let gate = Arc::new(AtomicBool::new(false));
            let held = gate.clone();
            let (_, sink) = collect();
            let runner = Runner::start_with(
                sink,
                Arc::new(move |_, _, _, cancel| {
                    while !held.load(Ordering::Relaxed) {
                        cancel.check()?;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                }),
            )
            .unwrap();
            let busy_folder = stored_video("youtube-busy");
            let idle_folder = stored_video("youtube-idle");
            let job = runner
                .submit(Request::More { video: "youtube-busy".into() })
                .unwrap();
            wait_until("the job to run", || {
                runner.job(job.id).is_some_and(|view| view.state == JobState::Running)
            });
            assert!(runner.is_busy_with("youtube-busy"));
            assert!(!runner.is_busy_with("youtube-idle"));
            // A find of the same link counts as the same video.
            let by_link = Library::open().unwrap().video("youtube-busy").unwrap().unwrap().origin;
            assert!(runner.submit(find(&by_link)).is_err());

            for result in [runner.delete_video("youtube-busy"), runner.free_up_video("youtube-busy").map(|_| Default::default())] {
                let problem = Problem::of(&result.unwrap_err());
                assert_eq!(problem.code, Code::Busy);
                assert!(problem.fix.as_deref().unwrap().contains("Cancel"));
            }
            assert!(busy_folder.join("transcript.json").is_file());
            assert!(Library::open().unwrap().video("youtube-busy").unwrap().is_some());
            assert_eq!(Library::open().unwrap().clips("youtube-busy").unwrap().len(), 1);
            // Another video is deleted while this one runs; deleting one by one counts the one it left alone.
            let freed = runner
                .delete_each(["youtube-busy".to_string(), "youtube-idle".to_string()])
                .unwrap();
            assert_eq!((freed.videos, freed.skipped), (1, 1));
            assert!(!idle_folder.exists());
            assert!(Library::open().unwrap().video("youtube-idle").unwrap().is_none());

            // Stopped, it can go.
            assert!(runner.cancel(job.id));
            wait_until("the job to stop", || ended(&runner, job.id));
            assert!(!runner.is_busy_with("youtube-busy"));
            // While its files are being removed no job may start on it.
            runner.lock().removing.push(("youtube-busy".into(), by_link.clone()));
            assert!(runner.is_busy_with("youtube-busy"));
            for request in [Request::More { video: "youtube-busy".into() }, find(&by_link)] {
                let refused = runner.submit(request).unwrap_err();
                assert!(Problem::of(&refused).message.contains("being deleted"));
            }
            runner.lock().removing.clear();
            runner.delete_video("youtube-busy").unwrap();
            assert!(!busy_folder.exists());
            assert!(Library::open().unwrap().video("youtube-busy").unwrap().is_none());
            // Nothing is left marked as being removed.
            assert!(runner.lock().removing.is_empty());
        });
    }

    #[test]
    fn a_job_that_waits_says_where_in_line_and_behind_which_video_and_moves_up_when_one_is_taken_out() {
        with_home("runner-waiting", || {
            at_once(VideosAtOnce::One);
            let gate = Arc::new(AtomicBool::new(false));
            let held = gate.clone();
            let (seen, sink) = collect();
            let runner = Runner::start_with(
                sink,
                Arc::new(move |_, _, _, cancel| {
                    while !held.load(Ordering::Relaxed) {
                        cancel.check()?;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                }),
            )
            .unwrap();
            let a = runner.submit(find("https://a.example/1")).unwrap();
            wait_until("the first to be fetched", || {
                runner.job(a.id).is_some_and(|view| view.state == JobState::Running)
            });
            let b = runner.submit(find("https://a.example/2")).unwrap();
            let c = runner.submit(find("https://a.example/3")).unwrap();
            assert_eq!(b.state, JobState::Queued);
            // The title is the link until it is known, and the job says whom it waits behind.
            assert_eq!(b.title.as_deref(), Some("https://a.example/2"));
            assert_eq!(
                b.waiting,
                Some(Waiting { place: 2, behind: "https://a.example/1".into() })
            );
            assert_eq!(
                runner.job(c.id).unwrap().waiting,
                Some(Waiting { place: 3, behind: "https://a.example/2".into() })
            );
            assert_eq!(runner.line().iter().map(|view| view.id).collect::<Vec<_>>(), [a.id, b.id, c.id]);
            // Taking the one in the middle out of the line moves the last one up, and says so.
            assert!(runner.cancel(b.id));
            assert_eq!(runner.job(b.id).unwrap().state, JobState::Cancelled);
            assert_eq!(
                runner.job(c.id).unwrap().waiting,
                Some(Waiting { place: 2, behind: "https://a.example/1".into() })
            );
            assert!(seen.lock().unwrap().iter().any(|event| matches!(event,
                Event::Job { job } if job.id == c.id && job.waiting.as_ref().is_some_and(|w| w.place == 2))));
            assert!(!runner.cancel(b.id), "it is out of the line already");
            gate.store(true, Ordering::Relaxed);
            wait_until("the rest to end", || ended(&runner, a.id) && ended(&runner, c.id));
            assert_eq!(runner.job(c.id).unwrap().state, JobState::Done);
            assert_eq!(runner.job(c.id).unwrap().waiting, None);
            assert!(runner.line().is_empty());
        });
    }

    #[test]
    fn a_video_that_waits_between_lines_shows_its_finished_steps_and_where_it_is_in_line() {
        with_home("runner-between", || {
            at_once(VideosAtOnce::One);
            let gate = Arc::new(AtomicBool::new(false));
            let held = gate.clone();
            let (_, sink) = collect();
            let runner = Runner::start_with(
                sink,
                Arc::new(move |_, _, stage, cancel| {
                    // Only the make line is held.
                    while stage == Stage::Make && !held.load(Ordering::Relaxed) {
                        cancel.check()?;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                }),
            )
            .unwrap();
            let a = runner.submit(find("https://a.example/1")).unwrap();
            let b = runner.submit(find("https://a.example/2")).unwrap();
            // Two videos pick at once, so whichever is picked first takes the make line and the other waits for it: it is not always
            // the one asked for first.
            wait_until("one of them to wait for the make line", || waits_to_make(&runner, a.id) || waits_to_make(&runner, b.id));
            let (waiter, holder) = if waits_to_make(&runner, a.id) { (a.id, b.id) } else { (b.id, a.id) };
            let waiting = runner.job(waiter).unwrap();
            assert_eq!(waiting.state, JobState::Running, "it has begun: only its last steps wait");
            let states: Vec<StepState> = waiting.steps.iter().map(|step| step.state).collect();
            assert_eq!(states, [StepState::Done, StepState::Done, StepState::Done, StepState::Waiting]);
            assert_eq!(waiting.waiting.map(|w| w.place), Some(2));
            // It can be taken out of the line there, with its steps done.
            assert!(runner.cancel(waiter));
            assert_eq!(runner.job(waiter).unwrap().state, JobState::Cancelled);
            assert_eq!(Library::open().unwrap().job(waiter).unwrap().unwrap().state, JobState::Cancelled);
            gate.store(true, Ordering::Relaxed);
            wait_until("the other to end", || ended(&runner, holder));
            assert_eq!(runner.job(holder).unwrap().state, JobState::Done);
        });
    }

    #[test]
    fn with_a_gateway_the_make_line_waits_for_a_slot_says_its_place_and_gives_the_slot_back() {
        with_home("runner-slot", || {
            at_once(VideosAtOnce::One);
            let gateway = crate::slot::tests::fake(|_, asks| if asks == 1 { (202, r#"{"granted":false,"position":2}"#) } else { (200, r#"{"granted":true}"#) });
            std::env::set_var("CLIPKIT_GATEWAY_URL", &gateway.address);
            let (seen, sink) = collect();
            let made = Arc::new(Mutex::new(Vec::new()));
            let log = made.clone();
            let runner = Runner::start_with(
                sink,
                Arc::new(move |id, _, stage, _| {
                    log.lock().unwrap().push((id, stage));
                    Ok(())
                }),
            )
            .unwrap();
            let job = runner.submit(find("https://a.example/1")).unwrap();
            wait_until("it to end", || ended(&runner, job.id));
            assert_eq!(runner.job(job.id).unwrap().state, JobState::Done);
            let events = seen.lock().unwrap();
            let waits: Vec<Option<usize>> = events
                .iter()
                .filter_map(|event| match event {
                    Event::Job { job } => Some(job.slot_wait.as_ref().map(|wait| wait.position)),
                    _ => None,
                })
                .collect();
            let first = waits.iter().position(|wait| *wait == Some(2)).expect("the place in line was shown");
            assert!(waits[first..].iter().any(Option::is_none), "and it went away when the slot came");
            assert_eq!(runner.job(job.id).unwrap().slot_wait, None);
            // Only the make line asks: one slot, given back once. It is given back just after the job says it ended, so that is waited for.
            let given_back = || gateway.seen.lock().unwrap().iter().any(|call| call.starts_with("/internal/slot/release"));
            wait_until("the slot to be given back", given_back);
            let asked = gateway.seen.lock().unwrap().clone();
            assert_eq!(asked.iter().filter(|call| call.starts_with("/internal/slot/release")).count(), 1, "{asked:?}");
            assert!(asked.iter().all(|call| call.contains(&format!("\"job_id\":{}", job.id))));
            std::env::remove_var("CLIPKIT_GATEWAY_URL");
        });
    }

    #[test]
    fn with_credits_a_job_is_held_charged_and_stopped_with_its_finished_work_when_the_account_runs_out() {
        with_home("runner-credits", || {
            at_once(VideosAtOnce::One);
            // The gateway holds and releases, and refuses the second charge.
            let gateway = crate::slot::tests::fake(|path, _| match path {
                "/internal/slot" => (200, r#"{"granted":true}"#),
                "/internal/credits/charge" => (402, r#"{"code":"out_of_credits","balance":-2,"needed":30}"#),
                _ => (200, "{}"),
            });
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_GATEWAY_URL", &gateway.address);
            let (_, sink) = collect();
            let runner = Runner::start_with(
                sink,
                Arc::new(|_, _, stage, cancel| {
                    // One AI request in the make line, then on to the next step, which the stop interrupts.
                    if stage == Stage::Make {
                        crate::credits::charge("ai", 0.05, serde_json::json!({}));
                        cancel.check()?;
                    }
                    Ok(())
                }),
            )
            .unwrap();
            let job = runner.submit(find("https://a.example/1")).unwrap();
            wait_until("it to end", || ended(&runner, job.id));
            let ended = runner.job(job.id).unwrap();
            assert_eq!(ended.state, JobState::Failed);
            assert_eq!(ended.problem.as_ref().map(|problem| problem.code), Some(Code::OutOfCredits));
            let asked = gateway.seen.lock().unwrap().clone();
            let id = format!("\"job_id\":{}", job.id);
            assert!(asked.iter().any(|call| call.starts_with("/internal/credits/hold") && call.contains(&id)), "{asked:?}");
            assert!(asked.iter().any(|call| call.starts_with("/internal/credits/charge") && call.contains("\"job_id\":\"")), "{asked:?}");
            assert_eq!(asked.iter().filter(|call| call.starts_with("/internal/credits/release") && call.contains(&id)).count(), 1, "{asked:?}");

            // An account that cannot hold the estimate does not start a job at all.
            let refusing = crate::slot::tests::fake(|_, _| (402, r#"{"code":"out_of_credits","balance":0,"needed":9}"#));
            std::env::set_var("CLIPKIT_GATEWAY_URL", &refusing.address);
            let refused = runner.submit(find("https://a.example/2")).unwrap_err();
            assert_eq!(Problem::of(&refused).code, Code::OutOfCredits);
            assert!(runner.line().is_empty());
            std::env::remove_var("CLIPKIT_MODE");
            std::env::remove_var("CLIPKIT_GATEWAY_URL");
        });
    }

    #[test]
    fn a_job_can_be_stopped_in_each_line() {
        for held_line in [Stage::Fetch, Stage::Pick, Stage::Make] {
            with_home(&format!("runner-stop-{}", held_line.name()), || {
                at_once(VideosAtOnce::One);
                let (_, sink) = collect();
                let inside = Arc::new(AtomicBool::new(false));
                let entered = inside.clone();
                let runner = Runner::start_with(
                    sink,
                    Arc::new(move |_, _, stage, cancel| {
                        // The line under test never lets go until it is stopped.
                        if stage == held_line {
                            loop {
                                entered.store(true, Ordering::Relaxed);
                                cancel.check()?;
                                std::thread::sleep(Duration::from_millis(5));
                            }
                        }
                        Ok(())
                    }),
                )
                .unwrap();
                let job = runner.submit(find("https://a.example/1")).unwrap();
                wait_until("it to be in the line", || inside.load(Ordering::Relaxed));
                assert!(runner.cancel(job.id), "stopped in the {} line", held_line.name());
                wait_until("it to end", || ended(&runner, job.id));
                let view = runner.job(job.id).unwrap();
                assert_eq!(view.state, JobState::Cancelled, "{}", held_line.name());
                assert_eq!(view.problem.map(|p| p.code), Some(Code::Cancelled));
                assert!(runner.line().is_empty());
                // And a new job is taken after it: nothing is left stuck.
                let again = runner.submit(find("https://a.example/1")).unwrap();
                assert!(runner.cancel(again.id) || ended(&runner, again.id));
            });
        }
    }

    #[test]
    fn after_a_restart_every_job_that_was_not_finished_goes_through_the_lines_again_in_order() {
        with_home("runner-restart", || {
            at_once(VideosAtOnce::One);
            let library = Library::open().unwrap();
            let add = |request: &Request, state: JobState| {
                let id = library
                    .add_job(request.kind().name(), request.video(), &serde_json::to_string(request).unwrap())
                    .unwrap();
                library.set_job(id, state, None, None).unwrap();
                id
            };
            // One was being made when the app closed, one was waiting, one was already done, and a new look was asked for.
            library.upsert_video("youtube-r", "https://a.example/r", "R", None, (60.0, 1920, 1080)).unwrap();
            let making = add(&find("https://a.example/1"), JobState::Running);
            let waiting = add(&find("https://a.example/2"), JobState::Queued);
            let done = add(&find("https://a.example/3"), JobState::Done);
            let restyle = add(
                &Request::Restyle { video: "youtube-r".into(), change: Restyle::default() },
                JobState::Queued,
            );
            drop(library);
            // Starting the runner is the restart: it takes the jobs up again.
            let (runner, gate) = gated();
            // The first find is let through ahead of the second, so that their order in the make line is not left to which picks
            // faster.
            gate.let_go(making, Stage::Fetch);
            gate.let_go(waiting, Stage::Fetch);
            gate.let_go(restyle, Stage::Make);
            gate.let_go(making, Stage::Pick);
            gate.wait_inside(making, Stage::Make);
            gate.open();
            wait_until("all to end", || [making, waiting, restyle].iter().all(|id| ended(&runner, *id)));
            for id in [making, waiting, restyle] {
                let view = runner.job(id).unwrap();
                assert_eq!(view.state, JobState::Done, "{id}: {:?}", view.problem);
                assert_eq!(Library::open().unwrap().job(id).unwrap().unwrap().state, JobState::Done);
            }
            assert_eq!(Library::open().unwrap().job(done).unwrap().unwrap().state, JobState::Done);
            // The finds went through the fetch line, then picking, then making, in the order they were asked for; the new look only made.
            let came = gate.came();
            let at = |job: (i64, Stage)| came.iter().position(|had| *had == job).expect("the job came into that line");
            assert!(at((making, Stage::Fetch)) < at((waiting, Stage::Fetch)));
            assert!(at((making, Stage::Make)) < at((waiting, Stage::Make)));
            assert!(came.iter().all(|entry| entry.0 != restyle || entry.1 == Stage::Make));
            assert!(came.iter().all(|entry| entry.0 != done));
            assert!(Library::open().unwrap().unfinished_jobs().unwrap().is_empty());
        });
    }

    #[test]
    fn two_jobs_never_work_on_one_video_whatever_the_line_they_are_in() {
        with_home("runner-same-video", || {
            at_once(VideosAtOnce::One);
            let gate = Arc::new(AtomicBool::new(false));
            let held = gate.clone();
            let (_, sink) = collect();
            let runner = Runner::start_with(
                sink,
                Arc::new(move |_, _, _, cancel| {
                    while !held.load(Ordering::Relaxed) {
                        cancel.check()?;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                }),
            )
            .unwrap();
            Library::open()
                .unwrap()
                .upsert_video("youtube-same", "https://a.example/same", "Same", None, (60.0, 1920, 1080))
                .unwrap();
            let first = runner.submit(find("https://a.example/same")).unwrap();
            let refused = |result: Result<JobView>| Problem::of(&result.unwrap_err()).code == Code::BadInput;
            // The same link again, and a job on the video that the link is.
            assert!(refused(runner.submit(find(" https://a.example/same "))));
            assert!(refused(runner.submit(Request::More { video: "youtube-same".into() })));
            assert!(runner.cancel(first.id));
            wait_until("it to end", || ended(&runner, first.id));
            // Once it is over the video can be worked on again; and then the link is refused while that runs.
            let more = runner.submit(Request::More { video: "youtube-same".into() }).unwrap();
            assert!(refused(runner.submit(find("https://a.example/same"))));
            assert!(refused(runner.submit(Request::More { video: "youtube-same".into() })));
            gate.store(true, Ordering::Relaxed);
            wait_until("it to end", || ended(&runner, more.id));
        });
    }

    /// A real run of the lines on a clone of a home that has the tools and the speech model, with short local video files:
    /// `QUEUE_HOME=<home> QUEUE_FILES="a.mp4,b.mp4,c.mp4" QUEUE_MODE=run|crash|resume cargo test -p clipkit-engine --lib
    /// real_lines -- --ignored --nocapture --test-threads=1`. It prints when each job entered each step.
    #[test]
    #[ignore = "a real run: needs QUEUE_HOME and QUEUE_FILES, makes real calls to the thinking model"]
    fn real_lines() {
        let home = std::env::var("QUEUE_HOME").expect("QUEUE_HOME");
        let files: Vec<String> = std::env::var("QUEUE_FILES")
            .expect("QUEUE_FILES")
            .split(',')
            .map(str::to_string)
            .collect();
        let mode = std::env::var("QUEUE_MODE").unwrap_or_else(|_| "run".into());
        std::env::set_var("CLIPKIT_HOME", &home);
        let began = Instant::now();
        let last: Arc<Mutex<HashMap<i64, String>>> = Arc::default();
        let log: Arc<Mutex<Vec<(i64, f64, String)>>> = Arc::default();
        let (seen, remember) = (last.clone(), log.clone());
        let runner = Runner::start(move |event| {
            let Event::Job { job } = event else { return };
            let step = job
                .steps
                .iter()
                .find(|step| step.state == StepState::Running)
                .map_or("-", |step| step.label);
            let said = match (&job.waiting, job.state) {
                (Some(w), _) => format!("waiting, {} in line behind \"{}\", steps done: {}", w.place, w.behind.rsplit('/').next().unwrap_or(""), job.steps.iter().filter(|s| s.state == StepState::Done).count()),
                (None, state) => format!("{} {step}", state.name()),
            };
            if seen.lock().unwrap().insert(job.id, said.clone()) != Some(said.clone()) {
                let at = began.elapsed().as_secs_f64();
                println!("[{at:7.1}s] job {} ({}): {said}", job.id, job.title.as_deref().unwrap_or("?").rsplit('/').next().unwrap_or("?"));
                remember.lock().unwrap().push((job.id, at, said));
            }
        })
        .unwrap();
        println!("mode {mode}: {} job(s) taken up again from the last run", runner.line().len());
        let mut ids = Vec::new();
        if mode != "resume" {
            for file in &files {
                let mut request = find(file);
                if let Request::Find(options) = &mut request {
                    options.count = "3".into();
                }
                ids.push(runner.submit(request).unwrap().id);
            }
        } else {
            ids = runner.line().iter().map(|view| view.id).collect();
        }
        if mode == "crash" {
            // Close the app (without any goodbye) once the first video is being made and the next has been fetched.
            wait_until_long("the first to be rendering and the second to wait", || {
                let log = log.lock().unwrap();
                log.iter().any(|(id, _, said)| *id == ids[0] && said.contains("Rendering"))
                    && log.iter().any(|(id, _, said)| *id == ids[1] && said.starts_with("waiting") && said.contains("steps done: 3"))
            });
            println!("[{:7.1}s] the app is closed here, with jobs in every state", began.elapsed().as_secs_f64());
            std::process::exit(0);
        }
        if mode == "run" && ids.len() > 2 {
            // The third is still waiting: take it out of the line.
            wait_until_long("the third to wait", || runner.job(ids[2]).is_some_and(|view| view.waiting.is_some()));
            println!("[{:7.1}s] taking job {} out of the line: {}", began.elapsed().as_secs_f64(), ids[2], runner.cancel(ids[2]));
        }
        wait_until_long("all to end", || ids.iter().all(|id| ended(&runner, *id)));
        for id in &ids {
            let view = runner.job(*id).unwrap();
            println!("job {id}: {:?}, {} clips ready, problem {:?}", view.state, view.clips_done, view.problem.map(|p| p.message));
        }
    }

    fn wait_until_long(what: &str, mut done: impl FnMut() -> bool) {
        for _ in 0..(60 * 40) {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        panic!("timed out waiting for {what}");
    }
}
