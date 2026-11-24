//! Getting a video into the engine, downloading as little as possible.
//!
//! A link first gives up only its sound, which is all the transcript and the
//! clip picker need. The picture is fetched later, and only for the ranges that
//! became clips. A local file is read where it is.

pub mod media;
mod pool;
pub mod twitch;
pub mod ytdlp;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::run;
use pool::Update;

/// Seconds added before and after each requested range, so an edit that
/// lengthens a clip a little does not need another download.
pub const SECTION_PADDING: f64 = 10.0;
/// How many parts of a video are downloaded at the same time.
pub const SECTION_DOWNLOADS: usize = 3;
/// A link to something longer than this (a day) is refused before anything is downloaded: it is a live-stream archive or a
/// trick, and its sound alone would fill the disk.
const MOST_HOURS: f64 = 24.0;
/// A download is refused when less than this is free.
const MIN_FREE_GB: f64 = 2.0;
/// A sound match below this is not trusted.
const MIN_MATCH: f32 = 0.6;
const MATCH_RATE: u32 = 8000;
/// How far from where it was asked for a part is looked for in the sound at first, and, when it is not there, how far then.
/// A site hands back a part that starts near the time asked for; a Twitch highlight (cut out of an earlier broadcast) can hand
/// back one that starts a minute off.
const NEAR: f64 = 15.0;
const FAR: f64 = 300.0;
/// How many times a part that came back from the wrong place is asked for again, a little differently.
const RETRIES: usize = 3;
/// The small mono copy of a video's sound that the speech model reads.
pub const SPEECH_FILE: &str = "speech.wav";
/// Captions are kept in YouTube's "json3" format, which has a time for every word.
const CAPTIONS_FILE: &str = "captions.json3";
/// The language assumed when a site does not say which one a video is in.
const DEFAULT_LANGUAGE: &str = "en";

// What can go wrong while bringing a video in.

/// The site refused the download, taking it for a robot.
pub(crate) fn blocked(site: &str) -> Problem {
    Problem::new(Code::Blocked, format!("{site} blocked this download."))
        .fix("Drop the video file in instead.")
}

pub(crate) fn private() -> Problem {
    Problem::new(Code::Private, "This video is private.")
        .fix("Use a public link, or drop the video file in.")
}

pub(crate) fn subscribers_only() -> Problem {
    Problem::new(
        Code::SubscribersOnly,
        "This Twitch video is for subscribers only.",
    )
    .fix("Clipkit can only use videos anyone can watch. Drop the video file in instead.")
}

/// A video that is not there: deleted, expired (Twitch removes old broadcasts) or never was.
pub(crate) fn gone(site: &str) -> Problem {
    Problem::new(
        Code::NotFound,
        format!("That {site} video is not available any more."),
    )
    .fix("It may have been deleted or have expired. Check the link, or drop the video file in.")
}

pub(crate) fn age_restricted() -> Problem {
    Problem::new(
        Code::AgeRestricted,
        "This video is age-restricted and cannot be downloaded.",
    )
    .fix("Drop the video file in instead.")
}

pub(crate) fn no_internet() -> Problem {
    Problem::new(Code::NoInternet, "No internet connection.").fix("Check it and try again.")
}

pub(crate) fn not_a_video() -> Problem {
    Problem::new(
        Code::NotAVideo,
        "That link is not a video Clipkit can download.",
    )
}

fn not_found(input: &str) -> Problem {
    Problem::new(
        Code::NotFound,
        format!("\"{input}\" is not a link or a file on this Mac."),
    )
}

fn too_long(hours: f64) -> Problem {
    Problem::new(
        Code::NotAVideo,
        format!("That video is {hours:.0} hours long, which is more than Clipkit takes (a day)."),
    )
    .fix("Use a shorter video, or drop in a part of it.")
}

fn no_space(free_gb: f64) -> Problem {
    Problem::new(
        Code::NoSpace,
        format!("Only {free_gb:.1} GB is free on this Mac."),
    )
    .fix(format!("Clipkit needs at least {MIN_FREE_GB:.0} GB."))
}

/// The download stopped for a reason this code has no name for. `reason` is
/// the downloader's own last word on it.
pub(crate) fn download_failed(reason: &str) -> Problem {
    Problem::new(Code::Unexpected, format!("The download failed: {reason}"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Link(String),
    File(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Reading the video's title, length and so on.
    Details,
    Download,
    /// Preparing the sound for the transcript.
    Audio,
}

/// One step of work, for the front end to show.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub step: Step,
    /// Which download this is out of how many, when there are several.
    pub part: Option<(usize, usize)>,
    pub percent: Option<f32>,
    /// Speed and time left, when known.
    pub detail: String,
}

impl Progress {
    pub fn step(step: Step) -> Self {
        Self {
            step,
            part: None,
            percent: None,
            detail: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Link,
    File,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    /// Names the video's work folder.
    pub key: String,
    pub kind: Kind,
    /// The link, or the file's full path.
    pub origin: String,
    pub title: String,
    pub channel: Option<String>,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub chapters: Vec<Chapter>,
    pub has_captions: bool,
    pub language: Option<String>,
}

impl VideoInfo {
    /// The language the site says is spoken, as a two-letter code.
    pub fn spoken_language(&self) -> &str {
        self.language.as_deref().unwrap_or(DEFAULT_LANGUAGE)
    }
}

/// A stretch of the video's picture and sound that is on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// The stretch of the source this file was fetched to cover.
    pub start: f64,
    pub end: f64,
    pub max_height: u32,
    /// Relative to the work folder for a download; the full path for a local file.
    pub file: String,
    /// The source time at this file's time zero: source time = file time + this.
    pub source_start: f64,
    /// How well the file's sound lined up with the full audio, 0 to 1.
    pub match_score: f32,
}

/// Everything known about a video and what has been fetched for it. Saved as
/// `video.json` in the work folder; it is what stops anything downloading twice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub info: VideoInfo,
    /// The sound as downloaded. Not kept for local files, which hold their own.
    pub audio: Option<String>,
    /// The small mono copy the speech model reads.
    pub speech: String,
    #[serde(default)]
    pub sections: Vec<Section>,
}

impl Manifest {
    /// Whether a part of the video that is on disk, fetched at `max_height` or taller, holds `start` to `end`. A local file is
    /// the picture itself, whole, at whatever size it is.
    pub fn covers(&self, folder: &Path, (start, end): (f64, f64), max_height: u32) -> bool {
        self.info.kind == Kind::File
            || self.sections.iter().any(|section| {
                section.max_height >= max_height
                    && section.start <= start + 0.001
                    && section.end >= end - 0.001
                    && folder.join(&section.file).is_file()
            })
    }
}

/// A way to download from links. yt-dlp is the first; others slot in here.
pub trait Downloader: Sync {
    fn info(&self, url: &str) -> Result<VideoInfo>;
    /// Saves only the sound into `folder` and returns the file.
    fn audio(
        &self,
        url: &str,
        folder: &Path,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf>;
    /// Saves the stretch `range` (start and end, in seconds) of picture and sound to `dest`, no taller than `max_height`. Several run at once, and setting `cancel`
    /// stops the download.
    fn section(
        &self,
        url: &str,
        range: (f64, f64),
        max_height: u32,
        dest: &Path,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<()>;
    /// Saves the captions the site made itself, in `language`, to `dest`, in
    /// YouTube's "json3" format. Says whether there were any.
    fn captions(&self, url: &str, language: &str, dest: &Path) -> Result<bool>;
}

fn downloader_for(_url: &str) -> Box<dyn Downloader> {
    Box::new(ytdlp::YtDlp)
}

/// The work-folder name for a video from `site` with that site's `id`.
pub fn link_key(site: &str, id: &str) -> String {
    let key: String = format!("{}-{id}", site.to_lowercase())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // A folder name can be 255 bytes at most, and files in it have names of their own: a very long id is cut, and told apart by its hash.
    if key.len() > MOST_KEY {
        return format!("{}-{:016x}", &key[..MOST_KEY - 17], fnv1a(key.as_bytes()));
    }
    key
}

/// The longest work-folder name made from a link.
const MOST_KEY: usize = 100;

/// Is `key` a name this engine gives a video's work folder (a letter, digit, `-` or `_`, and not long)? Whatever else a window
/// or a file says is not one: it could be a path out of the videos folder.
pub fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MOST_KEY
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn parse_source(input: &str) -> Result<Source> {
    let input = input.trim();
    if input.starts_with("http://") || input.starts_with("https://") {
        return Ok(Source::Link(input.to_string()));
    }
    let path = match input.strip_prefix("~/") {
        Some(rest) => paths::user_home().join(rest),
        None => PathBuf::from(input),
    };
    match path.canonicalize() {
        Ok(path) if path.is_file() => Ok(Source::File(path)),
        _ => Err(not_found(input).into()),
    }
}

/// The small mono copy of the sound in a video's work folder.
pub fn speech_file(folder: &Path) -> Result<PathBuf> {
    let audio = folder.join(SPEECH_FILE);
    if !audio.is_file() {
        return Err(Problem::new(
            Code::BadFile,
            "This video's sound is missing from its work folder.",
        )
        .fix("Bring the video in again.")
        .into());
    }
    Ok(audio)
}

/// Brings a video in: its details and its sound. Returns the work folder.
pub fn fetch(input: &str, on_progress: &mut dyn FnMut(Progress)) -> Result<(PathBuf, Manifest)> {
    match parse_source(input)? {
        Source::File(path) => {
            tracing::info!("fetching a video file from this Mac");
            fetch_file(&path, on_progress)
        }
        Source::Link(url) => {
            tracing::info!(
                host = crate::logging::host_of(&url),
                "fetching a video link"
            );
            fetch_link(&url, on_progress)
        }
    }
}

fn fetch_file(path: &Path, on_progress: &mut dyn FnMut(Progress)) -> Result<(PathBuf, Manifest)> {
    let meta = path.metadata()?;
    let stamp = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = format!(
        "file-{:016x}",
        fnv1a(format!("{}|{}|{stamp}", path.display(), meta.len()).as_bytes())
    );
    let folder = paths::videos_dir().join(&key);
    if let Some(manifest) = load_complete(&folder) {
        return Ok((folder, manifest));
    }
    let probe = media::probe(path)?;
    if !probe.has_audio {
        return Err(Problem::no_speech("This video has no sound.").into());
    }
    std::fs::create_dir_all(&folder)?;
    on_progress(Progress::step(Step::Audio));
    media::speech_copy(path, &folder.join(SPEECH_FILE))?;
    let whole = Section {
        start: 0.0,
        end: probe.duration,
        max_height: probe.height,
        file: path.display().to_string(),
        source_start: 0.0,
        match_score: 1.0,
    };
    let manifest = Manifest {
        info: VideoInfo {
            key,
            kind: Kind::File,
            origin: path.display().to_string(),
            title: path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            channel: None,
            duration: probe.duration,
            width: probe.width,
            height: probe.height,
            fps: probe.fps,
            chapters: Vec::new(),
            has_captions: false,
            language: None,
        },
        audio: None,
        speech: SPEECH_FILE.into(),
        sections: if probe.has_video {
            vec![whole]
        } else {
            Vec::new()
        },
    };
    save(&folder, &manifest)?;
    Ok((folder, manifest))
}

fn fetch_link(url: &str, on_progress: &mut dyn FnMut(Progress)) -> Result<(PathBuf, Manifest)> {
    // A link seen before goes straight to its folder, with no request to the site.
    if let Some(folder) = links()
        .get(url)
        .filter(|key| is_key(key))
        .map(|key| paths::videos_dir().join(key))
    {
        if let Some(manifest) = load_complete(&folder) {
            tracing::info!(video = manifest.info.key, "this video was fetched before");
            return Ok((folder, manifest));
        }
    }
    let downloader = downloader_for(url);
    on_progress(Progress::step(Step::Details));
    let info = downloader.info(url)?;
    if info.duration > MOST_HOURS * 3600.0 {
        return Err(too_long(info.duration / 3600.0).into());
    }
    let folder = paths::videos_dir().join(&info.key);
    std::fs::create_dir_all(&folder)?;
    remember_link(url, &info.key)?;
    if let Some(manifest) = load_complete(&folder) {
        return Ok((folder, manifest));
    }
    require_space(&folder)?;
    let audio = downloader.audio(url, &folder, on_progress)?;
    on_progress(Progress::step(Step::Audio));
    media::speech_copy(&audio, &folder.join(SPEECH_FILE))?;
    let manifest = Manifest {
        info,
        audio: audio
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        speech: SPEECH_FILE.into(),
        sections: Vec::new(),
    };
    save(&folder, &manifest)?;
    Ok((folder, manifest))
}

/// Makes sure the picture for `ranges` (source seconds) is on disk, fetching
/// only what is missing, [`SECTION_DOWNLOADS`] parts at a time. Returns the updated manifest.
///
/// Progress is reported over all the parts together, in the shape of "part N of M, P%": `N - 1 + P/100` is how many parts' worth
/// has arrived, the finished ones plus the share of each that is on its way. `cancel` stops every download that is running.
/// The manifest is saved as each part arrives, so a stop or a failure keeps the parts that did.
pub fn fetch_sections(
    folder: &Path,
    ranges: &[(f64, f64)],
    max_height: u32,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Manifest> {
    fetch_sections_as_they_come(folder, ranges, max_height, cancel, on_progress, &mut |_| {})
}

/// Like [`fetch_sections`], and `on_part` is given the manifest each time a part has arrived (and once at the start, with what
/// is on disk already), so that what needs only a part can begin while the others are still coming.
pub fn fetch_sections_as_they_come(
    folder: &Path,
    ranges: &[(f64, f64)],
    max_height: u32,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
    on_part: &mut dyn FnMut(&Manifest),
) -> Result<Manifest> {
    let mut manifest = open(folder)?;
    on_part(&manifest);
    if manifest.info.kind == Kind::File {
        return Ok(manifest); // the file itself is the picture
    }
    let audio = folder.join(
        manifest
            .audio
            .as_deref()
            .ok_or_else(|| anyhow!("the audio is missing"))?,
    );
    let downloader = downloader_for(&manifest.info.origin);
    let planned = plan_ranges(ranges, SECTION_PADDING, manifest.info.duration);
    std::fs::create_dir_all(folder.join("sections"))?;
    let parts: Vec<Part> = planned
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, range)| !manifest.covers(folder, range, max_height))
        .map(|(index, (start, end))| Part {
            number: index + 1,
            start,
            end,
            name: format!(
                "sections/{:08}-{:08}-{max_height}.mp4",
                (start * 1000.0).round() as u64,
                (end * 1000.0).round() as u64
            ),
        })
        .collect();
    let mut tally = Tally::new(planned.len(), parts.len());
    let total = planned.len();
    let (origin, video_seconds) = (manifest.info.origin.clone(), manifest.info.duration);
    pool::run(
        parts.len(),
        SECTION_DOWNLOADS,
        cancel,
        |job, stop, report| {
            require_space(folder)?;
            fetch_one(
                &*downloader,
                &parts[job],
                &Fetch {
                    origin: &origin,
                    folder,
                    audio: &audio,
                    max_height,
                    video_seconds,
                    total,
                },
                stop,
                report,
            )
        },
        |update| {
            let detail = match update {
                Update::Progress(job, progress) => {
                    let Some(percent) = progress.percent else {
                        return Ok(());
                    };
                    tally.reach(job, f64::from(percent) / 100.0);
                    progress.detail
                }
                Update::Done(job, section) => {
                    tally.reach(job, 1.0);
                    // A site that does not say the video's frame rate (a Twitch clip) is read from the first part that arrives.
                    if manifest.info.fps <= 0.0 {
                        manifest.info.fps = media::probe(&folder.join(&section.file))?.fps;
                    }
                    manifest.sections.retain(|kept| kept.file != section.file);
                    manifest.sections.push(section);
                    save(folder, &manifest)?;
                    on_part(&manifest);
                    String::new()
                }
            };
            let (number, percent) = tally.reading();
            on_progress(Progress {
                part: Some((number, total)),
                percent: Some(percent),
                detail,
                ..Progress::step(Step::Download)
            });
            Ok(())
        },
    )?;
    Ok(manifest)
}

/// One part of the video still to be fetched.
struct Part {
    /// Which part this is of all those planned, counting from 1.
    number: usize,
    start: f64,
    end: f64,
    /// Where it is saved, relative to the work folder.
    name: String,
}

/// What every part's fetch shares.
struct Fetch<'a> {
    origin: &'a str,
    folder: &'a Path,
    audio: &'a Path,
    max_height: u32,
    video_seconds: f64,
    /// How many parts the video is fetched in, for the log.
    total: usize,
}

/// How far the download of all the parts has got. Parts already on disk count as done and each part on its way counts by its
/// share; a part never goes back when a try of it starts again.
struct Tally {
    total: usize,
    /// How many parts' worth has arrived.
    worth: f64,
    /// How far each part still to fetch has got, 0 to 1.
    share: Vec<f64>,
}

impl Tally {
    fn new(total: usize, to_fetch: usize) -> Self {
        Self {
            total,
            worth: total.saturating_sub(to_fetch) as f64,
            share: vec![0.0; to_fetch],
        }
    }

    /// Part `job` of those still to fetch has got `share` of the way.
    fn reach(&mut self, job: usize, share: f64) {
        let share = share.clamp(0.0, 1.0).max(self.share[job]);
        self.worth += share - self.share[job];
        self.share[job] = share;
    }

    /// The reading in the shape the front ends show, "part N of M, P%", where `N - 1 + P/100` is the parts' worth done.
    fn reading(&self) -> (usize, f32) {
        let number = ((self.worth + 1e-9).floor() as usize + 1).min(self.total.max(1));
        let percent = (self.worth - (number - 1) as f64) * 100.0;
        (number, percent.clamp(0.0, 100.0) as f32)
    }
}

/// Downloads one part of the video and finds where in the video it really starts, asking again, a little differently, when it
/// came back from the wrong place.
fn fetch_one(
    downloader: &dyn Downloader,
    part: &Part,
    fetch: &Fetch,
    stop: &AtomicBool,
    report: &mut dyn FnMut(Progress),
) -> Result<Section> {
    let Part {
        number,
        start,
        end,
        name,
    } = part;
    let (start, end) = (*start, *end);
    let dest = fetch.folder.join(name);
    tracing::info!(
        part = number,
        of = fetch.total,
        start,
        end,
        max_height = fetch.max_height,
        "downloading a part of the video"
    );
    let began = Instant::now();
    let (mut ask, mut tries) = ((start, end), 0);
    let (source_start, match_score) = loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Problem::cancelled().into());
        }
        // A part left by the last try would be taken for the one asked for now.
        let _ = std::fs::remove_file(&dest);
        downloader.section(fetch.origin, ask, fetch.max_height, &dest, stop, report)?;
        let (source_start, score) = align(&dest, fetch.audio, ask.0)?;
        // A part that cannot be found in the sound cannot be checked either; it is taken as asked for.
        if score < MIN_MATCH || tries == RETRIES {
            break (source_start, score);
        }
        match ask_again(
            ask,
            (start, end),
            source_start,
            media::probe(&dest)?.duration,
            fetch.video_seconds,
        ) {
            Some(next) => (ask, tries) = (next, tries + 1),
            None => break (source_start, score),
        }
    };
    tracing::info!(
        part = number,
        of = fetch.total,
        secs = crate::logging::secs(began.elapsed()),
        asked_again = tries,
        "part of the video downloaded"
    );
    Ok(Section {
        start,
        end,
        max_height: fetch.max_height,
        file: name.clone(),
        source_start,
        match_score,
    })
}

/// The site's own captions for a fetched video, downloaded once. `None` when
/// the video is a local file or the site has no captions for it.
pub fn fetch_captions(folder: &Path, manifest: &Manifest) -> Result<Option<PathBuf>> {
    let dest = folder.join(CAPTIONS_FILE);
    if dest.is_file() {
        return Ok(Some(dest));
    }
    if manifest.info.kind == Kind::File || !manifest.info.has_captions {
        return Ok(None);
    }
    let found = downloader_for(&manifest.info.origin).captions(
        &manifest.info.origin,
        manifest.info.spoken_language(),
        &dest,
    )?;
    Ok(found.then_some(dest))
}

/// Pads each range, keeps it inside the video, and joins ranges that touch.
pub fn plan_ranges(ranges: &[(f64, f64)], padding: f64, duration: f64) -> Vec<(f64, f64)> {
    let mut padded: Vec<(f64, f64)> = ranges
        .iter()
        .filter(|(start, end)| end > start)
        .map(|(start, end)| {
            (
                (start - padding).max(0.0),
                if duration > 0.0 {
                    (end + padding).min(duration)
                } else {
                    end + padding
                },
            )
        })
        .collect();
    padded.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in padded {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Finds the source time at a downloaded part's time zero.
///
/// A site hands back a part that starts near the time asked for, not on it.
/// The part's own sound is matched against the full audio already on disk,
/// which gives the true position to within a fraction of a frame.
fn align(section: &Path, audio: &Path, expected_start: f64) -> Result<(f64, f32)> {
    let probe = media::probe(section)?;
    let length = probe.duration.min(30.0);
    let needle = media::decode_mono(section, 0.0, length, MATCH_RATE)?;
    // The needle's first sample plays at `audio_start` on the part's own clock.
    let search = |reach: f64| -> Result<Option<(f64, f32)>> {
        let from = (expected_start - reach).max(0.0);
        let haystack = media::decode_mono(audio, from, length + 2.0 * reach, MATCH_RATE)?;
        Ok(media::find_offset(&haystack, &needle, MATCH_RATE as usize)
            .map(|(offset, score)| (from + offset - probe.audio_start, score)))
    };
    let near = search(NEAR)?;
    let found = match near {
        Some((_, score)) if score >= MIN_MATCH => near,
        _ => search(FAR)?
            .filter(|(_, score)| *score >= MIN_MATCH)
            .or(near),
    };
    match found {
        Some((start, score)) if score >= MIN_MATCH => Ok((start, score)),
        Some((_, score)) => Ok((expected_start, score)),
        None => Ok((expected_start, 0.0)),
    }
}

/// Where to ask for a part again, when the one that came back does not hold what is needed. `ask` is what was asked for,
/// `want` what the part is for, `landed` where the part really starts in the video and `length` how long it is. A part that
/// starts a little early, as a part cut at a stream's chunks does, is as asked for; one that is a long way off is asked for
/// again that much earlier or later. `None` when it will do.
fn ask_again(
    ask: (f64, f64),
    want: (f64, f64),
    landed: f64,
    length: f64,
    duration: f64,
) -> Option<(f64, f64)> {
    let slack = SECTION_PADDING + 1.0;
    if landed <= want.0 + slack && landed + length >= want.1 - slack {
        return None;
    }
    let shift = want.0 - landed;
    let start = (ask.0 + shift).max(0.0);
    let end = if duration > 0.0 {
        (ask.1 + shift).min(duration)
    } else {
        ask.1 + shift
    };
    (start < end && ((start - ask.0).abs() > 0.5 || (end - ask.1).abs() > 0.5))
        .then_some((start, end))
}

/// The saved details of a video that has been fetched into `folder`.
pub fn open(folder: &Path) -> Result<Manifest> {
    load(folder).ok_or_else(|| anyhow!("{} has not been fetched yet.", folder.display()))
}

fn load(folder: &Path) -> Option<Manifest> {
    paths::read_json(&folder.join("video.json"))
}

/// The saved manifest, but only when the files it names are still there.
fn load_complete(folder: &Path) -> Option<Manifest> {
    let manifest = load(folder)?;
    let present = |name: &str| folder.join(name).is_file();
    let audio_ok =
        manifest.info.kind == Kind::File || manifest.audio.as_deref().is_some_and(present);
    (present(&manifest.speech) && audio_ok).then_some(manifest)
}

fn save(folder: &Path, manifest: &Manifest) -> Result<()> {
    paths::write_atomic(
        &folder.join("video.json"),
        &serde_json::to_string_pretty(manifest)?,
    )
}

/// Which work folder each link seen so far belongs to.
fn links() -> BTreeMap<String, String> {
    paths::read_json(&paths::videos_dir().join("links.json")).unwrap_or_default()
}

fn remember_link(url: &str, key: &str) -> Result<()> {
    let mut all = links();
    all.insert(url.to_string(), key.to_string());
    paths::write_atomic(
        &paths::videos_dir().join("links.json"),
        &serde_json::to_string_pretty(&all)?,
    )
}

fn require_space(folder: &Path) -> Result<()> {
    match free_gb(folder) {
        Some(free_gb) if free_gb < MIN_FREE_GB => Err(no_space(free_gb).into()),
        _ => Ok(()),
    }
}

/// Free space on the disk holding `folder`, or `None` when it cannot be read.
fn free_gb(folder: &Path) -> Option<f64> {
    let mut command = Command::new("/bin/df");
    command.arg("-Pk").arg(folder);
    let out = run(&mut command, None, Duration::from_secs(10)).ok()?;
    parse_df(&out.stdout)
}

fn parse_df(text: &str) -> Option<f64> {
    let kilobytes: f64 = text
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    Some(kilobytes / 1024.0 / 1024.0)
}

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ *byte as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_part_covers_a_stretch_only_when_it_is_on_disk_tall_enough_and_holds_it() {
        let folder = crate::process::scratch("intake-covers");
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        std::fs::write(folder.join("sections/a.mp4"), "x").unwrap();
        let section = |max_height, file: &str| Section {
            start: 10.0,
            end: 60.0,
            max_height,
            file: file.into(),
            source_start: 10.0,
            match_score: 1.0,
        };
        let mut manifest = Manifest {
            info: VideoInfo {
                key: "k".into(),
                kind: Kind::Link,
                origin: "o".into(),
                title: "t".into(),
                channel: None,
                duration: 100.0,
                width: 1920,
                height: 1080,
                fps: 30.0,
                chapters: Vec::new(),
                has_captions: false,
                language: None,
            },
            audio: None,
            speech: "speech.wav".into(),
            sections: vec![
                section(720, "sections/a.mp4"),
                section(1080, "sections/gone.mp4"),
            ],
        };
        // The 1080 part is not on disk (yet) and the 720 one is too small.
        assert!(!manifest.covers(&folder, (20.0, 50.0), 1080));
        assert!(manifest.covers(&folder, (20.0, 50.0), 720));
        assert!(!manifest.covers(&folder, (5.0, 50.0), 720));
        manifest.sections[1].file = "sections/a.mp4".into();
        assert!(manifest.covers(&folder, (20.0, 50.0), 1080));
        // A file on this Mac is the whole picture.
        manifest.info.kind = Kind::File;
        manifest.sections.clear();
        assert!(manifest.covers(&folder, (0.0, 9999.0), 1080));
    }
    use super::*;
    use crate::process::scratch;

    #[test]
    fn a_work_folder_name_is_plain_and_never_too_long() {
        assert_eq!(link_key("YouTube", "abc_D-1"), "youtube-abc_D-1");
        assert_eq!(
            link_key("Generic", "../../etc/passwd"),
            "generic-______etc_passwd"
        );
        let long = link_key("Generic", &"x".repeat(5000));
        assert!(long.len() <= MOST_KEY && is_key(&long), "{long}");
        assert_ne!(
            long,
            link_key("Generic", &format!("{}y", "x".repeat(5000))),
            "two long ids stay two folders"
        );
        for key in ["youtube-abc", "twitch-clip-1", "file-00ff"] {
            assert!(is_key(key));
        }
        for bad in [
            "",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "a b",
            "x\0",
            &"a".repeat(101),
        ] {
            assert!(!is_key(bad), "{bad:?}");
        }
    }

    #[test]
    fn tells_a_link_from_a_file() {
        assert_eq!(
            parse_source(" https://youtu.be/abc ").unwrap(),
            Source::Link("https://youtu.be/abc".into())
        );
        let file = scratch("source").join("video.mp4");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            parse_source(file.to_str().unwrap()).unwrap(),
            Source::File(file.canonicalize().unwrap())
        );

        let err = parse_source("not-a-real-file.mp4").unwrap_err();
        assert_eq!(Problem::of(&err).code, Code::NotFound);
    }

    #[test]
    fn ranges_are_padded_kept_inside_the_video_and_joined() {
        let planned = plan_ranges(
            &[(100.0, 130.0), (5.0, 20.0), (135.0, 160.0), (590.0, 598.0)],
            10.0,
            600.0,
        );
        assert_eq!(planned, vec![(0.0, 30.0), (90.0, 170.0), (580.0, 600.0)]);
        assert_eq!(plan_ranges(&[(50.0, 40.0)], 10.0, 600.0), vec![]);
    }

    #[test]
    fn a_part_that_came_back_from_the_wrong_place_is_asked_for_again_where_it_will_land_right() {
        let want = (116.0, 207.0);
        // As asked, or starting up to a chunk early (the usual): it will do.
        assert_eq!(ask_again(want, want, 116.0, 91.0, 500.0), None);
        assert_eq!(ask_again(want, want, 106.5, 91.0, 500.0), None);
        // A minute late: ask a minute earlier, the same length.
        assert_eq!(
            ask_again(want, want, 176.0, 91.0, 500.0),
            Some((56.0, 147.0))
        );
        // Asked again, it came back 2 s early: that does.
        assert_eq!(ask_again((56.0, 147.0), want, 114.0, 91.0, 500.0), None);
        // Too early: ask later. Never before the start or past the end of the video.
        assert_eq!(
            ask_again(want, want, 40.0, 91.0, 500.0),
            Some((192.0, 283.0))
        );
        assert_eq!(
            ask_again((10.0, 100.0), (10.0, 100.0), 80.0, 90.0, 500.0),
            Some((0.0, 30.0))
        );
        assert_eq!(
            ask_again((420.0, 500.0), (420.0, 500.0), 300.0, 80.0, 500.0),
            None
        );
        // Asking again at the same place would change nothing.
        assert_eq!(ask_again(want, want, 116.0, 60.0, 500.0), None);
    }

    #[test]
    fn the_download_of_several_parts_at_once_reads_as_one_progress_that_never_goes_back() {
        // Ten parts, four already on disk, three on their way at half.
        let mut tally = Tally::new(10, 6);
        assert_eq!(tally.reading(), (5, 0.0));
        for job in 0..3 {
            tally.reach(job, 0.5);
        }
        // 4 + 1.5 parts' worth: in the sixth part, halfway.
        assert_eq!(tally.reading(), (6, 50.0));
        // A try that starts again from 0 does not take it back.
        tally.reach(1, 0.1);
        assert_eq!(tally.reading(), (6, 50.0));
        tally.reach(0, 1.0);
        tally.reach(1, 1.0);
        tally.reach(2, 1.0);
        assert_eq!(tally.reading(), (8, 0.0));
        for job in 3..6 {
            tally.reach(job, 1.0);
        }
        assert_eq!(tally.reading(), (10, 100.0));
        // The overall fraction a front end works out from it is parts' worth over parts.
        let mut tally = Tally::new(25, 25);
        tally.reach(0, 1.0);
        tally.reach(1, 0.25);
        tally.reach(2, 0.5);
        let (number, percent) = tally.reading();
        let fraction = ((number - 1) as f64 + f64::from(percent) / 100.0) / 25.0;
        assert!((fraction - 1.75 / 25.0).abs() < 1e-6, "{fraction}");
    }

    #[test]
    fn errors_read_as_plain_instructions() {
        assert_eq!(
            blocked("YouTube").to_string(),
            "YouTube blocked this download. Drop the video file in instead."
        );
        assert_eq!(
            no_space(0.75).to_string(),
            "Only 0.8 GB is free on this Mac. Clipkit needs at least 2 GB."
        );
    }

    #[test]
    fn reads_free_space_from_df() {
        let text = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s5 239362496 80000000 158334976 34% /System/Volumes/Data\n";
        assert!((parse_df(text).unwrap() - 151.0).abs() < 0.1);
        assert_eq!(parse_df("garbage"), None);
    }

    #[test]
    fn a_manifest_survives_saving_and_loading() {
        let folder = scratch("manifest");
        let manifest = Manifest {
            info: VideoInfo {
                key: "youtube-abc".into(),
                kind: Kind::Link,
                origin: "https://youtu.be/abc".into(),
                title: "T".into(),
                channel: None,
                duration: 60.0,
                width: 1920,
                height: 1080,
                fps: 30.0,
                chapters: vec![],
                has_captions: true,
                language: Some("en".into()),
            },
            audio: Some("audio.m4a".into()),
            speech: SPEECH_FILE.into(),
            sections: vec![Section {
                start: 0.0,
                end: 30.0,
                max_height: 1080,
                file: "sections/a.mp4".into(),
                source_start: -0.12,
                match_score: 0.97,
            }],
        };
        save(&folder, &manifest).unwrap();
        assert_eq!(load(&folder), Some(manifest.clone()));
        // The sound files are not there, so the folder does not count as fetched.
        assert_eq!(load_complete(&folder), None);
        std::fs::write(folder.join("audio.m4a"), "").unwrap();
        std::fs::write(folder.join(SPEECH_FILE), "").unwrap();
        assert_eq!(load_complete(&folder), Some(manifest));
    }
}
