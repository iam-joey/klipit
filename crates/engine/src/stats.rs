//! A local log of how long things take and how many there were, for testers to paste into a message.
//!
//! One line is kept for each finished job (`stats.jsonl` in the home folder, never sent anywhere): what kind of job, how
//! it ended, the video's length, how long each step took, how many clips, how many were exported and how big, and which
//! speech source and thinking model were used. **Never** a video's name or link, a clip's title or any transcript text:
//! [`Record`] has no field that could hold one. "Copy my stats" turns the log into plain text ([`report`]).
//!
//! The [`Collector`] watches the runner's events (the app passes every event to [`Collector::observe`]), so the runner
//! itself knows nothing of this.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::library::{now, JobState, Library};
use crate::paths;
use crate::process;
use crate::results;
use crate::runner::{Event, JobKind, JobView, StepState};
use crate::settings;
use crate::speech;

const FILE: &str = "stats.jsonl";
/// The log keeps this many jobs; older ones are dropped when it grows past it.
const KEEP: usize = 500;
/// The report lists this many of the latest jobs one by one.
const LIST: usize = 25;

/// How long each of the four steps took, in seconds. A step that did not run in the job is `None`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StepSeconds {
    pub download: Option<f64>,
    pub transcript: Option<f64>,
    pub picking: Option<f64>,
    pub rendering: Option<f64>,
}

/// One finished job. Numbers and the names of the app's own choices only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// When it ended, in seconds since 1970.
    pub at: i64,
    pub app: String,
    /// `find`, `restyle`, `more`, `camera` or `export`.
    pub job: String,
    /// `done`, `failed` or `cancelled`.
    pub outcome: String,
    /// The kind of problem when it failed (a code such as `blocked`), never its message.
    pub problem: Option<String>,
    pub content_type: Option<String>,
    pub video_seconds: Option<f64>,
    pub steps: StepSeconds,
    pub total_seconds: f64,
    pub clips: Option<usize>,
    pub exports: Option<usize>,
    pub export_bytes: Option<u64>,
    /// The speech source that made the transcript, such as `whisper-turbo-compressed` or `deepgram`.
    pub speech: Option<String>,
    /// The thinking model as chosen in Settings: `claude/sonnet`, `codex`, or `auto`.
    pub thinking: Option<String>,
}

fn file() -> PathBuf {
    paths::home().join(FILE)
}

/// Adds one line to the log, dropping the oldest lines past [`KEEP`].
pub fn append(record: &Record) -> anyhow::Result<()> {
    std::fs::create_dir_all(paths::home())?;
    let line = serde_json::to_string(record)?;
    writeln!(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file())?,
        "{line}"
    )?;
    // A line is never under 100 bytes, so a file smaller than KEEP of them cannot hold more than KEEP lines: no need to read it.
    if std::fs::metadata(file())?.len() > (KEEP * 100) as u64 {
        trim()?;
    }
    Ok(())
}

fn trim() -> anyhow::Result<()> {
    let lines = std::fs::read_to_string(file())?;
    let count = lines.lines().count();
    if count > KEEP {
        let kept: Vec<&str> = lines.lines().skip(count - KEEP).collect();
        paths::write_atomic(&file(), &(kept.join("\n") + "\n"))?;
    }
    Ok(())
}

/// Every record in the log, oldest first. Lines that cannot be read are skipped.
pub fn records() -> Vec<Record> {
    std::fs::read_to_string(file())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Empties the log.
pub fn clear() -> anyhow::Result<()> {
    match std::fs::remove_file(file()) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// How long each step of one job has been seen running.
#[derive(Default)]
struct Timing {
    began: [Option<Instant>; 4],
    seconds: [Option<f64>; 4],
}

impl Timing {
    /// Takes in how the job stands now. A step counts from when it is first seen running to when it is seen done (or the job ends).
    fn update(&mut self, job: &JobView, at: Instant) {
        let ended = job.state.is_finished();
        for (index, step) in job.steps.iter().enumerate().take(4) {
            match (step.state, self.began[index]) {
                (StepState::Running, None) if !ended => self.began[index] = Some(at),
                (state, Some(began)) if ended || state == StepState::Done => {
                    *self.seconds[index].get_or_insert(0.0) +=
                        at.duration_since(began).as_secs_f64();
                    self.began[index] = None;
                }
                _ => {}
            }
        }
    }

    fn steps(&self) -> StepSeconds {
        StepSeconds {
            download: self.seconds[0],
            transcript: self.seconds[1],
            picking: self.seconds[2],
            rendering: self.seconds[3],
        }
    }
}

/// The one field of a saved transcript the log wants (reading the rest, every word, is not needed).
#[derive(Deserialize)]
struct SavedModel {
    model: String,
}

struct Running {
    timing: Timing,
    began: Instant,
}

/// Watches the runner's events and writes a [`Record`] when a job ends.
pub struct Collector {
    app: String,
    jobs: Mutex<HashMap<i64, Running>>,
}

impl Collector {
    pub fn new(app_version: &str) -> Self {
        Self {
            app: app_version.to_string(),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    /// Takes in one of the runner's events. Never fails: a log that cannot be written must not trouble the app.
    pub fn observe(&self, event: &Event) {
        let Event::Job { job } = event else { return };
        let at = Instant::now();
        let finished = {
            let mut jobs = self
                .jobs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let running = jobs.entry(job.id).or_insert_with(|| Running {
                timing: Timing::default(),
                began: at,
            });
            running.timing.update(job, at);
            if job.state.is_finished() {
                jobs.remove(&job.id)
            } else {
                None
            }
        };
        if let Some(running) = finished {
            let record = self.record(job, &running.timing, running.began.elapsed().as_secs_f64());
            let _ = append(&record);
        }
    }

    fn record(&self, job: &JobView, timing: &Timing, total_seconds: f64) -> Record {
        let kind = match job.kind {
            JobKind::Find => "find",
            JobKind::Restyle => "restyle",
            JobKind::More => "more",
            JobKind::Camera => "camera",
            JobKind::Export => "export",
        };
        let chosen = settings::load();
        let provider = chosen
            .thinking_model
            .clone()
            .unwrap_or_else(|| "auto".into());
        let thinking = match chosen
            .thinking_models
            .get(&provider)
            .filter(|model| !model.is_empty())
        {
            Some(model) => format!("{provider}/{model}"),
            None => provider,
        };
        let mut record = Record {
            at: now(),
            app: self.app.clone(),
            job: kind.into(),
            outcome: job.state.name().into(),
            problem: job
                .problem
                .as_ref()
                .and_then(|problem| serde_json::to_value(problem.code).ok())
                .and_then(|code| code.as_str().map(str::to_string)),
            steps: timing.steps(),
            total_seconds,
            thinking: Some(thinking),
            ..Record::default()
        };
        let Some(key) = job.video_key.as_deref() else {
            return record;
        };
        if let Ok(library) = Library::open() {
            if let Ok(Some(video)) = library.video(key) {
                record.video_seconds = Some(video.duration);
                record.content_type = video.content_type;
                if job.kind == JobKind::Find {
                    record.clips = Some(video.clips);
                }
            }
            if job.kind == JobKind::Export && job.state == JobState::Done {
                // The finished files this job wrote: the ones changed since it began.
                let files: Vec<u64> = library
                    .clips(key)
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|clip| clip.exported.iter())
                    .filter_map(|(_, file)| std::fs::metadata(file).ok())
                    .filter(|meta| {
                        meta.modified()
                            .ok()
                            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                            .is_some_and(|time| time.as_secs() as i64 >= job.started_at)
                    })
                    .map(|meta| meta.len())
                    .collect();
                record.exports = Some(files.len());
                record.export_bytes = Some(files.iter().sum());
            }
        }
        record.speech =
            paths::read_json::<SavedModel>(&results::folder_of(key).join(speech::TRANSCRIPT_FILE))
                .map(|saved| saved.model);
        record
    }
}

/// "1 min 55 s", "42 s".
fn span(seconds: f64) -> String {
    let total = seconds.round() as u64;
    match (total / 3600, total / 60 % 60, total % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1_000_000.0)
}

/// Days since 1970 as a calendar date.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn stamp(at: i64) -> String {
    let (year, month, day) = civil(at.div_euclid(86_400));
    let minute = at.rem_euclid(86_400) / 60;
    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}",
        minute / 60,
        minute % 60
    )
}

/// The Mac, in a line: system version, chip and memory. Nothing that names the person or the Mac. Asked once.
pub(crate) fn machine() -> &'static str {
    static MACHINE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MACHINE.get_or_init(|| {
        let mut command = std::process::Command::new("/usr/sbin/sysctl");
        command.args([
            "-n",
            "kern.osproductversion",
            "machdep.cpu.brand_string",
            "hw.memsize",
        ]);
        let Some(out) = process::run(&mut command, None, Duration::from_secs(5))
            .ok()
            .filter(|out| out.success)
        else {
            return String::new();
        };
        let mut lines = out.stdout.lines();
        match (
            lines.next(),
            lines.next(),
            lines.next().and_then(|bytes| bytes.parse::<u64>().ok()),
        ) {
            (Some(system), Some(chip), Some(bytes)) => {
                format!("macOS {system}, {chip}, {} GB", bytes >> 30)
            }
            _ => String::new(),
        }
    })
}

fn line(record: &Record) -> String {
    let mut parts = vec![format!(
        "{}  {} {}",
        stamp(record.at),
        record.job,
        record.outcome
    )];
    if let Some(problem) = &record.problem {
        parts.push(format!("problem: {problem}"));
    }
    if let Some(seconds) = record.video_seconds {
        parts.push(format!("video {}", span(seconds)));
    }
    let steps = [
        ("download", record.steps.download),
        ("transcript", record.steps.transcript),
        ("picking", record.steps.picking),
        ("rendering", record.steps.rendering),
    ];
    let times: Vec<String> = steps
        .iter()
        .filter_map(|(name, seconds)| {
            seconds
                .filter(|seconds| *seconds >= 0.5)
                .map(|seconds| format!("{name} {}", span(seconds)))
        })
        .collect();
    if !times.is_empty() {
        parts.push(times.join(", "));
    }
    parts.push(format!("total {}", span(record.total_seconds)));
    if let Some(clips) = record.clips {
        parts.push(format!("{clips} clips"));
    }
    if let (Some(exports), Some(bytes)) = (record.exports, record.export_bytes) {
        parts.push(format!("{exports} exported, {}", megabytes(bytes)));
    }
    if let Some(speech) = &record.speech {
        parts.push(format!("speech {speech}"));
    }
    if let Some(thinking) = &record.thinking {
        parts.push(format!("thinking {thinking}"));
    }
    parts.join(" · ")
}

/// The plain text "Copy my stats" puts on the clipboard.
pub fn report(app_version: &str) -> String {
    report_of(app_version, machine(), &records())
}

fn report_of(app_version: &str, machine: &str, records: &[Record]) -> String {
    let mut text = format!(
        "{} {app_version} stats (times and counts only: no video names, links or text)\n",
        crate::brand::name()
    );
    if !machine.is_empty() {
        text += &format!("Mac: {machine}\n");
    }
    if records.is_empty() {
        return text + "No jobs yet.\n";
    }
    let count = |outcome: &str| {
        records
            .iter()
            .filter(|record| record.outcome == outcome)
            .count()
    };
    text += &format!(
        "Jobs: {} ({} done, {} failed, {} stopped)\n",
        records.len(),
        count("done"),
        count("failed"),
        count("cancelled")
    );
    let finds: Vec<&Record> = records
        .iter()
        .filter(|record| record.job == "find" && record.outcome == "done")
        .collect();
    if !finds.is_empty() {
        let video: f64 = finds.iter().filter_map(|record| record.video_seconds).sum();
        let clips: usize = finds.iter().filter_map(|record| record.clips).sum();
        let total: f64 = finds.iter().map(|record| record.total_seconds).sum();
        text += &format!(
            "Finding clips: {} videos, {} of video, {clips} clips, {} in all",
            finds.len(),
            span(video),
            span(total)
        );
        if video > 0.0 {
            text += &format!(
                " ({:.1} s of work for each minute of video)",
                total / (video / 60.0)
            );
        }
        text += "\n";
    }
    let exported: u64 = records
        .iter()
        .filter_map(|record| record.export_bytes)
        .sum();
    let exports: usize = records.iter().filter_map(|record| record.exports).sum();
    if exports > 0 {
        text += &format!("Exported: {exports} clips, {}\n", megabytes(exported));
    }
    text += &format!("\nLatest {}:\n", records.len().min(LIST));
    for record in records.iter().rev().take(LIST).rev() {
        text += &line(record);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home as in_home;
    use crate::runner::{StepId, StepView};

    fn view(id: i64, kind: JobKind, state: JobState, steps: [StepState; 4]) -> JobView {
        let ids = [
            StepId::Download,
            StepId::Transcript,
            StepId::Picking,
            StepId::Rendering,
        ];
        JobView {
            id,
            kind,
            video_key: None,
            title: Some("A secret title".into()),
            state,
            steps: steps
                .iter()
                .zip(ids)
                .map(|(state, id)| StepView {
                    id,
                    label: "",
                    state: *state,
                    fraction: None,
                    minutes_left: None,
                    note: None,
                })
                .collect(),
            note: None,
            problem: None,
            clips_done: 0,
            clips_total: None,
            results_ready: true,
            started_at: 0,
            finished_at: None,
        }
    }

    #[test]
    fn each_step_is_timed_from_running_to_done_and_a_step_never_seen_running_has_no_time() {
        use StepState::{Done, Running, Waiting};
        let start = Instant::now();
        let mut timing = Timing::default();
        let step = |secs| start + Duration::from_secs(secs);
        timing.update(
            &view(
                1,
                JobKind::Find,
                JobState::Running,
                [Running, Waiting, Waiting, Waiting],
            ),
            step(0),
        );
        timing.update(
            &view(
                1,
                JobKind::Find,
                JobState::Running,
                [Done, Running, Waiting, Waiting],
            ),
            step(10),
        );
        timing.update(
            &view(
                1,
                JobKind::Find,
                JobState::Running,
                [Done, Running, Waiting, Waiting],
            ),
            step(15),
        );
        timing.update(
            &view(
                1,
                JobKind::Find,
                JobState::Running,
                [Done, Done, Running, Waiting],
            ),
            step(40),
        );
        // The job is stopped while picking: what ran so far is counted.
        timing.update(
            &view(
                1,
                JobKind::Find,
                JobState::Cancelled,
                [Done, Done, Running, Waiting],
            ),
            step(46),
        );
        let steps = timing.steps();
        assert_eq!(
            (
                steps.download,
                steps.transcript,
                steps.picking,
                steps.rendering
            ),
            (Some(10.0), Some(30.0), Some(6.0), None)
        );
    }

    #[test]
    fn a_job_that_starts_with_the_early_steps_done_times_only_the_rendering() {
        use StepState::{Done, Running};
        let start = Instant::now();
        let mut timing = Timing::default();
        timing.update(
            &view(
                2,
                JobKind::Export,
                JobState::Running,
                [Done, Done, Done, Running],
            ),
            start,
        );
        timing.update(
            &view(2, JobKind::Export, JobState::Done, [Done, Done, Done, Done]),
            start + Duration::from_secs(90),
        );
        assert_eq!(
            timing.steps(),
            StepSeconds {
                download: None,
                transcript: None,
                picking: None,
                rendering: Some(90.0)
            }
        );
    }

    #[test]
    fn a_finished_job_is_logged_with_numbers_only() {
        in_home("stats-log", || {
            let collector = Collector::new("0.1.0");
            let running = view(
                7,
                JobKind::Find,
                JobState::Running,
                [
                    StepState::Running,
                    StepState::Waiting,
                    StepState::Waiting,
                    StepState::Waiting,
                ],
            );
            collector.observe(&Event::Job { job: running });
            assert!(
                records().is_empty(),
                "nothing is written until the job ends"
            );
            let mut ended = view(7, JobKind::Find, JobState::Failed, [StepState::Done; 4]);
            ended.problem = Some(crate::problem::Problem::new(
                crate::problem::Code::Blocked,
                "The site said no to https://example.com/watch?v=secret",
            ));
            collector.observe(&Event::Job { job: ended });
            let all = records();
            assert_eq!(all.len(), 1);
            assert_eq!(
                (
                    all[0].job.as_str(),
                    all[0].outcome.as_str(),
                    all[0].app.as_str()
                ),
                ("find", "failed", "0.1.0")
            );
            assert_eq!(all[0].problem.as_deref(), Some("blocked"));
            let raw = std::fs::read_to_string(file()).unwrap();
            assert!(
                !raw.contains("secret") && !raw.contains("example.com"),
                "no title, link or message: {raw}"
            );
            clear().unwrap();
            assert!(records().is_empty());
        });
    }

    #[test]
    fn the_log_keeps_only_the_latest_jobs() {
        in_home("stats-trim", || {
            for at in 0..(KEEP as i64 + 20) {
                append(&Record {
                    at,
                    job: "find".into(),
                    outcome: "done".into(),
                    ..Record::default()
                })
                .unwrap();
            }
            let all = records();
            assert_eq!((all.len(), all[0].at), (KEEP, 20));
        });
    }

    #[test]
    fn the_report_is_plain_text_with_the_totals_and_the_latest_jobs() {
        let find = Record {
            at: 1_795_000_000,
            app: "0.1.0".into(),
            job: "find".into(),
            outcome: "done".into(),
            video_seconds: Some(600.0),
            steps: StepSeconds {
                download: Some(20.0),
                transcript: Some(95.0),
                picking: Some(48.0),
                rendering: Some(250.0),
            },
            total_seconds: 420.0,
            clips: Some(8),
            speech: Some("whisper-turbo-compressed".into()),
            thinking: Some("claude/sonnet".into()),
            ..Record::default()
        };
        let export = Record {
            job: "export".into(),
            exports: Some(3),
            export_bytes: Some(120_000_000),
            total_seconds: 70.0,
            ..find.clone()
        };
        let text = report_of("0.1.0", "macOS 26.1, Apple M2, 16 GB", &[find, export]);
        assert!(
            text.contains("Jobs: 2 (2 done, 0 failed, 0 stopped)"),
            "{text}"
        );
        assert!(
            text.contains("Finding clips: 1 videos, 10 min 0 s of video, 8 clips"),
            "{text}"
        );
        assert!(
            text.contains("2026-11-")
                && text.contains(
                    "download 20 s, transcript 1 min 35 s, picking 48 s, rendering 4 min 10 s"
                ),
            "{text}"
        );
        assert!(
            text.contains("3 exported, 120 MB") && text.contains("speech whisper-turbo-compressed"),
            "{text}"
        );
        assert!(report_of("0.1.0", "", &[]).contains("No jobs yet."));
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(stamp(0), "1970-01-01 00:00");
        assert_eq!(
            stamp(1_709_164_800 + 3_600 * 13 + 60 * 5),
            "2024-02-29 13:05"
        );
    }
}
