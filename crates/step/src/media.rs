//! The ffmpeg work the steps do themselves, for an uploaded file: what container it is, its whole sound, and one clip's
//! part of it read straight from the store.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use clipkit_engine::export::looks::escaped;
use clipkit_engine::intake::media::{tool, upright, OPEN_ONLY};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::process::run;
use serde_json::Value;

use crate::checked::SPARE;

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

/// The sound of a file as speech needs it, decoded and counted sample by sample: what a container says of its own length
/// is its maker's claim. No more than `most` seconds (and a little) come out, whatever is in the file.
fn decode(input: &Path, demuxer: &str, most: f64, output: &[&str], dest: &Path) -> Result<bool> {
    let cap = most + 2.0 * SPARE;
    let filter = format!("aresample=16000:async=1:first_pts=0,atrim=end_sample={}", (cap * 16000.0).ceil() as u64);
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(OPEN_ONLY).args(["-format_whitelist", "mov,mp4,matroska,webm", "-f", demuxer, "-y", "-v", "error", "-i"]).arg(input);
    command.args(["-vn", "-sn", "-dn", "-map", "0:a:0", "-af", &filter, "-ac", "1", "-ar", "16000", "-t", &format!("{cap:.3}")]).args(output).arg(dest);
    let out = run(&mut command, None, LIMIT)?;
    Ok(out.success)
}

/// How long a file we wrote ourselves is.
fn measure(file: &Path) -> Result<f64> {
    let mut command = Command::new(tool("ffprobe")?);
    command.args(OPEN_ONLY).args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"]).arg(file);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    out.stdout.trim().parse().ok().filter(|seconds: &f64| *seconds > 0.0).ok_or_else(|| unreadable("no sound came out"))
}

/// The sound of `file`, at most `most` seconds of it (and a little), encoded again as small mono AAC: all that speech needs
/// (and too little to be heard in a video, which takes its voice from the part fetched for it), and what the steps that
/// hold the speech and AI keys read is then written by our own encoder, not by whoever made the file. Returns how long it
/// really is.
pub fn extract_audio(file: &Path, demuxer: &str, most: f64, dest: &Path) -> Result<f64> {
    // The encoder's fast search: an hour takes half as long, and at this rate speech is heard no worse.
    if !decode(file, demuxer, most, &["-c:a", "aac", "-aac_coder", "fast", "-b:a", "64k", "-f", "mp4"], dest)? {
        return Err(unreadable("the sound could not be decoded"));
    }
    measure(dest)
}

/// The job's sound as the engine reads it (`speech.wav`), cut at `most` seconds (and a little) whatever the job's `audio`
/// holds. It is read as the MP4 that `fetch` writes and as nothing else.
pub fn speech_audio(audio: &Path, most: f64, dest: &Path) -> Result<()> {
    if !decode(audio, "mov", most, &["-c:a", "pcm_s16le"], dest)? {
        return Err(Problem::new(Code::BadFile, "The sound of this video could not be read.").into());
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
    /// Filmed in HDR, whose colours take more work to bring to the usual ones.
    pub hdr: bool,
}

fn parse_look(json: &str) -> Option<Look> {
    let value: Value = serde_json::from_str(json).ok()?;
    let format = &value["format"];
    format["format_name"].as_str().and_then(demuxer)?;
    let streams = value["streams"].as_array()?;
    let of = |kind: &'static str| streams.iter().filter(move |stream| stream["codec_type"] == kind);
    // A cover picture is not a video.
    let picture = of("video").find(|stream| stream["disposition"]["attached_pic"] != 1);
    // As it is shown: a phone writes an upright video as a sideways one with a note to turn it.
    let (width, height) = picture.map_or((0, 0), upright);
    Some(Look {
        duration: format["duration"].as_str()?.parse().ok().filter(|seconds| *seconds > 0.0)?,
        streams: format["nb_streams"].as_u64().map_or(streams.len() as u32, |count| count as u32),
        width,
        height,
        has_video: picture.is_some(),
        has_audio: of("audio").next().is_some(),
        hdr: picture.is_some_and(|picture| picture["color_primaries"] == "bt2020" || matches!(picture["color_transfer"].as_str(), Some("smpte2084" | "arib-std-b67"))),
    })
}

/// What ffmpeg itself said. Its words name `source`, whose file name is the uploader's: that is taken out, and any other
/// address.
fn own_words(said: &str, source: &str) -> String {
    let said = said.replace(source, "").to_ascii_lowercase();
    said.split(' ').filter(|word| !word.contains("://")).collect::<Vec<_>>().join(" ")
}

/// Whether ffmpeg's words say it could not get the file, rather than that the file is not one.
fn out_of_reach(said: &str, source: &str) -> bool {
    let said = own_words(said, source);
    ["http error", "server returned", "connection", "timed out", "input/output error", "network", "tls", "resolve"].iter().any(|sign| said.contains(sign))
}

/// Whether ffmpeg's words say there is something in the file it cannot turn into pictures or sound.
fn undecodable(said: &str, source: &str) -> bool {
    let said = own_words(said, source);
    ["no decoder found", "decoder (codec", "error while decoding", "error while opening decoder", "could not find codec parameters", "invalid data found when processing input", "moov atom not found"]
        .iter()
        .any(|sign| said.contains(sign))
}

fn unknown_codec() -> anyhow::Error {
    Problem::new(Code::BadFile, "The picture of this video is in a format Clipkit cannot read.").fix("Save it again as an MP4 (H.264) and upload that.").into()
}

fn store_out_of_reach() -> anyhow::Error {
    Problem::new(Code::ServiceDown, "The file could not be read from the store just now.").into()
}

/// Whether a first picture can be made of the video at `source`: a file can name a codec nothing decodes, which its header
/// does not show, and must not get as far as the steps that are paid for. When that cannot be told within `within`, it is
/// not refused here.
pub fn decodes(source: &str, within: Duration) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-nostdin", "-v", "error", "-protocol_whitelist", protocols(source), "-format_whitelist", "mov,mp4,matroska,webm", "-i", source]);
    // `V`: a video, not a cover picture. One line for the one frame, after the header's lines.
    command.args(["-map", "0:V:0", "-frames:v", "1", "-f", "framecrc", "-"]);
    let Ok(out) = run(&mut command, None, within) else { return Ok(()) };
    let frame = out.stdout.lines().any(|line| !line.starts_with('#'));
    match (out.success, frame) {
        (true, true) => Ok(()),
        (false, _) if out_of_reach(&out.stderr, source) => Err(store_out_of_reach()),
        (false, _) if !undecodable(&out.stderr, source) => Ok(()),
        _ => Err(unknown_codec()),
    }
}

/// The length of the sound by the packets that are really there, when they can all be read in `within`: the file is read
/// through, and nothing is decoded. `None` when that could not be done.
pub fn scan(source: &str, within: Duration) -> Option<f64> {
    let mut command = Command::new(tool("ffprobe").ok()?);
    command.args(["-protocol_whitelist", protocols(source), "-format_whitelist", "mov,mp4,matroska,webm", "-v", "error"]);
    command.args(["-select_streams", "a:0", "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0"]).arg(source);
    let out = run(&mut command, None, within).ok().filter(|out| out.success)?;
    scanned(&out.stdout)
}

/// From ffprobe's `pts,duration` lines: from the first moment to the last, or all the packets added up, whichever is more.
fn scanned(lines: &str) -> Option<f64> {
    let (mut first, mut last, mut total) = (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
    for line in lines.lines() {
        let mut fields = line.split(',').map(|field| field.trim().parse::<f64>().ok().filter(|value| value.is_finite()));
        let (at, length) = (fields.next().flatten(), fields.next().flatten().unwrap_or(0.0).max(0.0));
        total += length;
        if let Some(at) = at {
            first = first.min(at);
            last = last.max(at + length);
        }
    }
    let seconds = total.max(last - first);
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

/// Where the picture of a file here stops, in seconds from the file's start, by the packets that are really there (the file is
/// read through and nothing is decoded). `None` when that could not be told.
pub fn picture_end(file: &Path) -> Option<f64> {
    let mut command = Command::new(tool("ffprobe").ok()?);
    command.args(OPEN_ONLY).args(["-format_whitelist", "mov,mp4,matroska,webm", "-v", "error", "-select_streams", "V:0"]);
    command.args(["-show_entries", "packet=pts_time,duration_time:format=start_time", "-of", "csv"]).arg(file);
    let out = run(&mut command, None, Duration::from_secs(300)).ok().filter(|out| out.success)?;
    picture_ends(&out.stdout)
}

/// From ffprobe's `packet,pts,duration` lines and its `format,start` line.
fn picture_ends(lines: &str) -> Option<f64> {
    let (mut start, mut end) = (0.0, f64::NEG_INFINITY);
    for line in lines.lines() {
        let mut fields = line.split(',');
        let kind = fields.next();
        let mut number = || fields.next().and_then(|field| field.trim().parse::<f64>().ok()).filter(|value| value.is_finite());
        match kind {
            Some("packet") => {
                if let (Some(at), length) = (number(), number()) {
                    end = end.max(at + length.unwrap_or(0.0).max(0.0));
                }
            }
            Some("format") => start = number().unwrap_or(0.0),
            _ => {}
        }
    }
    let seconds = end - start;
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

/// Looks at the upload at `source` (a signed address or a file): ffprobe reads only the pieces that say what is in it.
pub fn look(source: &str) -> Result<Look> {
    let mut command = Command::new(tool("ffprobe")?);
    command.args(["-protocol_whitelist", protocols(source), "-format_whitelist", "mov,mp4,matroska,webm", "-v", "error", "-of", "json"]);
    command.args(["-show_entries", "format=format_name,duration,nb_streams:stream=codec_type,width,height,color_primaries,color_transfer:stream_disposition=attached_pic:stream_side_data=rotation"]).arg(source);
    let out = run(&mut command, None, Duration::from_secs(15))?;
    // A file that could not be got is not a bad file: the API throws a bad file away.
    if !out.success && out_of_reach(&out.stderr, source) {
        return Err(store_out_of_reach());
    }
    // Its own words may name the signed address: they are not passed on.
    out.success.then(|| parse_look(&out.stdout)).flatten().ok_or_else(|| unreadable("ffprobe could not read it"))
}

/// The picture size a part is made in: the source's, brought down so that its shorter side is at most 1080, in even numbers.
pub fn part_size(width: u32, height: u32) -> (u32, u32) {
    let scale = (1080.0 / f64::from(width.min(height).max(1))).min(1.0);
    let even = |value: u32| ((f64::from(value) * scale / 2.0).round() as u32).max(1) * 2;
    (even(width), even(height))
}

/// The frame rate a part of a video of `fps` frames a second is made at (to the three decimals ffmpeg is told).
pub fn part_fps(fps: f64) -> f64 {
    let fps = if fps > 1.0 && fps <= 60.5 { fps } else { 30.0 };
    (fps * 1000.0).round() / 1000.0
}

/// The most seconds the last frame of a part is held for, where its picture ends early.
const HELD: f64 = 2.0;

/// Two frames either way are the rounding of a cut.
fn slack(fps: f64) -> f64 {
    (2.0 / part_fps(fps)).max(0.1)
}

/// Whether a picture that stops at `picture_end` is too short for a clip that keeps the video up to `end`: by more than the
/// last frame is held for. A clip made in pieces is then ended where [`cut`] would have a clip made in one end.
pub fn falls_short(end: f64, picture_end: f64, fps: f64) -> bool {
    end - picture_end > HELD + slack(fps)
}

/// Seconds `start` to `start + length` of the upload at `source` (a signed address or a file), made into an MP4 that starts
/// exactly there, at a steady frame rate. ffmpeg reads only the pieces of the file it needs. The picture is encoded again
/// (quickly, at near-lossless quality), since a copy could only start on a keyframe. The clip needs the picture for the
/// first `needed` seconds of it: where it stops more than [`HELD`] before that, the seconds of the part it does run
/// for are returned, and the clip has to end there. A part with no picture at all is refused.
pub fn cut(source: &str, format: &str, (start, length, needed): (f64, f64, f64), (width, height): (u32, u32), fps: f64, dest: &Path) -> Result<Option<f64>> {
    let format = demuxer(format).ok_or_else(|| unreadable("an unknown container"))?;
    let fps = part_fps(fps);
    let (wide, high) = part_size(width, height);
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-y", "-v", "error", "-protocol_whitelist", protocols(source), "-f", format]);
    command.args(["-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}"), "-i", source]);
    // A file's picture can end before its sound does (or before the length it gives): the last frame is held for what is
    // missing, never past the end of what was asked for.
    let filter = format!("scale={wide}:{high},tpad=stop_mode=clone:stop_duration={HELD}");
    command.args(["-map", "0:V:0", "-map", "0:a:0", "-vf", &filter, "-r", &format!("{fps:.3}"), "-t", &format!("{length:.3}")]);
    // The export takes its voice from here, at the sound's own rate and channels. Sound that starts late or stops for a moment is
    // filled with silence, so that it stays with the picture.
    command.args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "16", "-pix_fmt", "yuv420p", "-af", "aresample=async=1:first_pts=0", "-c:a", "aac", "-b:a", "192k"]);
    command.arg(dest);
    read_out(command, source)?;
    let reached = picture_seconds(dest)?;
    if needed - reached <= slack(fps) {
        return Ok(None);
    }
    // It fell short with the last frame held all it may be, so the picture itself ran that much less.
    match reached - HELD {
        seconds if seconds > 0.0 => Ok(Some(seconds)),
        _ => Err(no_picture()),
    }
}

/// How a file's picture is shown.
pub struct Shown {
    /// Its stored size, widened by the shape of its pixels, and turned as a phone's note says.
    pub size: (u32, u32),
    pub colours: Colours,
}

/// What a picture's colours are, by what it takes to bring them to the usual ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colours {
    Usual,
    /// Of the wide range (BT.2020), as a phone films HDR of the HLG kind: made to be read as an ordinary curve too.
    Wide,
    /// HDR of the PQ kind (SMPTE 2084), which has to be mapped (`crate::hdr`).
    Pq,
}

pub fn shown(file: &Path) -> Result<Shown> {
    let mut command = Command::new(tool("ffprobe")?);
    command.args(OPEN_ONLY).args(["-format_whitelist", "mov,mp4,matroska,webm", "-v", "error", "-select_streams", "V:0", "-of", "json"]);
    command.args(["-show_entries", "stream=width,height,sample_aspect_ratio,color_primaries,color_transfer:stream_side_data=rotation"]).arg(file);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    let said: Value = serde_json::from_str(&out.stdout).map_err(|_| unreadable("ffprobe could not read it"))?;
    let mut stream = said["streams"][0].clone();
    let pixel = stream["sample_aspect_ratio"].as_str().and_then(|text| text.split_once(':')).and_then(|(wide, high)| Some(wide.parse::<f64>().ok()? / high.parse::<f64>().ok()?));
    let width = stream["width"].as_u64().ok_or_else(|| unreadable("no picture"))?;
    stream["width"] = ((width as f64 * pixel.filter(|pixel| (0.25..=4.0).contains(pixel)).unwrap_or(1.0)).round() as u64).into();
    let colours = if stream["color_transfer"] == "smpte2084" {
        Colours::Pq
    } else if stream["color_primaries"] == "bt2020" {
        Colours::Wide
    } else {
        Colours::Usual
    };
    Ok(Shown { size: upright(&stream), colours })
}

/// The sound rate of a joined recording.
const JOIN_RATE: u32 = 48_000;

/// One of the files a recording is joined from, written as all of them are, so that they can be put end to end with nothing
/// between and nothing out of step: `frames` pictures of `size` at `fps` frames a second (a smaller or other shape has black
/// round it, never cut), and exactly as long a stretch of stereo sound (silence where it has none or stops early). Turned
/// upright, as ffmpeg reads it. A take filmed in HDR (`colours`) is brought to the usual colours, so that takes of both kinds
/// can stand side by side.
pub fn take(file: &Path, (demuxer, has_audio, colours): (&str, bool, Colours), (wide, high): (u32, u32), fps: f64, frames: u64, dest: &Path) -> Result<()> {
    let samples = (frames as f64 * f64::from(JOIN_RATE) / fps).round() as u64;
    let colours = match colours {
        Colours::Usual => String::new(),
        // (Read as the picture an ordinary screen makes of it, which the HLG kind is made to allow.)
        Colours::Wide => "colorspace=all=bt709:iprimaries=bt2020:ispace=bt2020ncl:itrc=bt2020-10:irange=tv:format=yuv420p,".to_string(),
        // Through the table, in ten bits; and what the file said of its light is not carried into the usual picture.
        Colours::Pq => {
            let table = dest.with_file_name("pq.cube");
            std::fs::write(&table, crate::hdr::table())?;
            format!(
                "scale=in_color_matrix=bt2020:in_range=tv,format=gbrp10le,lut3d=file={}:interp=tetrahedral,\
                 scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,sidedata=mode=delete,",
                escaped(&table.to_string_lossy())
            )
        }
    };
    let picture = format!(
        "scale='trunc(iw*if(gt(sar,0),sar,1)/2)*2':ih,setsar=1,scale={wide}:{high}:force_original_aspect_ratio=decrease:force_divisible_by=2:out_range=tv,\
         pad={wide}:{high}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps:.3}:start_time=0,tpad=stop_mode=clone:stop=-1,trim=end_frame={frames},{colours}format=yuv420p,\
         setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
    );
    let sound = format!("aresample={JOIN_RATE}:async=1:first_pts=0,aformat=sample_fmts=s16:channel_layouts=stereo,apad,atrim=end_sample={samples}");
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(OPEN_ONLY).args(["-format_whitelist", "mov,mp4,matroska,webm", "-f", demuxer, "-y", "-v", "error", "-i"]).arg(file);
    if !has_audio {
        command.args(["-f", "lavfi", "-i", &format!("anullsrc=r={JOIN_RATE}:cl=stereo")]);
    }
    command.args(["-map", "0:V:0", "-map", if has_audio { "0:a:0" } else { "1:a:0" }, "-map_metadata", "-1", "-map_chapters", "-1", "-vf", &picture, "-af", &sound]);
    // No B frames, so that a copy of the pictures starts where its sound does.
    command.args(["-c:v", "libx264", "-preset", "superfast", "-crf", "18", "-bf", "0", "-c:a", "pcm_s16le"]).arg(dest);
    let out = run(&mut command, None, LIMIT)?;
    if !out.success {
        return Err(if undecodable(&out.stderr, &file.to_string_lossy()) { unknown_codec() } else { unreadable(out.last_error_line()) });
    }
    Ok(())
}

/// The files `take` made, named in `list` (beside them), end to end as one MP4. The pictures are copied; the sound is encoded
/// once over the whole, so no gap comes of the encoder at a join.
pub fn join(list: &Path, dest: &Path) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(OPEN_ONLY).args(["-f", "concat", "-y", "-v", "error", "-i"]).arg(list);
    command.args(["-map", "0:v:0", "-map", "0:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]).arg(dest);
    let out = run(&mut command, None, LIMIT)?;
    if !out.success {
        return Err(Problem::new(Code::Unexpected, "The files could not be joined.").detail(out.last_error_line()).into());
    }
    Ok(())
}

/// Runs the ffmpeg that reads part of the upload at `source`.
fn read_out(mut command: Command, source: &str) -> Result<()> {
    let out = run(&mut command, None, LIMIT)?;
    if out.success {
        return Ok(());
    }
    // What it said may name the signed address: it is not passed on.
    Err(match () {
        () if out_of_reach(&out.stderr, source) => store_out_of_reach(),
        () if undecodable(&out.stderr, source) => unknown_codec(),
        () => Problem::new(Code::Unexpected, "That part of the video could not be read.").into(),
    })
}

/// The sound of seconds `start` to `start + length` of the upload at `source`, at its own rate and channels, made into an
/// M4A that starts exactly there, as the sound of a part ([`cut`]) is: the voice of a video made in pieces and of its
/// preview.
pub fn voice(source: &str, format: &str, (start, length): (f64, f64), dest: &Path) -> Result<()> {
    let format = demuxer(format).ok_or_else(|| unreadable("an unknown container"))?;
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-y", "-v", "error", "-protocol_whitelist", protocols(source), "-f", format]);
    command.args(["-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}"), "-i", source]);
    command.args(["-vn", "-sn", "-dn", "-map", "0:a:0", "-af", "aresample=async=1:first_pts=0", "-c:a", "aac", "-b:a", "192k", "-t", &format!("{length:.3}")]);
    command.arg(dest);
    read_out(command, source)
}

/// There is no picture to make the clip of.
pub fn no_picture() -> anyhow::Error {
    Problem::new(Code::CutShort, "This video has no picture for the clip.").fix("Export the video again as an MP4.").into()
}

/// How long the picture of a part we wrote runs: nothing when there is none.
fn picture_seconds(file: &Path) -> Result<f64> {
    let mut command = Command::new(tool("ffprobe")?);
    command.args(OPEN_ONLY).args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=duration", "-of", "default=nw=1:nk=1"]).arg(file);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    Ok(out.stdout.trim().parse().unwrap_or(0.0))
}

/// The tallest the editor's preview is.
const PREVIEW_HEIGHT: u32 = 480;

/// What came out of `preview`.
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub seconds: f64,
}

/// Seconds `start` to `start + length` of `file`, a part of the video that was fetched, made small for the editor: the whole
/// picture, at most 480 high, a key frame every second so that it can be moved about in. It is stopped after `limit`.
pub fn preview(source: &str, (start, length): (f64, f64), dest: &Path, limit: Duration) -> Result<Preview> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-y", "-v", "error", "-protocol_whitelist", protocols(source), "-format_whitelist", "mov,mp4,matroska,webm"]);
    command.args(["-ss", &format!("{:.3}", start.max(0.0)), "-t", &format!("{length:.3}"), "-i", source]);
    command.args(["-map", "0:V:0", "-map", "0:a:0", "-vf", &format!("scale=-2:trunc(min({PREVIEW_HEIGHT}\\,ih)/2)*2")]);
    command.args(["-c:v", "libx264", "-preset", "veryfast", "-b:v", "600k", "-maxrate", "900k", "-bufsize", "1800k", "-pix_fmt", "yuv420p"]);
    command.args(["-force_key_frames", "expr:gte(t,n_forced)", "-c:a", "aac", "-ac", "1", "-b:a", "64k", "-movflags", "+faststart"]).arg(dest);
    let out = run(&mut command, None, limit)?;
    if !out.success {
        return Err(Problem::new(Code::Unexpected, "The preview could not be made.").detail(out.last_error_line()).into());
    }
    let mut command = Command::new(tool("ffprobe")?);
    command.args(OPEN_ONLY).args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height:format=duration", "-of", "json"]).arg(dest);
    let out = run(&mut command, None, Duration::from_secs(60))?;
    let said: Value = serde_json::from_str(&out.stdout)?;
    let side = |name: &str| said["streams"][0][name].as_u64().filter(|side| *side > 0);
    let seconds = said["format"]["duration"].as_str().and_then(|text| text.parse().ok()).filter(|seconds: &f64| *seconds > 0.0);
    match (side("width"), side("height"), seconds) {
        (Some(width), Some(height), Some(seconds)) => Ok(Preview { width: width as u32, height: height as u32, seconds }),
        _ => Err(Problem::new(Code::Unexpected, "The preview could not be made.").detail("no picture came out").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_written_sideways_is_looked_at_as_it_is_shown() {
        let folder = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-turned-{}", std::process::id())));
        std::fs::create_dir_all(&folder).unwrap();
        let (flat, turned) = (folder.join("flat.mp4"), folder.join("turned.mp4"));
        let ffmpeg = |args: &[&str]| std::process::Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).status().is_ok_and(|status| status.success());
        // Without ffmpeg there is nothing to try.
        if !ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=320x180:duration=1", "-f", "lavfi", "-i", "sine=duration=1", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", flat.to_str().unwrap()]) {
            return;
        }
        assert!(ffmpeg(&["-display_rotation", "90", "-i", flat.to_str().unwrap(), "-c", "copy", turned.to_str().unwrap()]));
        let size = |file: &Path| look(file.to_str().unwrap()).map(|look| (look.width, look.height)).unwrap();
        assert_eq!((size(&flat), size(&turned)), ((320, 180), (180, 320)));
        std::fs::remove_dir_all(folder).unwrap();
    }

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
        // HDR of either kind is told, as joining it takes more work.
        let film = |colours: &str| parse_look(&said.replace(r#""disposition":{"attached_pic":1}"#, colours)).unwrap().hdr;
        assert!(film(r#""color_transfer":"smpte2084""#) && film(r#""color_transfer":"arib-std-b67""#) && film(r#""color_primaries":"bt2020""#));
        assert!(!film(r#""color_transfer":"bt709""#));
    }

    #[test]
    fn the_length_is_what_the_packets_add_up_to_or_span() {
        assert_eq!(scanned("0.0,1.0\n1.0,1.0\n2.0,1.0\n"), Some(3.0));
        // Times squeezed together: the packets still add up. Durations left out: the times still span.
        assert_eq!(scanned("0.0,1.0\n0.0,1.0\n0.0,1.0\n"), Some(3.0));
        assert_eq!(scanned("10.0,N/A\n70.0,N/A\n"), Some(60.0));
        assert_eq!(scanned("N/A,N/A\n"), None);
    }

    #[test]
    fn the_picture_ends_with_its_last_packet_counted_from_the_files_start() {
        assert_eq!(picture_ends("packet,1.5,0.5\npacket,2.5,N/A\npacket,2.0,0.5,side\npacket,N/A,1.0\nformat,1.0\n"), Some(1.5));
        assert_eq!(picture_ends("packet,0.0,0.04\nformat,N/A\n"), Some(0.04));
        assert_eq!(picture_ends("format,0.0\n"), None);
    }

    #[test]
    fn a_store_that_cannot_be_reached_is_not_a_bad_file() {
        let source = "https://x/u/a/uploads/1/connection.mp4?sig=tls";
        let said = |words: &str| out_of_reach(&format!("{source}: {words}"), source);
        assert!(said("Server returned 503 Service Unavailable") && said("Connection refused"));
        assert!(!said("moov atom not found") && !said("Invalid data found when processing input"));
    }

    #[test]
    fn a_codec_nothing_decodes_is_the_files_fault_whatever_the_file_is_called() {
        let source = "https://x/u/a/uploads/1/no decoder found.mp4?sig=1";
        let said = |words: &str| undecodable(&format!("{words}: {source}"), source);
        assert!(said("Decoding requested, but no decoder found for: none"));
        assert!(!said("Cannot allocate memory") && !said("No space left on device"));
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
