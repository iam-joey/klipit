//! The matte of a clip: which pixels of its picture are a person, for the looks that put something between the person and what is behind them (words
//! behind the speaker, a white outline round them).
//!
//! It is made once for a clip, from the frames the clip keeps, by the person segmentation that is part of macOS ([`vision`]): nothing ships for it and
//! nothing is fetched. What is kept, in the `mattes` folder of the video's work folder beside the clip's other files, is a small grey video with one
//! frame for each frame of the clip (white where a person is) and a file of facts about it. A clip whose style needs no matte never has one made, and
//! a new style for a clip that has one draws from the file: the matte depends on the picture and on what is kept of it, not on the look.
//!
//! A matte is not always good: a stretch with nobody in it, or where Vision is unsure of most of what it found, is noted as `poor` in the facts, and the
//! looks draw such a stretch the way they would with no matte at all (the words where the face rules put them, no outline). On another system than a Mac
//! there is no matte, and every stretch is poor.

#[cfg(target_os = "macos")]
mod vision;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clips::{CaptionPlace, ClipFile};
use crate::export::batch::reach;
use crate::export::encode;
use crate::export::source::{frame_spans, probe, total_frames, FrameSpan, Picture};
use crate::intake::media::{guard_inputs, tool};
use crate::intake::{fnv1a, Manifest};
use crate::layouts::scan::part_for;
use crate::paths;
use crate::process::stream_chunks;

/// The folder of a video's work folder that holds the mattes of its clips.
pub const FOLDER: &str = "mattes";
/// Raised when a matte made before would not be the one made now.
const VERSION: u32 = 1;
/// The widest a matte is (pixels): enough for the edge of a head that fills the frame, and a quarter of the work of the full picture.
const WIDEST: u32 = 960;
/// A long clip takes a couple of minutes; this is only for a program that hangs.
const LIMIT: Duration = Duration::from_secs(1800);
/// A frame with less of it than this covered by people has nobody in it.
const NOBODY: f64 = 0.012;
/// A frame where more than this share of what Vision found is neither clearly a person nor clearly not is one it is unsure of.
const UNSURE: f64 = 0.45;
/// A stretch of poor frames shorter than this is left as it is (a hand over the lens, a flash): the looks do not jump for it.
const SHORTEST_POOR: f64 = 0.35;
/// Good frames between two poor stretches for less than this are poor too, so that the look does not flick back and forth.
const SHORTEST_GOOD: f64 = 0.6;

/// What is known of a clip's matte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    /// What it was made from (see [`made_from`]).
    pub made_from: String,
    pub frames: i64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    /// The stretches of the clip (seconds on its own clock, from and to) where the matte is not good enough to draw with.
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

    /// The facts of a clip that has no matte at all: all of it is poor.
    fn none(clip: &ClipFile) -> Self {
        Self { made_from: String::new(), frames: 0, fps: 0.0, width: 0, height: 0, poor: vec![(0.0, clip.seconds().max(0.0) + 1.0)], covered: 0.0, took: 0.0 }
    }
}

/// Whether the clip's style draws with a matte: its captions go behind the speaker, or the speaker is outlined.
pub fn needed(clip: &ClipFile) -> bool {
    clip.recipe.as_ref().is_some_and(|recipe| recipe.captions.place == Some(CaptionPlace::Behind) || recipe.cutout.is_some())
}

/// The matte video of the clip `id` in the video's work folder `folder`.
pub fn file(folder: &Path, id: &str) -> PathBuf {
    folder.join(FOLDER).join(format!("{id}.mp4"))
}

fn facts_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(FOLDER).join(format!("{id}.json"))
}

/// What a matte is made from, boiled down: the video and the stretches of it the clip keeps. Not the clip's look, and not which download of the picture
/// it was read from (they all show the same frames).
fn made_from(clip: &ClipFile) -> String {
    let kept: Vec<(i64, i64)> = clip.kept.iter().map(|span| ((span.start * 1000.0).round() as i64, (span.end * 1000.0).round() as i64)).collect();
    format!("{:016x}", fnv1a(json!({"v": VERSION, "video": clip.video.key, "kept": kept}).to_string().as_bytes()))
}

/// The facts of the clip's matte, when it has one that was made from the clip as it is now.
pub fn current(folder: &Path, clip: &ClipFile) -> Option<Facts> {
    let facts: Facts = paths::read_json(&facts_file(folder, &clip.id))?;
    (facts.made_from == made_from(clip) && file(folder, &clip.id).metadata().is_ok_and(|found| found.len() > 0)).then_some(facts)
}

/// What the looks are told of the clip's matte: its facts, or (with no matte that is current) that all of the clip is poor. `None` for a clip whose
/// style draws with no matte.
pub fn told(folder: &Path, clip: &ClipFile) -> Option<Facts> {
    needed(clip).then(|| current(folder, clip).unwrap_or_else(|| Facts::none(clip)))
}

/// A stamp of the clip's matte for whatever keeps what was drawn with it: it changes when the matte does. Empty for a clip that draws with none.
pub fn stamp(folder: &Path, clip: &ClipFile) -> Option<serde_json::Value> {
    told(folder, clip).map(|facts| json!([facts.made_from, facts.frames, facts.poor]))
}

/// A clip's matte as the export reads it: the grey video and the facts about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub file: PathBuf,
    pub facts: Facts,
}

impl Held {
    pub fn standing(&self) -> crate::export::plan::Standing<'_> {
        crate::export::plan::Standing { file: &self.file, width: self.facts.width, height: self.facts.height, poor: &self.facts.poor }
    }

    /// What tells this matte from another, for whatever keeps a video made with it.
    pub fn print(&self) -> String {
        format!("{}|{}", self.facts.made_from, crate::export::batch::file_stamp(&self.file))
    }
}

/// The matte the clip's look is drawn with: there when the clip's style needs one and it has one that is current.
pub fn held(folder: &Path, clip: &ClipFile) -> Option<Held> {
    if !needed(clip) {
        return None;
    }
    current(folder, clip).map(|facts| Held { file: file(folder, &clip.id), facts })
}

/// The matte of `clip`, made now when the clip's style needs one and there is none that is current. `Ok(None)` for a clip that needs none. A matte that
/// cannot be made (no Vision, the picture is not on this Mac) is no reason to stop: the looks fall back, and the reason is logged.
pub fn ensure(folder: &Path, manifest: &Manifest, clip: &ClipFile) -> Option<Facts> {
    if !needed(clip) {
        return None;
    }
    if let Some(facts) = current(folder, clip) {
        return Some(facts);
    }
    match make(folder, manifest, clip) {
        Ok(facts) => Some(facts),
        Err(error) => {
            tracing::warn!(clip = clip.id, error = format!("{error:#}"), "the speaker could not be cut out of this clip, so its look is drawn without");
            None
        }
    }
}

/// The size a matte of a `width` x `height` picture is made at: no wider than [`WIDEST`], on even numbers.
fn size_for(width: u32, height: u32) -> (usize, usize) {
    crate::layouts::frames::even_grid(WIDEST, width, height)
}

/// The filter that brings the frames of `spans` out of the picture, one after the other, at `width` x `height`.
fn frames_filter(spans: &[FrameSpan], base: i64, seeks: bool, picture: &Picture, (width, height): (usize, usize), format: &str) -> String {
    let fps = picture.fps_value();
    // Where a frame of the file begins in the time the filters see: halfway between it and the one before (as the export cuts).
    let edge = |frame: i64| ((frame - base) as f64 - if seeks { 0.0 } else { 0.5 }) / fps;
    let mut graph = Vec::new();
    if spans.len() > 1 {
        graph.push(format!("[0:v]split={}{}", spans.len(), (0..spans.len()).map(|n| format!("[v{n}]")).collect::<String>()));
    }
    for (n, span) in spans.iter().enumerate() {
        let from = if spans.len() > 1 { format!("[v{n}]") } else { "[0:v]".to_string() };
        graph.push(format!("{from}trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS[t{n}]", edge(span.first), edge(span.first + span.count)));
    }
    let joined: String = (0..spans.len()).map(|n| format!("[t{n}]")).collect();
    let join = if spans.len() > 1 { format!("concat=n={}:v=1:a=0,", spans.len()) } else { String::new() };
    graph.push(format!("{joined}{join}fps={},scale={width}:{height}:flags=bicubic,format={format}[out]", picture.fps_text()));
    graph.join(";")
}

/// How much of a matte frame is a person, and how much of what was found Vision is unsure of.
fn judge(matte: &[u8]) -> (f64, f64) {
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
    (sum as f64 / 255.0 / matte.len().max(1) as f64, if found == 0 { 0.0 } else { unsure as f64 / found as f64 })
}

/// The poor stretches of a clip, in seconds, from which of its frames are poor: short poor stretches are let be, and short good ones between two poor
/// ones are poor with them.
fn poor_stretches(poor: &[bool], fps: f64) -> Vec<(f64, f64)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (at, _) in poor.iter().enumerate().filter(|(_, poor)| **poor) {
        match runs.last_mut() {
            Some(last) if (at - last.1) as f64 / fps < SHORTEST_GOOD => last.1 = at + 1,
            _ => runs.push((at, at + 1)),
        }
    }
    runs.into_iter()
        // (How many of its frames are really poor, so that two blinks far apart inside the joining distance do not make a stretch.)
        .filter(|&(from, to)| poor[from..to].iter().filter(|poor| **poor).count() as f64 / fps >= SHORTEST_POOR)
        .map(|(from, to)| (from as f64 / fps, to as f64 / fps))
        .collect()
}

/// The encoder a matte is written with: x264 where this ffmpeg has it, the Mac's own otherwise. A matte is soft shapes in grey, a few hundred kilobits.
fn encoder_args() -> Result<Vec<&'static str>> {
    Ok(if encode::encoders()?.x264 {
        vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-g", "25"]
    } else {
        vec!["-c:v", "h264_videotoolbox", "-b:v", "2500k", "-g", "25"]
    })
}

#[cfg(not(target_os = "macos"))]
fn make(_folder: &Path, _manifest: &Manifest, _clip: &ClipFile) -> Result<Facts> {
    Err(anyhow!("people can be cut out of the picture on a Mac only"))
}

/// Makes the matte of `clip`: reads the frames it keeps, asks Vision about each, and writes the grey video and its facts.
#[cfg(target_os = "macos")]
fn make(folder: &Path, manifest: &Manifest, clip: &ClipFile) -> Result<Facts> {
    let began = Instant::now();
    let (from, to) = reach(clip, manifest.info.duration);
    let part = part_for(folder, manifest, from, to, crate::export::Size::default().width())?;
    let picture = probe(&part.file, part.source_start)?;
    let spans = frame_spans(clip, &picture);
    let frames = total_frames(&spans);
    if frames <= 0 || spans[0].first < 0 {
        return Err(anyhow!("the picture file does not hold the clip"));
    }
    let fps = picture.fps_value();
    let (width, height) = size_for(picture.width, picture.height);
    let (first, last) = (spans[0].first, spans.iter().map(|span| span.first + span.count).max().unwrap_or(0));
    let seeks = first > 0;
    let mut args: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"].map(String::from).to_vec();
    if seeks {
        args.extend(["-ss".into(), format!("{:.6}", (first as f64 - 0.5) / fps)]);
    }
    args.extend(["-t".into(), format!("{:.6}", (last - first + 2) as f64 / fps), "-i".into(), picture.file.display().to_string()]);
    let mut args = guard_inputs(&args);
    args.extend(["-filter_complex".into(), frames_filter(&spans, first, seeks, &picture, (width, height), "bgra"), "-map".into(), "[out]".into(), "-f".into(), "rawvideo".into(), "pipe:1".into()]);
    let mut reader = Command::new(tool("ffmpeg")?);
    reader.args(&args);

    let out = file(folder, &clip.id);
    std::fs::create_dir_all(folder.join(FOLDER))?;
    let partial = out.with_extension("part.mp4");
    let mut writer = Command::new(tool("ffmpeg")?)
        .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "gray", "-s", &format!("{width}x{height}"), "-r", &picture.fps_text(), "-i", "pipe:0"])
        .args(encoder_args()?)
        .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart", "-f", "mp4"])
        .arg(&partial)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut sink = writer.stdin.take().expect("stdin is piped");

    let segmenter = vision::Segmenter::new(width, height)?;
    let mut matte = vec![0u8; width * height];
    let mut poor: Vec<bool> = Vec::with_capacity(frames as usize);
    let mut covered = 0.0;
    let read = stream_chunks(&mut reader, width * height * 4, LIMIT, |frame| {
        if poor.len() as i64 >= frames {
            return Ok(());
        }
        segmenter.matte(frame, &mut matte)?;
        let (share, unsure) = judge(&matte);
        covered += share;
        poor.push(share < NOBODY || unsure > UNSURE);
        sink.write_all(&matte)?;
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
    let written = writer.wait()?;
    let failed = |why: String| {
        let _ = std::fs::remove_file(&partial);
        anyhow!(why)
    };
    let read = read.map_err(|error| failed(format!("{error:#}")))?;
    if !read.success || !held {
        return Err(failed(format!("the picture gave {} of the clip's {frames} frames: {}", poor.len() as i64 - short.max(0), read.last_error_line())));
    }
    if !written.success() {
        return Err(failed("the matte could not be written".into()));
    }
    std::fs::rename(&partial, &out)?;
    let facts = Facts {
        made_from: made_from(clip),
        frames,
        fps,
        width: width as u32,
        height: height as u32,
        poor: poor_stretches(&poor, fps),
        covered: covered / frames as f64,
        took: began.elapsed().as_secs_f64(),
    };
    paths::write_atomic(&facts_file(folder, &clip.id), &serde_json::to_string_pretty(&facts)?)?;
    tracing::info!(clip = clip.id, frames, secs = crate::logging::secs(began.elapsed()), vision_secs = crate::logging::secs(segmenter.asked()), poor = facts.poor_share(), "the speaker cut out of a clip");
    Ok(facts)
}

/// The matte of one still picture (a JPEG or PNG file), written as a white PNG of the same shape at `out` that is see-through where nobody is: for the small pictures of the studio screen,
/// which show a look on one frame of the clip. Made if it is not there yet.
///
/// [`still_file`] says where the matte of a frame is kept: beside it, under the same name.
pub fn still(picture: &Path, out: &Path) -> Result<()> {
    if out.metadata().is_ok_and(|have| have.len() > 0) {
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = picture;
        Err(anyhow!("people can be cut out of the picture on a Mac only"))
    }
    #[cfg(target_os = "macos")]
    {
        let size = crate::intake::media::probe(picture)?;
        let (width, height) = size_for(size.width, size.height);
        let mut reader = Command::new(tool("ffmpeg")?);
        reader.args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(picture).args(["-frames:v", "1", "-vf", &format!("scale={width}:{height}:flags=bicubic,format=bgra"), "-f", "rawvideo", "pipe:1"]);
        let mut matte = vec![0u8; width * height];
        let mut seen = false;
        let read = stream_chunks(&mut reader, width * height * 4, Duration::from_secs(60), |frame| {
            if !seen {
                vision::Segmenter::new(width, height)?.matte(frame, &mut matte)?;
                seen = true;
            }
            Ok(())
        })?;
        if !read.success || !seen {
            return Err(anyhow!("the still could not be read: {}", read.last_error_line()));
        }
        // A frame with nobody in it, or one Vision is unsure of, has no matte: the still is drawn without.
        let (share, unsure) = judge(&matte);
        if share < NOBODY || unsure > UNSURE {
            matte.fill(0);
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let partial = out.with_extension(format!("{}-{}.part.png", std::process::id(), CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let mut writer = Command::new(tool("ffmpeg")?)
            // White, see-through where there is nobody: a window can lay it on a picture without reading its pixels.
            .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "gray", "-s", &format!("{width}x{height}"), "-i", "pipe:0"])
            .args(["-filter_complex", "[0:v]format=gray,split[a][b];[a]lutyuv=y=255[w];[w][b]alphamerge[out]", "-map", "[out]", "-frames:v", "1", "-f", "image2"])
            .arg(&partial)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        writer.stdin.take().expect("stdin is piped").write_all(&matte)?;
        if !writer.wait()?.success() {
            let _ = std::fs::remove_file(&partial);
            return Err(anyhow!("the still's matte could not be written"));
        }
        if let Err(error) = std::fs::rename(&partial, out) {
            let _ = std::fs::remove_file(&partial);
            if !out.metadata().is_ok_and(|have| have.len() > 0) {
                return Err(error.into());
            }
        }
        Ok(())
    }
}

/// Where the matte of the still picture `frame` is kept (`frame-1200.jpg` has `frame-1200.matte.png`). The window finds it by the same rule.
pub fn still_file(frame: &Path) -> PathBuf {
    frame.with_extension("matte.png")
}

#[cfg(test)]
mod tests;
