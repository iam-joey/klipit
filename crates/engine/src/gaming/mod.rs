//! Gaming and streamer clips: finding the moments a transcript cannot show.
//!
//! The picker reads words, and the winning gaming clips are mostly not words: a scream, a laugh that cannot be held in, a silence
//! and then an explosion, a streamer frozen in front of a cutscene, a chat that all types "💀" at once. This module measures
//! those (the sound, the chat replay of a YouTube live, the streamer's camera and the game's cuts), joins them into candidate
//! windows, writes down only the parts of a long stream that matter, and hands the model the signals beside the transcript.
//!
//! * [`audio`]: shouts, laughter-like pulses and silences broken by an explosion, from the sound alone.
//! * [`chat`]: how fast the chat comes and how much of it laughs, cheers or groans.
//! * [`visual`]: the camera moving hard, the game cutting, cinematic bars; [`camera`] finds where the camera is and moves its box onto
//!   the picture; [`face`] reads the streamer's face on it (who, and what it shows).
//! * [`gate`]: is a candidate the streamer playing, with a real picture of the game (not a pause screen, a menu, a mosaic, a friend)?
//! * [`lag`]: how late the chat answers this stream, and how far each sign of the sound is trusted.
//! * [`windows`]: the signals joined, and the best windows from them.
//! * [`regions`]: writing down only those windows of a long stream.
//! * [`shape`]: where the payoff of a picked clip is and how much tail to keep after it.
//! * [`title`]: the title as the winning reels write it, and its emoji.
//! * [`limits`]: the bounds on a clip's length, as data.
//! * [`blind`]: a viewer who has only the clip says whether it opens clearly, has a moment, ends naturally and delivers its title.
//! * [`standalone`]: the picked clips re-cut so that each makes sense on its own, by a model that sees the clip and the stretch round it.

pub mod audio;
pub mod blind;
pub mod camera;
pub mod checks;
pub mod chat;
pub mod cli;
pub mod cover;
pub mod face;
pub mod funny;
pub mod gate;
pub mod lag;
pub mod limits;
pub mod prompt;
pub mod regions;
pub mod shape;
pub mod standalone;
pub mod style;
pub mod title;
pub mod vision;
pub mod visual;
pub mod windows;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;

use crate::intake::{self, media};
use crate::layouts::scan::part_for;
use crate::layouts::settings::Settings;
use crate::paths;
use crate::problem::{Code, Problem};
pub use windows::{Signals, Window};

pub const SIGNALS_FILE: &str = "gaming-signals.json";
const VERSION: u32 = 1;
/// The picture of a window is read from this far before its peak, and after it, so that the setup and the reaction are in it.
pub const LOOK_BEFORE: f64 = 30.0;
pub const LOOK_AFTER: f64 = 12.0;
/// The picture is downloaded at this width (720p).
pub const LOOK_WIDTH: u32 = 1280;
/// How many of a stream's best windows have their picture read before the clips are picked.
pub const LOOK_WINDOWS: usize = 80;
/// How many windows the stream's best moments come to: about one in every three minutes would be too many to read; the model is shown
/// these and picks the clips from them. What is said round them is written down, and the rest of the stream is not.
pub const HEARD_WINDOWS: usize = 120;
/// The most the speech service is asked to listen to, in hours.
pub const HEARD_HOURS: f64 = 2.5;
/// A video whose windows come to this much of it is written down whole: there is nothing worth leaving out.
const WHOLE_SHARE: f64 = 0.8;
/// The chat replay as it is fetched: big, and not kept once it is measured.
pub const CHAT_FILE: &str = "live_chat.json";
/// The folder of the pictures cut for the model to look at, in the video's folder: not kept once the clips are picked.
pub const FRAMES_FOLDER: &str = "vision";

/// Gives back what was fetched and cut only to find and look at a stream's moments, once its clips are picked: the picture of every
/// stretch but those of the clips chosen (`kept`, which the layouts go on to use), and the pictures cut for the model. All of it can be
/// had again. Returns the bytes of picture given back.
pub fn tidy(folder: &Path, kept: &[(f64, f64)]) -> u64 {
    let _ = std::fs::remove_dir_all(folder.join(FRAMES_FOLDER));
    match intake::keep_sections_of(folder, kept) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!("the picture fetched to find the moments was not given back: {error:#}");
            0
        }
    }
}

/// How a long look at a stream's picture is going.
pub enum Looking {
    /// The picture of the windows is coming down.
    Download(intake::Progress),
    /// The streamer's camera is being looked for.
    Camera,
    /// So many of the windows are read, of so many.
    Window { done: usize, of: usize },
}

/// What to say when nobody is heard talking in a gaming video: its moments are picked from what is said round the shouts and the laughs.
pub fn no_speech() -> Problem {
    Problem::new(Code::NoSpeech, "Nobody was heard talking in this stream, so there is nothing to pick its moments from.")
        .fix("Clipkit finds a stream's moments from what the streamer says round the shouts and laughs. Try a stream where the streamer talks, or check that the language chosen is the one they speak.")
}

/// `error` in a gaming video's own words, when it says that nothing is said in it.
pub fn in_gaming_words(error: anyhow::Error) -> anyhow::Error {
    if Problem::of(&error).code == Code::NoSpeech {
        return no_speech().into();
    }
    error
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Problem::cancelled().into());
    }
    Ok(())
}

/// Whether a clip is a gaming clip: it was made with a gaming style, or styled since with the captions and title of one (every caption look of a
/// gaming video is a style whose name says so, also when the captions are off).
pub fn is_gaming_clip(clip: &crate::clips::ClipFile) -> bool {
    clip.recipe.as_ref().is_some_and(|recipe| recipe.name.starts_with("gaming")) || clip.captions.style.starts_with("gaming")
}

/// The signals saved for the video in `folder`.
pub fn saved(folder: &Path) -> Option<Signals> {
    paths::read_json::<Signals>(&folder.join(SIGNALS_FILE))
        .filter(|signals| signals.version == VERSION)
        .map(Signals::measured)
}

pub fn save(folder: &Path, signals: &Signals) -> Result<()> {
    paths::write_atomic(&folder.join(SIGNALS_FILE), &serde_json::to_string(signals)?)
}

/// Measures the sound of the video in `folder` and reads its chat replay (`chat`, or the one saved with the video), and saves what
/// they say. A saved result is kept when it was made from the same chat.
pub fn analyse(folder: &Path, duration: f64, chat_file: Option<&Path>) -> Result<Signals> {
    let chat_file = chat_file
        .map(Path::to_path_buf)
        .or_else(|| Some(folder.join(CHAT_FILE)).filter(|file| file.is_file()));
    let chat_len = chat_file
        .as_ref()
        .and_then(|file| std::fs::metadata(file).ok())
        .map(|meta| meta.len());
    if let Some(done) = saved(folder) {
        // The chat replay is big and is not kept: signals made from one stay good when it is gone.
        let chat_same = done.chat.is_some() == chat_len.is_some() || (done.chat.is_some() && chat_len.is_none());
        if chat_same && (done.seconds as f64 - duration).abs() < 3.0 {
            return Ok(done);
        }
    }
    let speech = intake::speech_file(folder)?;
    let seconds = media::probe(&speech)?.duration;
    tracing::info!(seconds = seconds.round(), "gaming: measuring the sound");
    let audio = audio::measure(&speech, seconds)?;
    let length = audio.seconds();
    let chat = match &chat_file {
        Some(file) => {
            let messages = chat::read(file)?;
            tracing::info!(messages = messages.len(), "gaming: the chat replay is read");
            Some(chat::track(&messages, length))
        }
        None => None,
    };
    let signals = Signals {
        version: VERSION,
        seconds: length,
        audio,
        chat,
        visual: None,
        lag: None,
        looked: None,
    }
    .measured();
    save(folder, &signals)?;
    Ok(signals)
}

/// Reads the picture of the best `count` windows: downloads those parts of the stream (720p), finds the camera, and measures how the
/// camera moves and how the game cuts. The windows are ranked again with it. Returns the signals with the picture in.
pub fn look(
    folder: &Path,
    signals: &mut Signals,
    windows: &[Window],
    settings: &Settings,
    cancel: &AtomicBool,
    on_step: &mut dyn FnMut(Looking),
) -> Result<()> {
    let duration = signals.seconds as f64;
    let ranges: Vec<(f64, f64)> = windows::merged(
        windows,
        LOOK_BEFORE - windows::SETUP,
        LOOK_AFTER - windows::AFTER,
        duration,
    );
    tracing::info!(
        parts = ranges.len(),
        "gaming: downloading the picture of the windows"
    );
    let manifest = intake::fetch_sections(folder, &ranges, LOOK_WIDTH, cancel, &mut |progress| on_step(Looking::Download(progress)))?;
    check(cancel)?;
    on_step(Looking::Camera);
    // The camera is looked for in parts spread over the stream.
    let mut by_time: Vec<&Window> = windows.iter().collect();
    by_time.sort_by(|a, b| a.peak.total_cmp(&b.peak));
    let probes: Vec<(f64, f64)> = (0..4.min(by_time.len()))
        .map(|i| by_time[i * by_time.len() / 4.min(by_time.len())])
        .map(|w| (w.peak - 20.0, w.peak + 8.0))
        .filter(|(from, to)| *from >= 0.0 && *to <= duration)
        .collect();
    let mut stream_camera = camera::find(folder, &manifest, &probes, settings, cancel)?;
    // A bordered camera is moved onto its picture: the finder's rectangle can hold a strip of the overlay (see `camera::refine`).
    if !stream_camera.none && !stream_camera.cutout {
        let parts: Vec<(PathBuf, f64)> = probes
            .iter()
            .filter_map(|(from, to)| part_for(folder, &manifest, *from, *to, LOOK_WIDTH).ok())
            .map(|part| (part.file, part.file_from + 4.0))
            .take(3)
            .collect();
        match camera::refine(&parts, stream_camera.camera, cancel) {
            Ok(refined) => {
                stream_camera.camera = refined;
                camera::save(folder, &stream_camera)?;
            }
            Err(error) => {
                // A stop is not a camera that could not be refined.
                check(cancel)?;
                tracing::warn!("the camera's edges were not looked for: {error:#}");
            }
        }
    }
    tracing::info!(
        votes = stream_camera.votes,
        probes = stream_camera.probes,
        none = stream_camera.none,
        "gaming: the camera"
    );
    let camera = (!stream_camera.none).then_some(stream_camera.camera);
    read_windows(folder, &manifest, signals, windows, camera, settings, cancel, on_step)?;
    // The picture as the picking will find it: the picks are made from this, whatever is read of the picture later (see `Signals::looked`).
    signals.looked = signals.picture_stamp();
    save(folder, signals)
}

/// Reads the picture of `windows` (whose parts are downloaded) into the signals and saves them.
#[allow(clippy::too_many_arguments)]
fn read_windows(
    folder: &Path,
    manifest: &intake::Manifest,
    signals: &mut Signals,
    windows: &[Window],
    camera: Option<visual::Camera>,
    settings: &Settings,
    cancel: &AtomicBool,
    on_step: &mut dyn FnMut(Looking),
) -> Result<()> {
    let duration = signals.seconds as f64;
    let mut track = signals
        .visual
        .take()
        .unwrap_or_else(|| visual::Track::new(signals.seconds));
    track.fit(signals.seconds);
    let mut faces = crate::layouts::faces::Faces::new(settings.scan.face_finder);
    for (done, window) in windows.iter().enumerate() {
        // A stop keeps nothing of a look that is half made: the windows read so far are read again (their picture is on disk).
        check(cancel)?;
        on_step(Looking::Window { done, of: windows.len() });
        let (from, to) = (
            (window.peak - LOOK_BEFORE).max(0.0),
            (window.peak + LOOK_AFTER).min(duration),
        );
        match part_for(folder, manifest, from, to, LOOK_WIDTH) {
            Ok(part) => {
                visual::measure(&part.file, part.file_from, to - from, from, camera, &mut track)?;
                check(cancel)?;
                read_more(&part, from, to, camera, &mut faces, settings, &mut track, cancel);
            }
            Err(error) => {
                tracing::warn!("the picture of {from:.0} to {to:.0} s is not there: {error:#}")
            }
        }
    }
    gate::finish(&mut track);
    signals.visual = Some(track);
    save(folder, signals)?;
    Ok(())
}

/// The stretches `spans` (picked clips) whose picture was not read yet are downloaded and read, so that the gate can say what they show;
/// the signals with that picture in. Spans that are read already cost nothing. The stream's camera is the one that was found by
/// [`look`]; without one, only the game panel is read.
pub fn see(home: &Path, folder: &Path, spans: &[(f64, f64)], cancel: &AtomicBool) -> Result<Option<Signals>> {
    let Some(mut signals) = saved(folder) else {
        return Ok(None);
    };
    let seen = |track: &visual::Track, from: f64, to: f64| {
        let (a, b) = (from as usize, (to as usize).min(track.covered.len()));
        b > a && track.covered[a..b].iter().filter(|c| **c).count() * 2 >= b - a
    };
    let missing: Vec<&(f64, f64)> = spans
        .iter()
        .filter(|(from, to)| signals.visual.as_ref().is_none_or(|track| !seen(track, *from, *to)))
        .collect();
    if missing.is_empty() {
        return Ok(Some(signals));
    }
    let windows: Vec<Window> = missing.iter().flat_map(|(from, to)| look_peaks(*from, *to)).map(|peak| signals.window_at(peak, 0.0)).collect();
    let settings = Settings::load(home)?;
    let duration = signals.seconds as f64;
    let ranges = windows::merged(&windows, LOOK_BEFORE - windows::SETUP, LOOK_AFTER - windows::AFTER, duration);
    tracing::info!(parts = ranges.len(), "gaming: reading the picture of picked clips that were not looked at");
    let manifest = intake::fetch_sections(folder, &ranges, LOOK_WIDTH, cancel, &mut |_| {})?;
    let camera = camera::saved(folder).filter(|found| !found.none).map(|found| found.camera);
    read_windows(folder, &manifest, &mut signals, &windows, camera, &settings, cancel, &mut |_| {})?;
    Ok(saved(folder))
}

/// The peaks of the windows whose looks (each from [`LOOK_BEFORE`] before its peak to [`LOOK_AFTER`] after) together cover `from` to
/// `to`: one for a clip, several for a longer stretch (a pick with the seconds round it that the stand-alone pass reads).
fn look_peaks(from: f64, to: f64) -> Vec<usize> {
    let mut peaks = Vec::new();
    let mut covered = from;
    while covered < to {
        // The last look ends where the stretch does, so that nothing is read past it.
        let peak = (covered + LOOK_BEFORE).min((to - LOOK_AFTER).max(from));
        peaks.push(peak.round() as usize);
        if peak + LOOK_AFTER <= covered {
            break;
        }
        covered = peak + LOOK_AFTER;
    }
    peaks
}

/// Reads the streamer's face on the camera and the writing on the game panel in the part of the stream from `from` to `to`, which `part`
/// holds, and puts both into `track`. What cannot be read is left unread (the gate then says nothing about it).
#[allow(clippy::too_many_arguments)]
fn read_more(
    part: &crate::layouts::scan::Part,
    from: f64,
    to: f64,
    camera: Option<visual::Camera>,
    faces: &mut crate::layouts::faces::Faces,
    settings: &Settings,
    track: &mut visual::Track,
    cancel: &AtomicBool,
) {
    let (first, last) = (from.round() as usize, (to.round() as usize).min(track.covered.len()));
    if first >= last {
        return;
    }
    if let Some(camera) = camera.as_ref() {
        if (first..last).any(|s| track.faced[s] < 0.0) {
            match face::read(&part.file, part.file_from, to - from, camera, faces, &settings.scan) {
                Ok(seen) => {
                    for (at, looks) in face::by_second(&seen).into_iter().enumerate() {
                        if first + at < last {
                            track.looks[first + at] = looks;
                            track.faced[first + at] = 0.0;
                        }
                    }
                }
                Err(error) => tracing::warn!("the camera of {from:.0} to {to:.0} s was not read: {error:#}"),
            }
        }
    }
    // (A stop is told by the caller, at the next window: what is left of this one is not read.)
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    if (first..last).all(|s| track.lines[s] == 0.0) {
        match gate::lines_of_text(&part.file, part.file_from, to - from, camera, faces) {
            Ok(lines) => {
                for (at, count) in lines.into_iter().enumerate() {
                    if first + at < last {
                        track.lines[first + at] = count;
                    }
                }
            }
            Err(error) => tracing::warn!("the writing of {from:.0} to {to:.0} s was not read: {error:#}"),
        }
    }
}

/// The windows to write down: the best ones by their signals, with the setup before them, and what the speech service will be asked to
/// listen to in all (at most `budget` seconds).
pub fn regions_for(signals: &Signals, count: usize, budget: f64) -> (Vec<Window>, Vec<(f64, f64)>) {
    let windows = signals.balanced(count, 0.0, signals.seconds as f64);
    let duration = signals.seconds as f64;
    let mut kept = Vec::new();
    for window in &windows {
        kept.push(window.clone());
        let regions = windows::merged(&kept, REGION_BEFORE, REGION_AFTER, duration);
        if regions::total_seconds(&regions) > budget {
            kept.pop();
            break;
        }
    }
    let regions = windows::merged(&kept, REGION_BEFORE, REGION_AFTER, duration);
    (kept, regions)
}

/// What is heard before a window (so that the setup and the line that starts the story are written down) and after it (the outcome).
/// A window starts 14 s before its peak and ends 5 s after it, so this is a minute before the peak and half a minute after: a clip's
/// setup can be 45 to 60 s before its payoff, and its outcome 25 to 30 s after.
pub const REGION_BEFORE: f64 = 46.0;
pub const REGION_AFTER: f64 = 25.0;

/// A line for a person: the window as a time, its score and why.
pub fn describe(window: &Window) -> String {
    format!(
        "{} peak (score {:.2}): {}",
        crate::moments::clock(window.peak),
        window.score,
        window.reasons.join("; ")
    )
}

/// Where the chat replay of a link is kept, fetched when it is not there; `None` when the video has none. `cancel` stops the wait.
pub fn chat_for(origin: &str, folder: &Path, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
    intake::ytdlp::live_chat(origin, folder, cancel)
}

/// Whether the picture of the stream was looked at: its camera is known (or known not to be there) and the windows' picture is in the signals.
pub fn looked(folder: &Path, signals: &Signals) -> bool {
    camera::saved(folder).is_some() && signals.visual.is_some()
}

/// What is done for a gaming video before its words are written down, the way the steps are run by hand (`clipkit gaming signals`, then
/// `gaming look`): its sound and its chat replay are measured, and the picture of its best windows is read (the streamer's camera, how it
/// moves, how the game cuts). Each step keeps what it made, so a video that was measured is not measured again. `tell` is given a line
/// for a person as each step begins and as it goes; `cancel` stops it, which is the only failure: a step that cannot be done is left out,
/// and the signals there are come back (`None` when the sound itself could not be measured; the clips are then picked from the words).
pub fn measure(home: &Path, folder: &Path, info: &intake::VideoInfo, cancel: &AtomicBool, tell: &mut dyn FnMut(String)) -> Result<Option<Signals>> {
    let stopped = |error: anyhow::Error, what: &str| {
        if Problem::is_cancelled(&error) {
            return Err(error);
        }
        tracing::warn!("{what}: {error:#}");
        Ok(())
    };
    let has_chat = saved(folder).is_some_and(|signals| signals.chat.is_some());
    let mut chat = None;
    if info.kind == intake::Kind::Link && !has_chat {
        tell("Fetching the chat of the stream, to see where it went wild".into());
        match chat_for(&info.origin, folder, cancel) {
            Ok(file) => chat = file,
            Err(error) => stopped(error, "the chat replay was not fetched")?,
        }
    }
    check(cancel)?;
    tell("Listening for the shouts, laughs and chat bursts of the stream".into());
    let mut signals = match analyse(folder, info.duration, chat.as_deref()) {
        Ok(signals) => signals,
        Err(error) => {
            stopped(error, "the stream's sound and chat could not be measured")?;
            return Ok(None);
        }
    };
    // The chat replay is tens of megabytes and what it says is in the signals now.
    if signals.chat.is_some() {
        let _ = std::fs::remove_file(folder.join(CHAT_FILE));
    }
    check(cancel)?;
    if !looked(folder, &signals) {
        tell("Looking at the picture of the stream's best moments".into());
        let windows = signals.balanced(LOOK_WINDOWS, 0.0, signals.seconds as f64);
        let settings = Settings::load(home)?;
        let mut said = String::new();
        let result = look(folder, &mut signals, &windows, &settings, cancel, &mut |step| {
            let note = match step {
                Looking::Download(progress) => progress.parts_note().map(|note| note.replace("the video", "the best moments of the stream")),
                Looking::Camera => Some("Finding where the streamer's camera is".into()),
                Looking::Window { done, of } => Some(format!("Looking at the stream's best moments: {} of {of}", done + 1)),
            };
            if let Some(note) = note.filter(|note| *note != said) {
                said.clone_from(&note);
                tell(note);
            }
        });
        if let Err(error) = result {
            stopped(error, "the picture of the stream was not looked at")?;
            // What a look that failed part of the way left in the signals is not kept: the saved ones are as they were.
            return Ok(saved(folder));
        }
    }
    Ok(Some(signals))
}

/// The parts of a gaming video to write down, when that is less than the whole of it: the regions round its best windows, within the
/// hours the speech service is asked for. `None` when the windows come to most of the video (a short or a dense one), which is then
/// written down whole.
pub fn regions_to_hear(signals: &Signals) -> Option<Vec<(f64, f64)>> {
    let (_, regions) = regions_for(signals, HEARD_WINDOWS, HEARD_HOURS * 3600.0);
    (!regions.is_empty() && regions::total_seconds(&regions) < WHOLE_SHARE * signals.seconds as f64).then_some(regions)
}

/// The signals of a gaming video's picks, with the windows listed to the model: `None` for a podcast, or when the signals were not made.
pub fn context(folder: &Path, content_type: &str) -> Option<(Signals, Vec<Window>)> {
    if content_type != "gaming" {
        return None;
    }
    let signals = saved(folder)?;
    let windows = signals.balanced(signals.seconds / 30 + 10, 0.0, signals.seconds as f64);
    Some((signals, windows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_looks_at_a_stretch_cover_all_of_it_and_a_clip_needs_one() {
        let covers = |from: f64, to: f64| {
            let peaks = look_peaks(from, to);
            let mut reached = from;
            for peak in &peaks {
                assert!(*peak as f64 - LOOK_BEFORE <= reached + 0.5, "a gap before the look at {peak}");
                reached = reached.max(*peak as f64 + LOOK_AFTER);
            }
            assert!(reached >= to - 0.5, "{from} to {to} is read only to {reached}");
            peaks
        };
        // A clip of 20 s is one look, which ends where the clip does.
        assert_eq!(covers(100.0, 120.0), [108]);
        // A pick of 40 s with 45 s each side, as the stand-alone pass reads it: the seconds before the pick are read too.
        assert_eq!(covers(100.0, 230.0), [130, 172, 214, 218]);
        // A stretch at the very start of the stream.
        assert_eq!(covers(0.0, 30.0), [18]);
    }

    #[test]
    fn the_words_round_a_window_reach_a_setup_a_minute_before_the_peak_and_an_outcome_half_a_minute_after() {
        assert!(windows::SETUP + REGION_BEFORE >= 60.0 && windows::AFTER + REGION_AFTER >= 30.0);
    }
}
