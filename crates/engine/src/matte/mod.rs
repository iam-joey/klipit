//! The matte of a clip: which pixels of its picture are a person, for the looks that put something between the person and what is behind them (words
//! behind the speaker, a white outline round them).
//!
//! It is made once for a clip, from the frames the clip keeps, by the person segmentation that is part of macOS ([`vision`]): nothing ships for it and
//! nothing is fetched. Where there is no Vision (Linux, Windows) or when `CLIPKIT_VISION=onnx` says so, a small open network does it instead ([`onnx`]; it
//! is fetched the first time and kept in the data folder). Both are a [`Segment`], and what is kept does not depend on which made it. What is kept, in the `mattes` folder of the video's work folder beside the clip's other files, is a small grey video with one
//! frame for each frame of the clip (white where a person is) and a file of facts about it. A clip whose style needs no matte never has one made, and
//! a new style for a clip that has one draws from the file: the matte depends on the picture and on what is kept of it, not on the look.
//!
//! A matte is not always good: a stretch with nobody in it, or where the cut-out is unsure of most of what it found, is noted as `poor` in the facts, and the
//! looks draw such a stretch the way they would with no matte at all (the words where the face rules put them, no outline). A matte that cannot be made at
//! all (the network cannot be fetched and is not there) is every stretch poor.

pub mod onnx;
#[cfg(target_os = "macos")]
mod vision;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clips::ClipFile;
use crate::export::batch::reach;
use crate::export::plan::{Reading, Standing};
use crate::export::source::{frame_spans, probe, total_frames, FrameSpan, Picture};
use crate::export::{encode, Cancel};
use crate::intake::media::{guard_inputs, tool};
use crate::intake::{fnv1a, Manifest};
use crate::layouts::cuts;
use crate::layouts::scan::part_for;
use crate::paths;
use crate::process::stream_chunks;
use crate::vision::{self as backend, Backend};

/// Cuts the people out of pictures of one size, one after the other.
pub trait Segment {
    /// How much of each pixel of `bgra` (blue, green, red and an unused byte for each pixel) is a person, 0 to 255, written into `out`, which is as big
    /// as the picture.
    fn matte(&self, bgra: &[u8], out: &mut [u8]) -> Result<()>;
    /// How long the cut-out itself has taken so far, of all the time a matte takes (for the log).
    fn asked(&self) -> Duration;
}

/// The person cut-out `which` for pictures of `width` x `height`.
pub fn segmenter(which: Backend, width: usize, height: usize) -> Result<Box<dyn Segment>> {
    match which {
        #[cfg(target_os = "macos")]
        Backend::Vision => Ok(Box::new(vision::Segmenter::new(width, height)?)),
        #[cfg(not(target_os = "macos"))]
        Backend::Vision => Err(anyhow!("Apple's Vision is only on a Mac")),
        Backend::Onnx => Ok(Box::new(onnx::Segmenter::new(width, height)?)),
    }
}

/// The folder of a video's work folder that holds the mattes of its clips.
pub const FOLDER: &str = "mattes";
/// Raised when a matte made before would not be the one made now.
const VERSION: u32 = 3;
/// The widest a matte is (pixels): enough for the edge of a head that fills the frame, and a quarter of the work of the full picture.
const WIDEST: u32 = 960;
/// A long clip takes a couple of minutes; this is only for a program that hangs.
const LIMIT: Duration = Duration::from_secs(1800);
/// A frame with less of it than this covered by people has nobody in it.
const NOBODY: f64 = 0.012;
/// A frame where more than this share of what Vision found is neither clearly a person nor clearly not is one it is unsure of.
const UNSURE: f64 = 0.45;
/// And so is one where this much of the whole picture is neither: people far from the camera that it half sees, however sure it is of someone near.
const UNSURE_AREA: f64 = 0.08;
/// And a frame where a person covers more than this much of the picture has no one to cut out of it: a matte that is solid (Vision filled it, or the
/// picture is one face-sized block) hides the words behind it as a plain rectangle of the camera picture does, so it is no better than no matte.
const FILLED: f64 = 0.97;
/// How often the one who waits is told how far the matte has got, in frames.
const TELL_EVERY: i64 = 12;

/// What is known of a clip's matte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    /// What it was made from (see [`made_from`]).
    pub made_from: String,
    pub frames: i64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    /// The stretches of the clip (seconds on its own clock, from and to) where the matte is not good enough to draw with: whole camera shots.
    pub poor: Vec<(f64, f64)>,
    /// How much of the picture is a person, on average over the clip.
    pub covered: f64,
    /// How long it took to make, in seconds.
    pub took: f64,
}

impl Facts {
    /// How much of the clip the matte is poor for, from 0 to 1.
    pub fn poor_share(&self) -> f64 {
        let seconds = self.frames as f64 / self.fps.max(1.0);
        if seconds <= 0.0 {
            return 1.0;
        }
        (self.poor.iter().map(|(from, to)| to - from).sum::<f64>() / seconds).clamp(0.0, 1.0)
    }
}

/// A clip's matte as the export reads it: the grey video and the facts about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub file: PathBuf,
    pub facts: Facts,
}

impl Held {
    pub fn standing(&self) -> Standing<'_> {
        Standing {
            file: &self.file,
            width: self.facts.width,
            height: self.facts.height,
            poor: &self.facts.poor,
        }
    }

    /// What tells this matte from another, for whatever keeps something made with it: the caption pictures (where the words go depends on its poor
    /// stretches), an exported file, a piece of a draft.
    pub fn print(&self) -> String {
        format!(
            "{}|{}",
            self.facts.made_from,
            crate::export::batch::file_stamp(&self.file)
        )
    }

    /// Whether the matte has a frame for each frame of the clip as `picture` gives them. A picture of another frame rate (a 4K download, a low fallback) has
    /// other frames, and a matte even one frame off would put the words on the speaker's face: such a matte is not drawn with.
    pub fn fits(&self, clip: &ClipFile, picture: &Picture) -> bool {
        (self.facts.fps - picture.fps_value()).abs() < 0.01
            && self.facts.frames == total_frames(&frame_spans(clip, picture))
    }
}

/// Where a clip stands with its matte.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// The clip's style draws with no matte.
    NotNeeded,
    /// Its style draws with one and it has none that was made from the clip as it is: every look falls back, as if all of the clip were poor.
    Missing,
    Held(Held),
}

impl State {
    pub fn held(&self) -> Option<&Held> {
        match self {
            State::Held(held) => Some(held),
            _ => None,
        }
    }

    /// The matte to draw with from `picture`: the clip's, when it has one and it fits that picture's frames.
    pub fn for_picture(&self, clip: &ClipFile, picture: &Picture) -> Option<&Held> {
        self.held().filter(|held| {
            let fits = held.fits(clip, picture);
            if !fits {
                tracing::warn!(clip = clip.id, "the clip's matte was made from other frames than this picture has, so the look is drawn without it");
            }
            fits
        })
    }

    /// The stretches of the clip (seconds) where nothing can be put behind the speaker, for a clip whose style draws with a matte: its matte's poor ones, or
    /// all of the clip when it has none. `None` for a clip that draws with no matte.
    pub fn poor(&self, clip: &ClipFile) -> Option<Vec<(f64, f64)>> {
        match self {
            State::NotNeeded => None,
            State::Missing => Some(vec![(0.0, clip.seconds().max(0.0) + 1.0)]),
            State::Held(held) => Some(held.facts.poor.clone()),
        }
    }

    /// How much of the clip that is, from 0 to 1.
    pub fn poor_share(&self) -> Option<f64> {
        match self {
            State::NotNeeded => None,
            State::Missing => Some(1.0),
            State::Held(held) => Some(held.facts.poor_share()),
        }
    }
}

/// The matte video of the clip `id` in the video's work folder `folder`.
pub fn file(folder: &Path, id: &str) -> PathBuf {
    folder.join(FOLDER).join(format!("{id}.mp4"))
}

fn facts_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(FOLDER).join(format!("{id}.json"))
}

/// Takes away the matte of the clip `id`, with the clip.
pub fn remove(folder: &Path, id: &str) {
    let _ = std::fs::remove_file(file(folder, id));
    let _ = std::fs::remove_file(facts_file(folder, id));
}

/// What a matte is made from, boiled down: the video and the stretches of it the clip keeps. Not the clip's look, and not which download of the picture
/// it was read from (one with other frames is found out when it is drawn with: [`Held::fits`]).
fn made_from(clip: &ClipFile) -> String {
    let kept: Vec<(i64, i64)> = clip
        .kept
        .iter()
        .map(|span| {
            (
                (span.start * 1000.0).round() as i64,
                (span.end * 1000.0).round() as i64,
            )
        })
        .collect();
    format!(
        "{:016x}",
        fnv1a(
            json!({"v": VERSION, "video": clip.video.key, "kept": kept})
                .to_string()
                .as_bytes()
        )
    )
}

/// Where `clip` stands with its matte: the one place that says whether its style draws with one ([`crate::clips::Recipe::draws_with_matte`]) and reads what is kept.
pub fn of(folder: &Path, clip: &ClipFile) -> State {
    if !clip
        .recipe
        .as_ref()
        .is_some_and(crate::clips::Recipe::draws_with_matte)
    {
        return State::NotNeeded;
    }
    let made = file(folder, &clip.id);
    paths::read_json::<Facts>(&facts_file(folder, &clip.id))
        .filter(|facts| {
            facts.made_from == made_from(clip) && made.metadata().is_ok_and(|found| found.len() > 0)
        })
        .map_or(State::Missing, |facts| {
            State::Held(Held { file: made, facts })
        })
}

/// Who waits for a matte: they can stop it, and are told how many of the clip's frames are done.
#[derive(Default)]
pub struct Watch<'a> {
    pub cancel: Option<&'a Cancel>,
    pub progress: Option<&'a mut dyn FnMut(i64, i64)>,
}

impl Watch<'_> {
    fn tell(&mut self, done: i64, of: i64) {
        if let Some(progress) = &mut self.progress {
            progress(done, of);
        }
    }
}

/// The matte of `clip`, made now when the clip's style draws with one and it has none. A matte that cannot be made (no Vision, the picture is not on this
/// Mac) is no reason to stop: the looks fall back, the reason is logged, and it is tried again the next time the clip is drawn. Only being stopped by
/// the one who waits is an error.
pub fn ensure(
    folder: &Path,
    manifest: &Manifest,
    clip: &ClipFile,
    watch: &mut Watch,
) -> Result<State> {
    let state = of(folder, clip);
    if state != State::Missing {
        return Ok(state);
    }
    match make(folder, manifest, clip, watch) {
        Ok(facts) => Ok(State::Held(Held {
            file: file(folder, &clip.id),
            facts,
        })),
        Err(error) if crate::problem::Problem::is_cancelled(&error) => Err(error),
        Err(error) => {
            tracing::warn!(
                clip = clip.id,
                error = format!("{error:#}"),
                "the speaker could not be cut out of this clip, so its look is drawn without"
            );
            Ok(State::Missing)
        }
    }
}

/// The size a matte of a `width` x `height` picture is made at: no wider than [`WIDEST`], on even numbers.
fn size_for(width: u32, height: u32) -> (usize, usize) {
    crate::layouts::frames::even_grid(WIDEST, width, height)
}

/// The filter that brings the frames of `spans` out of the picture, one after the other, at `width` x `height`, cut where the export cuts them (`reading`).
fn frames_filter(
    spans: &[FrameSpan],
    reading: &Reading,
    picture: &Picture,
    (width, height): (usize, usize),
    format: &str,
) -> String {
    let fps = picture.fps_value();
    let mut graph = Vec::new();
    if spans.len() > 1 {
        graph.push(format!(
            "[0:v]split={}{}",
            spans.len(),
            (0..spans.len())
                .map(|n| format!("[v{n}]"))
                .collect::<String>()
        ));
    }
    for (n, span) in spans.iter().enumerate() {
        let from = if spans.len() > 1 {
            format!("[v{n}]")
        } else {
            "[0:v]".to_string()
        };
        graph.push(format!(
            "{from}trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS[t{n}]",
            reading.edge(span.first, fps),
            reading.edge(span.first + span.count, fps)
        ));
    }
    let joined: String = (0..spans.len()).map(|n| format!("[t{n}]")).collect();
    let join = if spans.len() > 1 {
        format!("concat=n={}:v=1:a=0,", spans.len())
    } else {
        String::new()
    };
    graph.push(format!(
        "{joined}{join}fps={},scale={width}:{height}:flags=bicubic,format={format}[out]",
        picture.fps_text()
    ));
    graph.join(";")
}

/// Whether a matte frame is too poor to draw with: nobody is in it, or Vision is unsure of much of what it found, or of a good part of the whole picture
/// (people far from the camera that it half sees).
fn poor_frame(matte: &[u8]) -> bool {
    let (share, unsure, grey) = judge(matte);
    share < NOBODY || share > FILLED || unsure > UNSURE || grey > UNSURE_AREA
}

/// How much of a matte frame is a person, how much of what was found Vision is unsure of, and how much of the whole frame that is.
fn judge(matte: &[u8]) -> (f64, f64, f64) {
    let (mut sum, mut found, mut unsure) = (0u64, 0u64, 0u64);
    for &value in matte {
        sum += u64::from(value);
        if value > 24 {
            found += 1;
            if value < 200 {
                unsure += 1;
            }
        }
    }
    let all = matte.len().max(1) as f64;
    (
        sum as f64 / 255.0 / all,
        if found == 0 {
            0.0
        } else {
            unsure as f64 / found as f64
        },
        unsure as f64 / all,
    )
}

/// The small grey picture of a frame (blue, green, red and a spare byte for each pixel) that the camera-cut finder reads ([`cuts::find`]), added to `thumbs`.
fn glance(bgra: &[u8], width: usize, height: usize, thumbs: &mut Vec<u8>) {
    for row in 0..cuts::THUMB_HEIGHT {
        for column in 0..cuts::THUMB_WIDTH {
            let (x, y) = (
                (column * 2 + 1) * width / (cuts::THUMB_WIDTH * 2),
                (row * 2 + 1) * height / (cuts::THUMB_HEIGHT * 2),
            );
            let at = (y.min(height - 1) * width + x.min(width - 1)) * 4;
            thumbs.push(
                ((u32::from(bgra[at]) + 2 * u32::from(bgra[at + 1]) + u32::from(bgra[at + 2])) / 4)
                    as u8,
            );
        }
    }
}

/// The poor stretches of a clip, in seconds: each camera shot (`starts`: the frame each begins on) is poor as a whole when most of its frames are, so that a
/// look never changes in the middle of a shot. Poor shots that follow each other are one stretch.
fn poor_stretches(poor: &[bool], starts: &[usize], fps: f64) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = Vec::new();
    let mut edges: Vec<usize> = starts
        .iter()
        .copied()
        .filter(|at| *at > 0 && *at < poor.len())
        .collect();
    edges.insert(0, 0);
    edges.push(poor.len());
    edges.dedup();
    for pair in edges.windows(2) {
        let shot = &poor[pair[0]..pair[1]];
        if shot.iter().filter(|poor| **poor).count() * 2 <= shot.len() {
            continue;
        }
        let (from, to) = (pair[0] as f64 / fps, pair[1] as f64 / fps);
        match found.last_mut() {
            Some(last) if (last.1 - from).abs() < 1e-9 => last.1 = to,
            _ => found.push((from, to)),
        }
    }
    found
}

/// The encoder a matte is written with: x264 where this ffmpeg has it, the Mac's own otherwise, and ffmpeg's built-in MPEG-4 where it has neither. A matte is
/// soft shapes in grey, a few hundred kilobits.
fn encoder_args() -> Result<Vec<&'static str>> {
    let found = encode::encoders()?;
    Ok(if found.x264 {
        vec![
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-g", "25",
        ]
    } else if found.videotoolbox {
        vec!["-c:v", "h264_videotoolbox", "-b:v", "2500k", "-g", "25"]
    } else {
        vec!["-c:v", "mpeg4", "-q:v", "2", "-g", "25"]
    })
}

/// A name for a file being written that no other call has: two may make the same thing at once (a draft and an export of one clip), and each finishes its
/// own before it is given its name.
fn part_name(file: &Path, extension: &str) -> PathBuf {
    static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    file.with_extension(format!(
        "{}-{}.part.{extension}",
        std::process::id(),
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))
}

/// Makes the matte of `clip`: reads the frames it keeps, asks the cut-out about each, and writes the grey video and its facts.
fn make(folder: &Path, manifest: &Manifest, clip: &ClipFile, watch: &mut Watch) -> Result<Facts> {
    let began = Instant::now();
    let (from, to) = reach(clip, manifest.info.duration);
    let part = part_for(
        folder,
        manifest,
        from,
        to,
        crate::export::Size::default().width(),
    )?;
    let picture = probe(&part.file, part.source_start)?;
    let spans = frame_spans(clip, &picture);
    let frames = total_frames(&spans);
    if frames <= 0 || spans[0].first < 0 {
        return Err(anyhow!("the picture file does not hold the clip"));
    }
    let fps = picture.fps_value();
    let (width, height) = size_for(picture.width, picture.height);
    // The cut-out first: when it cannot start, nothing has been started that would have to be stopped.
    let segmenter = segmenter(backend::backend(), width, height)?;
    let (first, last) = (
        spans[0].first,
        spans
            .iter()
            .map(|span| span.first + span.count)
            .max()
            .unwrap_or(0),
    );
    let reading = Reading::new(first, fps);
    let mut args: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(String::from)
        .to_vec();
    if let Some(seek) = reading.seek {
        args.extend(["-ss".into(), format!("{seek:.6}")]);
    }
    args.extend([
        "-t".into(),
        format!("{:.6}", (last - first + 2) as f64 / fps),
        "-i".into(),
        picture.file.display().to_string(),
    ]);
    let mut args = guard_inputs(&args);
    args.extend([
        "-filter_complex".into(),
        frames_filter(&spans, &reading, &picture, (width, height), "bgra"),
        "-map".into(),
        "[out]".into(),
        "-f".into(),
        "rawvideo".into(),
        "pipe:1".into(),
    ]);
    let mut reader = Command::new(tool("ffmpeg")?);
    reader.args(&args);

    let out = file(folder, &clip.id);
    std::fs::create_dir_all(folder.join(FOLDER))?;
    let partial = part_name(&out, "mp4");
    let mut writer = Command::new(tool("ffmpeg")?)
        .args([
            "-hide_banner",
            "-nostdin",
            "-y",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            &picture.fps_text(),
            "-i",
            "pipe:0",
        ])
        .args(encoder_args()?)
        .args([
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(&partial)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut sink = writer.stdin.take().expect("stdin is piped");

    let mut matte = vec![0u8; width * height];
    let mut poor: Vec<bool> = Vec::with_capacity(frames as usize);
    // Where each camera shot begins: where the clip jumps over something cut out of it, and where the picture changes from one frame to the next.
    let mut starts: Vec<usize> = spans
        .iter()
        .scan(0usize, |before, span| {
            let at = *before;
            *before += span.count as usize;
            Some(at)
        })
        .collect();
    // (Found by the finder the layouts use, from a small grey picture of each frame.)
    let mut thumbs: Vec<u8> = Vec::with_capacity(frames as usize * cuts::THUMB_LEN);
    let mut covered = 0.0;
    // How much of each frame Vision half sees, for the log: what the judgement of far people rests on.
    let mut greys: Vec<f64> = Vec::with_capacity(frames as usize);
    watch.tell(0, frames);
    let read = stream_chunks(&mut reader, width * height * 4, LIMIT, |frame| {
        if poor.len() as i64 >= frames {
            return Ok(());
        }
        if let Some(cancel) = watch.cancel {
            cancel.check()?;
        }
        glance(frame, width, height, &mut thumbs);
        segmenter.matte(frame, &mut matte)?;
        let (share, _, grey) = judge(&matte);
        covered += share;
        greys.push(grey);
        poor.push(poor_frame(&matte));
        sink.write_all(&matte)?;
        if poor.len() as i64 % TELL_EVERY == 0 || poor.len() as i64 == frames {
            watch.tell(poor.len() as i64, frames);
        }
        Ok(())
    });
    // A picture that ends a frame or two before the clip does (the last frames of a file): the last matte is held.
    let short = frames - poor.len() as i64;
    let held = read.is_ok() && !poor.is_empty() && short <= 3;
    if held {
        for _ in 0..short {
            let _ = sink.write_all(&matte);
            poor.push(*poor.last().expect("not empty"));
        }
    }
    drop(sink);
    // The writer is always waited for, and what it wrote is taken away when the matte is not whole.
    let written = writer.wait();
    let failed = |why: anyhow::Error| {
        let _ = std::fs::remove_file(&partial);
        why
    };
    let read = read.map_err(failed)?;
    if !read.success || !held {
        return Err(failed(anyhow!(
            "the picture gave {} of the clip's {frames} frames: {}",
            poor.len() as i64 - short.max(0),
            read.last_error_line()
        )));
    }
    if !written.is_ok_and(|status| status.success()) {
        return Err(failed(anyhow!("the matte could not be written")));
    }
    let times: Vec<f64> = (0..poor.len()).map(|frame| frame as f64 / fps).collect();
    let rules = crate::layouts::settings::Settings::load(&paths::home())?.scan;
    starts.extend(
        cuts::find(&thumbs, &times, &rules)
            .into_iter()
            .map(|at| (at * fps).round() as usize),
    );
    starts.sort_unstable();
    starts.dedup();
    let facts = Facts {
        made_from: made_from(clip),
        frames,
        fps,
        width: width as u32,
        height: height as u32,
        poor: poor_stretches(&poor, &starts, fps),
        covered: covered / frames as f64,
        took: began.elapsed().as_secs_f64(),
    };
    // The video under its name, then its facts: a matte is only taken for one when both are there and the facts name the clip as it is.
    std::fs::rename(&partial, &out).map_err(|error| failed(error.into()))?;
    paths::write_atomic(
        &facts_file(folder, &clip.id),
        &serde_json::to_string_pretty(&facts)?,
    )?;
    tracing::info!(
        clip = clip.id,
        frames,
        shots = starts.len(),
        secs = crate::logging::secs(began.elapsed()),
        vision_secs = crate::logging::secs(segmenter.asked()),
        poor = facts.poor_share(),
        half_seen = crate::layouts::frames::median(&mut greys),
        half_seen_most = greys.iter().copied().fold(0.0, f64::max),
        "the speaker cut out of a clip"
    );
    Ok(facts)
}

/// The matte of one still picture (a JPEG or PNG file), as a white PNG of the same shape that is see-through where nobody is, kept beside the picture
/// ([`still_file`]): for the small pictures of the studio screen, which show a look on one frame of the clip. `shape` is the width and height of the video the picture is a frame of. Made if it is not there yet. `None` when
/// the picture has no matte to draw with (nobody is in it, or Vision is unsure of it): the screen then draws the look as it falls back, and a small file
/// beside the picture says so, so that it is not asked again.
pub fn still(picture: &Path, shape: (u32, u32)) -> Result<Option<PathBuf>> {
    let out = still_file(picture);
    let none = out.with_extension("none");
    if out.metadata().is_ok_and(|have| have.len() > 0) {
        return Ok(Some(out));
    }
    if none.is_file() {
        return Ok(None);
    }
    {
        let (width, height, matte) = cut_out_still(picture, shape, backend::backend())?;
        if poor_frame(&matte) {
            let (share, unsure, grey) = judge(&matte);
            tracing::info!(picture = %picture.display(), share, unsure, grey, "no matte for a still: nobody to cut out of it, or the cut-out is unsure of it");
            std::fs::write(&none, b"")?;
            return Ok(None);
        }
        let partial = part_name(&out, "png");
        let mut writer = Command::new(tool("ffmpeg")?)
            // White, see-through where there is nobody: a window can lay it on a picture without reading its pixels.
            .args([
                "-hide_banner",
                "-nostdin",
                "-y",
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-s",
                &format!("{width}x{height}"),
                "-i",
                "pipe:0",
            ])
            .args([
                "-filter_complex",
                "[0:v]format=gray,split[a][b];[a]lutyuv=y=255[w];[w][b]alphamerge[out]",
                "-map",
                "[out]",
                "-frames:v",
                "1",
                "-f",
                "image2",
            ])
            .arg(&partial)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let fed = writer
            .stdin
            .take()
            .expect("stdin is piped")
            .write_all(&matte);
        if !writer.wait().is_ok_and(|status| status.success()) || fed.is_err() {
            let _ = std::fs::remove_file(&partial);
            return Err(anyhow!("the still's matte could not be written"));
        }
        if let Err(error) = std::fs::rename(&partial, &out) {
            let _ = std::fs::remove_file(&partial);
            if !out.metadata().is_ok_and(|have| have.len() > 0) {
                return Err(error.into());
            }
        }
        Ok(Some(out))
    }
}

/// The matte of one still picture, cut out by `which`: its width, its height and a byte for each pixel (how much of it is a person). `shape` is as for [`still`].
pub fn cut_out_still(
    picture: &Path,
    shape: (u32, u32),
    which: Backend,
) -> Result<(usize, usize, Vec<u8>)> {
    let (width, height) = size_for(shape.0, shape.1);
    let mut reader = Command::new(tool("ffmpeg")?);
    reader
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(picture)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={width}:{height}:flags=bicubic,format=bgra"),
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
    let mut matte = vec![0u8; width * height];
    let mut seen = false;
    let read = stream_chunks(
        &mut reader,
        width * height * 4,
        Duration::from_secs(60),
        |frame| {
            if !seen {
                segmenter(which, width, height)?.matte(frame, &mut matte)?;
                seen = true;
            }
            Ok(())
        },
    )?;
    if !read.success || !seen {
        return Err(anyhow!(
            "the still could not be read: {}",
            read.last_error_line()
        ));
    }
    Ok((width, height, matte))
}

/// Where the matte of the still picture `frame` is kept (`frame-1200.jpg` has `frame-1200.matte.png`).
pub fn still_file(frame: &Path) -> PathBuf {
    frame.with_extension("matte.png")
}

#[cfg(test)]
mod tests;
