//! `clipkit make`: one command from a video link or file to finished clips.
//!
//! It runs the nine phases in order: fetch, transcript, moments, pick, clips, layouts, captions, sounds, export. Each phase
//! keeps what it made, and this reuses it, so a run that was stopped (or one made again for a video already worked on)
//! carries on from where it left off: a phase whose result is there is not done again, and the export only renders the
//! clips whose clip file, captions, sounds or picture have changed.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use serde_json::json;

use crate::adjust;
use crate::captions;
use crate::clips::{self, Cleanup, ClipFile, SwearMode};
use crate::export::batch::{self, Exported};
use crate::export::{self, Cancel, Mode, Size};
use crate::intake::{self, fnv1a};
use crate::layouts::{
    self,
    run::{clip_files, select_clips},
};
use crate::model;
use crate::paths;
use crate::picks;
use crate::sounds;
use crate::speech::{self, sources};

/// The phases, in the order they run.
pub const PHASES: [&str; 9] = [
    "fetch",
    "transcript",
    "moments",
    "pick",
    "clips",
    "layouts",
    "captions",
    "sounds",
    "export",
];

#[derive(Default)]
pub struct Options<'a> {
    /// Which speech model or service to transcribe with; the default one when not given.
    pub speech_model: Option<&'a str>,
    pub language: Option<&'a str>,
    /// What to pick; anything given here picks (or finds the same picks saved).
    pub pick: picks::Options,
    /// "podcast" or "gaming"; the one the picks were made for when not given.
    pub content_type: Option<&'a str>,
    /// One layout for every clip, instead of choosing.
    pub layout: Option<&'a str>,
    /// Draw every clip's captions in this style.
    pub style: Option<&'a str>,
    /// Write `style` into the clip files, so that it is theirs from now on, instead of only drawing in it this once.
    pub keep_style: bool,
    /// Turn the sounds on or off for the export. `None` leaves them as they were set (off to begin with).
    pub sounds_on: Option<bool>,
    /// One volume for all the sounds: 1 is as the library labels them.
    pub sounds_volume: Option<f64>,
    /// What to do about swear words in every clip, written into the clip files. `None` leaves each as it is (as said to begin with).
    pub swears: Option<SwearMode>,
    /// What to cut from each clip when the clip files are made.
    pub cleanup: Cleanup,
    pub mode: Mode,
    /// The size of the videos; see [`batch::Options::size`].
    pub size: Option<Size>,
    pub out: Option<&'a Path>,
    /// When `out` is not given: a folder of this name in the video's own work folder (the app's previews go there).
    pub out_in_work_folder: Option<&'a str>,
    /// Only the clip whose name starts with this, in the last four phases.
    pub clip: Option<&'a str>,
    /// Export again even what has not changed.
    pub force: bool,
}

/// What is happening, for a screen to show.
pub enum Event<'a> {
    /// Phase `number` (counting from 1) of [`PHASES`] has begun.
    Starting {
        number: usize,
    },
    /// Phase `number` is done; `reused` says its result was already there. `note` is what it came to.
    Finished {
        number: usize,
        reused: bool,
        note: String,
    },
    /// The transcript is being made by this kind of speech source: a cloud service (its time is spent sending the sound and
    /// waiting for the reply, which no clock can foretell) or a model on this Mac.
    Transcribing {
        cloud: bool,
    },
    /// A line about how a long phase is going: a download or a transcription.
    Working(String),
    /// How far a long phase has got, 0 to 1: a download, a transcription.
    Progress {
        number: usize,
        fraction: f64,
    },
    /// The video is known: its work folder and what is known of it.
    Video {
        folder: &'a Path,
        info: &'a intake::VideoInfo,
    },
    /// The transcript is ready.
    Transcript(&'a speech::Transcript),
    /// The picks are known, and which kind of video they were made for.
    Picked {
        content_type: &'a str,
    },
    Export(batch::Event<'a>),
}

pub struct Made {
    pub folder: PathBuf,
    pub exported: Vec<Exported>,
}

/// A fingerprint of what the captions of a clip are drawn from, kept in the clip's captions folder: the sounds of a clip
/// are planned after it and change the clip file, which must not make the captions be drawn again.
fn drawn_from(clip: &ClipFile, style: Option<&str>, fps: u32) -> String {
    let mut whole = json!({"kept": clip.kept, "words": clip.words, "hook": clip.hook, "parts": clip.parts, "layout_settings": clip.layout_settings, "captions": [&clip.captions.style, &clip.captions.keywords], "stars": clip.captions.swears.stars(), "style": style, "fps": fps, "v": 2});
    // Emphasis and stickers are drawn with the captions; a clip without them is drawn from what it always was.
    let drawn = clip.caption_effects();
    if !drawn.is_empty() {
        whole["effects"] = json!(drawn);
    }
    format!("{:016x}", fnv1a(whole.to_string().as_bytes()))
}

const DRAWN_FROM_FILE: &str = ".drawn-from";

fn captions_are_current(folder: &Path, clip: &ClipFile, style: Option<&str>, fps: u32) -> bool {
    let at = folder.join(captions::CAPTIONS_FOLDER).join(&clip.id);
    at.join("list.json").is_file()
        && std::fs::read_to_string(at.join(DRAWN_FROM_FILE))
            .is_ok_and(|saved| saved.trim() == drawn_from(clip, style, fps))
}

/// The line to show for a download that has got to a quarter of a part, and nothing for the progress between.
fn download_note(progress: &intake::Progress) -> Option<String> {
    let ((number, of), percent) = progress.part.zip(progress.percent)?;
    (percent as u32 % 25 == 0).then(|| format!("downloading part {number} of {of}: {percent:.0}%"))
}

/// How far the download has got, over all its parts.
fn download_fraction(progress: &intake::Progress) -> Option<f64> {
    let ((number, of), percent) = progress.part.zip(progress.percent)?;
    Some(((number.saturating_sub(1)) as f64 + f64::from(percent) / 100.0) / of.max(1) as f64)
}

/// How far phase 6 has got. The parts of the video come down (most of the wait) while the clips are planned as their parts arrive,
/// so the two are counted together; what is shown never goes back.
struct LayoutProgress {
    clips: usize,
    planned: usize,
    /// How far the download has got; none until it says (a video already on disk, or a file, has nothing to download).
    download: Option<f64>,
    shown: f64,
}

/// The share of phase 6 that the download is.
const DOWNLOAD_SHARE: f64 = 0.8;

impl LayoutProgress {
    fn new(clips: usize) -> Self {
        Self {
            clips,
            planned: 0,
            download: None,
            shown: 0.0,
        }
    }

    fn downloaded(&mut self, fraction: f64) {
        self.download = Some(fraction.clamp(0.0, 1.0));
    }

    fn fraction(&mut self) -> f64 {
        let planned = self.planned as f64 / self.clips.max(1) as f64;
        let now = match self.download {
            Some(download) => DOWNLOAD_SHARE * download + (1.0 - DOWNLOAD_SHARE) * planned,
            None => planned,
        };
        self.shown = self.shown.max(now.clamp(0.0, 1.0));
        self.shown
    }
}

/// Runs everything for `input`. Each phase's start and finish, with its note and how long it took, goes in the log.
pub fn run(
    input: &str,
    options: &Options,
    cancel: &Cancel,
    on_event: &mut dyn FnMut(Event),
) -> Result<Made> {
    let mut phase_began = Instant::now();
    run_phases(input, options, cancel, &mut |event| {
        log_event(&event, &mut phase_began);
        on_event(event);
    })
}

fn log_event(event: &Event, phase_began: &mut Instant) {
    let name = |number: &usize| PHASES.get(number - 1).copied().unwrap_or("?");
    match event {
        Event::Starting { number } => {
            *phase_began = Instant::now();
            tracing::info!(phase = name(number), number, "phase started");
        }
        Event::Finished {
            number,
            reused,
            note,
        } => {
            let secs = crate::logging::secs(phase_began.elapsed());
            // The first phase's note names the video, and a video's name is not logged (see `stats`): `video found` says the rest.
            let note = if *number == 1 { "" } else { note.as_str() };
            tracing::info!(
                phase = name(number),
                number,
                reused,
                secs,
                note,
                "phase finished"
            );
        }
        Event::Working(note) => tracing::debug!(note, "working"),
        Event::Transcribing { cloud } => tracing::info!(cloud, "transcribing"),
        Event::Picked { content_type } => tracing::info!(content_type, "picked"),
        _ => {}
    }
}

fn run_phases(
    input: &str,
    options: &Options,
    cancel: &Cancel,
    on_event: &mut dyn FnMut(Event),
) -> Result<Made> {
    let home = paths::home();

    // 1. fetch
    on_event(Event::Starting { number: 1 });
    let (folder, manifest) = intake::fetch(input, &mut |progress| {
        if let Some(fraction) = download_fraction(&progress) {
            on_event(Event::Progress {
                number: 1,
                fraction,
            });
        }
        download_note(&progress)
            .into_iter()
            .for_each(|note| on_event(Event::Working(note)));
    })?;
    tracing::info!(
        video = manifest.info.key,
        kind = ?manifest.info.kind,
        duration_secs = manifest.info.duration.round(),
        width = manifest.info.width,
        height = manifest.info.height,
        "video found"
    );
    on_event(Event::Video {
        folder: &folder,
        info: &manifest.info,
    });
    // A size the video does not offer is refused now, before anything that costs time or model calls.
    let size = export::size::choose(&manifest.info, options.size)?;
    on_event(Event::Finished {
        number: 1,
        reused: true,
        note: format!(
            "\"{}\", {:.0} s; videos at {}, which it can do at {}",
            manifest.info.title,
            manifest.info.duration,
            size.label(),
            export::size::available_text(&manifest.info)
        ),
    });
    cancel.check()?;

    // 2. transcript
    on_event(Event::Starting { number: 2 });
    let saved = speech::saved(&folder)
        .ok()
        .filter(|_| options.speech_model.is_none() && options.language.is_none());
    let reused = saved.is_some();
    let transcript = match saved {
        Some(transcript) => transcript,
        None => {
            let id = match options.speech_model {
                Some(id) => id,
                None => sources::default_source()?,
            };
            let model = speech::open(id)?;
            on_event(Event::Transcribing {
                cloud: speech::services::find(id).is_some(),
            });
            let mut shown = None;
            speech::transcribe(&folder, model.as_ref(), options.language, &mut |done| {
                on_event(Event::Progress {
                    number: 2,
                    fraction: done,
                });
                let percent = (done * 100.0) as u32 / 10 * 10;
                if shown != Some(percent) {
                    shown = Some(percent);
                    on_event(Event::Working(format!("transcribing {percent}%")));
                }
            })?
            .1
        }
    };
    on_event(Event::Transcript(&transcript));
    on_event(Event::Finished {
        number: 2,
        reused,
        note: format!(
            "{} words, language {}, by {}",
            transcript.words.len(),
            transcript.language,
            transcript.model
        ),
    });
    cancel.check()?;

    // 3 and 4. moments and pick. Picking finds the moments itself, once it knows the kind of video.
    on_event(Event::Starting { number: 3 });
    let asked = options.pick.instruction.is_some()
        || !options.pick.categories.is_empty()
        || options.pick.length.is_some()
        || options.pick.count.is_some()
        || options.pick.all
        || options.pick.from.is_some()
        || options.pick.to.is_some();
    let mut pick_options = options.pick.clone();
    if pick_options.content_type.is_none() {
        pick_options.content_type = options.content_type.map(str::to_string);
    }
    let (found, picked_now) = match picks::saved(&folder, &transcript) {
        Ok(found)
            if !asked
                && options
                    .content_type
                    .is_none_or(|kind| kind == found.content_type()) =>
        {
            on_event(Event::Finished {
                number: 3,
                reused: true,
                note: "found with the picks".into(),
            });
            on_event(Event::Starting { number: 4 });
            on_event(Event::Finished {
                number: 4,
                reused: true,
                note: format!(
                    "{} clips picked, {} video",
                    found.best().len(),
                    found.content_type()
                ),
            });
            (found, false)
        }
        _ => {
            let provider = model::default_provider()?;
            on_event(Event::Starting { number: 4 });
            let done = picks::pick_reporting(
                &folder,
                &manifest.info,
                &transcript,
                provider.as_ref(),
                &pick_options,
                &mut |read, of| {
                    on_event(Event::Progress {
                        number: 4,
                        fraction: read as f64 / of.max(1) as f64,
                    });
                    if read < of {
                        on_event(Event::Working(format!(
                            "reading part {} of {of} of the video",
                            read + 1
                        )));
                    }
                },
            )?;
            on_event(Event::Finished {
                number: 3,
                reused: false,
                note: "found while picking".into(),
            });
            on_event(Event::Finished {
                number: 4,
                reused: done.calls == 0,
                note: format!(
                    "{} clips picked, {} video, {} model calls",
                    done.picks.best().len(),
                    done.picks.content_type(),
                    done.calls
                ),
            });
            (done.picks, done.calls > 0)
        }
    };
    let content_type = found.content_type().to_string();
    on_event(Event::Picked {
        content_type: &content_type,
    });
    cancel.check()?;

    // 5. clips
    on_event(Event::Starting { number: 5 });
    let reused =
        !picked_now && clip_files(&folder).is_ok_and(|files| files.len() >= found.best().len());
    if !reused {
        let made = clips::make_ranked(
            &home,
            &folder,
            &manifest.info,
            &transcript,
            found.best(),
            1,
            &content_type,
            options.cleanup,
        )?;
        // New picks (another kind of video, another instruction) are a new set of clips: the last set is not kept beside it.
        if picked_now {
            let keep: Vec<String> = made.clips.iter().map(|clip| clip.id.clone()).collect();
            adjust::drop_clips_except(&folder, &keep);
        }
    }
    let files = select_clips(clip_files(&folder)?, options.clip)?;
    let mut loaded: Vec<(PathBuf, ClipFile)> = files
        .iter()
        .map(|file| Ok((file.clone(), clips::load(file)?)))
        .collect::<Result<_>>()?;
    for (file, clip) in &mut loaded {
        let before = clip.captions.clone();
        if let Some(style) = options.style.filter(|_| options.keep_style) {
            clip.captions.style = style.to_string();
        }
        if let Some(swears) = options.swears {
            clip.captions.swears = swears;
        }
        if clip.captions != before {
            clips::save(file, clip)?;
        }
    }
    on_event(Event::Finished {
        number: 5,
        reused,
        note: format!("{} clip files", files.len()),
    });
    cancel.check()?;

    // 6. layouts: only the clips that have none yet.
    on_event(Event::Starting { number: 6 });
    let unplanned: Vec<PathBuf> = loaded
        .iter()
        .filter(|(_, clip)| {
            clip.parts.iter().any(|part| part.layout == "auto")
                || options
                    .layout
                    .is_some_and(|name| clip.parts.iter().any(|part| part.layout != name))
        })
        .map(|(file, _)| file.clone())
        .collect();
    let planned_now = unplanned.len();
    if !unplanned.is_empty() {
        let layout_options = layouts::run::Options {
            content_type: &content_type,
            layout: options.layout,
            quality: 1080,
        };
        let mut laid_out = Vec::new();
        let mut progress = LayoutProgress::new(planned_now);
        layouts::run::run_files(
            &home,
            &folder,
            unplanned,
            &layout_options,
            cancel.flag(),
            &mut |event| match event {
                layouts::run::Event::Download(download) => {
                    if let Some(fraction) = download_fraction(&download) {
                        progress.downloaded(fraction);
                        on_event(Event::Progress {
                            number: 6,
                            fraction: progress.fraction(),
                        });
                    }
                    download_note(&download)
                        .into_iter()
                        .for_each(|note| on_event(Event::Working(note)));
                }
                layouts::run::Event::Planned(clip) => {
                    progress.planned += 1;
                    on_event(Event::Progress {
                        number: 6,
                        fraction: progress.fraction(),
                    });
                    laid_out.push(format!("{} laid out, {} parts", clip.id, clip.report.parts));
                    laid_out.extend(clip.report.asks.iter().map(ToString::to_string));
                }
            },
        )?;
        laid_out
            .into_iter()
            .for_each(|line| on_event(Event::Working(line)));
        // Planning rewrote the clip files.
        for (file, clip) in &mut loaded {
            *clip = clips::load(file)?;
        }
    }
    // Planning downloads the parts of the video the clips use, which the manifest read at the start does not list.
    let manifest = intake::open(&folder)?;
    on_event(Event::Finished {
        number: 6,
        reused: planned_now == 0,
        note: format!("{planned_now} of {} clips planned now", files.len()),
    });
    cancel.check()?;

    // 7. captions: only the clips whose captions are missing or were drawn from something else.
    on_event(Event::Starting { number: 7 });
    let fps = manifest.info.fps.round().max(1.0) as u32;
    let stale: Vec<PathBuf> = loaded
        .iter()
        .filter(|(_, clip)| !captions_are_current(&folder, clip, options.style, fps))
        .map(|(file, _)| file.clone())
        .collect();
    let drawn = stale.len();
    if !stale.is_empty() {
        let caption_options = captions::Options {
            content_type: &content_type,
            style: options.style,
            fps: Some(fps),
        };
        captions::run(&home, &folder, &stale, &caption_options, &mut |clip| {
            on_event(Event::Working(format!(
                "{} drawn, {} pictures",
                clip.id, clip.images
            )))
        })?;
        for file in &stale {
            let clip = clips::load(file)?;
            paths::write_atomic(
                &folder
                    .join(captions::CAPTIONS_FOLDER)
                    .join(&clip.id)
                    .join(DRAWN_FROM_FILE),
                &drawn_from(&clip, options.style, fps),
            )?;
        }
    }
    on_event(Event::Finished {
        number: 7,
        reused: drawn == 0,
        note: format!("{drawn} of {} clips drawn now", files.len()),
    });
    cancel.check()?;

    // 8. sounds: planning is quick and leaves a clip file alone when nothing changes; what a person added is kept.
    on_event(Event::Starting { number: 8 });
    let sound_options = sounds::run::Options {
        clip: options.clip,
        on: options.sounds_on,
        volume: options.sounds_volume,
        ..Default::default()
    };
    let with_sounds = sounds::run::run(&home, &folder, &manifest, &sound_options, &mut |_| {})?
        .iter()
        .filter(|clip| clip.on)
        .count();
    on_event(Event::Finished {
        number: 8,
        reused: false,
        note: format!("sounds on for {with_sounds} of {} clips", files.len()),
    });
    cancel.check()?;

    // 9. export
    on_event(Event::Starting { number: 9 });
    let work_out = options.out_in_work_folder.map(|name| folder.join(name));
    let export_options = batch::Options {
        mode: options.mode,
        size: options.size,
        out: options.out.or(work_out.as_deref()),
        clip: options.clip,
        only: &[],
        force: options.force,
    };
    let exported = batch::run(
        &home,
        &folder,
        &manifest,
        &export_options,
        cancel,
        &mut |event| on_event(Event::Export(event)),
    )?;
    let made = exported
        .iter()
        .filter(|done| done.status == batch::Status::Rendered)
        .count();
    on_event(Event::Finished {
        number: 9,
        reused: made == 0,
        note: format!("{made} of {} videos made now", exported.len()),
    });
    Ok(Made { folder, exported })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;

    #[test]
    fn captions_are_drawn_again_only_when_what_they_are_drawn_from_changes() {
        let mut clip = made();
        let before = drawn_from(&clip, None, 25);
        // Sounds are planned after the captions and rewrite the clip file; the captions do not care.
        clip.sounds.on = true;
        clip.scorecard = None;
        assert_eq!(drawn_from(&clip, None, 25), before);
        assert_ne!(drawn_from(&clip, Some("glow"), 25), before);
        assert_ne!(drawn_from(&clip, None, 30), before);
        clip.hook.lines = vec!["Another title".into()];
        assert_ne!(drawn_from(&clip, None, 25), before);
        // Starring the swears changes the pictures; the sound choices among the star modes do not.
        let mut starred = made();
        starred.captions.swears = SwearMode::Star;
        assert_ne!(drawn_from(&starred, None, 25), before);
        starred.captions.swears = SwearMode::StarBleep;
        assert_eq!(
            drawn_from(&starred, None, 25),
            drawn_from(
                &{
                    let mut mute = made();
                    mute.captions.swears = SwearMode::StarMute;
                    mute
                },
                None,
                25
            )
        );
    }

    #[test]
    fn the_layouts_phase_counts_the_download_and_the_planning_together_and_never_goes_back() {
        let mut progress = LayoutProgress::new(4);
        // Clips whose parts were there already are planned before any download is reported.
        progress.planned = 2;
        assert_eq!(progress.fraction(), 0.5);
        progress.downloaded(0.25);
        // 0.8 * 0.25 + 0.2 * 0.5 = 0.3 is less than was shown: it stays.
        assert_eq!(progress.fraction(), 0.5);
        progress.downloaded(1.0);
        progress.planned = 3;
        assert!((progress.fraction() - 0.95).abs() < 1e-9);
        progress.planned = 4;
        assert!((progress.fraction() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_phases_are_nine_in_the_order_of_the_spec() {
        assert_eq!(
            PHASES.join(" "),
            "fetch transcript moments pick clips layouts captions sounds export"
        );
    }

    #[test]
    fn each_phase_is_logged_when_it_starts_and_when_it_finishes_with_its_note_but_never_the_videos_name(
    ) {
        let log = crate::logging::capture(|| {
            let mut began = Instant::now();
            log_event(&Event::Starting { number: 1 }, &mut began);
            log_event(
                &Event::Finished {
                    number: 1,
                    reused: true,
                    note: "\"My Secret Title\", 600 s".into(),
                },
                &mut began,
            );
            log_event(&Event::Starting { number: 4 }, &mut began);
            log_event(
                &Event::Finished {
                    number: 4,
                    reused: false,
                    note: "5 clips picked, podcast video, 3 model calls".into(),
                },
                &mut began,
            );
        });
        assert!(
            log.contains("phase started") && log.contains("phase=\"pick\""),
            "{log}"
        );
        assert!(
            log.contains("phase finished")
                && log.contains("5 clips picked, podcast video, 3 model calls"),
            "{log}"
        );
        assert!(
            log.contains("secs=") && log.contains("reused=false"),
            "{log}"
        );
        assert!(!log.contains("My Secret Title"), "{log}");
    }
}
