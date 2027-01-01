//! The video of a script: each line's picture for as long as the line is said, moving slowly, dissolving into the next, with the captions and
//! the "Made with AI" mark over it (drawn by `packages/captions`) and the voice under it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::voice::{Said, Times};
use super::Script;
use crate::captions;
use crate::export::check::{self, Expected};
use crate::export::encode::encoders;
use crate::export::settings::Settings;
use crate::export::Size;
use crate::intake::media::{guard_inputs, tool};
use crate::problem::{Code, Problem};

const FPS: u32 = 30;
const WIDTH: u32 = 1080;
const HEIGHT: u32 = 1920;
/// How long one picture takes to dissolve into the next, in frames.
const DISSOLVE: u32 = 10;
/// The mark the video always carries, in the corner and in the file.
pub const LABEL: &str = "Made with AI";
/// The captions of a video made from an idea.
const STYLE: &str = "bold";
const LIMIT: Duration = Duration::from_secs(900);
const ID: &str = "faceless";

pub struct Input<'a> {
    pub script: &'a Script,
    pub language: &'a str,
    pub times: &'a Times,
    /// The picture of each line, in order.
    pub pictures: &'a [PathBuf],
    pub voice: &'a Path,
}

pub struct Made {
    pub video: PathBuf,
    pub thumb: PathBuf,
    /// The clip file the captions were drawn from.
    pub clip: PathBuf,
    pub seconds: f64,
}

/// Words that never stand out.
const PLAIN: [&str; 30] = ["about", "after", "again", "because", "before", "being", "could", "every", "from", "have", "here", "into", "just", "like", "that", "their", "them", "then", "there", "these", "they", "this", "what", "when", "where", "which", "while", "with", "would", "your"];

/// The word of a line that pops in larger: a number, else its longest telling word.
fn key_word(words: &[Said], from: f64, to: f64) -> Option<&Said> {
    let bare = |word: &Said| word.text.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let inside = || words.iter().filter(|word| word.start >= from - 1e-6 && word.start < to);
    inside().find(|word| bare(word).chars().any(|c| c.is_ascii_digit())).or_else(|| {
        inside()
            .filter(|word| bare(word).chars().count() >= 5 && !PLAIN.contains(&bare(word).as_str()))
            .max_by_key(|word| bare(word).chars().count())
    })
}

/// The title on at most two lines of about the same length.
fn title_lines(title: &str) -> Vec<String> {
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.len() < 3 {
        return vec![words.join(" ")];
    }
    let cut = (1..words.len()).min_by_key(|&n| words[..n].join(" ").len().max(words[n..].join(" ").len())).unwrap_or(1);
    vec![words[..cut].join(" "), words[cut..].join(" ")]
}

/// The clip file the captions are drawn from: the video is its own source, its words the script's.
fn clip_file(input: &Input, seconds: f64) -> Value {
    let words: Vec<Value> = input
        .times
        .words
        .iter()
        .map(|word| {
            let start = word.start.clamp(0.0, seconds);
            json!({"text": word.text, "start": start, "end": word.end.clamp(start, seconds), "confidence": 1.0})
        })
        .collect();
    let mut keywords = Vec::new();
    let mut effects = Vec::new();
    for &(from, to) in &input.times.lines {
        if let Some(word) = key_word(&input.times.words, from, to) {
            keywords.push(word.text.trim_matches(|c: char| !c.is_alphanumeric()).to_string());
            let start = word.start.clamp(0.0, seconds - 0.05);
            effects.push(json!({"kind": "emphasis", "start": start, "end": word.end.clamp(start + 0.05, seconds), "strength": 0.6}));
        }
    }
    json!({
        "version": crate::clips::VERSION,
        "id": ID,
        "video": {"key": ID, "origin": ID, "title": input.script.title, "duration": seconds, "width": WIDTH, "height": HEIGHT, "language": if input.language == "en" { "en" } else { "hi" }, "transcript": "script"},
        "kept": [{"start": 0.0, "end": seconds}],
        "cuts": [],
        "words": words,
        "hook": {"lines": title_lines(&input.script.title), "highlight": []},
        "parts": [{"start": 0.0, "layout": ID}],
        "layout_settings": {ID: {"safe_zones": {"title": {"x": 60, "y": 300, "width": 960, "height": 260}, "captions": {"x": 60, "y": 1240, "width": 960, "height": 300}}}},
        "captions": {"style": STYLE, "keywords": keywords},
        "zooms": [],
        "effects": effects,
        "recipe": {"name": ID, "ending": {"logo": {"text": LABEL, "place": "top_left"}}},
        "sounds": {"on": false, "volume": 1.0, "auto": false, "cues": []},
        "steps": [],
    })
}

fn ffmpeg(args: &[String]) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-nostdin", "-hide_banner", "-y"]);
    if let Some(threads) = std::env::var("CLIPKIT_FFMPEG_THREADS").ok().and_then(|text| text.trim().parse::<u32>().ok()).filter(|threads| *threads > 0) {
        command.args(["-filter_complex_threads", &threads.to_string()]);
    }
    command.args(guard_inputs(args));
    let out = crate::process::run(&mut command, None, LIMIT)?;
    if !out.success {
        return Err(Problem::new(Code::Unexpected, "The video could not be made.").fix("Try again.").detail(format!("ffmpeg: {}", out.last_error_line())).into());
    }
    Ok(())
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn path(file: &Path) -> String {
    file.to_string_lossy().into_owned()
}

/// The frame each picture comes in at, and the frames of the video.
fn frames(lines: &[(f64, f64)], seconds: f64) -> (Vec<u32>, u32) {
    let end = ((seconds * f64::from(FPS)).round() as u32).max(1);
    let mut starts = Vec::new();
    for (index, &(from, _)) in lines.iter().enumerate() {
        let at = if index == 0 { 0 } else { (from * f64::from(FPS)).round() as u32 };
        // A dissolve needs room: no picture comes sooner than one takes.
        let least = starts.last().map_or(0, |before| before + DISSOLVE + 1);
        starts.push(at.max(least));
    }
    let end = end.max(starts.last().map_or(0, |last| last + DISSOLVE + 1));
    (starts, end)
}

/// One picture as a piece of video of `count` frames, moving slowly: in, across, out or up, in turn.
fn moving(picture: &Path, number: usize, count: u32, encoder: &[String], out: &Path) -> Result<()> {
    // Moved over a picture twice the frame's size, so that it moves by less than a pixel of the frame at a time.
    let (wide, tall) = (WIDTH * 2, HEIGHT * 2);
    let through = format!("(on/{})", count.saturating_sub(1).max(1));
    let (middle_x, middle_y) = ("(iw-iw/zoom)/2".to_string(), "(ih-ih/zoom)/2".to_string());
    let (zoom, x, y) = match number % 4 {
        0 => (format!("1+0.11*{through}"), middle_x, middle_y),
        1 => ("1.12".to_string(), format!("(iw-iw/zoom)*{through}"), middle_y),
        2 => (format!("1.11-0.11*{through}"), middle_x, middle_y),
        _ => ("1.12".to_string(), middle_x, format!("(ih-ih/zoom)*(1-{through})")),
    };
    let graph = format!(
        "scale={wide}:{tall}:force_original_aspect_ratio=increase,crop={wide}:{tall},setsar=1,zoompan=z='{zoom}':x='{x}':y='{y}':d={count}:s={WIDTH}x{HEIGHT}:fps={FPS},format=yuv420p"
    );
    let mut args = owned(&["-i", &path(picture), "-vf", &graph, "-frames:v", &count.to_string()]);
    args.extend_from_slice(encoder);
    args.push(path(out));
    ffmpeg(&args)
}

/// The caption pictures as ffmpeg's list of them, each for as long as it is on.
fn caption_list(folder: &Path, out: &Path) -> Result<()> {
    let broken = || Problem::new(Code::Unexpected, "The captions could not be drawn.").fix("Try again.");
    let list: Value = serde_json::from_slice(&std::fs::read(folder.join("list.json"))?)?;
    let mut text = String::from("ffconcat version 1.0\n");
    let mut last = String::new();
    for frame in list["frames"].as_array().ok_or_else(broken)? {
        let (start, end, file) = (frame["start"].as_f64(), frame["end"].as_f64(), frame["file"].as_str());
        let (Some(start), Some(end), Some(file)) = (start, end, file) else { return Err(broken().into()) };
        if end <= start {
            continue;
        }
        last = format!("file '{}'\n", path(&folder.join(file)).replace('\'', r"'\''"));
        text.push_str(&last);
        text.push_str(&format!("duration {:.6}\n", end - start));
    }
    if last.is_empty() {
        return Err(broken().into());
    }
    // The last picture once more, or its time is not counted.
    text.push_str(&last);
    std::fs::write(out, text)?;
    Ok(())
}

/// Makes the video in `work`, with the engine's settings in `home`.
pub fn render(input: &Input, home: &Path, work: &Path) -> Result<Made> {
    if !input.times.sound(input.script.lines.len()) || input.pictures.len() != input.script.lines.len() {
        return Err(Problem::new(Code::BadInput, "The voice and the pictures do not fit the script.").fix("Make the video again.").into());
    }
    std::fs::create_dir_all(work)?;
    let settings = Settings::load(home)?;
    let (starts, total) = frames(&input.times.lines, input.times.seconds);
    let seconds = f64::from(total) / f64::from(FPS);

    let clips = work.join(crate::clips::CLIPS_FOLDER);
    std::fs::create_dir_all(&clips)?;
    let clip = clips.join(format!("{ID}.json"));
    std::fs::write(&clip, serde_json::to_string_pretty(&clip_file(input, seconds))?)?;
    let options = captions::Options { content_type: "podcast", style: None, fps: Some(FPS), cancel: None };
    captions::run(home, work, std::slice::from_ref(&clip), &options, &mut |_| {})?;
    let list = work.join("captions.ffconcat");
    caption_list(&work.join("captions").join(ID), &list)?;

    let found = encoders()?;
    let finished = &settings.finished;
    let video_codec: Vec<String> = if found.x264 {
        owned(&["-c:v", "libx264", "-preset", &finished.preset, "-crf", &finished.crf.to_string()])
    } else {
        owned(&["-c:v", "h264_videotoolbox", "-b:v", &format!("{}k", finished.fallback_video_kbps)])
    };
    // The pieces are encoded once more with the captions, so they are kept close to their pictures.
    let piece_codec: Vec<String> = if found.x264 { owned(&["-c:v", "libx264", "-preset", "ultrafast", "-crf", "12"]) } else { owned(&["-c:v", "h264_videotoolbox", "-b:v", "30000k"]) };

    let mut args = Vec::new();
    for (index, picture) in input.pictures.iter().enumerate() {
        let next = starts.get(index + 1).map_or(total, |next| next + DISSOLVE);
        let piece = work.join(format!("piece-{index}.mp4"));
        moving(picture, index, next - starts[index], &piece_codec, &piece)?;
        args.extend(["-i".to_string(), path(&piece)]);
    }
    let pieces = input.pictures.len();
    args.extend(owned(&["-f", "concat", "-safe", "0", "-i", &path(&list), "-i", &path(input.voice)]));
    let mut graph = String::new();
    let mut last = "[0:v]".to_string();
    for (index, start) in starts.iter().enumerate().skip(1) {
        let out = format!("[x{index}]");
        graph.push_str(&format!("{last}[{index}:v]xfade=transition=fade:duration={:.6}:offset={:.6}{out};", f64::from(DISSOLVE) / f64::from(FPS), f64::from(*start) / f64::from(FPS)));
        last = out;
    }
    graph.push_str(&format!("{last}[{pieces}:v]overlay=0:0:eof_action=repeat:format=auto,format=yuv420p[v];[{}:a]apad[a]", pieces + 1));
    let video = work.join("video.mp4");
    args.extend(owned(&["-filter_complex", &graph, "-map", "[v]", "-map", "[a]", "-r", &FPS.to_string(), "-frames:v", &total.to_string(), "-t", &format!("{seconds:.6}")]));
    args.extend(video_codec);
    args.extend(owned(&["-g", &(FPS * 2).to_string(), "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", &format!("{}k", finished.audio_kbps), "-ar", "48000", "-map_metadata", "-1", "-metadata", &format!("comment={LABEL}"), "-movflags", "+faststart"]));
    args.push(path(&video));
    ffmpeg(&args)?;

    let report = check::check(&video, Expected { size: Size::P1080, shape: Default::default(), fps: f64::from(FPS), frames: i64::from(total), seconds, sound: true }, &settings.checks)?;
    if !report.passed() {
        return Err(Problem::new(Code::Unexpected, "The video did not pass its checks.").fix("Try again.").detail(report.problems.join("; ")).into());
    }
    let thumb = work.join("thumb.jpg");
    ffmpeg(&owned(&["-ss", &format!("{:.3}", 1.2_f64.min(seconds / 2.0)), "-i", &path(&video), "-frames:v", "1", "-q:v", "3", &path(&thumb)]))?;
    Ok(Made { video, thumb, clip, seconds })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::faceless::tests::script;

    #[test]
    fn pictures_follow_the_lines_and_one_word_of_each_stands_out() {
        let (starts, total) = frames(&[(0.1, 2.0), (2.25, 4.0), (4.05, 4.1), (4.35, 8.0)], 8.6);
        assert_eq!((starts, total), (vec![0, 68, 122, 133], 258));
        assert_eq!(title_lines("Why the sky is blue"), ["Why the", "sky is blue"]);
        assert_eq!(title_lines("Sky"), ["Sky"]);
        let words: Vec<Said> = "Sunlight holds every colour, 7 in all.".split(' ').enumerate().map(|(n, text)| Said { text: text.into(), start: n as f64, end: n as f64 + 0.5 }).collect();
        assert_eq!(key_word(&words, 0.0, 10.0).unwrap().text, "7");
        assert_eq!(key_word(&words, 0.0, 3.5).unwrap().text, "Sunlight");
        assert!(key_word(&words, 5.0, 5.5).is_none());
        let times = Times { seconds: 12.0, lines: vec![(0.1, 2.0), (2.25, 4.0), (4.25, 8.0), (8.25, 11.0)], words };
        let clip = clip_file(&Input { script: &script(), language: "hinglish", times: &times, pictures: &[], voice: Path::new("v") }, 12.0);
        assert_eq!((&clip["recipe"]["ending"]["logo"]["text"], &clip["video"]["language"]), (&json!(LABEL), &json!("hi")));
        let read: crate::clips::ClipFile = serde_json::from_value(clip).unwrap();
        crate::clips::check(&read).unwrap();
    }
}
