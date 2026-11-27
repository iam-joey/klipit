//! Gaming and streamer clips: finding the moments a transcript cannot show.
//!
//! The picker reads words, and the winning gaming clips are mostly not words: a scream, a laugh that cannot be held in, a silence
//! and then an explosion, a streamer frozen in front of a cutscene, a chat that all types "💀" at once. This module measures
//! those (the sound, the chat replay of a YouTube live, the streamer's camera and the game's cuts), joins them into candidate
//! windows, writes down only the parts of a long stream that matter, and hands the model the signals beside the transcript.
//!
//! * [`audio`]: shouts, laughter-like pulses and silences broken by an explosion, from the sound alone.
//! * [`chat`]: how fast the chat comes and how much of it laughs, cheers or groans.
//! * [`visual`]: the camera moving hard, the game cutting, cinematic bars; [`camera`] finds where the camera is.
//! * [`windows`]: the signals joined, and the best windows from them.
//! * [`regions`]: writing down only those windows of a long stream.
//! * [`shape`]: where the payoff of a picked clip is and how much tail to keep after it.
//! * [`title`]: the title as the winning reels write it, and its emoji.

pub mod audio;
pub mod camera;
pub mod chat;
pub mod cli;
pub mod cover;
pub mod prompt;
pub mod regions;
pub mod shape;
pub mod style;
pub mod title;
pub mod visual;
pub mod windows;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Result;

use crate::intake::{self, media};
use crate::layouts::scan::part_for;
use crate::layouts::settings::Settings;
use crate::paths;
pub use windows::{Signals, Window};

pub const SIGNALS_FILE: &str = "gaming-signals.json";
const VERSION: u32 = 1;
/// The picture of a window is read from this far before its peak, and after it, so that the setup and the reaction are in it.
pub const LOOK_BEFORE: f64 = 30.0;
pub const LOOK_AFTER: f64 = 12.0;
/// The picture is downloaded at this width (720p).
pub const LOOK_WIDTH: u32 = 1280;

/// The signals saved for the video in `folder`.
pub fn saved(folder: &Path) -> Option<Signals> {
    paths::read_json::<Signals>(&folder.join(SIGNALS_FILE))
        .filter(|signals| signals.version == VERSION)
}

pub fn save(folder: &Path, signals: &Signals) -> Result<()> {
    paths::write_atomic(&folder.join(SIGNALS_FILE), &serde_json::to_string(signals)?)
}

/// Measures the sound of the video in `folder` and reads its chat replay (`chat`, or the one saved with the video), and saves what
/// they say. A saved result is kept when it was made from the same chat.
pub fn analyse(folder: &Path, duration: f64, chat_file: Option<&Path>) -> Result<Signals> {
    let chat_file = chat_file
        .map(Path::to_path_buf)
        .or_else(|| Some(folder.join("live_chat.json")).filter(|file| file.is_file()));
    let chat_len = chat_file
        .as_ref()
        .and_then(|file| std::fs::metadata(file).ok())
        .map(|meta| meta.len());
    if let Some(done) = saved(folder) {
        if done.chat.is_some() == chat_len.is_some() && (done.seconds as f64 - duration).abs() < 3.0
        {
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
    };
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
    let manifest = intake::fetch_sections(folder, &ranges, LOOK_WIDTH, cancel, &mut |_| {})?;
    // The camera is looked for in parts spread over the stream.
    let mut by_time: Vec<&Window> = windows.iter().collect();
    by_time.sort_by(|a, b| a.peak.total_cmp(&b.peak));
    let probes: Vec<(f64, f64)> = (0..4.min(by_time.len()))
        .map(|i| by_time[i * by_time.len() / 4.min(by_time.len())])
        .map(|w| (w.peak - 20.0, w.peak + 8.0))
        .filter(|(from, to)| *from >= 0.0 && *to <= duration)
        .collect();
    let stream_camera = camera::find(folder, &manifest, &probes, settings)?;
    tracing::info!(
        votes = stream_camera.votes,
        probes = stream_camera.probes,
        none = stream_camera.none,
        "gaming: the camera"
    );
    let camera = (!stream_camera.none).then_some(stream_camera.camera);
    let mut track = signals
        .visual
        .take()
        .unwrap_or_else(|| visual::Track::new(signals.seconds));
    for window in windows {
        let (from, to) = (
            (window.peak - LOOK_BEFORE).max(0.0),
            (window.peak + LOOK_AFTER).min(duration),
        );
        match part_for(folder, &manifest, from, to, LOOK_WIDTH) {
            Ok(part) => visual::measure(
                &part.file,
                part.file_from,
                to - from,
                from,
                camera,
                &mut track,
            )?,
            Err(error) => {
                tracing::warn!("the picture of {from:.0} to {to:.0} s is not there: {error:#}")
            }
        }
    }
    signals.visual = Some(track);
    save(folder, signals)?;
    Ok(())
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

/// What is heard before a window (so that the setup and the line that starts the story are written down) and after it.
pub const REGION_BEFORE: f64 = 22.0;
pub const REGION_AFTER: f64 = 12.0;

/// A line for a person: the window as a time, its score and why.
pub fn describe(window: &Window) -> String {
    format!(
        "{} peak (score {:.2}): {}",
        crate::moments::clock(window.peak),
        window.score,
        window.reasons.join("; ")
    )
}

/// Where the chat replay of a link is kept, fetched when it is not there; `None` when the video has none.
pub fn chat_for(origin: &str, folder: &Path) -> Result<Option<PathBuf>> {
    intake::ytdlp::live_chat(origin, folder)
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
