//! The ffmpeg work the steps do themselves, for an uploaded file: what container it is, its whole sound, and one clip's
//! part of it read straight from the store.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use clipkit_engine::intake::media::{tool, OPEN_ONLY};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::process::run;
use serde_json::Value;

const LIMIT: Duration = Duration::from_secs(1800);

fn unreadable(detail: &str) -> anyhow::Error {
    Problem::new(Code::BadFile, "This file is not a video Clipkit can read.").fix("Upload an MP4 or MOV file.").detail(detail).into()
}

/// The container formats an upload may be: MP4 and MOV, Matroska and WebM. Anything else (a playlist, above all) is
/// refused.
const CONTAINERS: [(&str, &str); 2] = [("mov", "mov"), ("matroska", "matroska")];

/// The ffmpeg demuxer for the file's container, from what ffprobe says it is.
fn demuxer(format_name: &str) -> Option<&'static str> {
    CONTAINERS.iter().find(|(name, _)| format_name.split(',').any(|found| found == *name)).map(|(_, demuxer)| *demuxer)
}

/// The demuxer of `file` and how many streams it has. ffprobe may open it only as one of the containers taken.
pub fn container(file: &Path) -> Result<(&'static str, u32)> {
    let mut command = Command::new(tool("ffprobe")?);
    command.args(OPEN_ONLY).args(["-format_whitelist", "mov,mp4,matroska,webm", "-v", "error", "-show_entries", "format=format_name,nb_streams", "-of", "default=nw=1"]).arg(file);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    let field = |name: &str| out.stdout.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
    let format = field("format_name=").and_then(demuxer).filter(|_| out.success);
    let streams = field("nb_streams=").and_then(|count| count.parse().ok());
    format.zip(streams).ok_or_else(|| unreadable(out.last_error_line()))
}

/// The whole sound of `file`, encoded again as small mono AAC: all that speech needs, and what the steps that hold the
/// speech and AI keys read is then written by our own encoder, not by whoever made the file.
pub fn extract_audio(file: &Path, dest: &Path) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(OPEN_ONLY).args(["-y", "-v", "error", "-i"]).arg(file).args(["-vn", "-map", "0:a:0", "-ac", "1", "-ar", "16000", "-c:a", "aac", "-b:a", "64k", "-f", "mp4"]).arg(dest);
    let out = run(&mut command, None, LIMIT)?;
    if !out.success {
        return Err(unreadable(out.last_error_line()));
    }
    Ok(())
}

/// What ffmpeg may open to read `source`. Plain http is only for a store on this computer; an R2 address is https.
fn protocols(source: &str) -> &'static str {
    if source.starts_with("https://") {
        "https,tls,tcp,crypto,data"
    } else if source.starts_with("http://") {
        "http,tcp,crypto,data"
    } else {
        "file,crypto,data"
    }
}

/// What ffprobe says of an upload without bringing it here.
#[derive(Debug, Default, PartialEq)]
pub struct Look {
    pub duration: f64,
    pub streams: u32,
    pub width: u32,
    pub height: u32,
    pub has_video: bool,
    pub has_audio: bool,
}

fn parse_look(json: &str) -> Option<Look> {
    let value: Value = serde_json::from_str(json).ok()?;
    let format = &value["format"];
    format["format_name"].as_str().and_then(demuxer)?;
    let streams = value["streams"].as_array()?;
    let of = |kind: &'static str| streams.iter().filter(move |stream| stream["codec_type"] == kind);
    // A cover picture is not a video.
    let picture = of("video").find(|stream| stream["disposition"]["attached_pic"] != 1);
    let side = |name: &str| picture.and_then(|stream| stream[name].as_u64()).unwrap_or(0) as u32;
    Some(Look {
        duration: format["duration"].as_str()?.parse().ok().filter(|seconds| *seconds > 0.0)?,
        streams: format["nb_streams"].as_u64().map_or(streams.len() as u32, |count| count as u32),
        width: side("width"),
        height: side("height"),
        has_video: picture.is_some(),
        has_audio: of("audio").next().is_some(),
    })
}

/// Looks at the upload at `source` (a signed address or a file): ffprobe reads only the pieces that say what is in it.
pub fn look(source: &str) -> Result<Look> {
    let mut command = Command::new(tool("ffprobe")?);
    command.args(["-protocol_whitelist", protocols(source), "-format_whitelist", "mov,mp4,matroska,webm", "-v", "error", "-of", "json"]);
    command.args(["-show_entries", "format=format_name,duration,nb_streams:stream=codec_type,width,height:stream_disposition=attached_pic"]).arg(source);
    let out = run(&mut command, None, Duration::from_secs(15))?;
    // Its own words may name the signed address: they are not passed on.
    out.success.then(|| parse_look(&out.stdout)).flatten().ok_or_else(|| unreadable("ffprobe could not read it"))
}

/// The picture size a part is made in: the source's, brought down so that its shorter side is at most 1080, in even numbers.
pub fn part_size(width: u32, height: u32) -> (u32, u32) {
    let scale = (1080.0 / f64::from(width.min(height).max(1))).min(1.0);
    let even = |value: u32| ((f64::from(value) * scale / 2.0).round() as u32).max(1) * 2;
    (even(width), even(height))
}

/// Seconds `start` to `start + length` of the upload at `source` (a signed address or a file), made into an MP4 that starts
/// exactly there, at a steady frame rate. ffmpeg reads only the pieces of the file it needs. The picture is encoded again
/// (quickly, at near-lossless quality), since a copy could only start on a keyframe.
pub fn cut(source: &str, format: &str, (start, length): (f64, f64), (width, height): (u32, u32), fps: f64, dest: &Path) -> Result<()> {
    let format = demuxer(format).ok_or_else(|| unreadable("an unknown container"))?;
    let fps = if fps > 1.0 && fps <= 60.5 { fps } else { 30.0 };
    let (wide, high) = part_size(width, height);
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-y", "-v", "error", "-protocol_whitelist", protocols(source), "-f", format]);
    command.args(["-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}"), "-i", source]);
    command.args(["-map", "0:v:0", "-map", "0:a:0", "-vf", &format!("scale={wide}:{high}"), "-r", &format!("{fps:.3}")]);
    command.args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "16", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k"]);
    command.arg(dest);
    let out = run(&mut command, None, LIMIT)?;
    if !out.success {
        // The last line may name the signed address: it is not passed on.
        return Err(Problem::new(Code::Unexpected, "That part of the video could not be read.").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_never_taller_than_the_clips_need_and_keeps_its_shape() {
        assert_eq!(part_size(1920, 1080), (1920, 1080));
        assert_eq!(part_size(3840, 2160), (1920, 1080));
        assert_eq!(part_size(2160, 3840), (1080, 1920));
        assert_eq!(part_size(1280, 720), (1280, 720));
        assert_eq!(part_size(853, 479), (854, 480));
    }

    #[test]
    fn a_cover_picture_is_not_a_video() {
        let said = r#"{"streams":[{"codec_type":"audio"},{"codec_type":"video","width":600,"height":600,"disposition":{"attached_pic":1}}],
            "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"61.5","nb_streams":2}}"#;
        let look = parse_look(said).unwrap();
        assert_eq!(look, Look { duration: 61.5, streams: 2, has_audio: true, ..Look::default() });
        assert_eq!(parse_look(&said.replace("mov,mp4,m4a,3gp,3g2,mj2", "hls")), None);
    }

    #[test]
    fn only_real_video_containers_are_read() {
        assert_eq!(demuxer("mov,mp4,m4a,3gp,3g2,mj2"), Some("mov"));
        assert_eq!(demuxer("matroska,webm"), Some("matroska"));
        assert_eq!(demuxer("hls"), None);
        assert_eq!(demuxer("mpegts"), None);
        assert_eq!(demuxer("concat"), None);
    }
}
