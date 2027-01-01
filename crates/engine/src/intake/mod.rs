//! Getting a video into the engine, downloading as little as possible.
//!
//! A link first gives up only its sound, which is all the transcript and the
//! clip picker need. The picture is fetched later, and only for the ranges that
//! became clips. A local file is read where it is.

pub mod chapters;
pub mod chatlog;
pub mod kick;
pub mod media;
mod pool;
pub mod route;
pub mod twitch;
pub mod ytdlp;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

use crate::export::size::picture_for;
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

pub(crate) fn geo_blocked() -> Problem {
    Problem::new(
        Code::GeoBlocked,
        "This video is not available in your country.",
    )
    .fix("Drop the video file in instead.")
}

/// The site is turning this Mac's downloads away for a while (too many requests).
pub(crate) fn rate_limited(site: &str) -> Problem {
    Problem::new(
        Code::Busy,
        format!("{site} is limiting downloads from this Mac for now."),
    )
    .fix("Wait a while (up to an hour) and try again, or drop the video file in instead.")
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
        Code::TooLong,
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

    /// How far the download has got, 0 to 1, over all its parts. A download of one thing (the sound) says only its percent.
    pub fn fraction(&self) -> Option<f64> {
        let percent = f64::from(self.percent?) / 100.0;
        match self.part {
            Some((number, of)) => {
                Some(((number.saturating_sub(1)) as f64 + percent) / of.max(1) as f64)
            }
            None => (self.step == Step::Download).then_some(percent),
        }
        .map(|fraction| fraction.clamp(0.0, 1.0))
    }

    /// The line to show for a download of parts: which part it is at.
    pub fn parts_note(&self) -> Option<String> {
        let (number, of) = self.part?;
        Some(format!("Downloading the video: part {number} of {of}"))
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
    /// What the site says the video is about, cut short: names and subjects for the speech model to listen for, and for proofreading.
    #[serde(default)]
    pub description: Option<String>,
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
    /// The least height asked for (0: none). Parts fetched before it was asked for hold 0.
    #[serde(default)]
    pub min_height: u32,
    /// Relative to the work folder for a download; the full path for a local file.
    pub file: String,
    /// The source time at this file's time zero: source time = file time + this.
    pub source_start: f64,
    /// How well the file's sound lined up with the full audio, 0 to 1.
    pub match_score: f32,
}

/// How tall a picture to download: no taller than `max_height`, and not shorter than `min_height` while the site has one (0: no
/// floor). The floor is only there for a wide picture, which a site scales down to its width and so makes short (see
/// [`size::picture_for`](crate::export::size::picture_for)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub max_height: u32,
    pub min_height: u32,
}

impl Want {
    /// No floor: the usual ask.
    pub fn up_to(max_height: u32) -> Self {
        Self {
            max_height,
            min_height: 0,
        }
    }
}

impl Section {
    /// Whether this part was fetched at least as tall as `want` asks.
    pub(crate) fn meets(&self, want: Want) -> bool {
        self.max_height >= want.max_height && self.min_height >= want.min_height
    }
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
    /// `audio` is not fit to be heard (Clipkit Cloud keeps a small mono copy, for speech to text): an export takes the
    /// voice from the part of the video its picture comes from, which holds the sound as the video has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice_in_parts: bool,
}

impl Manifest {
    /// Whether a part of the video that is on disk, fetched tall enough for a frame `frame_width` wide, holds `start` to `end`. A
    /// local file is the picture itself, whole, at whatever size it is.
    pub fn covers(&self, folder: &Path, (start, end): (f64, f64), frame_width: u32) -> bool {
        let want = picture_for(&self.info, frame_width);
        self.info.kind == Kind::File
            || self.sections.iter().any(|section| {
                section.meets(want)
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
    /// Saves the stretch `range` (start and end, in seconds) of picture and sound to `dest`, as tall as `want` says. Several run at once, and setting `cancel`
    /// stops the download.
    fn section(
        &self,
        url: &str,
        range: (f64, f64),
        want: Want,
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
    fetch_within(input, None, on_progress)
}

/// A link longer than its caller takes; nothing of it was downloaded.
#[derive(Debug)]
pub struct OverLimit {
    pub seconds: f64,
}

impl std::fmt::Display for OverLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "This video is {} minutes long, which is longer than can be made.", (self.seconds / 60.0).ceil())
    }
}

impl std::error::Error for OverLimit {}

/// `fetch`, refusing a link longer than `most_seconds` as soon as the site says how long it is. A file is not looked at.
pub fn fetch_within(input: &str, most_seconds: Option<f64>, on_progress: &mut dyn FnMut(Progress)) -> Result<(PathBuf, Manifest)> {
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
            fetch_link(&url, most_seconds, on_progress)
        }
    }
}

/// A video's title without bringing it in: a file's name, the title of a video already fetched, or else what the site says (one
/// quick request). `None` when it cannot be told.
pub fn peek_title(input: &str) -> Option<String> {
    match parse_source(input).ok()? {
        Source::File(path) => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned()),
        Source::Link(url) => links()
            .get(&url)
            .and_then(|key| load(&paths::videos_dir().join(key)))
            .map(|manifest| manifest.info.title)
            .or_else(|| downloader_for(&url).info(&url).ok().map(|info| info.title)),
    }
    .filter(|title| !title.trim().is_empty())
}

/// How long a video is, in seconds, without bringing it in: a file's own length, the length of a video already fetched, or else what the site says.
pub fn peek_duration(input: &str) -> Option<f64> {
    match parse_source(input).ok()? {
        Source::File(path) => media::probe(&path).ok().map(|probe| probe.duration),
        Source::Link(url) => links()
            .get(&url)
            .and_then(|key| load(&paths::videos_dir().join(key)))
            .map(|manifest| manifest.info.duration)
            .or_else(|| downloader_for(&url).info(&url).ok().map(|info| info.duration)),
    }
    .filter(|seconds| *seconds > 0.0)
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
        min_height: 0,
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
            description: None,
            language: None,
        },
        audio: None,
        speech: SPEECH_FILE.into(),
        sections: if probe.has_video {
            vec![whole]
        } else {
            Vec::new()
        },
        voice_in_parts: false,
    };
    save(&folder, &manifest)?;
    Ok((folder, manifest))
}

fn fetch_link(url: &str, most_seconds: Option<f64>, on_progress: &mut dyn FnMut(Progress)) -> Result<(PathBuf, Manifest)> {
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
    if most_seconds.is_some_and(|most| info.duration > most) {
        return Err(OverLimit { seconds: info.duration }.into());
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
        voice_in_parts: false,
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
    frame_width: u32,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Manifest> {
    fetch_sections_as_they_come(
        folder,
        ranges,
        frame_width,
        cancel,
        on_progress,
        &mut |_| {},
    )
}

/// Like [`fetch_sections`], and `on_part` is given the manifest each time a part has arrived (and once at the start, with what
/// is on disk already), so that what needs only a part can begin while the others are still coming.
pub fn fetch_sections_as_they_come(
    folder: &Path,
    ranges: &[(f64, f64)],
    frame_width: u32,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
    on_part: &mut dyn FnMut(&Manifest),
) -> Result<Manifest> {
    let mut manifest = open(folder)?;
    if manifest.info.kind == Kind::File {
        on_part(&manifest);
        return Ok(manifest); // the file itself is the picture
    }
    let audio = folder.join(
        manifest
            .audio
            .as_deref()
            .ok_or_else(|| anyhow!("the audio is missing"))?,
    );
    let downloader = downloader_for(&manifest.info.origin);
    let want = picture_for(&manifest.info, frame_width);
    let (stretches, planned) = stretches_to_fetch(&manifest, folder, ranges, frame_width);
    tracing::info!(
        stretches,
        to_fetch = planned.len(),
        max_height = want.max_height,
        min_height = want.min_height,
        "video parts: what the clips need, and how many parts that leaves to download"
    );
    std::fs::create_dir_all(folder.join("sections"))?;
    let parts: Vec<Part> = planned
        .iter()
        .copied()
        .enumerate()
        .map(|(index, (start, end))| Part {
            number: index + 1,
            start,
            end,
            name: format!(
                "sections/{:08}-{:08}-{}.mp4",
                (start * 1000.0).round() as u64,
                (end * 1000.0).round() as u64,
                part_height_name(want)
            ),
        })
        .collect();
    // Said before anything else, so that whoever follows the progress knows there is a download to wait for from the start.
    if !parts.is_empty() {
        on_progress(Progress {
            part: Some((1, planned.len())),
            percent: Some(0.0),
            ..Progress::step(Step::Download)
        });
    }
    on_part(&manifest);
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
                    want,
                    video_seconds,
                    total,
                },
                stop,
                report,
            )
        },
        |update| {
            let detail = match update {
                Update::Started(job) => {
                    tally.started(job, parts[job].end - parts[job].start, Instant::now());
                    return Ok(());
                }
                Update::Tick => {
                    if !tally.tick(Instant::now()) {
                        return Ok(());
                    }
                    String::new()
                }
                Update::Progress(job, progress) => {
                    let Some(percent) = progress.percent else {
                        return Ok(());
                    };
                    tally.reach(job, f64::from(percent) / 100.0);
                    progress.detail
                }
                Update::Done(job, section) => {
                    tally.finished(job, Instant::now());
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

/// The height part of a part's file name: the tallest asked for, and the shortest when there is a floor, so that a part fetched
/// with a floor never takes the place of one fetched without.
fn part_height_name(want: Want) -> String {
    match want.min_height {
        0 => want.max_height.to_string(),
        min => format!("{}-from-{min}", want.max_height),
    }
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
    want: Want,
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
    /// When each part that is being fetched began, and how many seconds of video it holds.
    running: Vec<Option<(Instant, f64)>>,
    /// How long the parts that arrived took for each second of video in them.
    pace: Vec<f64>,
}

/// How long a part has been seen to take to download for each second of video it holds, until parts have been downloaded to tell.
const GUESS_SECS_PER_VIDEO_SEC: f64 = 0.6;
/// How far the clock alone takes a part: the last of it is only for the part arriving.
const MOST_GUESSED: f64 = 0.95;
/// A change of this much of the whole is the least worth telling when only the clock moved.
const WORTH_TELLING: f64 = 0.002;

impl Tally {
    fn new(total: usize, to_fetch: usize) -> Self {
        Self {
            total,
            worth: total.saturating_sub(to_fetch) as f64,
            share: vec![0.0; to_fetch],
            running: vec![None; to_fetch],
            pace: Vec::new(),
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

    /// Part `job` began, and holds `video_seconds` of the video.
    fn started(&mut self, job: usize, video_seconds: f64, now: Instant) {
        self.running[job] = Some((now, video_seconds.max(1.0)));
    }

    /// Part `job` has arrived: how long it took says how long the others will.
    fn finished(&mut self, job: usize, now: Instant) {
        if let Some((began, video_seconds)) = self.running[job].take() {
            self.pace
                .push(now.duration_since(began).as_secs_f64() / video_seconds);
        }
        self.reach(job, 1.0);
    }

    /// Moves every part that is running on by the clock. A download of a stretch cut out of a stream says nothing of how far it
    /// is until it is done, so without this the bar stands still for as long as the part takes. What a part really says is
    /// never taken back. Says whether the whole moved enough to be worth telling.
    fn tick(&mut self, now: Instant) -> bool {
        let rate = if self.pace.is_empty() {
            GUESS_SECS_PER_VIDEO_SEC
        } else {
            self.pace.iter().sum::<f64>() / self.pace.len() as f64
        };
        let before = self.worth;
        for job in 0..self.running.len() {
            if let Some((began, video_seconds)) = self.running[job] {
                let expected = (video_seconds * rate).max(1.0);
                let elapsed = now.duration_since(began).as_secs_f64();
                self.reach(job, MOST_GUESSED * (1.0 - (-elapsed / expected).exp()));
            }
        }
        (self.worth - before) / self.total.max(1) as f64 >= WORTH_TELLING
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
        max_height = fetch.want.max_height,
        min_height = fetch.want.min_height,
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
        downloader.section(fetch.origin, ask, fetch.want, &dest, stop, report)?;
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
        max_height: fetch.want.max_height,
        min_height: fetch.want.min_height,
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

/// How many stretches of the video the `ranges` need, and the parts to download for the ones no part on disk holds. A stretch that a
/// part on disk holds is not fetched again even when it lies next to one that is not: parts fetched for other clips on other days
/// do not make a joined stretch that none of them holds, which would be fetched all over again.
fn stretches_to_fetch(
    manifest: &Manifest,
    folder: &Path,
    ranges: &[(f64, f64)],
    frame_width: u32,
) -> (usize, Vec<(f64, f64)>) {
    let wanted = pad_ranges(ranges, SECTION_PADDING, manifest.info.duration);
    let count = wanted.len();
    let missing = wanted
        .into_iter()
        .filter(|&range| !manifest.covers(folder, range, frame_width))
        .collect();
    (count, merge_ranges(missing))
}

/// Pads each range and keeps it inside the video.
fn pad_ranges(ranges: &[(f64, f64)], padding: f64, duration: f64) -> Vec<(f64, f64)> {
    ranges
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
        .collect()
}

/// Joins ranges that touch.
fn merge_ranges(mut ranges: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Pads each range, keeps it inside the video, and joins ranges that touch.
pub fn plan_ranges(ranges: &[(f64, f64)], padding: f64, duration: f64) -> Vec<(f64, f64)> {
    merge_ranges(pad_ranges(ranges, padding, duration))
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

/// Writes down that the downloaded parts of a link's picture are gone (the person freed the space): the next job that needs a
/// picture downloads it again. A local file's picture is the person's own file, which is never listed as gone.
pub fn forget_sections(folder: &Path) -> Result<()> {
    let Some(mut manifest) = load(folder) else {
        return Ok(());
    };
    if manifest.info.kind == Kind::File || manifest.sections.is_empty() {
        return Ok(());
    }
    manifest.sections.clear();
    save(folder, &manifest)
}

/// Removes the downloaded parts that another part of a taller picture holds whole: the parts fetched to look at a stretch (at 720p) once the clip made from it
/// has its 1080p part. The video's record no longer lists them. Returns how many bytes were given back. A local file's picture is left alone.
pub fn drop_superseded(folder: &Path) -> Result<u64> {
    let Some(mut manifest) = load(folder) else {
        return Ok(0);
    };
    if manifest.info.kind == Kind::File {
        return Ok(0);
    }
    let all = manifest.sections.clone();
    let (mut freed, before) = (0, all.len());
    manifest.sections.retain(|section| {
        let held_taller = all.iter().any(|other| {
            other.file != section.file
                && other.max_height > section.max_height
                && other.start <= section.start + 0.001
                && other.end >= section.end - 0.001
                && folder.join(&other.file).is_file()
        });
        if !held_taller {
            return true;
        }
        let file = folder.join(&section.file);
        freed += std::fs::metadata(&file).map_or(0, |meta| meta.len());
        let _ = std::fs::remove_file(&file);
        false
    });
    if manifest.sections.len() != before {
        save(folder, &manifest)?;
    }
    Ok(freed)
}

/// Gives back the downloaded parts of a link's picture that hold nothing of `keep` (stretches of the source, in seconds): their files are
/// removed and the video's record no longer lists them, so that a job that needs one fetches it again. A local file's picture is the
/// person's own file and is left alone. Returns how many bytes were given back.
pub fn keep_sections_of(folder: &Path, keep: &[(f64, f64)]) -> Result<u64> {
    let Some(mut manifest) = load(folder) else {
        return Ok(0);
    };
    if manifest.info.kind == Kind::File {
        return Ok(0);
    }
    let (mut freed, before) = (0, manifest.sections.len());
    manifest.sections.retain(|section| {
        if keep.iter().any(|(from, to)| section.start < *to && section.end > *from) {
            return true;
        }
        let file = folder.join(&section.file);
        freed += std::fs::metadata(&file).map_or(0, |meta| meta.len());
        let _ = std::fs::remove_file(&file);
        false
    });
    if manifest.sections.len() != before {
        save(folder, &manifest)?;
    }
    Ok(freed)
}

/// Takes a video's link out of the list of links seen, so that its folder is not looked for.
pub fn forget_links_to(key: &str) -> Result<()> {
    let mut all = links();
    let before = all.len();
    all.retain(|_, kept| kept != key);
    if all.len() == before {
        return Ok(());
    }
    paths::write_atomic(
        &paths::videos_dir().join("links.json"),
        &serde_json::to_string_pretty(&all)?,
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
pub fn free_gb(folder: &Path) -> Option<f64> {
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
            min_height: 0,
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
                description: None,
                language: None,
            },
            audio: None,
            speech: "speech.wav".into(),
            sections: vec![
                section(720, "sections/a.mp4"),
                section(1080, "sections/gone.mp4"),
            ],
            voice_in_parts: false,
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

    #[test]
    fn a_wide_video_is_refetched_once_when_its_part_was_fetched_without_the_floor() {
        let folder = crate::process::scratch("intake-covers-wide");
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        std::fs::write(folder.join("sections/a.mp4"), "x").unwrap();
        let mut manifest = Manifest {
            info: VideoInfo {
                key: "k".into(),
                kind: Kind::Link,
                origin: "o".into(),
                title: "t".into(),
                channel: None,
                duration: 100.0,
                width: 3840,
                height: 1608,
                fps: 24.0,
                chapters: Vec::new(),
                has_captions: false,
                description: None,
                language: None,
            },
            audio: None,
            speech: "speech.wav".into(),
            sections: vec![Section {
                start: 0.0,
                end: 100.0,
                max_height: 1080,
                min_height: 0,
                file: "sections/a.mp4".into(),
                source_start: 0.0,
                match_score: 1.0,
            }],
            voice_in_parts: false,
        };
        // The part from before the floor is 1920 x 804: not enough rows for a 1080 frame.
        assert!(!manifest.covers(&folder, (10.0, 20.0), 1080));
        // What is asked for now, once fetched, is not asked for again even when the site had nothing taller.
        manifest.sections[0].max_height = 1094;
        manifest.sections[0].min_height = 1026;
        assert!(manifest.covers(&folder, (10.0, 20.0), 1080));
        assert_eq!(part_height_name(Want::up_to(1080)), "1080");
        assert_eq!(
            part_height_name(picture_for(&manifest.info, 1080)),
            "1094-from-1026"
        );
        // A section written before there was a floor still loads.
        let old: Section = serde_json::from_str(
            r#"{"start":0.0,"end":1.0,"max_height":1080,"file":"f","source_start":0.0,"match_score":1.0}"#,
        )
        .unwrap();
        assert_eq!(old.min_height, 0);
    }

    #[test]
    fn parts_on_disk_for_neighbouring_clips_are_not_fetched_again_as_one_joined_stretch() {
        let folder = crate::process::scratch("intake-stretches");
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        let mut sections = Vec::new();
        // Two clips 30 s apart were fetched on different days: a part for each.
        for (start, end) in [(90.0, 140.0), (170.0, 220.0)] {
            let file = format!("sections/{start}.mp4");
            std::fs::write(folder.join(&file), "x").unwrap();
            sections.push(Section {
                start,
                end,
                max_height: 1080,
                min_height: 0,
                file,
                source_start: start,
                match_score: 1.0,
            });
        }
        let manifest = Manifest {
            info: VideoInfo {
                key: "k".into(),
                kind: Kind::Link,
                origin: "o".into(),
                title: "t".into(),
                channel: None,
                duration: 1000.0,
                width: 1920,
                height: 1080,
                fps: 30.0,
                chapters: Vec::new(),
                has_captions: false,
                description: None,
                language: None,
            },
            audio: None,
            speech: "speech.wav".into(),
            sections,
            voice_in_parts: false,
        };
        // The clips are 100 to 130 and 180 to 210; padded they are 90 to 140 and 170 to 220, which do not touch, but with a
        // clip between them (140 to 170) they would join into one stretch that no single part holds.
        let ranges = [(100.0, 130.0), (180.0, 210.0)];
        assert_eq!(
            stretches_to_fetch(&manifest, &folder, &ranges, 1080),
            (2, vec![])
        );
        let joined = [(100.0, 130.0), (140.0, 170.0), (180.0, 210.0)];
        // Only the clip in between is missing, and only it is fetched (with its padding, which joins the others' edges).
        let (count, missing) = stretches_to_fetch(&manifest, &folder, &joined, 1080);
        assert_eq!((count, missing.len()), (3, 1));
        assert_eq!(missing[0], (130.0, 180.0));
        // A 4K frame of a video that is 1080p asks for no more than the video has, which the parts are: nothing is fetched again.
        assert_eq!(stretches_to_fetch(&manifest, &folder, &ranges, 2160).1.len(), 0);
        // A taller picture than the parts hold, of a video that has one, is fetched whole.
        let mut uhd = manifest.clone();
        (uhd.info.width, uhd.info.height) = (3840, 2160);
        assert_eq!(stretches_to_fetch(&uhd, &folder, &ranges, 2160).1.len(), 2);
    }

    #[test]
    fn a_downloads_progress_is_a_fraction_over_all_its_parts_or_the_sounds_own_percent() {
        let part = |part, percent| Progress {
            part,
            percent: Some(percent),
            ..Progress::step(Step::Download)
        };
        assert_eq!(part(Some((3, 4)), 50.0).fraction(), Some(0.625));
        // The sound of the video is one download: its percent is all there is.
        assert_eq!(part(None, 40.0).fraction(), Some(0.4));
        assert_eq!(Progress::step(Step::Download).fraction(), None);
        assert_eq!(
            Progress {
                percent: Some(10.0),
                ..Progress::step(Step::Audio)
            }
            .fraction(),
            None
        );
        assert_eq!(
            part(Some((4, 14)), 0.0).parts_note().as_deref(),
            Some("Downloading the video: part 4 of 14")
        );
        assert_eq!(part(None, 10.0).parts_note(), None);
    }

    use super::*;
    use crate::process::scratch;

    #[test]
    fn a_part_that_says_nothing_of_how_far_it_is_is_moved_on_by_the_clock_and_never_taken_back() {
        let began = Instant::now();
        let at = |secs: f64| began + Duration::from_secs_f64(secs);
        let mut tally = Tally::new(2, 2);
        tally.started(0, 60.0, at(0.0));
        tally.started(1, 30.0, at(0.0));
        // Guessed at 0.6 s for each second of video: the 30 s part in about 18 s, the 60 s one in about 36 s.
        let mut seen = vec![tally.worth];
        for secs in [2.0, 6.0, 12.0, 20.0, 30.0, 45.0] {
            assert!(tally.tick(at(secs)), "the clock moved it at {secs} s");
            seen.push(tally.worth);
        }
        assert!(
            seen.windows(2).all(|pair| pair[1] > pair[0]),
            "it stood still: {seen:?}"
        );
        // Never all of it: the last of a part is for the part arriving.
        assert!(tally.worth < 2.0 * MOST_GUESSED + 1e-9, "{}", tally.worth);
        // What a part really says is kept, and a smaller guess does not take it back.
        let before = tally.worth;
        tally.reach(0, 0.99);
        assert!(tally.worth >= before);
        let kept = tally.worth;
        tally.reach(0, 0.5);
        assert_eq!(tally.worth, kept);
        // The part that arrived tells how long the next ones take: here 10 s for 30 s of video.
        tally.finished(1, at(50.0));
        assert_eq!(tally.share[1], 1.0);
        assert!((tally.pace[0] - 50.0 / 30.0).abs() < 1e-9);
        // A part that has arrived is not moved on again, and with nothing running the clock changes nothing.
        tally.finished(0, at(51.0));
        assert!(!tally.tick(at(80.0)));
        assert_eq!(tally.reading(), (2, 100.0));
    }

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
                description: None,
                language: Some("en".into()),
            },
            audio: Some("audio.m4a".into()),
            speech: SPEECH_FILE.into(),
            sections: vec![Section {
                start: 0.0,
                end: 30.0,
                max_height: 1080,
                min_height: 0,
                file: "sections/a.mp4".into(),
                source_start: -0.12,
                match_score: 0.97,
            }],
            voice_in_parts: false,
        };
        save(&folder, &manifest).unwrap();
        assert_eq!(load(&folder), Some(manifest.clone()));
        // The parts that hold nothing of what is kept are given back, file and record; the one that holds some of it stays.
        let mut more = manifest.clone();
        more.sections.push(Section { start: 100.0, end: 140.0, file: "sections/b.mp4".into(), ..manifest.sections[0].clone() });
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        std::fs::write(folder.join("sections/a.mp4"), vec![0u8; 300]).unwrap();
        std::fs::write(folder.join("sections/b.mp4"), vec![0u8; 500]).unwrap();
        save(&folder, &more).unwrap();
        assert_eq!(keep_sections_of(&folder, &[(20.0, 50.0)]).unwrap(), 500);
        assert!(folder.join("sections/a.mp4").is_file() && !folder.join("sections/b.mp4").exists());
        assert_eq!(load(&folder), Some(manifest.clone()));
        assert_eq!(keep_sections_of(&folder, &[(20.0, 50.0)]).unwrap(), 0, "nothing more to give back");
        // A part fetched at 720p to look at a stretch is given back once a 1080p part holds the whole of it; a part nothing taller holds stays.
        let mut tall = manifest.clone();
        tall.sections = vec![
            Section { max_height: 720, file: "sections/small.mp4".into(), ..manifest.sections[0].clone() },
            Section { max_height: 1080, start: -5.0, end: 35.0, file: "sections/big.mp4".into(), ..manifest.sections[0].clone() },
            Section { max_height: 720, start: 200.0, end: 230.0, file: "sections/alone.mp4".into(), ..manifest.sections[0].clone() },
        ];
        for (name, size) in [("small", 100), ("big", 400), ("alone", 50)] {
            std::fs::write(folder.join(format!("sections/{name}.mp4")), vec![0u8; size]).unwrap();
        }
        save(&folder, &tall).unwrap();
        assert_eq!(drop_superseded(&folder).unwrap(), 100);
        assert!(!folder.join("sections/small.mp4").exists() && folder.join("sections/big.mp4").is_file() && folder.join("sections/alone.mp4").is_file());
        assert_eq!(load(&folder).unwrap().sections.len(), 2);
        assert_eq!(drop_superseded(&folder).unwrap(), 0);
        save(&folder, &manifest).unwrap();
        std::fs::remove_file(folder.join("sections/a.mp4")).unwrap();
        // The sound files are not there, so the folder does not count as fetched.
        assert_eq!(load_complete(&folder), None);
        std::fs::write(folder.join("audio.m4a"), "").unwrap();
        std::fs::write(folder.join(SPEECH_FILE), "").unwrap();
        assert_eq!(load_complete(&folder), Some(manifest));
    }
}
