//! `clipkit make`: one command from a video link or file to finished clips.
//!
//! It runs the nine phases in order: fetch, transcript, moments, pick, clips, layouts, captions, sounds, export. Each phase
//! keeps what it made, and this reuses it, so a run that was stopped (or one made again for a video already worked on)
//! carries on from where it left off: a phase whose result is there is not done again, and the export only renders the
//! clips whose clip file, captions, sounds or picture have changed.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;

use crate::adjust;
use crate::captions;
use crate::clips::{self, Cleanup, ClipFile, SwearMode};
use crate::export::batch::{self, Exported};
use crate::export::{self, Cancel, Mode, Size, Songs};
use crate::gaming;
use crate::intake;
use crate::layouts::{
    self,
    run::{clip_files, select_clips},
};
use crate::model;
use crate::paths;
use crate::picks;
use crate::post;
use crate::problem::{Code, Problem};
use crate::recipes::{self, EditStyle};
use crate::sounds;
use crate::speech::{self, sources};
use crate::studio::{self, StyleChoice};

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
    /// A subtitle file (.srt or .vtt) of the person's own, read as the words of the video instead of listening to it: no speech model is asked.
    pub subtitles: Option<&'a Path>,
    /// What to pick; anything given here picks (or finds the same picks saved).
    pub pick: picks::Options,
    /// "podcast" or "gaming"; the one the picks were made for when not given.
    pub content_type: Option<&'a str>,
    /// One layout for every clip, instead of choosing.
    pub layout: Option<&'a str>,
    /// Draw every clip's captions in this style.
    pub style: Option<&'a str>,
    /// The edit style (a style preset) each new clip gets: one for all, or by its length. Left out when `layout` or `style` is
    /// given, since the person has then chosen how the clips look.
    pub edit_style: EditStyle,
    /// A look from Style Studio for each new clip (a clip that has a style or was edited is left as it is). Its layout is `layout`, which the
    /// caller gives, so that the clips are planned with it.
    pub studio: Option<&'a StyleChoice>,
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
    /// With the song under the voice or clean; see [`batch::Options::songs`].
    pub songs: Songs,
    /// The size of the videos; see [`batch::Options::size`].
    pub size: Option<Size>,
    pub out: Option<&'a Path>,
    /// When `out` is not given: a folder of this name in the video's own work folder (the app's previews go there).
    pub out_in_work_folder: Option<&'a str>,
    /// Only the clip whose name starts with this, in the last four phases.
    pub clip: Option<&'a str>,
    /// Only these clips, by their ids, when not empty, in the last five phases: "Show more clips" makes the clips it chose and
    /// leaves the others as they are, so nothing is downloaded, drawn or rendered again for them.
    pub only: &'a [String],
    /// Export again even what has not changed.
    pub force: bool,
    /// Stop once this phase (counting from 1) is done: the app's runner runs the first two phases (the download and the
    /// transcript) and then the first four (also the picks) of a video apart from the rest, so that the next video can be
    /// fetched and picked while another is being made. A later run finds those phases done.
    pub stop_after: Option<usize>,
    /// The picks saved for the video are taken as they are, without asking for new ones; the flag says whether they were made
    /// just now (by an earlier run of the same job), so that the clips are made afresh for them.
    pub picked: Option<bool>,
    /// The key of a video whose clips are made again with another look: everything is taken from what is saved for it. Nothing is fetched, transcribed or
    /// picked again, no model is asked (not for the Instagram captions either: the clips keep the ones they have), and a saved transcript or saved picks that
    /// are not there, or are of an older kind, are a plain problem rather than a reason to start over.
    pub saved_only: Option<&'a str>,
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

/// How far phase 6 has got. The parts of the video come down (most of the wait) while the clips are planned as their parts arrive,
/// so the two are counted together; what is shown never goes back.
pub(crate) struct LayoutProgress {
    clips: usize,
    pub(crate) planned: usize,
    /// How far the download has got; none until it says (a video already on disk, or a file, has nothing to download).
    download: Option<f64>,
    /// How far the clip being planned is judged to have got, by the clock, 0 to 1: scanning a clip takes seconds and says nothing
    /// until it is done.
    inflight: f64,
    /// When the last clip was planned (or the phase began), and how long each took to follow the one before.
    since: Instant,
    took: Vec<f64>,
    shown: f64,
}

/// The share of phase 4 that reading the parts of the video is; the model's ranking of the clips takes the rest.
const READ_SHARE: f64 = 0.9;

/// The share of phase 6 that the download is.
const DOWNLOAD_SHARE: f64 = 0.8;
/// How long a clip is guessed to take to plan, until some have been.
const GUESS_PLANNING_SECS: f64 = 8.0;
/// A clip being planned is judged no more than this far on by the clock.
const MOST_GUESSED: f64 = 0.9;
/// The least the bar moves for when only the clock moved it.
const WORTH_TELLING: f64 = 0.002;

impl LayoutProgress {
    pub(crate) fn new(clips: usize) -> Self {
        Self {
            clips,
            planned: 0,
            download: None,
            inflight: 0.0,
            since: Instant::now(),
            took: Vec::new(),
            shown: 0.0,
        }
    }

    pub(crate) fn downloaded(&mut self, fraction: f64) {
        let reached = fraction.clamp(0.0, 1.0);
        // The wait for the last part says nothing of how long planning a clip takes: that is counted from the part arriving.
        if reached >= 1.0 && self.download != Some(1.0) {
            self.since = Instant::now();
        }
        self.download = Some(reached);
    }

    /// A clip has been planned at `now`.
    pub(crate) fn planned_one(&mut self, now: Instant) {
        self.planned += 1;
        self.took.push(now.duration_since(self.since).as_secs_f64());
        self.since = now;
        self.inflight = 0.0;
    }

    /// Moves the clip being planned on by the clock, and says whether the bar moved enough to tell.
    pub(crate) fn waiting(&mut self, now: Instant) -> bool {
        let expected = if self.took.is_empty() {
            GUESS_PLANNING_SECS
        } else {
            self.took.iter().sum::<f64>() / self.took.len() as f64
        };
        let elapsed = now.duration_since(self.since).as_secs_f64();
        self.inflight = MOST_GUESSED * (1.0 - (-elapsed / expected.max(1.0)).exp());
        let before = self.shown;
        self.fraction() - before >= WORTH_TELLING
    }

    pub(crate) fn fraction(&mut self) -> f64 {
        let ahead = if self.planned < self.clips {
            self.inflight
        } else {
            0.0
        };
        let planned = (self.planned as f64 + ahead) / self.clips.max(1) as f64;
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

/// The plain problem for a video whose saved results (`what`) are not there, when its look is being changed: they are not made again then.
fn saved_missing(what: &str) -> anyhow::Error {
    Problem::new(Code::NoPicks, format!("Clipkit does not have {what} saved any more, so the look of these clips cannot be changed."))
        .fix("Find the clips of this video again.")
        .into()
}

/// Whether a transcript of a stream's regions alone is thrown away before the transcript step: when the video is made as a kind that is not
/// gaming (or as none given, which cannot be taken to be gaming), and the person gave no subtitles of their own. The make line is given no kind,
/// for it picks nothing: a video whose saved picks are a gaming stream's (`saved_kind`) keeps the regions' transcript that those picks were
/// made from, and not a whole one (an 11-hour stream written down whole would make the picks stale and cost hours of speech service).
fn forgets_regions(
    content_type: Option<&str>,
    saved_kind: Option<&str>,
    own_subtitles: bool,
) -> bool {
    content_type.or(saved_kind) != Some("gaming") && !own_subtitles
}

fn run_phases(
    input: &str,
    options: &Options,
    cancel: &Cancel,
    on_event: &mut dyn FnMut(Event),
) -> Result<Made> {
    let home = paths::home();
    // A look changed on clips already made uses only what is saved: whatever starts from here (and is handed this) cannot ask a model.
    let _offline = options.saved_only.map(|_| crate::model::offline());

    // 1. fetch
    on_event(Event::Starting { number: 1 });
    let mut last_note = String::new();
    let (folder, manifest) = match options.saved_only {
        Some(key) => {
            let folder = crate::results::folder_of(key);
            let manifest = intake::open(&folder).map_err(|_| saved_missing("the video"))?;
            (folder, manifest)
        }
        None => intake::fetch(input, &mut |progress| {
            if let Some(fraction) = progress.fraction() {
                on_event(Event::Progress {
                    number: 1,
                    fraction,
                });
            }
            if let Some(note) = progress.parts_note().filter(|note| *note != last_note) {
                last_note.clone_from(&note);
                on_event(Event::Working(note));
            }
        })?,
    };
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

    // A gaming stream's moments are looked for in its sound, its chat and its picture as well as in its words (see `gaming`): measured now, so
    // that the picks have them and the clips are laid out with the streamer's camera. Not being able to is no reason to stop; the picks are
    // then made from the words alone. Of a long stream only what is said round its best windows is written down.
    let heard = if options.saved_only.is_none() && options.content_type == Some("gaming") {
        gaming::measure(&home, &folder, &manifest.info, cancel.flag(), &mut |note| {
            on_event(Event::Working(note))
        })?
        .as_ref()
        .and_then(gaming::regions_to_hear)
    } else {
        None
    };

    // 2 to 5. transcript, moments, pick, clips. A video whose look is being changed has all of this saved already, in its clip files (the words, the title, the
    // Instagram caption, the layout scan): nothing of it is read again, let alone made again, and no model is asked.
    let (content_type, reused): (String, bool) = if options.saved_only.is_some() {
        for number in 2..=4 {
            on_event(Event::Starting { number });
            on_event(Event::Finished {
                number,
                reused: true,
                note: "saved".into(),
            });
        }
        on_event(Event::Starting { number: 5 });
        if clip_files(&folder).map_or(true, |files| files.is_empty()) {
            return Err(saved_missing("the clips"));
        }
        (options.content_type.unwrap_or("podcast").to_string(), true)
    } else {
        // 2. transcript
        on_event(Event::Starting { number: 2 });
        // A transcript of a stream's windows alone is not the words of the whole video: a video made as another kind now, or as none given, is listened to whole.
        if forgets_regions(
            options.content_type,
            picks::saved_kind(&folder).as_deref(),
            options.subtitles.is_some(),
        ) && gaming::regions::partial(&folder)
        {
            gaming::regions::forget(&folder);
        }
        // The person's own subtitles, when given, are the words of the video: nothing is listened to, and nothing saved before stands in their way. Without
        // them, a transcript saved from subtitles earlier is not the video's words any more: the video is listened to.
        let (transcript, reused, warning) = match options.subtitles {
            Some(file) => {
                let (transcript, warning) =
                    speech::use_subtitles(&folder, file, options.language, &manifest.info)?;
                // Their words are the whole video's.
                gaming::regions::unmark(&folder);
                (transcript, false, warning)
            }
            None => {
                let mut saved = speech::saved(&folder).ok().filter(|saved| {
                    options.speech_model.is_none()
                        && options.language.is_none()
                        && !saved.from_subtitles()
                });
                // A transcript of Hindi made before it was written in Roman letters is written so now.
                if let Some(transcript) = saved.as_mut() {
                    speech::roman::ensure(&folder, transcript)?;
                }
                match saved {
                    Some(transcript) => (transcript, true, None),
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
                        let mut tell = |done: f64| {
                            on_event(Event::Progress {
                                number: 2,
                                fraction: done,
                            });
                            let percent = (done * 100.0) as u32 / 10 * 10;
                            if shown != Some(percent) {
                                shown = Some(percent);
                                on_event(Event::Working(format!(
                                    "Writing down what is said: {percent}%"
                                )));
                            }
                        };
                        let written = match &heard {
                            Some(regions) => gaming::regions::transcribe(
                                &folder,
                                model.as_ref(),
                                options.language,
                                regions,
                                cancel.flag(),
                                &mut tell,
                            ),
                            None => speech::transcribe(
                                &folder,
                                model.as_ref(),
                                options.language,
                                &mut tell,
                            )
                            .map(|(_, transcript)| {
                                // Written down whole over what may have been a stream's regions alone.
                                gaming::regions::unmark(&folder);
                                transcript
                            }),
                        };
                        // (A stream in which nobody talks is said in a stream's words.)
                        let transcript = if options.content_type == Some("gaming") {
                            written.map_err(gaming::in_gaming_words)?
                        } else {
                            written?
                        };
                        (transcript, false, None)
                    }
                }
            }
        };
        on_event(Event::Transcript(&transcript));
        on_event(Event::Finished {
            number: 2,
            reused,
            note: format!(
                "{} words, language {}, {}{}",
                transcript.words.len(),
                transcript.language,
                transcript.written(),
                warning.map_or_else(String::new, |warning| format!(". {warning}"))
            ),
        });
        cancel.check()?;
        if options.stop_after == Some(2) {
            return Ok(Made {
                folder,
                exported: Vec::new(),
            });
        }

        // 3 and 4. moments and pick. Picking finds the moments itself, once it knows the kind of video.
        on_event(Event::Starting { number: 3 });
        let asked = options.pick.instruction.is_some()
            || !options.pick.categories.is_empty()
            || options.pick.length.is_some()
            || !options.pick.lengths.is_empty()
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
                if options.picked.is_some()
                    || (!asked
                        && found.lengths_known()
                        && options
                            .content_type
                            .is_none_or(|kind| kind == found.content_type())) =>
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
                (found, options.picked.unwrap_or(false))
            }
            // Picks that were just made and cannot be found are a failure, not a reason to pick again without the person's choices.
            Err(error) if options.picked.is_some() => return Err(error),
            _ => {
                let provider = model::default_provider()?;
                on_event(Event::Starting { number: 4 });
                let done = picks::pick_reporting(
                    &folder,
                    &manifest.info,
                    &transcript,
                    provider.as_ref(),
                    &pick_options,
                    cancel,
                    &mut |progress| match progress {
                        picks::Progress::Read(read, of) => {
                            // Reading the parts is most of picking; the model then ranks the clips of all of them together, which
                            // takes a while of its own, so the bar does not say "all done" before that is.
                            on_event(Event::Progress {
                                number: 4,
                                fraction: READ_SHARE * read as f64 / of.max(1) as f64,
                            });
                            on_event(Event::Working(if read < of {
                                format!(
                                    "Reading the video to find the best moments: part {} of {of}",
                                    read + 1
                                )
                            } else {
                                "Choosing the best clips from the moments found".into()
                            }));
                        }
                        picks::Progress::Step(note) => on_event(Event::Working(note.to_string())),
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
        if options.stop_after == Some(4) {
            return Ok(Made {
                folder,
                exported: Vec::new(),
            });
        }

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
        // Each clip's Instagram caption is written, in one request, for the clips that have none.
        post::fill_quietly(&folder, &manifest.info);
        (content_type, reused)
    };
    let mut files = select_clips(clip_files(&folder)?, options.clip)?;
    if !options.only.is_empty() {
        files.retain(|file| {
            file.file_stem()
                .is_some_and(|id| options.only.iter().any(|only| id == only.as_str()))
        });
    }
    if files.is_empty() {
        return Err(
            Problem::new(Code::NoPicks, "None of the clips asked for is there.")
                .fix("Make the clips first.")
                .into(),
        );
    }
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
    // The look the person chose is put on the clips first, so that each is laid out once, for the shape, padding and frame it has: the
    // clips that are not laid out for their look are the ones planned below. A clip with a style of its own, or edited, is left alone.
    let mut styled = 0;
    if let Some(choice) = options.studio {
        on_event(Event::Working(
            "Putting the chosen look on each clip".into(),
        ));
        let mut styler = studio::Styler::new(&home, choice.build(&content_type)?, choice)?;
        for (file, clip) in &mut loaded {
            if clip.recipe.is_none() && !clip.edited() && styler.put_on(clip)? {
                clips::save(file, clip)?;
                styled += 1;
            }
        }
    }
    let unplanned: Vec<PathBuf> = loaded
        .iter()
        .filter(|(_, clip)| {
            clip.parts.iter().any(|part| part.layout == "auto")
                || !layouts::plan::planned_for_style(clip, clip.recipe.as_ref())
                || options
                    .layout
                    .is_some_and(|name| clip.parts.iter().any(|part| part.layout != name))
        })
        .map(|(file, _)| file.clone())
        .collect();
    let planned_now = unplanned.len();
    tracing::info!(
        clips = files.len(),
        to_plan = planned_now,
        "layouts: the clips that are not planned yet"
    );
    if !unplanned.is_empty() {
        let layout_options = layouts::run::Options {
            content_type: &content_type,
            layout: options.layout,
            quality: 1080,
        };
        let mut progress = LayoutProgress::new(planned_now);
        let mut last_note = String::new();
        layouts::run::run_files(
            &home,
            &folder,
            unplanned,
            &layout_options,
            cancel.flag(),
            &mut |event| match event {
                layouts::run::Event::Download(download) => {
                    if let Some(fraction) = download.fraction() {
                        progress.downloaded(fraction);
                        on_event(Event::Progress {
                            number: 6,
                            fraction: progress.fraction(),
                        });
                    }
                    if let Some(note) = download.parts_note().filter(|note| *note != last_note) {
                        last_note.clone_from(&note);
                        on_event(Event::Working(note));
                    }
                }
                layouts::run::Event::Waiting => {
                    if progress.waiting(Instant::now()) {
                        on_event(Event::Progress {
                            number: 6,
                            fraction: progress.fraction(),
                        });
                    }
                }
                layouts::run::Event::Planned(clip) => {
                    progress.planned_one(Instant::now());
                    on_event(Event::Progress {
                        number: 6,
                        fraction: progress.fraction(),
                    });
                    last_note = format!(
                        "Planning how the clips fill the screen: {} of {planned_now} done",
                        progress.planned
                    );
                    on_event(Event::Working(last_note.clone()));
                    tracing::debug!(clip = clip.id, parts = clip.report.parts, "clip laid out");
                    for ask in &clip.report.asks {
                        tracing::debug!(clip = clip.id, "layout: {ask}");
                    }
                }
            },
        )?;
        // Planning rewrote the clip files.
        for (file, clip) in &mut loaded {
            *clip = clips::load(file)?;
        }
    }
    // Planning downloads the parts of the video the clips use, which the manifest read at the start does not list.
    let manifest = intake::open(&folder)?;
    // The style that goes with each new clip's length. A layout or caption style chosen by the person is left to them.
    if options.studio.is_none() && options.layout.is_none() && options.style.is_none() {
        on_event(Event::Working(
            "Giving each clip the style that goes with its length".into(),
        ));
        // A gaming video has its own styles; the podcast ones are made for length.
        let edit_style = if content_type == "gaming" && options.edit_style == EditStyle::Mix {
            EditStyle::Gaming
        } else {
            options.edit_style
        };
        styled = recipes::assign(&home, &folder, &manifest, &mut loaded, edit_style)?;
    }
    on_event(Event::Finished {
        number: 6,
        reused: planned_now == 0 && styled == 0,
        note: format!(
            "{planned_now} of {} clips planned now, {styled} styled",
            files.len()
        ),
    });
    cancel.check()?;

    // 7. captions: only the clips whose captions are missing or were drawn from something else.
    on_event(Event::Starting { number: 7 });
    let fps = captions::fps_of(&manifest.info);
    let stale: Vec<PathBuf> = loaded
        .iter()
        .filter(|(_, clip)| !captions::current(&folder, clip, options.style, Some(fps)))
        .map(|(file, _)| file.clone())
        .collect();
    let drawn = stale.len();
    if !stale.is_empty() {
        // A look that is drawn with the clip's matte (words behind the speaker, a line round them) has it made first, once for the clip: a minute or so
        // for a minute of clip, said as it goes and stopped when the job is.
        let cut_out: Vec<&ClipFile> = loaded
            .iter()
            .filter(|(file, clip)| {
                stale.contains(file)
                    && crate::matte::of(&folder, clip) == crate::matte::State::Missing
            })
            .map(|(_, clip)| clip)
            .collect();
        for (n, clip) in cut_out.iter().enumerate() {
            let which = if cut_out.len() > 1 {
                format!(" (clip {} of {})", n + 1, cut_out.len())
            } else {
                String::new()
            };
            let mut said = -1;
            let mut tell = |done: i64, of: i64| {
                let percent = done * 100 / of.max(1);
                if percent != said {
                    said = percent;
                    on_event(Event::Working(format!(
                        "Cutting out the speaker{which}: {percent}%"
                    )));
                }
            };
            tracing::info!(
                clip = clip.id,
                "cutting the speaker out of a clip, for a look that is drawn with its matte"
            );
            crate::matte::ensure(
                &folder,
                &manifest,
                clip,
                &mut crate::matte::Watch {
                    cancel: Some(cancel),
                    progress: Some(&mut tell),
                },
            )?;
        }
        let caption_options = captions::Options {
            content_type: &content_type,
            style: options.style,
            fps: Some(fps),
            cancel: Some(cancel),
        };
        let mut done = 0;
        captions::run(&home, &folder, &stale, &caption_options, &mut |clip| {
            done += 1;
            tracing::debug!(clip = clip.id, pictures = clip.images, "captions drawn");
            on_event(Event::Progress {
                number: 7,
                fraction: f64::from(done) / drawn as f64,
            });
            on_event(Event::Working(format!(
                "Adding captions: {done} of {drawn} clips done"
            )));
        })?;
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
        only: options.only,
        on: options.sounds_on,
        volume: options.sounds_volume,
        ..Default::default()
    };
    let mut planned = 0;
    let with_sounds = sounds::run::run(&home, &folder, &manifest, &sound_options, &mut |_| {
        planned += 1;
        on_event(Event::Progress {
            number: 8,
            fraction: f64::from(planned) / files.len().max(1) as f64,
        });
    })?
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
        songs: options.songs,
        size: options.size,
        out: options.out.or(work_out.as_deref()),
        clip: options.clip,
        only: options.only,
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
    fn planning_a_clip_moves_the_bar_by_the_clock_until_the_clip_is_done_and_never_goes_back() {
        let began = Instant::now();
        let at = |secs: f64| began + std::time::Duration::from_secs_f64(secs);
        let mut progress = LayoutProgress::new(4);
        progress.since = began;
        let mut seen = vec![progress.fraction()];
        // The first clip takes 10 s to plan; the bar moves while it does, and holds back the last of it for the clip arriving.
        for secs in [1.0, 3.0, 6.0, 10.0, 20.0] {
            assert!(progress.waiting(at(secs)), "the clock moved it at {secs} s");
            seen.push(progress.fraction());
        }
        assert!(seen.windows(2).all(|pair| pair[1] > pair[0]), "{seen:?}");
        assert!(
            *seen.last().unwrap() < 0.25,
            "a quarter is one clip done: {seen:?}"
        );
        progress.planned_one(at(22.0));
        assert!(progress.fraction() >= 0.25);
        // What the clock guessed is not taken back, and the next clip is judged by how long the first took (22 s).
        let after_one = progress.fraction();
        assert!(
            !progress.waiting(at(22.1)),
            "no real move in a tenth of a second"
        );
        assert!(progress.fraction() >= after_one);
        // The last clip's end is the end.
        progress.planned = 3;
        progress.planned_one(at(40.0));
        assert!((progress.fraction() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn changing_the_look_of_a_video_works_from_its_clip_files_alone_and_never_asks_the_model_or_fetches_or_transcribes_or_picks(
    ) {
        crate::process::with_home("make-saved-only", || {
            let asked = || crate::model::ASKED_OFFLINE.with(std::cell::Cell::get);
            let before = asked();
            let key = "youtube-savedonly";
            let options = Options {
                saved_only: Some(key),
                ..Default::default()
            };
            let run = |options: &Options| {
                let cancel = Cancel::default();
                let mut phases = Vec::new();
                let result =
                    run_phases(
                        "https://example.com/x",
                        options,
                        &cancel,
                        &mut |event| match event {
                            Event::Finished { number: 5, .. } => cancel.cancel(),
                            Event::Finished { number, reused, .. } => phases.push((number, reused)),
                            _ => {}
                        },
                    );
                (result.err().map(|error| Problem::of(&error)), phases)
            };
            // A video that is not saved: said plainly (nothing is fetched from the link).
            let (problem, _) = run(&options);
            assert!(problem.unwrap().message.contains("cannot be changed"));
            let folder = paths::videos_dir().join(key);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(
                folder.join("video.json"),
                serde_json::to_string(&crate::chat::session::tests::manifest()).unwrap(),
            )
            .unwrap();
            // Saved, but without clip files: what is missing is said.
            let (problem, _) = run(&options);
            assert!(problem.unwrap().message.contains("the clips saved"));
            // With its clip files and nothing else (no transcript, no picks, as a video made by an earlier version may have): all of the first five phases are
            // taken as they are, and the run goes on to the layouts (stopped here, by the cancel).
            let file = folder.join(clips::CLIPS_FOLDER).join("1-kai.json");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            clips::save(&file, &crate::clips::tests::made()).unwrap();
            let (problem, phases) = run(&options);
            assert_eq!(problem.unwrap().code, Code::Cancelled);
            assert_eq!(phases, [(1, true), (2, true), (3, true), (4, true)]);
            assert_eq!(asked(), before, "the model was asked for");
            // The guard is what stops it: while it is on, asking is refused, and for a thread started from the restyle that was handed it as well.
            let _on = crate::model::offline();
            assert!(crate::model::default_provider().is_err());
            let offline = crate::model::Offline::current();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    let _own = offline.enter();
                    let refused = crate::model::default_provider()
                        .err()
                        .map(|error| Problem::of(&error).message);
                    assert!(refused.unwrap().contains("only what is saved"));
                });
            });
        });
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

    #[test]
    fn a_transcript_of_a_streams_regions_is_forgotten_unless_the_video_is_made_as_gaming_or_has_subtitles_of_its_own(
    ) {
        assert!(
            forgets_regions(Some("podcast"), None, false) && forgets_regions(None, None, false)
        );
        assert!(
            !forgets_regions(Some("gaming"), None, false)
                && !forgets_regions(Some("podcast"), None, true)
                && !forgets_regions(None, None, true)
        );
        // The make line is given no kind: the saved picks' kind stands for it (a gaming stream's regions are kept), and a kind that is given wins.
        assert!(
            !forgets_regions(None, Some("gaming"), false)
                && forgets_regions(None, Some("podcast"), false)
        );
        assert!(forgets_regions(Some("podcast"), Some("gaming"), false));
    }

    #[test]
    fn a_video_made_with_no_kind_given_is_listened_to_whole_and_subtitles_say_the_words_are_the_whole_videos(
    ) {
        crate::process::with_home("make-regions-forgotten", || {
            let Ok(ffmpeg) = crate::intake::media::tool("ffmpeg") else {
                return;
            };
            let folder = crate::process::scratch("make-regions-forgotten-files");
            let video = folder.join("stream.mp4");
            let made = std::process::Command::new(ffmpeg)
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x240:rate=25:duration=24",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=300:duration=24",
                ])
                .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-shortest"])
                .arg(&video)
                .status();
            if !made.is_ok_and(|status| status.success()) {
                return;
            }
            let good = folder.join("good.srt");
            std::fs::write(&good, "1\n00:00:01,000 --> 00:00:05,000\nThis is what is said first.\n\n2\n00:00:06,000 --> 00:00:22,000\nAnd this is the rest of it, all the way to the end.\n").unwrap();
            let input = video.display().to_string();
            // Own subtitles: their transcript is the whole video's, so a mark of regions left before is taken away and the transcript stays.
            let options = Options {
                subtitles: Some(&good),
                speech_model: Some("there-is-no-such-model"),
                stop_after: Some(2),
                ..Default::default()
            };
            let work = run_phases(&input, &options, &Cancel::default(), &mut |_| {})
                .unwrap()
                .folder;
            std::fs::write(work.join("gaming-regions.json"), "[[1.0, 9.0]]").unwrap();
            run_phases(&input, &options, &Cancel::default(), &mut |_| {}).unwrap();
            assert!(
                !gaming::regions::partial(&work) && work.join(speech::TRANSCRIPT_FILE).is_file()
            );
            // No kind given: what was saved of regions is not the video's words; the video is listened to (here the missing model is opened).
            std::fs::write(work.join("gaming-regions.json"), "[[1.0, 9.0]]").unwrap();
            let again = Options {
                speech_model: Some("there-is-no-such-model"),
                stop_after: Some(2),
                ..Default::default()
            };
            let problem = run_phases(&input, &again, &Cancel::default(), &mut |_| {})
                .map(|_| ())
                .unwrap_err();
            assert!(
                Problem::of(&problem)
                    .message
                    .contains("there-is-no-such-model"),
                "{problem:#}"
            );
            assert!(
                !gaming::regions::partial(&work) && !work.join(speech::TRANSCRIPT_FILE).exists()
            );
        });
    }

    #[test]
    fn a_video_with_the_persons_own_subtitles_is_never_listened_to_and_stops_with_a_plain_message_when_they_are_for_another_cut(
    ) {
        crate::process::with_home("make-subtitles", || {
            let Ok(ffmpeg) = crate::intake::media::tool("ffmpeg") else {
                return;
            };
            let folder = crate::process::scratch("make-subtitles-files");
            let video = folder.join("talk.mp4");
            let made = std::process::Command::new(ffmpeg)
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x240:rate=25:duration=24",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=300:duration=24",
                ])
                .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-shortest"])
                .arg(&video)
                .status();
            if !made.is_ok_and(|status| status.success()) {
                return;
            }
            let (good, wrong) = (folder.join("good.srt"), folder.join("wrong.srt"));
            std::fs::write(&good, "1\n00:00:01,000 --> 00:00:05,000\nThis is what is said first.\n\n2\n00:00:06,000 --> 00:00:22,000\nAnd this is the rest of it, all the way to the end.\n").unwrap();
            std::fs::write(&wrong, "1\n00:00:01,000 --> 00:00:05,000\nWords.\n\n2\n00:05:00,000 --> 00:05:05,000\nFar past the end of a 24 second video.\n").unwrap();
            // A speech model that does not exist: listening to the video would fail, so getting past the transcript step shows nothing listened.
            let input = video.display().to_string();
            let run = |subtitles: &Path| {
                let options = Options {
                    subtitles: Some(subtitles),
                    speech_model: Some("there-is-no-such-model"),
                    stop_after: Some(2),
                    ..Default::default()
                };
                let mut notes = Vec::new();
                let result = run_phases(&input, &options, &Cancel::default(), &mut |event| {
                    if let Event::Finished {
                        number: 2,
                        note,
                        reused,
                        ..
                    } = event
                    {
                        notes.push((note, reused));
                    }
                });
                (
                    result.map(|_| ()).map_err(|error| Problem::of(&error)),
                    notes,
                )
            };
            let (result, notes) = run(&good);
            result.unwrap();
            assert_eq!(notes.len(), 1);
            assert!(
                notes[0].0.contains("from your subtitles") && notes[0].0.contains("language en"),
                "{}",
                notes[0].0
            );
            assert!(
                !notes[0].0.contains("subtitles-"),
                "the note says who wrote it in words: {}",
                notes[0].0
            );
            assert!(!notes[0].1);
            // The same video found again without the subtitles is listened to, not given the words of the file: here that means the (missing) speech model is opened.
            let again = Options {
                speech_model: Some("there-is-no-such-model"),
                stop_after: Some(2),
                ..Default::default()
            };
            let problem = run_phases(&input, &again, &Cancel::default(), &mut |_| {})
                .map(|_| ())
                .unwrap_err();
            assert!(
                Problem::of(&problem)
                    .message
                    .contains("there-is-no-such-model"),
                "{problem:#}"
            );
            // Subtitles for a longer cut are refused before anything else is done, saying what is wrong.
            let (result, notes) = run(&wrong);
            let problem = result.unwrap_err();
            assert!(
                problem.message.contains("longer cut") && problem.message.contains("0:24"),
                "{}",
                problem.message
            );
            assert!(notes.is_empty());
        });
    }
}
