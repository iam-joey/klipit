//! Laying the sounds over the voice, at export.
//!
//! The voice comes first: the clip's kept parts are cut out of the source sound, joined and
//! levelled to -14 LUFS. The sounds are placed on a track of their own, each at its label's loudness
//! times its cue's volume times the clip's volume, and added on top, so they never turn the voice
//! down. The result is then finished: measured, moved by the gain that makes it -14 LUFS, held under
//! -1 dBFS by a limiter (which takes some loudness back from a peaky sound), measured again and
//! corrected until it is within a fifth of a LU of the target, so peaky game audio ends as loud as
//! speech does and the export's own check never fails it. With the sounds off the result is the
//! levelled voice and nothing else.
//!
//! Swear words the person chose to cover are taken out of the voice before it is levelled, word by word from its start
//! to its end, and a beep goes on the sounds' track in their place when the choice is a bleep.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use super::library::{Library, RATE};
use super::place::starts;
use super::voice;
use crate::clips::{Censor, ClipFile, Cover, Span, Timeline};
use crate::intake::media::{guard_inputs, tool};
use crate::intake::{Kind as SourceKind, Manifest};
use crate::music::{self, Bed};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::{fit_graph, run};

/// The loudness every clip ends at.
pub const TARGET_LUFS: f64 = -14.0;
/// The limiter's ceiling: -1 dBFS.
const CEILING: f64 = 0.891;
/// What a quick look adds to the AAC encoder: its fast search for the bits, which takes a few hundredths of the time and is not heard in a look.
const QUICK_AAC: [&str; 2] = ["-aac_coder", "fast"];
/// The same in dBFS (-1.0), for what is not measured.
const CEILING_DB: f64 = -1.0;
/// Where two parts of the voice meet they are crossfaded over this many seconds.
const JOIN: f64 = 0.012;
/// A covered word fades out and back in over this many seconds, so that its edges do not click.
const FADE: f64 = 0.004;
/// The beep that takes a swear's place: a tone this high, at this height (-12 dBFS) on the sounds' track.
const BLEEP_HZ: f64 = 1000.0;
const BLEEP_LEVEL: f64 = 0.25;
const LIMIT: Duration = Duration::from_secs(900);
/// The finished sound is accepted this close to the target, in LU (the export's check allows a whole one).
const TOLERANCE: f64 = 0.2;
/// How many times the level is corrected after the first try. A limiter that takes loudness back needs one or two.
const CORRECTIONS: usize = 3;

/// The last this many seconds of the clip's sound are watched for an ending that is much louder than the rest (the source's music swelling).
const TAIL: f64 = 2.0;
/// An ending this many LU louder than the clip before it is put down to this many LU above it.
const TAIL_LOUDER: f64 = 3.0;
const TAIL_LEFT: f64 = 1.5;
/// The ending is brought down over this many seconds.
const TAIL_EASE: f64 = 0.5;

/// How long the voice of the lead fades in and out, so that its two ends do not click against what is next to them (the silence before it, the clip after it).
const LEAD_FADE: f64 = 0.01;

/// The lead of `clip` as the sound has it: where it starts on the clip's own clock and how long it is, in seconds; `None` for a clip that starts with itself.
/// (The sound is made for the clip moved onto the picture's frames, whose lead is the one the picture plays.)
fn lead_place(clip: &ClipFile) -> Option<(f64, f64)> {
    let lead = clip.lead()?;
    let at = Timeline::new(clip).clip_time(lead.start)?;
    Some((at, lead.seconds()))
}

/// `covered` (seconds of the clip) on the clock of the video, which starts with the lead: each stretch is that much later, and a stretch that is in the lead
/// is also there, where the lead plays it.
fn on_video(covered: &[Span], lead: Option<(f64, f64)>) -> Vec<Span> {
    let Some((at, seconds)) = lead else {
        return covered.to_vec();
    };
    let in_lead = covered
        .iter()
        .map(|span| Span { start: span.start.max(at), end: span.end.min(at + seconds) })
        .filter(|span| span.end > span.start)
        .map(|span| Span { start: span.start - at, end: span.end - at });
    in_lead.chain(covered.iter().map(|span| Span { start: span.start + seconds, end: span.end + seconds })).collect()
}

/// What was written: how many sounds are in the track and how loud it came out.
#[derive(Debug, Clone, PartialEq)]
pub struct Mixed {
    /// How many sounds are in it. Zero for the plain voice.
    pub sounds: usize,
    /// How loud the file is, measured: integrated loudness in LUFS, and the highest peak in dBFS.
    pub lufs: f64,
    pub peak: f64,
    /// How far the finishing moved the level to land on -14 LUFS, in dB: below zero is lowered, above is raised.
    pub gain: f64,
    /// How the music bed sat against the voice, when the clip has one.
    pub bed: Option<Bed>,
}

/// The file with the sound of the video in `folder`: the audio that was downloaded, or the video file itself.
pub fn source_audio(folder: &Path, manifest: &Manifest) -> PathBuf {
    match (&manifest.audio, manifest.info.kind) {
        (Some(audio), _) => folder.join(audio),
        (None, SourceKind::File) => PathBuf::from(&manifest.info.origin),
        (None, SourceKind::Link) => folder.join("audio.m4a"),
    }
}

pub(super) fn ffmpeg(args: &[&str]) -> Result<String> {
    ffmpeg_saying("error", args)
}

/// Runs ffmpeg with `level` of log, which is what it reports its measurements at ("info").
fn ffmpeg_saying(level: &str, args: &[&str]) -> Result<String> {
    let graph = fit_graph(&guard_inputs(args))?;
    let mut command = Command::new(tool("ffmpeg")?);
    command
        .args(["-v", level, "-nostats", "-nostdin", "-y"])
        .args(&graph.args);
    let output = run(&mut command, None, LIMIT)?;
    if !output.success {
        return Err(
            Problem::new(Code::Unexpected, "The sound of the clip could not be made.")
                .fix("Try again. If it keeps happening, send a report from Settings.")
                .detail(format!("ffmpeg: {}", output.last_error_line()))
                .into(),
        );
    }
    Ok(output.stderr)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A filter that silences each stretch of `covered` (seconds into the clip), with a short fade at both ends. Its gain is worked
/// out for every sample, so the silence starts and ends where the word does.
fn silencer(covered: &[Span]) -> String {
    let gains: Vec<String> = covered
        .iter()
        .map(|span| {
            format!(
                "(1-between(t,{0:.4},{1:.4})*min(1,min(t-{0:.4},{1:.4}-t)/{FADE}))",
                span.start, span.end
            )
        })
        .collect();
    if gains.is_empty() {
        return String::new();
    }
    // One expression for every channel.
    format!("aeval='val(ch)*{}':c=same,", gains.join("*"))
}

/// How long the clip's voice fades out at its end, in seconds: a short fade, so that it does not click against the silence after it, or the longer one a
/// style asks for (a gaming clip's sound fades out over a fifth of a second).
fn closing_fade(clip: &ClipFile) -> f64 {
    clip.recipe.as_ref().and_then(|recipe| recipe.ending.audio_fade).unwrap_or(0.012)
}

/// Where the source sound is read for `clip`'s voice (where from and for how long, seconds of the video): from the first moment of the video the clip
/// uses to the last, whatever order its parts play in.
fn voice_window(clip: &ClipFile) -> (f64, f64) {
    let (from, to) = clip.extent();
    // The part that is first in the video reaches back into what was cut away for its crossfade, unless the clip starts with it.
    let reach = if clip.kept.first().is_some_and(|span| span.start > from) { JOIN / 2.0 } else { 0.0 };
    let from = (from - reach).max(0.0);
    (from, to - from + 0.5)
}

/// The voice of the clip, as `voice` in a filter graph that reads the source sound from the start of [`voice_window`]:
/// joined from the kept parts, with the `covered` stretches silenced, and then passed through `cleaned` (what is done to the voice, see
/// [`voice::filters`]) and `level`, a loudnorm filter. With a `lead` (see [`lead_place`])
/// the voice of the video has a copy of that stretch of the levelled voice in front, faded in and out a little; the level is the clip's, so the lead is
/// as loud as the same words are in the clip.
fn voice_filter(clip: &ClipFile, cleaned: &str, level: &str, covered: &[Span], lead: Option<(f64, f64)>) -> String {
    let origin = voice_window(clip).0;
    let parts = clip.kept.len();
    let leading = lead.is_some();
    // Parts that play out of their order in the video are not crossfaded: in ffmpeg 7.1, which production runs, `acrossfade` gives no sound at all when
    // its second input ends before its first. Each is faded out and in over half as long instead, and they are laid end to end.
    let moved = clip.kept.windows(2).any(|pair| pair[1].start < pair[0].start);
    let mut graph = Vec::new();
    if parts > 1 {
        graph.push(format!(
            "[0:a]asplit={parts}{}",
            (0..parts)
                .map(|index| format!("[a{index}]"))
                .collect::<String>()
        ));
    }
    for (index, span) in clip.kept.iter().enumerate() {
        let source = if parts > 1 {
            format!("[a{index}]")
        } else {
            "[0:a]".to_string()
        };
        // Each part reaches half the crossfade past its cut into the sound that was cut away, so that the two overlap by the
        // whole crossfade and the track is as long as the picture.
        let (lead, tail) = (
            if index > 0 && !moved { JOIN / 2.0 } else { 0.0 },
            if index + 1 < parts && !moved { JOIN / 2.0 } else { 0.0 },
        );
        // The clip opens and closes with a short fade, so that it does not click against the silence round it. A style may ask for a longer
        // one at the end (a gaming clip's sound fades out over a fifth of a second).
        let closing = closing_fade(clip).min(span.seconds() + lead);
        // (With a lead the closing fade is put on the clip's voice after the lead is cut from it: see below.)
        let fades = format!(
            "{}{}",
            if index == 0 { ",afade=t=in:d=0.01" } else { "" },
            if index + 1 == parts && !leading {
                format!(
                    ",afade=t=out:st={:.3}:d={closing:.3}",
                    (span.seconds() + lead - closing).max(0.0)
                )
            } else {
                String::new()
            }
        );
        let (from, to) = ((span.start - origin - lead).max(0.0), span.end - origin + tail);
        let mut joins = String::new();
        if moved && index > 0 {
            joins += &format!(",afade=t=in:d={}", JOIN / 2.0);
        }
        if moved && index + 1 < parts {
            joins += &format!(",afade=t=out:st={:.4}:d={}", (to - from - JOIN / 2.0).max(0.0), JOIN / 2.0);
        }
        // A part whose sound stops early (or that lies past its end) is made up with silence to its full length, so that the sound is as long as the
        // picture and what follows stays in step with it.
        graph.push(format!(
            "{source}atrim=start={from:.4}:end={to:.4},asetpts=PTS-STARTPTS,apad=whole_dur={:.4}{fades}{joins}[k{index}]",
            to - from
        ));
    }
    // Joined by short crossfades, which make no click where two parts meet (and are too short to hear a dip in). In pairs, then pairs of pairs: one
    // after another, a recording with hundreds of cuts would pass its first words through hundreds of filters.
    let mut names: Vec<String> = (0..parts).map(|index| format!("[k{index}]")).collect();
    let mut made = 0;
    if moved {
        graph.push(format!("{}concat=n={parts}:v=0:a=1[j]", names.concat()));
        names = vec!["[j]".to_string()];
    }
    while names.len() > 1 {
        names = names
            .chunks(2)
            .map(|pair| match pair {
                [first, second] => {
                    made += 1;
                    graph.push(format!("{first}{second}acrossfade=d={JOIN}:c1=tri:c2=tri[j{made}]"));
                    format!("[j{made}]")
                }
                _ => pair[0].clone(),
            })
            .collect();
    }
    let joined = names.concat();
    let named = if lead.is_some() { "clip" } else { "voice" };
    graph.push(format!(
        "{joined}aformat=channel_layouts=stereo,{}{cleaned}{level},aresample={RATE}[{named}]",
        silencer(covered)
    ));
    if let Some((at, seconds)) = lead {
        // The lead's slice is of the voice as it is before its ending: a moment that reaches the clip's end must not fade out as if the clip were ending
        // there. The ending's fade is put on the clip's own copy, at the end of the clip.
        graph.push("[clip]asplit=2[whole][copy]".to_string());
        graph.push(format!(
            "[copy]atrim=start={at:.6}:end={:.6},asetpts=PTS-STARTPTS,afade=t=in:d={LEAD_FADE},afade=t=out:st={:.6}:d={LEAD_FADE}[lead]",
            at + seconds,
            (seconds - LEAD_FADE).max(0.0)
        ));
        let closing = closing_fade(clip).min(clip.seconds());
        graph.push(format!("[whole]afade=t=out:st={:.3}:d={closing:.3}[closed]", (clip.seconds() - closing).max(0.0)));
        graph.push("[lead][closed]concat=n=2:v=0:a=1[voice]".to_string());
    }
    graph.join(";")
}

/// Puts down an ending that is much louder than the rest of the clip, in place, and returns how many dB it was put down by (0 when it
/// was fine). A clip taken where the source's music swells, or an audience cheers, would otherwise end at twice the level it was heard
/// at. `seconds` is where the clip ends in `sound`.
fn tame_end(sound: &Path, seconds: f64, dir: &Path) -> Result<f64> {
    let from = (seconds - TAIL).max(0.0);
    if seconds - from < 1.0 {
        return Ok(0.0);
    }
    let tail = dir.join("tail.wav");
    ffmpeg(&[
        "-ss",
        &format!("{from:.3}"),
        "-t",
        &format!("{:.3}", seconds - from),
        "-i",
        &text(sound),
        "-c:a",
        "pcm_f32le",
        &text(&tail),
    ])?;
    // Against the clip up to the ending: the ending's own loudness would otherwise pull the whole up with it.
    let head = dir.join("head.wav");
    ffmpeg(&["-t", &format!("{from:.3}"), "-i", &text(sound), "-c:a", "pcm_f32le", &text(&head)])?;
    let (whole, _) = loudness(&head)?;
    let (end, _) = loudness(&tail)?;
    // Silence measures as -70 or less, and that is nothing to put down.
    if end <= -60.0 || end - whole < TAIL_LOUDER {
        return Ok(0.0);
    }
    let down = end - whole - TAIL_LEFT;
    let gain = 10f64.powf(-down / 20.0);
    let eased = dir.join("eased.wav");
    ffmpeg(&[
        "-i",
        &text(sound),
        "-af",
        &format!(
            "volume='if(lt(t,{from:.3}),1,if(lt(t,{seconds:.3}),1-(1-{gain:.5})*min(1,(t-{from:.3})/{TAIL_EASE}),{gain:.5}+(1-{gain:.5})*min(1,(t-{seconds:.3})/{TAIL_EASE})))':eval=frame",
        ),
        "-c:a",
        "pcm_f32le",
        &text(&eased),
    ])?;
    std::fs::rename(&eased, sound)?;
    Ok(down)
}

/// Listens to the clip's voice once, as it is before levelling, and returns the loudnorm filter that levels it exactly
/// (ffmpeg's two-pass loudnorm).
fn leveller(
    clip: &ClipFile,
    audio: &Path,
    from: f64,
    span: f64,
    covered: &[Span],
    cleaned: &str,
) -> Result<String> {
    let first = format!("loudnorm=I={TARGET_LUFS}:TP=-1.5:LRA=11:print_format=json");
    let report = ffmpeg_saying(
        "info",
        &[
            "-ss",
            &format!("{from:.3}"),
            "-t",
            &format!("{span:.3}"),
            "-i",
            &text(audio),
            "-filter_complex",
            &voice_filter(clip, cleaned, &first, covered, None),
            "-map",
            "[voice]",
            "-f",
            "null",
            "-",
        ],
    )?;
    let unheard = || {
        Problem::new(
            Code::Unexpected,
            "The loudness of the voice could not be measured.",
        )
        .detail(report.lines().last().unwrap_or_default())
    };
    let json: serde_json::Value = report
        .rfind('{')
        .zip(report.rfind('}'))
        .and_then(|(start, end)| serde_json::from_str(report.get(start..=end)?).ok())
        .ok_or_else(unheard)?;
    let field = |name: &str| json[name].as_str().ok_or_else(unheard);
    Ok(format!(
        "loudnorm=I={TARGET_LUFS}:TP=-1.5:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
        field("input_i")?,
        field("input_tp")?,
        field("input_lra")?,
        field("input_thresh")?,
        field("target_offset")?
    ))
}

/// The sounds of `clip` on a track as long as its video: stereo, 32-bit float, ready to add to the voice.
/// Returns the track and how many sounds are on it. A cue is where the clip has it, which is after the lead: it is not heard in the lead.
fn sound_track(clip: &ClipFile, library: &Library) -> Result<(Vec<f32>, usize)> {
    let timeline = Timeline::new(clip);
    let lead = clip.lead_seconds();
    let frames = (clip.video_seconds() * f64::from(RATE)).ceil() as usize + 1;
    let mut track = vec![0.0f32; frames * 2];
    let mut placed = 0;
    // The sounds the clip's effects bring (a whoosh with a whip) play even with the sounds turned off: the effect asked for them.
    for cue in clip.sounds.cues.iter().cloned().chain(clip.effect_cues()) {
        let cue = &cue;
        let sound = library.get(&cue.name)?;
        let Some(start) = starts(cue, library, &timeline) else {
            continue;
        };
        let gain = (10f64.powf(sound.loudness / 20.0) * cue.volume * clip.sounds.volume) as f32;
        let first = ((start + lead) * f64::from(RATE)) as usize;
        for (offset, sample) in sound
            .samples
            .iter()
            .enumerate()
            .take(frames.saturating_sub(first))
        {
            let value = sample * gain;
            track[(first + offset) * 2] += value;
            track[(first + offset) * 2 + 1] += value;
        }
        placed += 1;
    }
    Ok((track, placed))
}

/// Puts a beep on `track` over each stretch of `covered`.
fn add_bleeps(track: &mut [f32], covered: &[Span]) {
    let rate = f64::from(RATE);
    for span in covered {
        let (first, last) = (
            (span.start * rate) as usize,
            ((span.end * rate) as usize).min(track.len() / 2),
        );
        for frame in first..last {
            let t = (frame - first) as f64 / rate;
            let fade = (t / FADE).min((span.seconds() - t) / FADE).clamp(0.0, 1.0);
            let value = ((std::f64::consts::TAU * BLEEP_HZ * t).sin() * BLEEP_LEVEL * fade) as f32;
            track[frame * 2] += value;
            track[frame * 2 + 1] += value;
        }
    }
}

/// A stereo WAV file of 32-bit float samples (left and right interleaved).
fn write_wav(path: &Path, samples: &[f32]) -> Result<()> {
    let channels: u16 = 2;
    let bytes = (samples.len() * 4) as u32;
    let mut file = Vec::with_capacity(samples.len() * 4 + 44);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + bytes).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&3u16.to_le_bytes());
    file.extend_from_slice(&channels.to_le_bytes());
    file.extend_from_slice(&RATE.to_le_bytes());
    file.extend_from_slice(&(RATE * 4 * u32::from(channels)).to_le_bytes());
    file.extend_from_slice(&(4 * channels).to_le_bytes());
    file.extend_from_slice(&32u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&bytes.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    std::fs::write(path, file)?;
    Ok(())
}

/// How loud a sound file is: its integrated loudness in LUFS and its highest peak in dBFS.
pub fn loudness(file: &Path) -> Result<(f64, f64)> {
    let report = ffmpeg_saying(
        "info",
        &[
            "-i",
            &text(file),
            "-vn",
            "-af",
            "ebur128=peak=true:framelog=quiet",
            "-f",
            "null",
            "-",
        ],
    )?;
    let after = |marker: &str, label: &str| -> Option<f64> {
        let rest = &report[report.find(marker)?..];
        let line = rest
            .lines()
            .find(|line| line.trim_start().starts_with(label))?;
        line.split_whitespace().nth(1)?.parse().ok()
    };
    match (
        after("Integrated loudness:", "I:"),
        after("True peak:", "Peak:"),
    ) {
        (Some(lufs), Some(peak)) => Ok((lufs, peak)),
        _ => Err(Problem::new(
            Code::Unexpected,
            "The loudness of the sound track could not be measured.",
        )
        .detail(report.lines().last().unwrap_or_default())
        .into()),
    }
}

/// Moves `input` to -14 LUFS with its peaks held under the ceiling, and returns the file and how many dB it was moved.
///
/// A sound whose peaks are far above its average (a game: explosions over a quiet bed) cannot be brought to -14 by loudnorm,
/// which keeps its peaks under -1.5 dBFS and so stops short; and a limiter that holds the peaks takes loudness back too. So the
/// gain is worked out from the measured loudness, the limiter is put after it, the result is measured again, and the gain is
/// corrected by what is still missing, at most [`CORRECTIONS`] times, from the same input each time (limiters are not stacked).
fn finish(input: &Path, dir: &Path, corrections: usize) -> Result<(PathBuf, f64)> {
    let (heard, peak) = loudness(input)?;
    let ceiling_db = 20.0 * CEILING.log10();
    let mut gain = TARGET_LUFS - heard;
    // Already there, with nothing above the ceiling: nothing to do (speech that loudnorm levelled, most of the time).
    if gain.abs() <= TOLERANCE && peak <= ceiling_db {
        return Ok((input.to_path_buf(), 0.0));
    }
    let out = dir.join("finished.wav");
    for attempt in 0..=corrections {
        ffmpeg(&[
            "-i",
            &text(input),
            "-af",
            &format!("volume={gain:.3}dB,alimiter=limit={CEILING}:level=disabled"),
            "-c:a",
            "pcm_f32le",
            &text(&out),
        ])?;
        // With no correction to make there is nothing to measure for.
        if corrections == 0 {
            break;
        }
        let (now, _) = loudness(&out)?;
        if (TARGET_LUFS - now).abs() <= TOLERANCE || attempt == corrections {
            break;
        }
        gain += TARGET_LUFS - now;
    }
    Ok((out, gain))
}

/// The encoder for an output file, by its extension: `.m4a` or `.wav`.
fn encoder(out: &Path) -> Result<&'static [&'static str]> {
    match out.extension().and_then(|extension| extension.to_str()) {
        Some("m4a") => Ok(&["-c:a", "aac", "-b:a", "192k"]),
        Some("wav") => Ok(&["-c:a", "pcm_s16le", "-ar", "48000"]),
        _ => Err(Problem::new(
            Code::BadInput,
            format!(
                "The sound track {} must be a .m4a or a .wav file.",
                out.display()
            ),
        )
        .into()),
    }
}

/// Writes the sound of `clip` to `out` (`.m4a` or `.wav`): its voice from `audio`, levelled, with the clip's sound
/// cues from `library` on top. A clip with no cues in it gets the levelled voice alone. The swear words `censor` covers
/// are silent, or a beep where they were.
pub fn mix(
    clip: &ClipFile,
    library: &Library,
    audio: &Path,
    out: &Path,
    censor: &Censor,
) -> Result<Mixed> {
    Ok(mix_inner(clip, library, (audio, 0.0), out, censor, None, false)?.0)
}

/// What a quick look lets the mix leave out: the listening to the voice (`level` is the loudnorm filter an earlier mix of the same voice
/// returned), and the measuring after the level is set, which ends the sound within half a loudness unit of -14 instead of a fifth.
#[derive(Debug, Clone, Copy, Default)]
pub struct Quick<'a> {
    pub level: Option<&'a str>,
}

fn mix_inner(
    clip: &ClipFile,
    library: &Library,
    (audio, audio_from): (&Path, f64),
    out: &Path,
    censor: &Censor,
    quick: Option<Quick>,
    by_gain: bool,
) -> Result<(Mixed, String)> {
    let encoder = encoder(out)?;
    let (voice_start, span) = voice_window(clip);
    // Where the voice is read from in `audio`, whose own start is `audio_from` seconds into the video.
    let seek = (voice_start - audio_from).max(0.0);
    let (mut track, sounds) = sound_track(clip, library)?;
    let covered = censor.covered(clip);
    let lead = lead_place(clip);
    let bleeping = censor.cover() == Some(Cover::Bleep) && !covered.is_empty();
    if bleeping {
        add_bleeps(&mut track, &on_video(&covered, lead));
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Over an end card the music carries on after the voice, which is over with the clip: the sound is as long as the picture, card included.
    let tail = if clip.music.is_some() {
        clip.end_card_seconds()
    } else {
        0.0
    };
    let seconds = format!("{:.3}", clip.video_seconds() + tail);
    let (gain, bed, level) = paths::in_scratch_dir("sounds", |dir| {
        let (voice, sounds_wav, bed_wav, summed) = (
            dir.join("voice.wav"),
            dir.join("sounds.wav"),
            dir.join("bed.wav"),
            dir.join("sum.wav"),
        );
        let cleaned = voice::filters(clip.voice, dir)?;
        let level = match quick.and_then(|quick| quick.level) {
            Some(known) => known.to_string(),
            None if by_gain => "anull".to_string(),
            None => leveller(clip, audio, seek, span, &covered, &cleaned)?,
        };
        ffmpeg(&[
            "-ss",
            &format!("{seek:.3}"),
            "-t",
            &format!("{span:.3}"),
            "-i",
            &text(audio),
            "-filter_complex",
            &voice_filter(clip, &cleaned, &level, &covered, lead),
            "-map",
            "[voice]",
            "-c:a",
            "pcm_f32le",
            &text(&voice),
        ])?;
        // What goes on top of the voice: the sounds, and the music bed, which is set against the finished voice.
        let mut layers = vec![voice.clone()];
        if sounds > 0 || bleeping {
            write_wav(&sounds_wav, &track)?;
            layers.push(sounds_wav);
        }
        let bed = match &clip.music {
            Some(setting) => {
                let file = music::Library::open(&paths::home())?.file(&setting.track)?;
                let heard = music::decode(&voice, 0.0, span + clip.lead_seconds(), 2)?;
                // The song runs unbroken under the lead and the clip: it starts as much earlier in the song as the lead is long, so that what plays at a
                // moment of the clip is what played there without a lead (when the song has that much before its start; else it comes up to that late).
                let mut setting = setting.clone();
                setting.offset = (setting.offset - clip.lead_seconds()).max(0.0);
                let (samples, report) = music::make(&file, &setting, &heard, clip.video_seconds() + tail)?;
                write_wav(&bed_wav, &samples)?;
                layers.push(bed_wav);
                Some(report)
            }
            None => None,
        };
        let input = if layers.len() == 1 {
            voice
        } else {
            let mut args: Vec<String> = Vec::new();
            for layer in &layers {
                args.extend(["-i".to_string(), text(layer)]);
            }
            let inputs: String = (0..layers.len())
                .map(|index| {
                    format!(
                        "[{}]",
                        if index == 0 && tail > 0.0 {
                            "v".into()
                        } else {
                            format!("{index}:a")
                        }
                    )
                })
                .collect();
            // Past the clip the voice is silent: what the source says after its last kept moment is cut off, and the sum runs as long as the bed.
            let (cut, longest) = if tail > 0.0 {
                (
                    format!(
                        "[0:a]atrim=duration={:.4},asetpts=PTS-STARTPTS[v];",
                        clip.video_seconds()
                    ),
                    "longest",
                )
            } else {
                (String::new(), "first")
            };
            args.extend([
                "-filter_complex".to_string(),
                format!(
                    "{cut}{inputs}amix=inputs={}:duration={longest}:normalize=0[sum]",
                    layers.len()
                ),
                "-map".to_string(),
                "[sum]".to_string(),
                "-c:a".to_string(),
                "pcm_f32le".to_string(),
                text(&summed),
            ]);
            ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
            summed
        };
        // An ending that is far louder than the rest of the clip (the source's music coming up, the bed swelling as the voice stops) is
        // put down before the whole is levelled. The end card, which is past the clip, is the music's and is left as it is.
        let eased = tame_end(&input, clip.video_seconds(), dir)?;
        if eased > 0.0 {
            tracing::info!(clip = %clip.id, down_db = eased, "the ending was louder than the rest of the clip and was put down");
        }
        let (finished, gain) = finish(&input, dir, if quick.is_some() { 0 } else { CORRECTIONS })?;
        let mut args = vec![
            "-i".to_string(),
            text(&finished),
            "-t".to_string(),
            seconds.clone(),
        ];
        args.extend(encoder.iter().map(|argument| argument.to_string()));
        if quick.is_some() && out.extension().is_some_and(|extension| extension == "m4a") {
            args.extend(QUICK_AAC.map(String::from));
        }
        args.push(text(out));
        ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
        Ok((gain, bed, level))
    })?;
    // A quick look does not listen to the finished file again.
    let (lufs, peak) = if quick.is_some() {
        (TARGET_LUFS, CEILING_DB)
    } else {
        loudness(out)?
    };
    Ok((
        Mixed {
            sounds,
            lufs,
            peak,
            gain,
            bed,
        },
        level,
    ))
}

/// Whether `clip`'s sound is its voice alone: no sounds on it (its cues, those its effects ask for, a beep for a swear) and no music bed.
pub fn voice_only(clip: &ClipFile, censor: &Censor) -> bool {
    let bleeping = censor.cover() == Some(Cover::Bleep) && !censor.covered(clip).is_empty();
    (!clip.sounds.on || clip.sounds.cues.is_empty())
        && clip.effect_cues().is_empty()
        && !bleeping
        && clip.music.is_none()
}

/// The levelled voice of a clip that has no sounds on it, in one pass, for a quick look. `level` is the loudnorm filter an earlier
/// call returned for the same sound, which saves listening to the voice again (a clip with a stretch cut out is as loud as it was, to
/// a tenth of a decibel); with none it is measured, as [`mix`] does. Returns the filter used.
///
/// The export's sound goes through two more steps after this (a measurement, and a correction that a quiet voice does not need), so
/// the two differ by well under a decibel where the voice is not peaky, and not at all in length.
pub fn mix_voice(
    clip: &ClipFile,
    audio: &Path,
    out: &Path,
    censor: &Censor,
    level: Option<&str>,
) -> Result<String> {
    let encoder = encoder(out)?;
    let (voice_start, span) = voice_window(clip);
    let covered = censor.covered(clip);
    paths::in_scratch_dir("voice", |dir| {
        let cleaned = voice::filters(clip.voice, dir)?;
        let level = match level {
            Some(known) => known.to_string(),
            None => leveller(clip, audio, voice_start, span, &covered, &cleaned)?,
        };
        let lead = lead_place(clip);
        let mut args: Vec<String> = [
            "-ss".to_string(),
            format!("{voice_start:.3}"),
            "-t".to_string(),
            format!("{span:.3}"),
            "-i".to_string(),
            text(audio),
            "-filter_complex".to_string(),
            voice_filter(clip, &cleaned, &level, &covered, lead),
            "-map".to_string(),
            "[voice]".to_string(),
            "-t".to_string(),
            format!("{:.3}", clip.video_seconds()),
        ]
        .to_vec();
        args.extend(encoder.iter().map(|argument| argument.to_string()));
        if out.extension().is_some_and(|extension| extension == "m4a") {
            args.extend(QUICK_AAC.map(String::from));
        }
        args.push(text(out));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        ffmpeg(&args)?;
        Ok(level)
    })
}

/// The sound of `clip` as the export wants it: with its sounds when the clip has them turned on, otherwise the levelled voice alone
/// (and the sounds its effects ask for, which do not wait for the sounds to be turned on). The voice is read from `audio`, which is the
/// video's sound from `audio_from` seconds in: 0 for all of it, and where it starts for a part of the video that was fetched.
pub fn mix_for_export(
    clip: &ClipFile,
    library: &Library,
    (audio, audio_from): (&Path, f64),
    out: &Path,
    censor: &Censor,
) -> Result<Mixed> {
    let mut each = clip.clone();
    if !each.sounds.on {
        each.sounds.cues.clear();
    }
    Ok(mix_inner(&each, library, (audio, audio_from), out, censor, None, false)?.0)
}

/// [`mix_for_export`] for a quick look (see [`Quick`]). Returns the level it used, for the next mix of the same voice.
pub fn mix_for_look(
    clip: &ClipFile,
    library: &Library,
    audio: &Path,
    out: &Path,
    censor: &Censor,
    quick: Quick,
) -> Result<String> {
    let mut each = clip.clone();
    if !each.sounds.on {
        each.sounds.cues.clear();
    }
    Ok(mix_inner(&each, library, (audio, 0.0), out, censor, Some(quick), false)?.1)
}

/// [`mix_for_export`] for a long recording, in about a quarter of the time. The voice is gone through once and brought to -14 by a gain and a
/// limiter, as the whole mix always ends: loudnorm, which listens to it all and then goes through it all again, is most of the other's time.
pub fn mix_long(
    clip: &ClipFile,
    library: &Library,
    (audio, audio_from): (&Path, f64),
    out: &Path,
    censor: &Censor,
) -> Result<Mixed> {
    let mut each = clip.clone();
    if !each.sounds.on {
        each.sounds.cues.clear();
    }
    Ok(mix_inner(&each, library, (audio, audio_from), out, censor, None, true)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{CueSource, SoundCue, Span, SwearMode};
    use crate::intake::media::probe;
    use crate::process::scratch;

    /// Twelve seconds of "speech" at an arbitrary level: a tone that comes and goes.
    fn voice_file(folder: &Path) -> Option<PathBuf> {
        tool("ffmpeg").ok()?;
        let file = folder.join("source.wav");
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=220:duration=25",
            "-af",
            "tremolo=f=3:d=0.8,volume=0.3",
            "-ar",
            "48000",
            &text(&file),
        ])
        .ok()?;
        Some(file)
    }

    /// Twenty seconds of game-like audio: a quiet hum with a loud, short boom every second, so the peaks are high and the
    /// average is low (the kind of sound a single pass of loudnorm cannot bring to -14 without clipping the booms).
    fn peaky_file(folder: &Path) -> Option<PathBuf> {
        tool("ffmpeg").ok()?;
        let file = folder.join("peaky.wav");
        ffmpeg(&["-f", "lavfi", "-i", "aevalsrc=0.95*sin(2*PI*70*t)*exp(-40*mod(t\\,1))+0.01*sin(2*PI*300*t):d=20:s=48000:c=stereo", &text(&file)]).ok()?;
        Some(file)
    }

    #[test]
    fn a_voice_that_stops_before_the_picture_does_is_made_up_with_silence() {
        if tool("ffmpeg").is_err() {
            return;
        }
        let folder = scratch("sounds-short-voice");
        // The sound ends at 11.5 s, half a second before the clip does.
        let source = folder.join("short.wav");
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=220:duration=11.5", "-af", "volume=0.3", "-ar", "48000", &text(&source)]).unwrap();
        let mut clip = clip();
        clip.sounds.cues.clear();
        let mixed = folder.join("mixed.wav");
        mix_voice(&clip, &source, &mixed, &Censor::none(), None).unwrap();
        let seconds: f64 = probe_seconds(&mixed);
        assert!((seconds - clip.seconds()).abs() < 0.03, "{seconds} s of sound for {} s of clip", clip.seconds());
    }

    fn probe_seconds(file: &Path) -> f64 {
        crate::intake::media::probe(file).unwrap().duration
    }

    fn clip() -> ClipFile {
        let mut clip = made();
        clip.kept = vec![
            Span {
                start: 1.0,
                end: 5.0,
            },
            Span {
                start: 7.0,
                end: 12.0,
            },
        ];
        clip.cuts.truncate(1);
        clip.cuts[0].earliest = 5.0;
        clip.cuts[0].latest = 7.0;
        clip.sounds.cues = vec![
            SoundCue::new(1.0, "impact", CueSource::Auto),
            SoundCue::new(4.8, "whoosh", CueSource::Auto),
            SoundCue::new(9.0, "boom", CueSource::Tagged),
            SoundCue::new(11.5, "riser", CueSource::Tagged),
        ];
        clip
    }

    #[test]
    fn the_sounds_sit_on_a_track_at_their_labelled_levels_and_the_volume_scales_them_all() {
        let (clip, library) = (clip(), Library::starter().unwrap());
        let (track, placed) = sound_track(&clip, &library).unwrap();
        assert_eq!(placed, 4);
        let frame = |seconds: f64| (seconds * f64::from(RATE)) as usize * 2;
        // The hit opens the clip, and its loudest point is at its label, -4 dBFS.
        let hit_peak = track[frame(0.0)..frame(0.35)]
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        assert!(
            (20.0 * f64::from(hit_peak).log10() + 4.0).abs() < 0.05,
            "{hit_peak}"
        );
        // The boom is at 6.0 s into the clip and the riser (1.6 s) ends on its moment, 8.5 s, so it starts at 6.9: quiet before the boom, a riser after it.
        assert!(track[frame(4.4)..frame(5.99)]
            .iter()
            .all(|sample| *sample == 0.0));
        assert!(track[frame(8.3)..frame(8.5)]
            .iter()
            .any(|sample| *sample != 0.0));
        assert!(track[frame(8.51)..].iter().all(|sample| *sample == 0.0));
        // One volume scales the whole track.
        let mut quieter = clip.clone();
        quieter.sounds.volume = 0.5;
        let (half, _) = sound_track(&quieter, &library).unwrap();
        assert!(half
            .iter()
            .zip(&track)
            .all(|(half, full)| (half * 2.0 - full).abs() < 1e-6));
    }

    #[test]
    fn an_ending_far_louder_than_the_rest_is_put_down_and_an_even_one_is_left() {
        if tool("ffmpeg").is_err() {
            return;
        }
        let folder = scratch("sounds-tame-end");
        let swell = folder.join("swell.wav");
        // Eight quiet seconds, then two loud ones: the source's music coming up at the end.
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=220:duration=8", "-f", "lavfi", "-i", "sine=frequency=330:duration=2", "-filter_complex", "[0:a]volume=0.05[a];[1:a]volume=0.6[b];[a][b]concat=n=2:v=0:a=1", "-ar", "48000", &text(&swell)]).unwrap();
        let (whole_before, _) = loudness(&swell).unwrap();
        let down = tame_end(&swell, 10.0, &folder).unwrap();
        assert!(down > 5.0, "put down by {down} dB");
        // The ending now sits a couple of LU above the clip, not twenty.
        let tail = folder.join("check.wav");
        ffmpeg(&["-ss", "8", "-t", "2", "-i", &text(&swell), &text(&tail)]).unwrap();
        let (end, _) = loudness(&tail).unwrap();
        let (whole, _) = loudness(&swell).unwrap();
        assert!(end - whole < 6.0, "ending {end}, whole {whole} (was {whole_before})");
        // An even clip is not touched.
        let even = folder.join("even.wav");
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=220:duration=10", "-af", "volume=0.1", "-ar", "48000", &text(&even)]).unwrap();
        assert_eq!(tame_end(&even, 10.0, &folder).unwrap(), 0.0);
    }

    #[test]
    fn a_wav_is_written_as_float_stereo() {
        let folder = scratch("sounds-wav");
        let file = folder.join("x.wav");
        write_wav(&file, &[0.5, -0.5, 0.25, -0.25]).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(
            (&bytes[0..4], &bytes[8..12], bytes.len()),
            (&b"RIFF"[..], &b"WAVE"[..], 44 + 16)
        );
        assert_eq!(f32::from_le_bytes(bytes[44..48].try_into().unwrap()), 0.5);
    }

    /// The samples of a 16-bit mono or stereo WAV file as written by `mix` for a `.wav` (left channel only).
    fn samples_of(file: &Path) -> Vec<i16> {
        let bytes = std::fs::read(file).unwrap();
        let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        bytes[data..]
            .chunks_exact(4)
            .map(|frame| i16::from_le_bytes([frame[0], frame[1]]))
            .collect()
    }

    #[test]
    fn a_cut_through_a_steady_tone_makes_no_click_and_leaves_the_track_as_long_as_the_picture() {
        let folder = scratch("sounds-cut-click");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        // A pure tone at a steady level, so that anything but the tone is a fault of the join.
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=20",
            "-af",
            "volume=0.3",
            "-ar",
            "48000",
            &text(&source),
        ])
        .unwrap();
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        clip.parts[0].start = 1.0;
        let out = folder.join("cut.wav");
        mix(&clip, &library, &source, &out, &Censor::none()).unwrap();
        let samples = samples_of(&out);
        // 4 + 5 seconds kept.
        assert!(
            (samples.len() as f64 / 48000.0 - 9.0).abs() < 0.01,
            "{}",
            samples.len()
        );
        // The tone at this level changes by about 330 * 2 pi / 48000 of its height from one sample to the next; the join is at 4 seconds.
        let height = samples.iter().map(|s| i32::from(*s).abs()).max().unwrap();
        let steepest = |from: f64, to: f64| {
            samples[(from * 48000.0) as usize..(to * 48000.0) as usize]
                .windows(2)
                .map(|w| (i32::from(w[1]) - i32::from(w[0])).abs())
                .max()
                .unwrap()
        };
        let (around, elsewhere) = (steepest(3.9, 4.1), steepest(1.0, 3.0));
        assert!(
            around as f64 <= elsewhere as f64 * 1.15 + 2.0,
            "a click at the join: {around} against {elsewhere} (height {height})"
        );
    }

    #[test]
    fn a_long_recordings_mix_is_as_long_and_as_loud_with_no_click_at_any_of_its_many_cuts() {
        let folder = scratch("sounds-long");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:duration=20", "-af", "volume=0.3", "-ar", "48000", &text(&source)]).unwrap();
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        // Eleven parts of 0.8 s, half a second apart.
        clip.kept = (0..11).map(|n| Span { start: 1.0 + 1.3 * f64::from(n), end: 1.8 + 1.3 * f64::from(n) }).collect();
        clip.parts[0].start = 1.0;
        let out = folder.join("long.wav");
        let mixed = mix_long(&clip, &library, (&source, 0.0), &out, &Censor::none()).unwrap();
        assert!((mixed.lufs - TARGET_LUFS).abs() < 0.5, "{}", mixed.lufs);
        let samples = samples_of(&out);
        assert!((samples.len() as f64 / 48000.0 - 8.8).abs() < 0.01, "{}", samples.len());
        let steepest = |from: f64, to: f64| {
            samples[(from * 48000.0) as usize..(to * 48000.0) as usize].windows(2).map(|w| (i32::from(w[1]) - i32::from(w[0])).abs()).max().unwrap()
        };
        let (anywhere, within) = (steepest(0.1, 8.7), steepest(0.1, 0.7));
        assert!(anywhere as f64 <= within as f64 * 1.15 + 2.0, "a click at a join: {anywhere} against {within}");
    }

    #[test]
    fn the_voice_read_from_a_part_of_the_video_is_the_voice_read_from_all_of_it() {
        let folder = scratch("sounds-part");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        // A tone that rises all the way through, so that sound read from the wrong moment is another sound.
        ffmpeg(&["-f", "lavfi", "-i", "aevalsrc=0.3*sin(2*PI*(200+20*t)*t):d=20:s=48000", &text(&source)]).unwrap();
        let part = folder.join("part.wav");
        ffmpeg(&["-ss", "0.4", "-t", "14", "-i", &text(&source), &text(&part)]).unwrap();
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        let (whole, cut) = (folder.join("whole.wav"), folder.join("cut.wav"));
        mix_for_export(&clip, &library, (&source, 0.0), &whole, &Censor::none()).unwrap();
        mix_for_export(&clip, &library, (&part, 0.4), &cut, &Censor::none()).unwrap();
        let (whole, cut) = (samples_of(&whole), samples_of(&cut));
        assert_eq!(whole.len(), cut.len());
        let furthest = whole.iter().zip(&cut).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap();
        assert!(furthest < 200, "{furthest}");
    }

    #[test]
    fn a_style_can_ask_for_the_sound_to_fade_out_over_a_fifth_of_a_second_at_the_end_and_without_it_the_cut_is_only_kept_from_clicking() {
        let folder = scratch("sounds-ending-fade");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:duration=20", "-af", "volume=0.3", "-ar", "48000", &text(&source)]).unwrap();
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        clip.parts[0].start = 1.0;
        let level = |samples: &[i16], from: f64, to: f64| {
            let part = &samples[(from * 48000.0) as usize..(to * 48000.0) as usize];
            (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
        };
        let plain = folder.join("plain.wav");
        mix(&clip, &library, &source, &plain, &Censor::none()).unwrap();
        let samples = samples_of(&plain);
        // Nine seconds kept: the last 20 ms are as loud as the rest but for the click-free 12 ms fade.
        assert!(level(&samples, 8.95, 8.99) > 0.5 * level(&samples, 4.0, 5.0));
        clip.recipe = Some(serde_json::from_value(serde_json::json!({"name": "gaming_seam", "ending": {"audio_fade": 0.2}})).unwrap());
        let faded = folder.join("faded.wav");
        mix(&clip, &library, &source, &faded, &Censor::none()).unwrap();
        let samples = samples_of(&faded);
        let (loud, middle, last) = (level(&samples, 4.0, 5.0), level(&samples, 8.85, 8.9), level(&samples, 8.97, 9.0));
        assert!(middle < 0.8 * loud && middle > 0.3 * loud, "{middle} against {loud}");
        assert!(last < 0.12 * loud, "{last} against {loud}");
    }

    #[test]
    fn a_sound_that_stops_early_is_made_up_with_silence_where_it_is_missing_however_much_that_is() {
        let folder = scratch("sounds-short");
        if tool("ffmpeg").is_err() {
            return;
        }
        let (mut clip, censor) = (clip(), Censor::none());
        clip.sounds.cues.clear();
        // The part that ends the source plays first: 7 to 12, then 1 to 5.
        clip.kept.reverse();
        for early in [0.7, 3.0] {
            let source = folder.join(format!("{early}.wav"));
            ffmpeg(&["-f", "lavfi", "-i", &format!("sine=frequency=330:duration={}", 12.0 - early), "-af", "volume=0.3", "-ar", "48000", &text(&source)]).unwrap();
            let out = folder.join(format!("voice-{early}.wav"));
            mix_voice(&clip, &source, &out, &censor, None).unwrap();
            let samples = samples_of(&out);
            let level = |from: f64, to: f64| {
                let part = &samples[(from * 48000.0) as usize..(to * 48000.0) as usize];
                (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
            };
            assert!((probe(&out).unwrap().duration - clip.video_seconds()).abs() < 0.05, "{early}");
            // Silent where the sound ran out, and the next part starts on time.
            assert!(level(5.0 - early + 0.05, 4.95) < 0.05 * level(1.0, 2.0), "{early}");
            assert!(level(5.05, 5.25) > 0.5 * level(1.0, 2.0), "{early}");
        }
    }

    #[test]
    fn the_sounds_an_effect_brings_play_even_with_the_sounds_off() {
        let folder = scratch("sounds-effect-cue");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.on = false;
        clip.sounds.cues.clear();
        clip.parts[0].start = 1.0;
        clip.add_effect(
            crate::clips::Effect::new(crate::clips::EffectKind::Whip, 2.0, 2.4)
                .with("sfx", serde_json::json!("whoosh")),
        )
        .unwrap();
        let mixed = mix_for_export(
            &clip,
            &library,
            (&source, 0.0),
            &folder.join("e.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(mixed.sounds, 1);
    }

    #[test]
    fn the_voice_in_one_pass_is_as_loud_and_as_long_as_the_mix_and_a_known_level_stands_in_for_listening_again(
    ) {
        let folder = scratch("sounds-voice-pass");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let mut clip = clip();
        clip.sounds.cues.clear();
        let (library, censor) = (Library::starter().unwrap(), Censor::none());
        assert!(voice_only(&clip, &censor));
        let mixed = folder.join("mixed.m4a");
        let mix = mix_for_export(&clip, &library, (&source, 0.0), &mixed, &censor).unwrap();
        let quick = folder.join("quick.m4a");
        let level = mix_voice(&clip, &source, &quick, &censor, None).unwrap();
        let (heard, _) = loudness(&quick).unwrap();
        assert!(
            (heard - mix.lufs).abs() < 0.5,
            "{heard} against {}",
            mix.lufs
        );
        let seconds = |file: &Path| {
            let report = ffmpeg_saying("info", &["-i", &text(file), "-f", "null", "-"]).unwrap();
            let at = report.rfind("time=").unwrap();
            report[at + 5..at + 16].to_string()
        };
        assert_eq!(seconds(&quick), seconds(&mixed));
        // With the level known, a clip with a stretch cut out is made without measuring again, and is as loud.
        let mut cut = clip.clone();
        cut.kept[1].start = 8.0;
        let again = folder.join("again.m4a");
        assert_eq!(
            mix_voice(&cut, &source, &again, &censor, Some(&level)).unwrap(),
            level
        );
        let (heard, _) = loudness(&again).unwrap();
        assert!((heard - TARGET_LUFS).abs() < 1.0, "{heard}");
        // A clip with its sounds turned on is not just a voice (turned off, its cues are not in the export either).
        let mut sounding = self::clip();
        sounding.sounds.on = true;
        assert!(!voice_only(&sounding, &censor));
        sounding.sounds.on = false;
        assert!(voice_only(&sounding, &censor));
    }

    #[test]
    fn a_cleaned_voice_ends_as_loud_and_as_long_as_any_in_the_export_and_in_the_quick_look() {
        let folder = scratch("sounds-voice");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.on = false;
        let seconds = |file: &str| (std::fs::metadata(folder.join(file)).unwrap().len() as f64) / f64::from(RATE * 4);
        mix_for_export(&clip, &library, (&source, 0.0), &folder.join("as-is.wav"), &Censor::none()).unwrap();
        for (name, clean) in [("light.wav", crate::clips::Clean::Light), ("strong.wav", crate::clips::Clean::Strong)] {
            clip.voice = Some(crate::clips::Voice { clean, level: true });
            let mixed = mix_for_export(&clip, &library, (&source, 0.0), &folder.join(name), &Censor::none()).unwrap();
            assert!((mixed.lufs - TARGET_LUFS).abs() < 1.0 && mixed.peak <= -0.9, "{mixed:?}");
            assert!((seconds(name) - seconds("as-is.wav")).abs() < 0.02, "{name}");
        }
        mix_voice(&clip, &source, &folder.join("quick.wav"), &Censor::none(), None).unwrap();
        assert!((seconds("quick.wav") - clip.video_seconds()).abs() < 0.02);
    }

    #[test]
    fn the_mix_is_at_minus_14_with_sounds_and_the_plain_voice_without_them() {
        let folder = scratch("sounds-mix");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let (clip, library) = (clip(), Library::starter().unwrap());
        let plain = mix_for_export(
            &{
                let mut off = clip.clone();
                off.sounds.on = false;
                off
            },
            &library,
            (&source, 0.0),
            &folder.join("plain.wav"),
            &Censor::none(),
        )
        .unwrap();
        let mixed = mix(
            &clip,
            &library,
            &source,
            &folder.join("mixed.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!((plain.sounds, mixed.sounds), (0, 4));
        assert!((plain.lufs - TARGET_LUFS).abs() < 1.0, "{plain:?}");
        assert!((mixed.lufs - TARGET_LUFS).abs() < 1.0, "{mixed:?}");
        assert!(mixed.peak <= -0.9, "{mixed:?}");
        // The plain voice is the levelled voice and nothing else: the same as a mix whose cues are all cut out.
        let mut none = clip.clone();
        none.sounds.cues.clear();
        mix(
            &none,
            &library,
            &source,
            &folder.join("empty.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(folder.join("plain.wav")).unwrap(),
            std::fs::read(folder.join("empty.wav")).unwrap()
        );
        assert_ne!(
            std::fs::read(folder.join("plain.wav")).unwrap(),
            std::fs::read(folder.join("mixed.wav")).unwrap()
        );
        // For the export, sounds that are off give the plain voice, and on give the mix.
        let mut off = clip.clone();
        off.sounds.on = false;
        mix_for_export(
            &off,
            &library,
            (&source, 0.0),
            &folder.join("export-off.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(folder.join("export-off.wav")).unwrap(),
            std::fs::read(folder.join("plain.wav")).unwrap()
        );
        off.sounds.on = true;
        mix_for_export(
            &off,
            &library,
            (&source, 0.0),
            &folder.join("export-on.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(folder.join("export-on.wav")).unwrap(),
            std::fs::read(folder.join("mixed.wav")).unwrap()
        );
    }

    #[test]
    fn a_look_of_a_clip_with_music_is_as_loud_and_as_long_as_the_mix_and_a_known_level_saves_listening_again(
    ) {
        let folder = scratch("sounds-music-look");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let bed = folder.join("bed.wav");
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=110:duration=6",
            "-ar",
            "48000",
            &text(&bed),
        ])
        .unwrap();
        let (mut clip, library, censor) = (clip(), Library::starter().unwrap(), Censor::none());
        clip.sounds.on = false;
        clip.parts[0].start = 1.0;
        clip.set_music(crate::clips::Music::new(bed.to_string_lossy()))
            .unwrap();
        assert!(!voice_only(&clip, &censor), "a bed is not just a voice");
        let whole =
            mix_for_export(&clip, &library, (&source, 0.0), &folder.join("whole.m4a"), &censor).unwrap();
        let level = mix_for_look(
            &clip,
            &library,
            &source,
            &folder.join("look.m4a"),
            &censor,
            Quick::default(),
        )
        .unwrap();
        let (heard, _) = loudness(&folder.join("look.m4a")).unwrap();
        assert!(
            (heard - whole.lufs).abs() < 0.6,
            "{heard} against {}",
            whole.lufs
        );
        let long = |file: &str| {
            let report = ffmpeg_saying(
                "info",
                &["-i", &text(&folder.join(file)), "-f", "null", "-"],
            )
            .unwrap();
            let at = report.rfind("time=").unwrap();
            report[at + 5..at + 16].to_string()
        };
        assert_eq!(long("look.m4a"), long("whole.m4a"));
        // With the level known, a clip with a stretch cut out is mixed without measuring the voice again, and is as loud.
        let mut cut = clip.clone();
        cut.kept[1].start = 8.0;
        let again = mix_for_look(
            &cut,
            &library,
            &source,
            &folder.join("again.m4a"),
            &censor,
            Quick {
                level: Some(&level),
            },
        )
        .unwrap();
        assert_eq!(again, level);
        let (heard, _) = loudness(&folder.join("again.m4a")).unwrap();
        assert!((heard - TARGET_LUFS).abs() < 1.0, "{heard}");
    }

    #[test]
    fn a_music_bed_is_summed_with_the_voice_and_the_result_is_still_at_minus_14_under_the_ceiling()
    {
        let folder = scratch("sounds-music");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let bed = folder.join("bed.wav");
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=110:duration=6",
            "-ar",
            "48000",
            &text(&bed),
        ])
        .unwrap();
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.on = false;
        clip.parts[0].start = 1.0;
        let plain = mix_for_export(
            &clip,
            &library,
            (&source, 0.0),
            &folder.join("plain.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(plain.bed, None);
        for level in [-6.0, 0.0] {
            let mut music = crate::clips::Music::new(bed.to_string_lossy());
            music.level = level;
            clip.set_music(music).unwrap();
            let out = folder.join(format!("music{level}.wav"));
            let mixed = mix_for_export(&clip, &library, (&source, 0.0), &out, &Censor::none()).unwrap();
            let report = mixed.bed.expect("a bed was made");
            assert!((report.speech_db - level).abs() < 0.5, "{report:?}");
            assert!((mixed.lufs - TARGET_LUFS).abs() < 0.5, "{mixed:?}");
            assert!(mixed.peak <= -0.9, "{mixed:?}");
            assert_ne!(
                std::fs::read(&out).unwrap(),
                std::fs::read(folder.join("plain.wav")).unwrap()
            );
            // The track is as long as the picture: the 9 s kept.
            assert!((samples_of(&out).len() as f64 / 48000.0 - 9.0).abs() < 0.01);
        }
        // Without music the sound is the plain voice, byte for byte.
        clip.clear_music().unwrap();
        mix_for_export(
            &clip,
            &library,
            (&source, 0.0),
            &folder.join("after.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(folder.join("after.wav")).unwrap(),
            std::fs::read(folder.join("plain.wav")).unwrap()
        );
        // A track that is not there is a problem the person can read.
        clip.set_music(crate::clips::Music::new("no-such-track"))
            .unwrap();
        let problem = Problem::of(
            &mix_for_export(
                &clip,
                &library,
                (&source, 0.0),
                &folder.join("x.wav"),
                &Censor::none(),
            )
            .unwrap_err(),
        );
        assert!(problem.message.contains("no-such-track"));
    }

    #[test]
    fn over_an_end_card_the_music_plays_on_alone_and_fades_out_while_the_voice_ends_with_the_clip() {
        let folder = scratch("sounds-music-card");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let bed = folder.join("bed.wav");
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=110:duration=6", "-ar", "48000", &text(&bed)]).unwrap();
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        clip.sounds.on = false;
        clip.parts[0].start = 1.0;
        let mut music = crate::clips::Music::new(bed.to_string_lossy());
        music.fade_out_ms = 1500;
        clip.set_music(music).unwrap();
        let mut recipe: crate::clips::Recipe = serde_json::from_value(serde_json::json!({"name": "x", "ending": {"card": {"seconds": 2.0, "text": "@me"}}})).unwrap();
        recipe.ending.card.as_mut().unwrap().fade_in = 0.0;
        let without = mix_for_export(&clip, &library, (&source, 0.0), &folder.join("plain.wav"), &Censor::none()).unwrap();
        clip.recipe = Some(recipe);
        let out = folder.join("card.wav");
        let mixed = mix_for_export(&clip, &library, (&source, 0.0), &out, &Censor::none()).unwrap();
        // 9 s of clip and a 2 s card: the sound is 11 s, as long as the picture.
        let samples = samples_of(&out);
        assert!((samples.len() as f64 / 48000.0 - 11.0).abs() < 0.01, "{}", samples.len());
        let power = |from: f64, to: f64| {
            let part = &samples[(from * 48000.0) as usize..(to * 48000.0) as usize];
            part.iter().map(|s| (f64::from(*s) / 32768.0).powi(2)).sum::<f64>() / part.len() as f64
        };
        // The 220 Hz voice is over at 9 s: the card has music (110 Hz) alone, and it fades out to nothing at the very end.
        assert!(power(9.2, 9.8) > 1e-5, "music over the card");
        assert!(power(10.95, 11.0) < power(9.2, 9.8) * 0.05, "faded out");
        assert!(mixed.bed.is_some() && without.bed.is_some());
        // Without a card nothing changes: 9 s.
        clip.recipe = None;
        mix_for_export(&clip, &library, (&source, 0.0), &folder.join("nocard.wav"), &Censor::none()).unwrap();
        assert!((samples_of(&folder.join("nocard.wav")).len() as f64 / 48000.0 - 9.0).abs() < 0.01);
    }

    #[test]
    fn peaky_game_audio_still_ends_at_minus_14_with_the_peaks_held_under_the_ceiling() {
        let folder = scratch("sounds-peaky");
        let Some(source) = peaky_file(&folder) else {
            return;
        };
        let (clip, library) = (clip(), Library::starter().unwrap());
        let (measured, _) = loudness(&source).unwrap();
        assert!(
            measured < -16.0,
            "the test sound should be quiet on average: {measured}"
        );
        for (name, on) in [("plain", false), ("with-sounds", true)] {
            let mut each = clip.clone();
            each.sounds.on = on;
            let out = folder.join(format!("{name}.m4a"));
            let mixed = mix_for_export(&each, &library, (&source, 0.0), &out, &Censor::none()).unwrap();
            // What the export's own check measures, of the finished file.
            let (lufs, peak) = loudness(&out).unwrap();
            assert!(
                (lufs - TARGET_LUFS).abs() <= 0.5,
                "{name}: {lufs} LUFS, {mixed:?}"
            );
            // The limiter holds the mix to -1 dBFS before it is encoded; the AAC encoder (this ffmpeg's) can overshoot that by half a dB, so the file's
            // own peak is held to under a quarter of a dB below full scale: nothing clips.
            assert!(peak <= -0.2, "{name}: peak {peak}");
        }
    }

    /// The left channel of a 16-bit WAV file.
    fn wav_left(file: &Path) -> Vec<f32> {
        let bytes = std::fs::read(file).unwrap();
        let data = bytes
            .windows(4)
            .position(|window| window == b"data")
            .unwrap()
            + 8;
        bytes[data..]
            .chunks_exact(4)
            .map(|frame| f32::from(i16::from_le_bytes([frame[0], frame[1]])) / 32768.0)
            .collect()
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum::<f64>()
            / samples.len().max(1) as f64)
            .sqrt()
    }

    #[test]
    fn a_swear_is_heard_as_said_silent_or_a_beep_exactly_where_the_word_was() {
        let folder = scratch("sounds-swears");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let (clip, library) = (clip(), Library::starter().unwrap());
        // The list can be anything: this one covers "was", which has room around it in the clip.
        let (timeline, word) = (Timeline::new(&clip), &clip.words[3]);
        let (from, to) = (
            timeline.clip_time(word.start).unwrap(),
            timeline.clip_time(word.end).unwrap(),
        );
        let heard = |mode: SwearMode| {
            let out = folder.join(format!("{}.wav", mode.name()));
            mix_for_export(
                &clip,
                &library,
                (&source, 0.0),
                &out,
                &Censor::new(mode, vec!["was".into()]),
            )
            .unwrap();
            wav_left(&out)
        };
        let (show, mute, bleep) = (
            heard(SwearMode::Show),
            heard(SwearMode::StarMute),
            heard(SwearMode::StarBleep),
        );
        let part = |samples: &[f32], (start, end): (f64, f64)| {
            samples[(start * 48000.0) as usize..(end * 48000.0) as usize].to_vec()
        };
        let (inside, before, after) = (
            (from + 0.02, to - 0.02),
            (from - 0.2, from - 0.05),
            (to + 0.05, to + 0.2),
        );
        // As said is the plain voice.
        mix_for_export(
            &clip,
            &library,
            (&source, 0.0),
            &folder.join("plain.wav"),
            &Censor::none(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(folder.join("plain.wav")).unwrap(),
            std::fs::read(folder.join("show.wav")).unwrap()
        );
        assert!(rms(&part(&show, inside)) > 0.02);
        // Muted: nothing in the word, and the voice either side of it as before.
        assert!(
            rms(&part(&mute, inside)) < 1e-4,
            "{}",
            rms(&part(&mute, inside))
        );
        for around in [before, after] {
            let ratio = rms(&part(&mute, around)) / rms(&part(&show, around));
            assert!((0.8..1.25).contains(&ratio), "{ratio}");
        }
        // Bleeped: the voice is gone from the word and a 1 kHz tone is there.
        let tone = part(&bleep, inside);
        let crossings = tone
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count() as f64;
        assert!(
            (crossings / (inside.1 - inside.0) - 2000.0).abs() < 150.0,
            "{crossings}"
        );
        assert!(rms(&tone) > 0.05);
        assert!(rms(&part(&bleep, before)) > 0.02 && rms(&part(&bleep, before)) < 0.5);
        // Nothing changes in how long the sound is.
        assert_eq!((mute.len(), bleep.len()), (show.len(), show.len()));
    }

    #[test]
    fn an_output_that_is_not_m4a_or_wav_is_refused_and_an_unknown_sound_is_named() {
        let (mut clip, library) = (clip(), Library::starter().unwrap());
        assert_eq!(
            Problem::of(
                &mix(
                    &clip,
                    &library,
                    Path::new("x.wav"),
                    Path::new("out.mp3"),
                    &Censor::none()
                )
                .unwrap_err()
            )
            .code,
            Code::BadInput
        );
        clip.sounds
            .cues
            .push(SoundCue::new(2.0, "kaboom", CueSource::Manual));
        let problem = Problem::of(&sound_track(&clip, &library).unwrap_err());
        assert!(problem.message.contains("kaboom") && problem.fix.unwrap().contains("impact"));
    }

    #[test]
    fn a_playlist_posing_as_the_source_sound_cannot_make_the_mix_reach_the_network() {
        if tool("ffmpeg").is_err() {
            return;
        }
        let (listener, playlist) = crate::intake::media::hostile_playlist("mix-playlist");
        let out = playlist.with_file_name("out.m4a");
        assert!(mix(
            &clip(),
            &Library::starter().unwrap(),
            &playlist,
            &out,
            &Censor::none()
        )
        .is_err());
        assert!(
            listener.accept().is_err(),
            "ffmpeg followed the playlist to the network"
        );
    }

    /// A clip of 20 seconds (1 to 21 s of the source) that opens with its best moment, 8.0 to 14.0 s of the source: 6 s that are 7.0 s into the clip. One cue,
    /// 3 s into the clip.
    fn leading() -> ClipFile {
        let mut clip = clip();
        clip.kept = vec![Span { start: 1.0, end: 21.0 }];
        clip.cuts.clear();
        clip.parts[0].start = 1.0;
        clip.sounds.cues = vec![SoundCue::new(4.0, "impact", CueSource::Auto)];
        clip.recipe = Some(serde_json::from_value(serde_json::json!({"name": "x", "best_first": true})).unwrap());
        clip.best_moment = Some(crate::clips::BestMoment { start: 8.0, end: 14.0, by: crate::clips::MomentBy::Manual });
        clip
    }

    /// The height of the tone of `hz` in `samples` (16-bit, left channel) from `from` to `to` seconds.
    fn height_of(samples: &[i16], from: f64, to: f64, hz: f64) -> f64 {
        let (first, last) = ((from * 48000.0) as usize, (to * 48000.0) as usize);
        let (mut cosine, mut sine) = (0.0, 0.0);
        for (n, sample) in samples[first..last].iter().enumerate() {
            let angle = std::f64::consts::TAU * hz * (first + n) as f64 / 48000.0;
            cosine += f64::from(*sample) * angle.cos();
            sine += f64::from(*sample) * angle.sin();
        }
        2.0 * (cosine * cosine + sine * sine).sqrt() / (last - first) as f64
    }

    #[test]
    fn the_lead_of_the_sound_is_a_slice_of_the_clips_own_voice_in_front_of_it_and_the_join_makes_no_click() {
        let folder = scratch("sounds-lead");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        // A tone that comes and goes (the voice file's), so that a slice taken from the wrong place is not the slice.
        let (mut clip, library) = (leading(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        let (with, without) = (folder.join("with.wav"), folder.join("without.wav"));
        mix(&clip, &library, &source, &with, &Censor::none()).unwrap();
        clip.recipe.as_mut().unwrap().best_first = false;
        mix(&clip, &library, &source, &without, &Censor::none()).unwrap();
        let (with, without) = (samples_of(&with), samples_of(&without));
        // 6 s longer, and everything after the lead is the clip's sound as it was (the level is the clip's).
        assert!((with.len() as f64 / 48000.0 - 26.0).abs() < 0.01, "{}", with.len());
        assert!((without.len() as f64 / 48000.0 - 20.0).abs() < 0.01);
        let shift = (6.0 * 48000.0) as usize;
        assert!(with[shift..].iter().zip(&without).all(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() <= 2));
        // The first 6 s are the clip's seconds 7.0 to 13.0, but for the 10 ms fades at each end.
        let slice = (7.0 * 48000.0) as usize;
        let lead = &with[..shift];
        let clip_part = &without[slice..slice + shift];
        let faded = (0.011 * 48000.0) as usize;
        assert!(lead[faded..shift - faded].iter().zip(&clip_part[faded..shift - faded]).all(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() <= 2));
        assert!(lead[faded..shift - faded].iter().any(|sample| sample.abs() > 1000), "the slice has something in it");
        // It starts and ends on a fade, so that it does not click against the silence before it or the clip after it.
        assert!(lead[..10].iter().all(|sample| sample.abs() < 300) && lead[shift - 10..].iter().all(|sample| sample.abs() < 300));
        let steepest = |samples: &[i16]| samples.windows(2).map(|pair| (i32::from(pair[1]) - i32::from(pair[0])).abs()).max().unwrap();
        assert!(steepest(&with[shift - 480..shift + 480]) as f64 <= steepest(&without[..48000]) as f64 * 1.2 + 2.0);
    }

    #[test]
    fn a_moment_that_reaches_the_end_of_the_clip_is_not_faded_out_in_the_lead_but_the_clip_still_ends_on_its_fade() {
        let folder = scratch("sounds-lead-ending");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        // The moment is the clip's last 6 s (15.0 to 21.0 s of the source), and the style fades the sound out over 0.2 s at the end, as a gaming clip's does.
        let (mut clip, library) = (leading(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        clip.recipe = Some(serde_json::from_value(serde_json::json!({"name": "x", "best_first": true, "ending": {"audio_fade": 0.2}})).unwrap());
        clip.best_moment = Some(crate::clips::BestMoment { start: 15.0, end: 21.0, by: crate::clips::MomentBy::Manual });
        assert_eq!(lead_place(&clip), Some((14.0, 6.0)));
        let (with, plain) = (folder.join("with.wav"), folder.join("plain.wav"));
        mix(&clip, &library, &source, &with, &Censor::none()).unwrap();
        // The same clip with no fade to speak of and no lead: what the voice is there when nothing fades it.
        clip.recipe = Some(serde_json::from_value(serde_json::json!({"name": "x"})).unwrap());
        mix(&clip, &library, &source, &plain, &Censor::none()).unwrap();
        let (with, plain) = (samples_of(&with), samples_of(&plain));
        let rate = 48000.0;
        let shift = (6.0 * rate) as usize;
        // The lead's last stretch before its own short fade (5.82 to 5.90 s) is as loud as the clip is at the same place, the 14.0 + 5.82 s of the clip.
        let loud = |samples: &[i16], from: f64, to: f64| samples[(from * rate) as usize..(to * rate) as usize].iter().map(|s| f64::from(*s).powi(2)).sum::<f64>().sqrt();
        let (in_lead, in_clip) = (loud(&with, 5.82, 5.90), loud(&plain, 14.0 + 5.82, 14.0 + 5.90));
        assert!(in_lead > 0.0 && in_lead > in_clip * 0.9 && in_lead < in_clip * 1.1, "{in_lead} against {in_clip}");
        // The clip itself ends on the fade: its last 0.1 s is a fraction of what it is without one.
        let end = with.len();
        let (closed, open) = (loud(&with, end as f64 / rate - 0.1, end as f64 / rate - 0.02), loud(&plain, plain.len() as f64 / rate - 0.1, plain.len() as f64 / rate - 0.02));
        assert!(closed < open * 0.5, "{closed} against {open}");
        assert!(with.len() > shift);
    }

    #[test]
    fn the_cues_are_heard_after_the_lead_and_a_swear_in_the_moment_is_beeped_in_both_places() {
        let library = Library::starter().unwrap();
        // A cue 3 s into the clip is heard at 9 s of the video, and not in the lead.
        let clip = leading();
        let (track, placed) = sound_track(&clip, &library).unwrap();
        assert_eq!(placed, 1);
        let frame = |seconds: f64| (seconds * f64::from(RATE)) as usize * 2;
        assert!(track[..frame(9.0)].iter().all(|sample| *sample == 0.0));
        assert!(track[frame(9.0)..frame(9.3)].iter().any(|sample| *sample != 0.0));
        assert_eq!(track.len() / 2, (26.0 * f64::from(RATE)).ceil() as usize + 1);
        // The covered stretches of the clip, on the video's clock: those of the moment are in the lead too.
        let (at, seconds) = lead_place(&clip).unwrap();
        assert_eq!((at, seconds), (7.0, 6.0));
        let covered = [Span { start: 6.0, end: 6.5 }, Span { start: 7.5, end: 8.0 }, Span { start: 9.0, end: 9.8 }];
        let moved: Vec<(f64, f64)> = on_video(&covered, Some((at, seconds))).iter().map(|span| ((span.start * 1e6).round() / 1e6, (span.end * 1e6).round() / 1e6)).collect();
        assert_eq!(moved, [(0.5, 1.0), (2.0, 2.8), (12.0, 12.5), (13.5, 14.0), (15.0, 15.8)]);
        assert_eq!(on_video(&covered, None), covered);
    }

    #[test]
    fn a_swear_that_is_bleeped_is_bleeped_in_the_lead_and_in_the_clip() {
        let folder = scratch("sounds-lead-bleep");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        let (mut clip, library) = (leading(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        clip.sounds.on = false;
        // The moment is 0.8 s before the word "was" and 6 s long, so the word is in it.
        let word = clip.words[3].clone();
        clip.best_moment = Some(crate::clips::BestMoment { start: word.start - 0.8, end: word.start + 5.2, by: crate::clips::MomentBy::Manual });
        assert!(clip.lead().is_some());
        let out = folder.join("bleep.wav");
        mix_for_export(&clip, &library, (&source, 0.0), &out, &Censor::new(SwearMode::StarBleep, vec!["was".into()])).unwrap();
        let heard = wav_left(&out);
        let (in_lead, in_clip) = (0.8 + 0.02, 6.0 + (word.start - 1.0) + 0.02);
        let length = word.end - word.start - 0.04;
        let part = |from: f64| heard[(from * 48000.0) as usize..((from + length) * 48000.0) as usize].to_vec();
        for (place, from) in [("lead", in_lead), ("clip", in_clip)] {
            let tone = part(from);
            let crossings = tone.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count() as f64;
            assert!((crossings / length - 2000.0).abs() < 200.0, "{place}: {crossings}");
            assert!(rms(&tone) > 0.05, "{place}");
        }
    }

    #[test]
    fn a_song_runs_unbroken_under_the_lead_and_the_clip_and_starts_as_much_earlier_in_the_song_as_the_lead_is_long() {
        let folder = scratch("sounds-lead-song");
        let Some(source) = voice_file(&folder) else {
            return;
        };
        // A steady voice and a song whose height rises with its time (a tone at 110 Hz, one twentieth of its time high): where it is is how high it is.
        let steady = folder.join("steady.wav");
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:duration=25", "-af", "volume=0.3", "-ar", "48000", &text(&steady)]).unwrap();
        drop(source);
        let song = folder.join("song.wav");
        ffmpeg(&["-f", "lavfi", "-i", "aevalsrc=0.05*t*sin(2*PI*110*t):d=30:s=48000:c=stereo", &text(&song)]).unwrap();
        let (mut clip, library) = (leading(), Library::starter().unwrap());
        clip.sounds.cues.clear();
        let mut music = crate::clips::Music::new(song.to_string_lossy());
        (music.offset, music.fade_in_ms, music.level) = (8.0, 0, -6.0);
        clip.set_music(music).unwrap();
        let (with, without) = (folder.join("with.wav"), folder.join("without.wav"));
        mix_for_export(&clip, &library, (&steady, 0.0), &with, &Censor::none()).unwrap();
        clip.recipe.as_mut().unwrap().best_first = false;
        mix_for_export(&clip, &library, (&steady, 0.0), &without, &Censor::none()).unwrap();
        let (with, without) = (samples_of(&with), samples_of(&without));
        assert!((with.len() as f64 / 48000.0 - 26.0).abs() < 0.01 && (without.len() as f64 / 48000.0 - 20.0).abs() < 0.01);
        // What plays at a moment of the clip is what played there without the lead: the song is at the same place in it (within a few percent).
        // (The two are not equally loud, since the lead is more voice for the level to be set against: a little over half a decibel here. What matters is that
        // it is the same everywhere: a song that started at the same place in the song, the lead's length too late, would be 14% too high at 3 s and 9% at 10 s.)
        let ratios: Vec<f64> = [3.0, 6.0, 10.0]
            .iter()
            .map(|at| height_of(&with, 6.0 + at, 6.0 + at + 0.5, 110.0) / height_of(&without, *at, *at + 0.5, 110.0))
            .collect();
        let (least, most) = (ratios.iter().copied().fold(f64::MAX, f64::min), ratios.iter().copied().fold(0.0, f64::max));
        assert!(most - least < 0.01 && (0.9..1.15).contains(&least), "{ratios:?}");
        // And it does not stop at the join: across it the song is as high as just before and just after, and rising.
        let (before, across, after) = (height_of(&with, 5.5, 5.9, 110.0), height_of(&with, 5.8, 6.2, 110.0), height_of(&with, 6.1, 6.5, 110.0));
        assert!(across > 0.8 * before.min(after) && before < after, "{before} {across} {after}");
        // With a song that has less than the lead before the place it starts at, it starts at its beginning and comes up that late.
        let mut early = leading();
        early.sounds.cues.clear();
        let mut music = crate::clips::Music::new(song.to_string_lossy());
        (music.offset, music.fade_in_ms, music.level) = (1.0, 0, -6.0);
        early.set_music(music).unwrap();
        let out = folder.join("early.wav");
        mix_for_export(&early, &library, (&steady, 0.0), &out, &Censor::none()).unwrap();
        let samples = samples_of(&out);
        // Offset 1.0 less 6 is 0: the song starts at its beginning with the video, so at 12.25 s of the video it is 12.25 s in, and at 6.25 s of it 6.25 s in (its
        // height is its time: the two heights are as 12.25 to 6.25 whatever the level, where a song started later in itself would give a smaller ratio).
        let ratio = height_of(&samples, 12.0, 12.5, 110.0) / height_of(&samples, 6.0, 6.5, 110.0);
        assert!((ratio - 12.25 / 6.25).abs() < 0.05, "{ratio}");
    }
}
