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
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::library::{now, JobState, Library};
use crate::machine::{self, Mac, Strain};
use crate::paths;
use crate::perf::{Sampler, Thermal};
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

/// How one phase of a job went (the phases are `make::PHASES`): how long it took and how hard it worked the Mac. Numbers only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PhasePerf {
    pub phase: String,
    pub secs: f64,
    /// The most memory the app and the programs it runs used while the phase ran, in megabytes (looked at every second or two).
    pub peak_mb: Option<u64>,
    /// The processor the app and its programs used, averaged, as a percent of the whole Mac.
    pub cpu: Option<u32>,
    /// The hottest the Mac said it was: `nominal`, `fair`, `serious` or `critical`.
    pub thermal: Option<String>,
    pub short_of_memory: bool,
    /// The most jobs that were in the same line (fetch, pick or make) as this one at once, itself included.
    pub together: usize,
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
    /// The Mac: model identifier, chip, memory, cores and system version.
    #[serde(default)]
    pub mac: Option<Mac>,
    /// Each phase that took a second or more.
    #[serde(default)]
    pub phases: Vec<PhasePerf>,
    /// `hot` or `memory` when a phase saw the Mac too hot or short of memory: Auto then makes one video at a time next.
    #[serde(default)]
    pub strain: Option<String>,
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

/// A phase that has begun and not ended.
struct Open {
    number: usize,
    began: Instant,
    together: usize,
}

struct Running {
    timing: Timing,
    began: Instant,
    open: Vec<Open>,
    phases: Vec<PhasePerf>,
}

/// The line (fetch, pick, make) a phase is worked in.
fn line_of(number: usize) -> usize {
    match number {
        1 | 2 => 0,
        3 | 4 => 1,
        _ => 2,
    }
}

/// Watches the runner's events and writes a [`Record`] when a job ends.
pub struct Collector {
    app: String,
    jobs: Mutex<HashMap<i64, Running>>,
    sampler: Sampler,
}

impl Collector {
    pub fn new(app_version: &str) -> Self {
        Self {
            app: app_version.to_string(),
            jobs: Mutex::new(HashMap::new()),
            sampler: Sampler::start(),
        }
    }

    /// Takes in one of the runner's events. Never fails: a log that cannot be written must not trouble the app.
    pub fn observe(&self, event: &Event) {
        let at = Instant::now();
        match event {
            Event::Job { job } => self.observe_job(job, at),
            Event::Phase {
                job_id,
                number,
                running,
            } => self.observe_phase(*job_id, *number, *running, at),
            _ => {}
        }
    }

    fn observe_phase(&self, id: i64, number: usize, running: bool, at: Instant) {
        let mut jobs = self
            .jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if running {
            let Some(job) = jobs.get_mut(&id) else { return };
            job.open.push(Open {
                number,
                began: at,
                together: 1,
            });
            // How many jobs are in each line now: every phase open in a line has been together with that many.
            let mut count = [0usize; 3];
            for job in jobs.values() {
                let mut lines: Vec<usize> =
                    job.open.iter().map(|open| line_of(open.number)).collect();
                lines.dedup();
                for line in lines {
                    count[line] += 1;
                }
            }
            for job in jobs.values_mut() {
                for open in &mut job.open {
                    open.together = open.together.max(count[line_of(open.number)]);
                }
            }
        } else if let Some(job) = jobs.get_mut(&id) {
            if let Some(at_open) = job.open.iter().rposition(|open| open.number == number) {
                let open = job.open.remove(at_open);
                job.phases.extend(self.measure(&open, at));
            }
        }
    }

    /// How a phase went, when it took long enough to say (a phase whose work was there already takes no time).
    fn measure(&self, open: &Open, at: Instant) -> Option<PhasePerf> {
        let secs = at.duration_since(open.began).as_secs_f64();
        if secs < 1.0 {
            return None;
        }
        let window = self.sampler.window(open.began, at);
        Some(PhasePerf {
            phase: crate::make::PHASES
                .get(open.number - 1)
                .copied()
                .unwrap_or("?")
                .into(),
            secs,
            peak_mb: window.map(|window| window.peak_rss >> 20),
            cpu: window.map(|window| window.cpu.round() as u32),
            thermal: window
                .and_then(|window| window.thermal)
                .map(|thermal| thermal.name().into()),
            short_of_memory: window.is_some_and(|window| window.short_of_memory()),
            together: open.together,
        })
    }

    fn observe_job(&self, job: &JobView, at: Instant) {
        let finished = {
            let mut jobs = self
                .jobs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !jobs.contains_key(&job.id) {
                self.sampler.working(true);
            }
            let running = jobs.entry(job.id).or_insert_with(|| Running {
                timing: Timing::default(),
                began: at,
                open: Vec::new(),
                phases: Vec::new(),
            });
            running.timing.update(job, at);
            if job.state.is_finished() {
                let mut ended = jobs.remove(&job.id);
                self.sampler.working(false);
                // A job stopped in the middle of a phase counts what it did.
                if let Some(running) = ended.as_mut() {
                    for open in std::mem::take(&mut running.open) {
                        running.phases.extend(self.measure(&open, at));
                    }
                }
                ended
            } else {
                None
            }
        };
        if let Some(running) = finished {
            let mut record =
                self.record(job, &running.timing, running.began.elapsed().as_secs_f64());
            record.mac = Some(machine::this().clone());
            record.strain = strain_of(&running.phases).map(|strain| {
                match strain {
                    Strain::Hot => "hot",
                    Strain::Memory => "memory",
                }
                .to_string()
            });
            for phase in &running.phases {
                tracing::info!(
                    phase = phase.phase,
                    secs = phase.secs.round(),
                    peak_mb = phase.peak_mb,
                    cpu = phase.cpu,
                    thermal = phase.thermal.as_deref().unwrap_or("unknown"),
                    together = phase.together,
                    "phase measured"
                );
            }
            // What this run did to the Mac decides what Auto does next (a run too short to be looked at changes nothing).
            if running.phases.iter().any(|phase| phase.peak_mb.is_some()) {
                machine::set_strain(strain_of(&running.phases));
            }
            record.phases = running.phases;
            if let Some(key) = job.video_key.as_deref() {
                save_details(key, &record);
            }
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

/// What the phases did to the Mac, when it was too much: too hot (serious or critical) or short of memory.
fn strain_of(phases: &[PhasePerf]) -> Option<Strain> {
    if phases
        .iter()
        .filter_map(|phase| phase.thermal.as_deref().and_then(Thermal::parse))
        .any(Thermal::is_hot)
    {
        Some(Strain::Hot)
    } else if phases.iter().any(|phase| phase.short_of_memory) {
        Some(Strain::Memory)
    } else {
        None
    }
}

/// What the last run that was looked at did to the Mac.
pub(crate) fn last_strain() -> Option<Strain> {
    let record = records()
        .into_iter()
        .rev()
        .find(|record| record.phases.iter().any(|phase| phase.peak_mb.is_some()))?;
    match record.strain.as_deref() {
        Some("hot") => Some(Strain::Hot),
        Some("memory") => Some(Strain::Memory),
        _ => None,
    }
}

const DETAILS_FILE: &str = "run-details.json";

/// Keeps the phases of the job that just ended with its video, for the "Run details" on the video's screen.
fn save_details(key: &str, record: &Record) {
    if record.phases.is_empty() {
        return;
    }
    let folder = results::folder_of(key);
    if folder.is_dir() {
        if let Ok(text) =
            serde_json::to_string(&(&record.job, record.total_seconds, &record.phases))
        {
            let _ = paths::write_atomic(&folder.join(DETAILS_FILE), &text);
        }
    }
}

fn friendly(phase: &str) -> &str {
    match phase {
        "fetch" => "Download",
        "transcript" => "Transcript",
        "moments" => "Finding moments",
        "pick" => "Picking clips",
        "clips" => "Cutting clips",
        "layouts" => "Framing the clips",
        "captions" => "Captions",
        "sounds" => "Sounds",
        "export" => "Rendering",
        other => other,
    }
}

fn gigabytes(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", mb as f64 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}

/// "4m 12s", "38s".
fn short_span(seconds: f64) -> String {
    let total = seconds.round() as u64;
    match (total / 3600, total / 60 % 60, total % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m:02}m"),
    }
}

/// One line for a phase: "Rendering 4m 12s · peak 3.1 GB · CPU 62% · Mac stayed cool".
fn detail_line(phase: &PhasePerf) -> String {
    let mut parts = vec![format!(
        "{} {}",
        friendly(&phase.phase),
        short_span(phase.secs)
    )];
    if let Some(mb) = phase.peak_mb {
        parts.push(format!("peak {}", gigabytes(mb)));
    }
    if let Some(cpu) = phase.cpu {
        parts.push(format!("CPU {cpu}%"));
    }
    match phase.thermal.as_deref().and_then(Thermal::parse) {
        Some(Thermal::Nominal) => parts.push("Mac stayed cool".into()),
        Some(Thermal::Fair) => parts.push("Mac got warm".into()),
        Some(Thermal::Serious) => parts.push("Mac ran hot".into()),
        Some(Thermal::Critical) => parts.push("Mac ran very hot".into()),
        None => {}
    }
    if phase.short_of_memory {
        parts.push("memory ran short".into());
    }
    if phase.together > 1 {
        parts.push(format!("{} at once", phase.together));
    }
    parts.join(" · ")
}

/// The lines of "Run details" on a video's screen: how each phase of its last job went. Empty when it was not measured.
pub fn run_details(key: &str) -> Vec<String> {
    let Some((_, total, phases)) = paths::read_json::<(String, f64, Vec<PhasePerf>)>(
        &results::folder_of(key).join(DETAILS_FILE),
    ) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = phases.iter().map(detail_line).collect();
    lines.push(format!("Whole run {}", short_span(total)));
    lines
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
        let mac = machine::this();
        if mac.os.is_empty() || mac.chip.is_empty() {
            return String::new();
        }
        let cores = match mac.performance_cores {
            Some(performance) => format!("{} cores ({performance} performance)", mac.cores),
            None => format!("{} cores", mac.cores),
        };
        format!(
            "{}{}, {}, {} GB, {cores}, macOS {}",
            if mac.name.is_empty() {
                "Mac"
            } else {
                &mac.name
            },
            if mac.model.is_empty() {
                String::new()
            } else {
                format!(" ({})", mac.model)
            },
            mac.chip,
            mac.memory_gb,
            mac.os
        )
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
    if !record.phases.is_empty() {
        parts.push(format!(
            "phases: {}",
            record
                .phases
                .iter()
                .map(|phase| {
                    format!(
                        "{} {} peak {} cpu {} {}{}",
                        phase.phase,
                        short_span(phase.secs),
                        phase.peak_mb.map_or("?".into(), gigabytes),
                        phase.cpu.map_or("?".into(), |cpu| format!("{cpu}%")),
                        phase.thermal.as_deref().unwrap_or("?"),
                        if phase.together > 1 {
                            format!(" x{}", phase.together)
                        } else {
                            String::new()
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if let Some(strain) = &record.strain {
        parts.push(format!("strain {strain}"));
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
    use std::time::Duration;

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
            waiting: None,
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

    #[test]
    fn a_phase_is_measured_and_its_numbers_are_kept_with_the_job_and_shown_as_run_details() {
        in_home("stats-phases", || {
            let collector = Collector::new("0.1.0");
            let key = "youtube-measured";
            std::fs::create_dir_all(results::folder_of(key)).unwrap();
            let mut running = view(9, JobKind::Find, JobState::Running, [StepState::Done; 4]);
            running.video_key = Some(key.into());
            collector.observe(&Event::Job {
                job: running.clone(),
            });
            let start = Instant::now();
            // A phase that took no time says nothing; a long one is measured from the looks taken while it ran.
            collector.observe_phase(9, 2, true, start);
            collector.observe_phase(9, 2, false, start + Duration::from_millis(100));
            collector.observe_phase(9, 9, true, start);
            for (second, rss, cpu) in [(10, 2_000u64 << 20, 50.0), (100, 3_200u64 << 20, 74.0)] {
                collector.sampler.add_look(
                    start + Duration::from_secs(second),
                    rss,
                    cpu,
                    Thermal::Nominal,
                    1,
                );
            }
            collector.observe_phase(9, 9, false, start + Duration::from_secs(252));
            let mut ended = running;
            ended.state = JobState::Done;
            collector.observe(&Event::Job { job: ended });
            let all = records();
            let phases = &all[0].phases;
            assert_eq!(phases.len(), 1, "{phases:?}");
            assert_eq!(phases[0].phase, "export");
            assert_eq!((phases[0].peak_mb, phases[0].cpu), (Some(3200), Some(62)));
            assert_eq!(phases[0].thermal.as_deref(), Some("nominal"));
            assert!(all[0].mac.is_some() && all[0].strain.is_none());
            assert_eq!(
                run_details(key),
                [
                    "Rendering 4m 12s · peak 3.1 GB · CPU 62% · Mac stayed cool",
                    "Whole run 0s"
                ]
                .map(String::from)
                .iter()
                .map(|line| line.replace("0s", &short_span(all[0].total_seconds)))
                .collect::<Vec<_>>()
            );
            // No numbers, names or links in what is kept.
            let text = std::fs::read_to_string(file()).unwrap();
            assert!(!text.contains("secret") && !text.contains(key), "{text}");
            assert!(report_of("0.1.0", "", &all)
                .contains("phases: export 4m 12s peak 3.1 GB cpu 62% nominal"));
            assert!(run_details("youtube-never-measured").is_empty());
        });
    }

    #[test]
    fn a_run_that_saw_the_mac_too_hot_keeps_auto_at_one_for_the_next_and_a_clean_run_lets_it_go() {
        in_home("stats-strain", || {
            let collector = Collector::new("0.1.0");
            let run = |id: i64, thermal: Thermal, pressure: u8| {
                let running = view(id, JobKind::Find, JobState::Running, [StepState::Done; 4]);
                collector.observe(&Event::Job {
                    job: running.clone(),
                });
                // Each run is hours after the one before: the looks of one are not in the window of another.
                let start = Instant::now() + Duration::from_secs(10_000 * id as u64);
                collector.observe_phase(id, 9, true, start);
                collector.sampler.add_look(
                    start + Duration::from_secs(3),
                    1 << 30,
                    40.0,
                    thermal,
                    pressure,
                );
                collector.observe_phase(id, 9, false, start + Duration::from_secs(60));
                let mut ended = running;
                ended.state = JobState::Done;
                collector.observe(&Event::Job { job: ended });
            };
            run(1, Thermal::Serious, 1);
            assert_eq!(records()[0].strain.as_deref(), Some("hot"));
            assert_eq!(last_strain(), Some(Strain::Hot));
            assert_eq!(machine::strain(), Some(Strain::Hot));
            run(2, Thermal::Fair, 2);
            assert_eq!(last_strain(), Some(Strain::Memory));
            run(3, Thermal::Fair, 1);
            assert_eq!(last_strain(), None);
            assert_eq!(machine::strain(), None);
        });
    }

    #[test]
    fn jobs_in_the_same_line_at_once_are_counted() {
        in_home("stats-together", || {
            let collector = Collector::new("0.1.0");
            let start = Instant::now();
            for id in [1, 2] {
                collector.observe(&Event::Job {
                    job: view(id, JobKind::Find, JobState::Running, [StepState::Done; 4]),
                });
            }
            collector.observe_phase(1, 7, true, start);
            collector.observe_phase(2, 9, true, start + Duration::from_secs(5));
            collector.observe_phase(2, 9, false, start + Duration::from_secs(30));
            collector.observe_phase(1, 7, false, start + Duration::from_secs(40));
            let jobs = collector.jobs.lock().unwrap();
            assert_eq!(jobs[&1].phases[0].together, 2);
            assert_eq!(jobs[&2].phases[0].together, 2);
        });
    }
}
