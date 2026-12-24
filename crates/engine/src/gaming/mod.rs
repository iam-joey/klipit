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
//! * [`blank`]: a clip that opens or ends on a black screen, or soon after a hard cut into another scene, is mended at that end.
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
pub mod blank;
pub mod blind;
pub mod camera;
pub mod chat;
pub mod checks;
pub mod cli;
pub mod cover;
pub mod face;
pub mod funny;
pub mod gate;
pub mod lag;
pub mod limits;
pub mod prompt;
pub mod regions;
pub mod segments;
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
/// The picture the stream is looked at in (the windows, the camera, the model's frames, the stand-alone pass, the black-screen check) is downloaded at 720p: the work wants
/// no more pixels (the frames are read at 320 x 180 and shown to the model at a fraction of the picture), and the parts of a long stream that are only checked for clips
/// come to about half the disk of the 1080p60 ones. The clips are made from a 1080p picture of their own stretches only, which the make step fetches (a part on
/// disk that is shorter than the size asked for is not taken for it: see [`intake::Section::meets`]). The number is the height the download is capped at.
pub const LOOK_WIDTH: u32 = 720;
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
pub const CHAT_FILE: &str = intake::chatlog::FILE;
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
    clip.recipe
        .as_ref()
        .is_some_and(|recipe| recipe.name.starts_with("gaming"))
        || clip.captions.style.starts_with("gaming")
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

/// Whether signals made earlier are still good for the video: they were made with a chat when there is one now (signals with a chat are kept when
/// the replay is gone, for it is big and not kept; signals made with none are made again when a replay is there), and for the sound as long as it
/// is now. The sound is the length of the speech file when it is still there (the video's stated length can differ from it by a few seconds), else
/// the video's stated `duration`.
fn keep_saved(
    done: &Signals,
    chat_there: bool,
    duration: f64,
    speech_seconds: Option<f64>,
) -> bool {
    (done.chat.is_some() || !chat_there)
        && (done.seconds as f64 - speech_seconds.unwrap_or(duration)).abs() < 3.0
}

/// Measures the sound of the video in `folder` and reads its chat replay (`chat`, or the one saved with the video), and saves what
/// they say. A saved result is kept while it is good (see [`keep_saved`]). `cancel` stops it between the pieces of sound and of chat.
pub fn analyse(
    folder: &Path,
    duration: f64,
    chapters: &[intake::Chapter],
    chat_file: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<Signals> {
    let chat_file = chat_file
        .map(Path::to_path_buf)
        .or_else(|| Some(folder.join(CHAT_FILE)).filter(|file| file.is_file()));
    let speech = intake::speech_file(folder);
    if let Some(mut done) = saved(folder) {
        let speech_seconds = speech
            .as_ref()
            .ok()
            .and_then(|file| media::probe(file).ok())
            .map(|info| info.duration);
        if keep_saved(&done, chat_file.is_some(), duration, speech_seconds) {
            // Signals made before the stretches of a stream were found get them from the sound they have (the chat's burst is kept as it was).
            if done.segments.is_empty() {
                done.segments = segments::find(duration, chapters, &done.audio.level);
                done = done.measured();
                save(folder, &done)?;
            }
            return Ok(done);
        }
    }
    let speech = speech?;
    let seconds = media::probe(&speech)?.duration;
    tracing::info!(seconds = seconds.round(), "gaming: measuring the sound");
    let raw = audio::measure_raw(&speech, seconds, cancel)?;
    // What the stream is made of is known before the signs are made rare, so that breaks do not set the scale.
    let stretches = segments::find(duration.max(raw.seconds() as f64), chapters, &raw.level);
    let play = segments::play_mask(&stretches, raw.seconds());
    for stretch in stretches
        .iter()
        .filter(|stretch| stretch.kind != segments::Kind::Play)
    {
        tracing::info!(
            from = stretch.start.round(),
            to = stretch.end.round(),
            "gaming: not play: {}",
            segments::describe(stretch)
        );
    }
    let audio = audio::calibrate(raw, Some(&play));
    let length = audio.seconds();
    // A chat that cannot be read is no chat: what the sound says is still worth having.
    let chat = match chat_file.as_deref().map(|file| chat::read(file, cancel)) {
        Some(Ok(messages)) => {
            tracing::info!(messages = messages.len(), "gaming: the chat replay is read");
            let track = chat::track_in(&messages, length, Some(&play));
            // The biggest bursts and what the crowd wrote in them are kept (the replay itself is given back).
            let spikes = chat::spikes(&messages, &track, 120);
            if let Ok(text) = serde_json::to_string(&spikes) {
                let _ = paths::write_atomic(&folder.join(chat::SPIKES_FILE), &text);
            }
            Some(track)
        }
        Some(Err(error)) if Problem::is_cancelled(&error) => return Err(error),
        Some(Err(error)) => {
            tracing::warn!("the chat replay could not be read: {error:#}");
            None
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
        segments: stretches,
        ..Signals::default()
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
    let manifest = intake::fetch_sections(folder, &ranges, LOOK_WIDTH, cancel, &mut |progress| {
        on_step(Looking::Download(progress))
    })?;
    check(cancel)?;
    on_step(Looking::Camera);
    let probes = camera_probes(windows, duration);
    let stream_camera = camera_of(folder, &manifest, &probes, settings, true, cancel)?;
    tracing::info!(
        votes = stream_camera.votes,
        probes = stream_camera.probes,
        none = stream_camera.none,
        "gaming: the camera"
    );
    // A stream with several stretches of play (a chat chapter or a break between them) is looked at for a camera in each: the streamer moves or hides
    // the camera between chapters, and a clip is laid out with the camera of the stretch it is in.
    let stretches: Vec<(f64, f64)> = segments::plays(&signals.segments)
        .into_iter()
        .filter(|(from, to)| to - from >= SEGMENT_CAMERA_LEAST)
        .collect();
    let mut own = Vec::new();
    if stretches.len() >= 2 {
        for (from, to) in stretches {
            let inside: Vec<Window> = windows
                .iter()
                .filter(|window| window.peak >= from && window.peak < to)
                .cloned()
                .collect();
            let probes: Vec<(f64, f64)> = camera_probes(&inside, duration)
                .into_iter()
                .filter(|(a, b)| *a >= from && *b <= to)
                .collect();
            if probes.len() < 2 {
                continue;
            }
            check(cancel)?;
            match camera_of(folder, &manifest, &probes, settings, false, cancel) {
                Ok(found) => {
                    tracing::info!(
                        from = from.round(),
                        to = to.round(),
                        none = found.none,
                        votes = found.votes,
                        probes = found.probes,
                        "gaming: the camera of a stretch of play"
                    );
                    own.push(camera::SegmentCamera {
                        start: from,
                        end: to,
                        camera: found,
                    });
                }
                Err(error) if Problem::is_cancelled(&error) => return Err(error),
                Err(error) => tracing::warn!(
                    "the camera of {from:.0} to {to:.0} s was not looked for: {error:#}"
                ),
            }
        }
    }
    paths::write_atomic(
        &folder.join(camera::SEGMENTS_FILE),
        &serde_json::to_string(&own)?,
    )?;
    let camera = (!stream_camera.none).then_some(stream_camera.camera);
    read_windows(
        folder, &manifest, signals, windows, camera, settings, cancel, on_step,
    )?;
    // The picture as the picking will find it: the picks are made from this, whatever is read of the picture later (see `Signals::looked`).
    signals.looked = signals.picture_stamp();
    save(folder, signals)
}

/// A stretch of play shorter than this has no camera of its own: the stream's is used.
const SEGMENT_CAMERA_LEAST: f64 = 20.0 * 60.0;

/// The camera found in `probes`, with a bordered one moved onto its picture: the finder's rectangle can hold a strip of the overlay (see
/// [`camera::refine`]). With `keep` it is saved as the stream's.
fn camera_of(
    folder: &Path,
    manifest: &intake::Manifest,
    probes: &[(f64, f64)],
    settings: &Settings,
    keep: bool,
    cancel: &AtomicBool,
) -> Result<camera::StreamCamera> {
    let mut found = camera::find_in(folder, manifest, probes, settings, cancel, keep)?;
    if !found.none && !found.cutout {
        let parts: Vec<(PathBuf, f64)> = probes
            .iter()
            .filter_map(|(from, to)| part_for(folder, manifest, *from, *to, LOOK_WIDTH).ok())
            .map(|part| (part.file, part.file_from + 4.0))
            .take(3)
            .collect();
        match camera::refine(&parts, found.camera, cancel) {
            Ok(refined) => {
                found.camera = refined;
                if keep {
                    camera::save(folder, &found)?;
                }
            }
            Err(error) => {
                // A stop is not a camera that could not be refined.
                check(cancel)?;
                tracing::warn!("the camera's edges were not looked for: {error:#}");
            }
        }
    }
    Ok(found)
}

/// The parts of the stream the camera is looked for in: four, spread over the stream by the time of the windows' peaks, each from 20 s before a peak to 8 s
/// after it and inside the stream (`duration` seconds).
pub fn camera_probes(windows: &[Window], duration: f64) -> Vec<(f64, f64)> {
    let mut by_time: Vec<&Window> = windows.iter().collect();
    by_time.sort_by(|a, b| a.peak.total_cmp(&b.peak));
    (0..4.min(by_time.len()))
        .map(|i| by_time[i * by_time.len() / 4.min(by_time.len())])
        .map(|w| (w.peak - 20.0, w.peak + 8.0))
        .filter(|(from, to)| *from >= 0.0 && *to <= duration)
        .collect()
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
        on_step(Looking::Window {
            done,
            of: windows.len(),
        });
        let (from, to) = (
            (window.peak - LOOK_BEFORE).max(0.0),
            (window.peak + LOOK_AFTER).min(duration),
        );
        match part_for(folder, manifest, from, to, LOOK_WIDTH) {
            Ok(part) => {
                // Measuring marks the seconds of the look as read, so what is new in this look is told first.
                let text = has_unread(&track, from, to);
                visual::measure(
                    &part.file,
                    part.file_from,
                    to - from,
                    from,
                    camera,
                    &mut track,
                )?;
                check(cancel)?;
                read_more(
                    &part, from, to, camera, &mut faces, settings, &mut track, text, cancel,
                );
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
pub fn see(
    home: &Path,
    folder: &Path,
    spans: &[(f64, f64)],
    cancel: &AtomicBool,
) -> Result<Option<Signals>> {
    let Some(mut signals) = saved(folder) else {
        return Ok(None);
    };
    let seen = |track: &visual::Track, from: f64, to: f64| {
        let (a, b) = (from as usize, (to as usize).min(track.covered.len()));
        // (A span read before brightness was measured is read again for it.)
        b > a
            && track.covered[a..b].iter().filter(|c| **c).count() * 2 >= b - a
            && track.bright[a..b.min(track.bright.len())]
                .iter()
                .filter(|v| **v >= 0.0)
                .count()
                * 2
                >= b - a
    };
    let missing: Vec<&(f64, f64)> = spans
        .iter()
        .filter(|(from, to)| {
            signals
                .visual
                .as_ref()
                .is_none_or(|track| !seen(track, *from, *to))
        })
        .collect();
    if missing.is_empty() {
        return Ok(Some(signals));
    }
    let windows: Vec<Window> = missing
        .iter()
        .flat_map(|(from, to)| look_peaks(*from, *to))
        .map(|peak| signals.window_at(peak, 0.0))
        .collect();
    let settings = Settings::load(home)?;
    let duration = signals.seconds as f64;
    let ranges = windows::merged(
        &windows,
        LOOK_BEFORE - windows::SETUP,
        LOOK_AFTER - windows::AFTER,
        duration,
    );
    tracing::info!(
        parts = ranges.len(),
        "gaming: reading the picture of picked clips that were not looked at"
    );
    let manifest = intake::fetch_sections(folder, &ranges, LOOK_WIDTH, cancel, &mut |_| {})?;
    let camera = camera::saved(folder)
        .filter(|found| !found.none)
        .map(|found| found.camera);
    read_windows(
        folder,
        &manifest,
        &mut signals,
        &windows,
        camera,
        &settings,
        cancel,
        &mut |_| {},
    )?;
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

/// Whether any second from `from` to `to` was not read by an earlier look. (A second with no lines of text in it and one that was never read both have
/// 0 lines, so the picture's own mark of what was read is the one to ask.)
fn has_unread(track: &visual::Track, from: f64, to: f64) -> bool {
    let (first, last) = (
        from.round() as usize,
        (to.round() as usize).min(track.covered.len()),
    );
    (first..last).any(|second| !track.covered[second])
}

/// Reads the streamer's face on the camera and the writing on the game panel in the part of the stream from `from` to `to`, which `part`
/// holds, and puts both into `track`; the writing only when `text` (the look has seconds that no earlier look read). What cannot be read is
/// left unread (the gate then says nothing about it).
#[allow(clippy::too_many_arguments)]
fn read_more(
    part: &crate::layouts::scan::Part,
    from: f64,
    to: f64,
    camera: Option<visual::Camera>,
    faces: &mut crate::layouts::faces::Faces,
    settings: &Settings,
    track: &mut visual::Track,
    text: bool,
    cancel: &AtomicBool,
) {
    let (first, last) = (
        from.round() as usize,
        (to.round() as usize).min(track.covered.len()),
    );
    if first >= last {
        return;
    }
    if let Some(camera) = camera.as_ref() {
        if (first..last).any(|s| track.faced[s] < 0.0) {
            match face::read(
                &part.file,
                part.file_from,
                to - from,
                camera,
                faces,
                &settings.scan,
            ) {
                Ok(seen) => {
                    for (at, looks) in face::by_second(&seen).into_iter().enumerate() {
                        if first + at < last {
                            track.looks[first + at] = looks;
                            track.faced[first + at] = 0.0;
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!("the camera of {from:.0} to {to:.0} s was not read: {error:#}")
                }
            }
        }
    }
    // (A stop is told by the caller, at the next window: what is left of this one is not read.)
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    if text {
        match gate::lines_of_text(&part.file, part.file_from, to - from, camera, faces) {
            Ok(lines) => {
                for (at, count) in lines.into_iter().enumerate() {
                    if first + at < last {
                        track.lines[first + at] = count;
                    }
                }
            }
            Err(error) => {
                tracing::warn!("the writing of {from:.0} to {to:.0} s was not read: {error:#}")
            }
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

/// Where the chat replay of a link is kept, fetched when it is not there; `None` when the video has none. `cancel` stops the wait. A YouTube
/// replay is yt-dlp's file; Twitch's and Kick's are asked of the sites and saved as messages with their second (see `intake::chatlog`).
pub fn chat_for(origin: &str, folder: &Path, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
    intake::chatlog::fetch(origin, folder, cancel)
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
pub fn measure(
    home: &Path,
    folder: &Path,
    info: &intake::VideoInfo,
    cancel: &AtomicBool,
    tell: &mut dyn FnMut(String),
) -> Result<Option<Signals>> {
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
            Ok(Some(file)) => chat = Some(file),
            Ok(None) => tell("This stream has no chat replay: going on without the chat".into()),
            Err(error) => {
                // A failed chat is never the find's failure: it goes on with the sound and the picture, and says so.
                stopped(error, "the chat replay was not fetched")?;
                tell("The chat of the stream could not be fetched: going on without it".into());
            }
        }
    }
    check(cancel)?;
    tell("Listening for the shouts, laughs and chat bursts of the stream".into());
    let mut signals = match analyse(
        folder,
        info.duration,
        &info.chapters,
        chat.as_deref(),
        cancel,
    ) {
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
        let result = look(
            folder,
            &mut signals,
            &windows,
            &settings,
            cancel,
            &mut |step| {
                let note = match step {
                    Looking::Download(progress) => progress
                        .parts_note()
                        .map(|note| note.replace("the video", "the best moments of the stream")),
                    Looking::Camera => Some("Finding where the streamer's camera is".into()),
                    Looking::Window { done, of } => Some(format!(
                        "Looking at the stream's best moments: {} of {of}",
                        done + 1
                    )),
                };
                if let Some(note) = note.filter(|note| *note != said) {
                    said.clone_from(&note);
                    tell(note);
                }
            },
        );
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
    (!regions.is_empty() && regions::total_seconds(&regions) < WHOLE_SHARE * signals.seconds as f64)
        .then_some(regions)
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
                assert!(
                    *peak as f64 - LOOK_BEFORE <= reached + 0.5,
                    "a gap before the look at {peak}"
                );
                reached = reached.max(*peak as f64 + LOOK_AFTER);
            }
            assert!(
                reached >= to - 0.5,
                "{from} to {to} is read only to {reached}"
            );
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
    fn a_look_that_overlaps_earlier_ones_reads_the_text_of_its_new_seconds() {
        let mut track = visual::Track::new(200);
        // Seconds 70 to 112 were read, with a line of text (a HUD) on all of them.
        for second in 70..112 {
            track.covered[second] = true;
            track.lines[second] = 1.0;
        }
        // The next look, 93 to 135, overlaps them and has new seconds: its text is read (the old rule needed every second of it to have no lines).
        assert!(has_unread(&track, 93.0, 135.0));
        // One that is read through is not read again, with text on it or none.
        assert!(!has_unread(&track, 80.0, 100.0));
        track.lines[80] = 0.0;
        assert!(!has_unread(&track, 70.0, 112.0));
        // A look past the end of the stream's track is judged by the seconds there are.
        assert!(!has_unread(
            &visual::Track {
                covered: vec![true; 10],
                ..visual::Track::new(10)
            },
            5.0,
            40.0
        ));
    }

    #[test]
    fn saved_signals_are_kept_for_the_same_sound_and_chat_and_made_again_when_a_chat_has_come() {
        let made = |seconds, chat: bool| Signals {
            seconds,
            chat: chat.then(chat::Track::default),
            ..Signals::default()
        };
        // The same length, no chat before and none now; with a chat before and none now (the replay is not kept).
        assert!(keep_saved(&made(3600, false), false, 3601.0, None));
        assert!(keep_saved(&made(3600, true), false, 3601.0, None));
        // Made with no chat, and a replay is there now.
        assert!(!keep_saved(&made(3600, false), true, 3600.0, None));
        assert!(keep_saved(&made(3600, true), true, 3600.0, None));
        // A stated length 4 s off the sound's own is no reason to measure again every time: the speech file's length is the one that counts.
        assert!(keep_saved(&made(3600, false), false, 3604.0, Some(3599.5)));
        assert!(
            !keep_saved(&made(3600, false), false, 3600.0, Some(3000.0)),
            "the sound is another one"
        );
        // With no speech file left, the stated length is all there is.
        assert!(!keep_saved(&made(3600, false), false, 3700.0, None));
    }

    #[test]
    fn the_words_round_a_window_reach_a_setup_a_minute_before_the_peak_and_an_outcome_half_a_minute_after(
    ) {
        assert!(windows::SETUP + REGION_BEFORE >= 60.0 && windows::AFTER + REGION_AFTER >= 30.0);
    }
}
