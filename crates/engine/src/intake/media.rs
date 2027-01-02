//! Reading media files with ffmpeg and ffprobe, and lining up two recordings
//! of the same sound.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::problem::{Code, Problem};
use crate::process::{run, run_bytes};
use crate::tools;

/// What a media file may make ffmpeg open: files, and nothing on the network. A "video" can really be a playlist (HLS, ffconcat)
/// that names other things to open, such as `http://169.254.169.254/` or a file on this Mac; without this ffmpeg would follow it.
pub const OPEN_ONLY: [&str; 2] = ["-protocol_whitelist", "file,crypto,data,pipe"];

/// `args` for ffmpeg with [`OPEN_ONLY`] put before every input (`-i`), which is where it counts: an input option applies to the
/// next input only. For the later steps (layouts, export, the sound mix) whose inputs are files that came from a download.
pub fn guard_inputs<S: AsRef<str>>(args: &[S]) -> Vec<String> {
    let mut guarded = Vec::with_capacity(args.len() + 2);
    for arg in args {
        if arg.as_ref() == "-i" {
            guarded.extend(OPEN_ONLY.map(String::from));
        }
        guarded.push(arg.as_ref().to_string());
    }
    guarded
}

/// Container formats that are not media but lists of other things to open.
const NOT_MEDIA: [&str; 8] = [
    "hls",
    "applehttp",
    "concat",
    "dash",
    "sdp",
    "rtsp",
    "rtp",
    "tee",
];

/// What ffprobe says about a media file.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// When the first audio sample plays, on the file's own clock.
    pub audio_start: f64,
}

/// ffmpeg and ffprobe: the copy that ships with the app first (see [`tools`]).
pub fn tool(name: &str) -> Result<PathBuf> {
    tools::find(name).ok_or_else(|| Problem::not_installed(name, name).into())
}

pub fn probe(path: &Path) -> Result<Probe> {
    let mut command = Command::new(tool("ffprobe")?);
    command
        .args(OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    if !out.success {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        return Err(Problem::new(
            Code::BadFile,
            format!("\"{name}\" is not a video or sound file Clipkit can read."),
        )
        .detail(out.last_error_line())
        .into());
    }
    parse_probe(&out.stdout)
        .with_context(|| format!("could not read the details of {}", path.display()))
}

pub fn parse_probe(json: &str) -> Result<Probe> {
    let value: Value = serde_json::from_str(json)?;
    if value["format"]["format_name"]
        .as_str()
        .is_some_and(|names| names.split(',').any(|name| NOT_MEDIA.contains(&name)))
    {
        return Err(Problem::new(
            Code::BadFile,
            "This file is a playlist that points at other things, not a video or a sound.",
        )
        .fix("Use the video file itself.")
        .into());
    }
    // ffprobe writes numbers as text; a missing stream indexes to null.
    let number = |value: &Value| value.as_str().and_then(|text| text.parse::<f64>().ok());
    let stream = |kind: &str| {
        value["streams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|stream| stream["codec_type"] == kind))
    };
    let (video, audio) = (stream("video"), stream("audio"));
    let null = Value::Null;
    let (picture, sound) = (video.unwrap_or(&null), audio.unwrap_or(&null));
    let (width, height) = upright(picture);
    Ok(Probe {
        duration: number(&value["format"]["duration"]).ok_or_else(|| anyhow!("no duration"))?,
        width,
        height,
        fps: picture["avg_frame_rate"]
            .as_str()
            .and_then(parse_rate)
            .unwrap_or(0.0),
        has_video: video.is_some(),
        has_audio: audio.is_some(),
        audio_start: number(&sound["start_time"]).unwrap_or(0.0),
    })
}

/// The width and height a video stream is shown at. A phone often writes an upright video as a sideways one with a note to turn it,
/// and ffmpeg turns it as it reads: the stored size is the wrong way round.
pub(crate) fn upright(stream: &Value) -> (u32, u32) {
    let size = |name: &str| stream[name].as_u64().unwrap_or(0) as u32;
    let turned = stream["side_data_list"].as_array().is_some_and(|notes| notes.iter().any(|note| note["rotation"].as_f64().is_some_and(|turn| (turn.abs() % 180.0 - 90.0).abs() < 1.0)));
    if turned { (size("height"), size("width")) } else { (size("width"), size("height")) }
}

/// "30000/1001" -> 29.97
fn parse_rate(text: &str) -> Option<f64> {
    let (top, bottom) = text.split_once('/')?;
    let (top, bottom) = (top.parse::<f64>().ok()?, bottom.parse::<f64>().ok()?);
    (bottom > 0.0).then(|| top / bottom)
}

/// Writes the small mono copy of a file's sound that the speech model reads.
pub fn speech_copy(source: &Path, dest: &Path) -> Result<()> {
    mono_copy(source, dest, &["-c:a", "pcm_s16le"])
}

/// The name and type of the still smaller copy that is sent to a cloud
/// speech service.
pub const UPLOAD_FILE: &str = "speech.ogg";
pub const UPLOAD_TYPE: &str = "audio/ogg";

/// How hard the encoder works, from 0 to 10. The least effort makes the copy
/// in under half the time, the same size, and the speech service hears the
/// same words in it.
const OPUS_EFFORT: &str = "0";

/// Writes that copy: speech-grade Opus, about 15 MB for an hour.
pub fn upload_copy(source: &Path, dest: &Path) -> Result<()> {
    mono_copy(
        source,
        dest,
        &[
            "-c:a",
            "libopus",
            "-b:a",
            "32k",
            "-application",
            "voip",
            "-compression_level",
            OPUS_EFFORT,
        ],
    )
}

/// Writes `length` seconds of the sound of `source`, from `start` seconds in, as the small copy a cloud speech service is sent.
/// The sound is decoded and encoded again, so that the piece starts exactly where asked.
pub fn upload_piece(source: &Path, start: f64, length: f64, dest: &Path) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args(OPEN_ONLY)
        .args(["-y", "-v", "error", "-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}"), "-i"])
        .arg(source)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "libopus", "-b:a", "32k", "-application", "voip", "-compression_level", OPUS_EFFORT])
        .arg(dest);
    let out = run(&mut command, None, Duration::from_secs(600))?;
    if !out.success {
        bail!("ffmpeg could not cut a piece of the sound: {}", out.last_error_line());
    }
    Ok(())
}

/// A copy of a file's sound as one channel at the rate speech models use.
fn mono_copy(source: &Path, dest: &Path, format: &[&str]) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args(OPEN_ONLY)
        .args(["-y", "-v", "error", "-i"])
        .arg(source);
    command
        .args(["-vn", "-ac", "1", "-ar", "16000"])
        .args(format)
        .arg(dest);
    let out = run(&mut command, None, Duration::from_secs(3600))?;
    if !out.success {
        return Err(
            Problem::new(Code::BadFile, "The sound of this video could not be read.")
                .detail(out.last_error_line())
                .into(),
        );
    }
    Ok(())
}

/// Copies `length` seconds of a sound file, starting `start` seconds in, to `dest`.
pub fn cut(source: &Path, start: f64, length: f64, dest: &Path) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args(OPEN_ONLY)
        .args([
            "-y",
            "-v",
            "error",
            "-ss",
            &format!("{start:.3}"),
            "-t",
            &format!("{length:.3}"),
            "-i",
        ])
        .arg(source);
    command.args(["-c", "copy"]).arg(dest);
    let out = run(&mut command, None, Duration::from_secs(600))?;
    if !out.success {
        bail!("ffmpeg could not cut the sound: {}", out.last_error_line());
    }
    Ok(())
}

/// Decodes `length` seconds of sound, starting `start` seconds in, as mono samples.
pub fn decode_mono(path: &Path, start: f64, length: f64, rate: u32) -> Result<Vec<f32>> {
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args(OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-ss",
            &format!("{start:.3}"),
            "-t",
            &format!("{length:.3}"),
            "-i",
        ])
        .arg(path);
    command.args([
        "-vn",
        "-ac",
        "1",
        "-ar",
        &rate.to_string(),
        "-f",
        "f32le",
        "-",
    ]);
    let (success, samples, _) = run_bytes(&mut command, None, Duration::from_secs(600))?;
    if !success {
        bail!("ffmpeg could not decode {}", path.display());
    }
    Ok(samples
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect())
}

/// Where `needle` sits inside `haystack`, in seconds, and how well it matched
/// (1.0 is a perfect match). Both are mono samples at `rate`.
///
/// The search runs twice: first on a coarse loudness outline to find the
/// neighbourhood, then sample by sample around it on the loudest few seconds.
pub fn find_offset(haystack: &[f32], needle: &[f32], rate: usize) -> Option<(f64, f32)> {
    let hop = (rate / 100).max(1);
    let outline = |samples: &[f32]| -> Vec<f32> {
        samples
            .chunks(hop)
            .map(|chunk| chunk.iter().map(|v| v.abs()).sum::<f32>() / chunk.len() as f32)
            .collect()
    };
    let (hay_outline, needle_outline) = (outline(haystack), outline(needle));
    if needle_outline.len() < 50 || hay_outline.len() < needle_outline.len() {
        return None;
    }
    let coarse = (0..=hay_outline.len() - needle_outline.len())
        .map(|lag| {
            (
                lag,
                similarity(
                    &hay_outline[lag..lag + needle_outline.len()],
                    &needle_outline,
                ),
            )
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;

    // The loudest stretch of the needle carries the most detail to match on.
    let window = needle.len().min(rate * 4);
    let step = (rate / 2).max(1);
    let anchor = (0..=needle.len() - window)
        .step_by(step)
        .max_by(|a, b| {
            energy(&needle[*a..*a + window]).total_cmp(&energy(&needle[*b..*b + window]))
        })
        .unwrap_or(0);
    let piece = &needle[anchor..anchor + window];
    let centre = coarse.0 * hop + anchor;
    let first = centre.saturating_sub(2 * hop);
    let last = (centre + 2 * hop).min(haystack.len().checked_sub(window)?);
    let fine = (first..=last)
        .map(|lag| (lag, similarity(&haystack[lag..lag + window], piece)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some(((fine.0 as f64 - anchor as f64) / rate as f64, fine.1))
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|v| v * v).sum()
}

/// Correlation of two equally long signals after removing each one's average: -1 to 1.
fn similarity(a: &[f32], b: &[f32]) -> f32 {
    let count = a.len() as f32;
    let (mean_a, mean_b) = (a.iter().sum::<f32>() / count, b.iter().sum::<f32>() / count);
    let (mut dot, mut norm_a, mut norm_b) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - mean_a, y - mean_b);
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a <= f32::EPSILON || norm_b <= f32::EPSILON {
        return 0.0;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

#[cfg(test)]
/// A hostile "video": an HLS playlist that names a web address, in `name` under a scratch folder, and a listener on that
/// address that a test then asks whether anything connected to it.
pub(crate) fn hostile_playlist(name: &str) -> (std::net::TcpListener, PathBuf) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let playlist = crate::process::scratch(name).join("evil.m3u8");
    std::fs::write(&playlist, format!("#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-VERSION:3\n#EXTINF:10,\n{address}/ssrf.ts\n#EXT-X-ENDLIST\n")).unwrap();
    (listener, playlist)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise whose loudness rises and falls, like speech with pauses.
    fn speech_like(samples: usize, rate: usize) -> Vec<f32> {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        (0..samples)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let noise = (state >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
                let t = i as f32 / rate as f32;
                let loudness = 0.5 + 0.5 * (t * 1.7).sin() * (t * 0.37 + 1.0).cos();
                noise * loudness.max(0.02)
            })
            .collect()
    }

    #[test]
    fn finds_a_piece_of_sound_inside_a_longer_one() {
        let rate = 8000;
        let full = speech_like(rate * 40, rate);
        let start = rate * 13 + 137; // 13.017125 s
        let piece = &full[start..start + rate * 20];
        let (offset, score) = find_offset(&full, piece, rate).unwrap();
        assert!(
            (offset - start as f64 / rate as f64).abs() < 0.001,
            "offset {offset}"
        );
        assert!(score > 0.99, "score {score}");
    }

    #[test]
    fn gives_up_on_sound_that_is_too_short() {
        let rate = 8000;
        let full = speech_like(rate * 5, rate);
        assert!(find_offset(&full, &full[..rate / 10], rate).is_none());
        assert!(find_offset(&full[..rate], &full, rate).is_none());
    }

    #[test]
    fn a_video_written_sideways_with_a_note_to_turn_it_is_read_upright() {
        for (turn, upright) in [("90", (720, 1280)), ("-90", (720, 1280)), ("180", (1280, 720)), ("-270", (720, 1280)), ("0", (1280, 720))] {
            let json = format!(r#"{{"streams":[{{"codec_type":"video","width":1280,"height":720,"side_data_list":[{{"rotation":{turn}}}]}}],"format":{{"duration":"2"}}}}"#);
            let probe = parse_probe(&json).unwrap();
            assert_eq!((probe.width, probe.height), upright, "{turn}");
        }
    }

    #[test]
    fn reads_ffprobe_output() {
        let json = r#"{"streams":[
            {"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"30000/1001"},
            {"codec_type":"audio","start_time":"0.023000"}],
            "format":{"duration":"367.386122"}}"#;
        let probe = parse_probe(json).unwrap();
        assert_eq!((probe.width, probe.height), (1920, 1080));
        assert!((probe.fps - 29.97).abs() < 0.01);
        assert!((probe.duration - 367.386).abs() < 0.001);
        assert!(probe.has_video && probe.has_audio);
        assert_eq!(probe.audio_start, 0.023);
    }

    #[test]
    fn a_playlist_posing_as_a_video_is_refused() {
        for format in ["hls,applehttp", "concat", "dash", "sdp"] {
            let json = format!(
                r#"{{"streams":[{{"codec_type":"audio"}}],"format":{{"format_name":"{format}","duration":"12.5"}}}}"#
            );
            assert_eq!(
                Problem::of(&parse_probe(&json).unwrap_err()).code,
                Code::BadFile,
                "{format}"
            );
        }
        assert!(parse_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"12.5"}}"#).is_ok());
    }

    #[test]
    fn every_input_of_a_guarded_command_is_preceded_by_the_whitelist() {
        let guarded = guard_inputs(&[
            "-y", "-i", "a.mp4", "-f", "concat", "-i", "b.txt", "-t", "3", "out.mp4",
        ]);
        assert_eq!(guarded.join(" "), "-y -protocol_whitelist file,crypto,data,pipe -i a.mp4 -f concat -protocol_whitelist file,crypto,data,pipe -i b.txt -t 3 out.mp4");
    }

    /// A playlist (HLS) that names a web address must not make ffmpeg open it.
    #[test]
    fn a_playlist_cannot_make_ffmpeg_reach_the_network() {
        if tool("ffmpeg").is_err() {
            return;
        }
        let (listener, playlist) = hostile_playlist("media-playlist");
        let dir = playlist.parent().unwrap().to_path_buf();
        assert!(probe(&playlist).is_err());
        assert!(mono_copy(&playlist, &dir.join("out.wav"), &["-c:a", "pcm_s16le"]).is_err());
        assert!(
            listener.accept().is_err(),
            "ffmpeg followed the playlist to the network"
        );
    }

    #[test]
    fn an_audio_only_file_has_no_picture() {
        let probe =
            parse_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{"duration":"12.5"}}"#)
                .unwrap();
        assert!(!probe.has_video && probe.has_audio);
        assert_eq!((probe.width, probe.fps), (0, 0.0));
    }
}
