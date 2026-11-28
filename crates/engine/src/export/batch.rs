//! Exporting every clip of a video: best first, only what changed, named from the hook title.
//!
//! A final export is made one of two ways (see [`Songs`]): with the clip's song mixed under the voice, ready to post (the default; a preview
//! has the bed too), or clean, the voice alone, for the song to be added in Instagram's own music picker. Either way the card that names the
//! song goes in the folder as a small text file next to the video (see [`song_file`]); a clean video's name ends in " (clean)", so that both
//! can sit side by side.
//!
//! This is where the phases meet. For each clip it makes the sound track (phase 8's `mix_for_export`), finds the caption
//! pictures (phase 7's folder) and the downloaded picture (phase 1; for a size the downloads so far are too small for, the
//! picture is downloaded first: 4K is fetched only when 4K is asked for), and hands them to [`super::render`]. What was exported
//! is recorded in the video's `exports` folder with a fingerprint of everything the file was made from, so that the next
//! run leaves alone every clip whose clip file, captions, sounds and picture are as they were.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::check::Report;
use super::size::{self, draws_own_captions, Size};
use super::source::{aligned, probe, Picture};
use super::{read_captions_stamped, render, CaptionList, Cancel, Inputs, Mode, Progress, Settings, Songs};
use crate::captions::{self, CAPTIONS_FOLDER};
use crate::clips::{self, Censor, ClipFile};
use crate::cover;
use crate::intake::{self, fnv1a, Manifest};
use crate::layouts::run::{clip_files, select_clips};
use crate::layouts::scan::part_for;
use crate::music::card;
use crate::paths;
use crate::post;
use crate::problem::{Code, Problem};
use crate::sounds::{mix_for_export, source_audio, Library};

/// The folder of a video's work folder that records what was exported.
pub const EXPORTS_FOLDER: &str = "exports";
/// Changes whenever a change to the engine would change the files it makes, so that old exports are made again.
const VERSION: u32 = 1;
/// Slack when looking for the downloaded picture that holds a clip, in seconds.
const REACH: f64 = 0.1;

pub struct Options<'a> {
    pub mode: Mode,
    /// With the clip's song or clean; a preview always has the song.
    pub songs: Songs,
    /// The size of the videos; 1080p when not given, or the biggest the video offers when it cannot do 1080p. A size the video
    /// does not offer is refused (see [`size::available`]).
    pub size: Option<Size>,
    /// The folder the videos go in; `~/Movies/Clipkit/<the video's title>` when not given.
    pub out: Option<&'a Path>,
    /// Only the clip whose name starts with this.
    pub clip: Option<&'a str>,
    /// Only these clips, by their names, when not empty.
    pub only: &'a [String],
    /// Render again even when nothing changed.
    pub force: bool,
}

impl Options<'_> {
    /// What the sound of the files is: only a final export can be clean.
    fn songs(&self) -> Songs {
        if self.mode == Mode::Final {
            self.songs
        } else {
            Songs::With
        }
    }
}

/// What happened to one clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Rendered,
    /// Nothing it is made from has changed since it was last exported, so it was left alone.
    Unchanged,
    /// Unchanged, but its hook title changed, so the file was given its new name.
    Renamed,
}

#[derive(Debug, Clone)]
pub struct Exported {
    pub id: String,
    pub file: PathBuf,
    pub status: Status,
    /// How long making the sound track took, and the render, in this run (zero when left alone).
    pub mix_took: Duration,
    pub render_took: Duration,
    pub report: Report,
    /// In plain words, when the clip is made from a picture smaller than the size needs (the biggest the original has), so
    /// that it was enlarged and may look soft. The clip is made all the same.
    pub warning: Option<String>,
}

/// What is happening, for a screen to show.
pub enum Event<'a> {
    /// The picture is being downloaded, since what there is is too small for the size.
    Fetching(intake::Progress),
    Starting {
        number: usize,
        of: usize,
        id: &'a str,
        file: &'a Path,
    },
    Mixing,
    Rendering(Progress),
    Finished(&'a Exported),
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    fingerprint: String,
    file: PathBuf,
    report: Report,
    #[serde(default)]
    warning: Option<String>,
}

/// The folder all videos go in unless the person chose another: `~/Movies/<the product's folder name>`.
pub fn movies_folder() -> PathBuf {
    paths::user_home()
        .join("Movies")
        .join(crate::brand::folder())
}

/// Where videos go when no folder is said: the export folder chosen in the settings (`movies_folder` when none is), in a
/// folder for the video.
pub fn default_folder(title: &str) -> PathBuf {
    crate::settings::load()
        .export_folder()
        .join(file_stem(title, "video"))
}

/// The most bytes of a title that go into a file name. A Mac file name is 255 bytes, and the size, a number, "(preview)" and ".mp4"
/// come after it; a title in Japanese or full of emoji is 3 or 4 bytes a letter, so its length in letters says nothing.
const MOST_NAME_BYTES: usize = 180;

/// A name for a file from a title: what a Mac allows, the way it was written, not too long.
pub fn file_stem(title: &str, fallback: &str) -> String {
    // Slashes and colons are the Mac's own separators, the control characters include NUL, and the invisible ones that turn text
    // round (U+202E: "evil\u{202E}4pm.exe") or hide it make a name that is not what it looks like.
    let hidden = |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}');
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_control() || hidden(c) || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut words = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > 90 || words.len() > MOST_NAME_BYTES {
        words = words.chars().take(90).collect::<String>();
        while words.len() > MOST_NAME_BYTES {
            words.pop();
        }
        if let Some((kept, _)) = words.rsplit_once(' ') {
            words = kept.to_string();
        }
    }
    let words = words
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    // A name that starts with a dash would read as an option to a program given it, and one with a dot is a hidden file.
    let words = words
        .trim_start_matches(['-', '.'])
        .trim_start()
        .to_string();
    if words.is_empty() {
        fallback.to_string()
    } else {
        words
    }
}

/// The name of the file for a clip: its title, with the size when it is not the usual one, and a number after it when
/// another clip has it already.
fn file_name(
    dir: &Path,
    stem: &str,
    (mode, songs, size): (Mode, Songs, Size),
    taken: &HashSet<PathBuf>,
    own: Option<&Path>,
) -> PathBuf {
    let suffix = format!(
        "{}{}{}",
        size.name_suffix(),
        if mode == Mode::Preview { " (preview)" } else { "" },
        if songs == Songs::Clean { " (clean)" } else { "" }
    );
    (1..)
        .map(|number| {
            dir.join(if number == 1 {
                format!("{stem}{suffix}.mp4")
            } else {
                format!("{stem} {number}{suffix}.mp4")
            })
        })
        .find(|path| !taken.contains(path) && (!path.exists() || Some(path.as_path()) == own))
        .expect("a name is free sometime")
}

/// Each mode, music choice and size of a clip has its own record, so that exporting at one size leaves the others as they are.
fn record_path(folder: &Path, id: &str, (mode, songs, size): (Mode, Songs, Size)) -> PathBuf {
    let size = if size == Size::default() {
        String::new()
    } else {
        format!(".{}", size.width())
    };
    folder
        .join(EXPORTS_FOLDER)
        .join(format!(
            "{id}.{}{}{size}.json",
            mode.name(),
            if songs == Songs::Clean { ".clean" } else { "" }
        ))
}

/// The file made for a clip in a mode, music choice and size, when it was made and is still there.
pub fn exported_file(folder: &Path, id: &str, (mode, songs): (Mode, Songs), size: Size) -> Option<PathBuf> {
    let record = paths::read_json::<Record>(&record_path(folder, id, (mode, songs, size)))?;
    record
        .file
        .metadata()
        .is_ok_and(|meta| meta.len() == record.report.bytes)
        .then_some(record.file)
}

pub(crate) fn file_stamp(path: &Path) -> String {
    let meta = path.metadata().ok();
    let stamp = meta
        .as_ref()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs());
    format!(
        "{}|{}|{stamp}",
        path.display(),
        meta.map_or(0, |meta| meta.len())
    )
}

/// The stretch of the video a clip's picture has to hold, with a little slack.
pub(crate) fn reach(clip: &ClipFile, duration: f64) -> (f64, f64) {
    (
        (clip.kept[0].start - REACH).max(0.0),
        (clip.kept[clip.kept.len() - 1].end + REACH).min(duration),
    )
}

/// What every clip of one run shares.
struct Run<'a> {
    home: &'a Path,
    folder: &'a Path,
    manifest: &'a Manifest,
    size: Size,
    /// Where each clip's file is, by the clip's name: a 4K export draws the captions again, from the file.
    files: HashMap<String, PathBuf>,
    library: Library,
    audio: PathBuf,
    /// The export settings as written, which is what a fingerprint holds of them.
    settings: String,
    options: &'a Options<'a>,
    cancel: &'a Cancel,
    /// The kind of video, read from its picks the first time a clip needs it (only a 4K export, which draws its own captions) and kept for the rest.
    content_type: std::cell::OnceCell<String>,
}

impl Run<'_> {
    fn content_type(&self) -> &str {
        self.content_type.get_or_init(|| crate::effects::content_type_of(self.folder))
    }
}

/// What the sound track of a clip is made from, besides the voice: the sounds on it, by their audio, and their levels.
pub(crate) fn sounds_fingerprint(library: &Library, clip: &ClipFile) -> Result<serde_json::Value> {
    if !clip.sounds.on {
        return Ok(json!(null));
    }
    let used: Result<Vec<_>> = clip
        .sounds
        .cues
        .iter()
        .map(|cue| {
            let sound = library.get(&cue.name)?;
            let samples: Vec<u8> = sound
                .samples
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect();
            Ok(json!([
                cue.at,
                cue.name,
                cue.volume,
                sound.loudness,
                fnv1a(&samples)
            ]))
        })
        .collect();
    Ok(json!({"volume": clip.sounds.volume, "cues": used?}))
}

/// Everything the exported file is made from, boiled down to a number: a clip whose number is as it was need not be made again.
/// The pictures are told apart by their size and time of writing, which is enough since they are only ever written whole.
fn fingerprint(
    run: &Run,
    clip: &ClipFile,
    censor: &Censor,
    (picture, source_start): (&Path, f64),
    captions: &Path,
    (list, list_print): &(CaptionList, u64),
) -> Result<String> {
    let sounds = sounds_fingerprint(&run.library, clip)?;
    let mut pictures: Vec<&str> = list
        .frames
        .iter()
        .map(|frame| frame.file.as_str())
        .collect();
    pictures.sort_unstable();
    pictures.dedup();
    let drawn: Vec<String> = pictures
        .into_iter()
        .map(|name| file_stamp(&captions.join(name)))
        .collect();
    let mut whole = json!({
        "version": VERSION,
        "mode": run.options.mode.name(),
        "settings": run.settings,
        "video": [clip.video.key, clip.video.width, clip.video.height],
        "kept": clip.kept,
        "parts": clip.parts,
        "layout_settings": clip.layout_settings,
        "zooms": clip.zooms,
        "sounds": sounds,
        "covered": censor.fingerprint(clip),
        "picture": file_stamp(picture),
        "source_start": source_start,
        "audio": file_stamp(&run.audio),
        "captions": [list_print, drawn.join(";")],
    });
    // A file with its captions drawn at its own size (4K: the same words in the same places, but not enlarged) is not the file a 1080 drawing made; every
    // other export is made, and fingerprinted, as it always was.
    if let Some(width) = captions_drawn_at(run.options.mode, run.size) {
        whole["captions_drawn_at"] = json!(width);
    }
    // Only a clip that has effects says so, so that the clips exported before there were any are not made again.
    if !clip.effects.is_empty() {
        whole["effects"] = json!(clip.effects);
    }
    // Likewise for music: the settings and the track's file, so that a changed bed or a replaced file is rendered again.
    if let Some(music) = &clip.music {
        let file =
            crate::music::Library::open(run.home).and_then(|library| library.file(&music.track))?;
        whole["music"] = json!([music, file_stamp(&file)]);
    }
    // The same for a style preset's recipe (the opening, the end card and what the layout needs of it); a logo is told apart by its size and time.
    if let Some(recipe) = &clip.recipe {
        whole["recipe"] = json!(recipe);
        if let Some(name) = &list.endcard {
            whole["endcard"] = json!(file_stamp(&captions.join(name)));
        }
        if let Some(image) = recipe.ending.card.as_ref().and_then(|card| card.image.as_ref()) {
            whole["logo"] = json!(file_stamp(Path::new(image)));
        }
        // The watermark logo is drawn into the caption pictures (and its stamp is in what they are drawn from), and a replaced file is told apart here too.
        if let Some(logo) = &recipe.ending.logo {
            whole["watermark"] = json!(file_stamp(Path::new(&logo.image)));
        }
    }
    Ok(format!("{:016x}", fnv1a(whole.to_string().as_bytes())))
}

/// The width the caption pictures of an export are drawn at when it draws its own (see [`draws_own_captions`]); `None` for one that uses the usual pictures.
fn captions_drawn_at(mode: Mode, size: Size) -> Option<u32> {
    draws_own_captions(mode, size).then(|| size.width())
}

/// Exports the clips of the video in `folder`, best first.
pub fn run(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    options: &Options,
    cancel: &Cancel,
    on_event: &mut dyn FnMut(Event),
) -> Result<Vec<Exported>> {
    let size = size::choose(&manifest.info, options.size)?;
    // Big caption pictures that an export which was cut off left behind are taken away before anything is made.
    captions::sweep_big(folder);
    let mut clips: Vec<ClipFile> = Vec::new();
    let mut files = HashMap::new();
    for file in select_clips(clip_files(folder)?, options.clip)? {
        let clip = clips::load(&file)?;
        files.insert(clip.id.clone(), file);
        clips.push(clip);
    }
    if !options.only.is_empty() {
        clips.retain(|clip| options.only.contains(&clip.id));
    }
    // What is downloaded already is used; only a picture too small for the size is fetched, for the stretches of the video the clips use.
    let windows: Vec<(f64, f64)> = clips
        .iter()
        .map(|clip| reach(clip, manifest.info.duration))
        .collect();
    let manifest = &intake::fetch_sections(
        folder,
        &windows,
        size.width(),
        cancel.flag(),
        &mut |progress| on_event(Event::Fetching(progress)),
    )?;
    let run = Run {
        home,
        folder,
        manifest,
        size,
        files,
        library: Library::open(home)?,
        audio: source_audio(folder, manifest),
        settings: Settings::text(home)?,
        options,
        cancel,
        content_type: std::cell::OnceCell::new(),
    };
    let out = options
        .out
        .map_or_else(|| default_folder(&manifest.info.title), Path::to_path_buf);

    // Names are given in the order of the clips' numbers, so that a clip keeps its name from one run to the next.
    let mut taken = HashSet::new();
    let mut jobs: Vec<(ClipFile, Option<Record>, PathBuf)> = Vec::new();
    for clip in clips.drain(..) {
        let kind = (options.mode, options.songs(), size);
        let record = paths::read_json::<Record>(&record_path(folder, &clip.id, kind));
        let name = file_name(
            &out,
            &file_stem(&clip.hook.lines.join(" "), &clip.id),
            kind,
            &taken,
            record.as_ref().map(|record| record.file.as_path()),
        );
        taken.insert(name.clone());
        jobs.push((clip, record, name));
    }
    let score = |clip: &ClipFile| clip.scorecard.as_ref().map_or(0.0, |card| card.total);
    jobs.sort_by(|a, b| score(&b.0).total_cmp(&score(&a.0)));

    let count = jobs.len();
    let songs = crate::music::Library::open(home)?;
    let mut done = Vec::new();
    for (position, (clip, record, target)) in jobs.into_iter().enumerate() {
        cancel.check()?;
        on_event(Event::Starting {
            number: position + 1,
            of: count,
            id: &clip.id,
            file: &target,
        });
        let before = record.as_ref().map(|record| record.file.clone());
        let exported = export_one(&run, &posting(&songs.heard(&clip), options.mode, options.songs()), record, &target, on_event)?;
        if options.mode == Mode::Final {
            song_file(&exported.file, before.as_deref(), card::for_clip(run.home, &clip))?;
            post_file(&exported.file, before.as_deref(), clip.post.as_deref())?;
            cover_file(&run, &exported.file, before.as_deref(), &clip);
        }
        // The file's name comes from the clip's words, so it is not logged: the clip's id and the numbers are.
        tracing::info!(
            clip = exported.id,
            effects = clip.effects.len(),
            mode = options.mode.name(),
            size = size.label(),
            status = ?exported.status,
            bytes = exported.report.bytes,
            seconds = exported.report.seconds.round(),
            mix_secs = crate::logging::secs(exported.mix_took),
            render_secs = crate::logging::secs(exported.render_took),
            checks_failed = ?exported.report.problems,
            "clip exported"
        );
        on_event(Event::Finished(&exported));
        done.push(exported);
    }
    Ok(done)
}

/// The clip as it is exported: a clean final export has no music bed (the song is added in Instagram, see the card), so that its sound is the
/// voice alone; any other has the song under the voice, mixed as the preview's is. Every export's sound is at -14 LUFS.
fn posting(clip: &ClipFile, mode: Mode, songs: Songs) -> ClipFile {
    let mut clip = clip.clone();
    if mode == Mode::Final && songs == Songs::Clean {
        clip.music = None;
    }
    clip
}

/// Where the card of the video `video` is written: next to it, named after it.
fn song_path(video: &Path) -> PathBuf {
    let stem = video.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    video.with_file_name(format!("{stem} - song.txt"))
}

/// Writes the music card (what to add in Instagram) next to `video`, or takes the old one away when the clip has no card now; the card of the
/// file `was` (the video's name before it was renamed to the new hook title) goes too.
fn song_file(video: &Path, was: Option<&Path>, card: Option<card::Card>) -> Result<()> {
    if let Some(old) = was.filter(|old| *old != video) {
        let _ = std::fs::remove_file(song_path(old));
    }
    let file = song_path(video);
    match card {
        Some(card) => paths::write_atomic(&file, &format!("{}\n", card.text))?,
        None => {
            let _ = std::fs::remove_file(&file);
        }
    }
    Ok(())
}

/// Writes the Instagram caption next to `video`, or takes the old one away when the clip has none; the caption of the file `was` goes too.
fn post_file(video: &Path, was: Option<&Path>, post: Option<&str>) -> Result<()> {
    if let Some(old) = was.filter(|old| *old != video) {
        let _ = std::fs::remove_file(post::file_path(old));
    }
    let file = post::file_path(video);
    match post {
        Some(text) => paths::write_atomic(&file, &format!("{}\n", text.trim()))?,
        None => {
            let _ = std::fs::remove_file(&file);
        }
    }
    Ok(())
}

/// Puts the clip's cover next to `video` (made now when it is not made yet); the cover of the file `was` goes too. A cover that cannot be made is
/// logged and the clip is exported all the same: the video is what was asked for.
fn cover_file(run: &Run, video: &Path, was: Option<&Path>, clip: &ClipFile) {
    if let Some(old) = was.filter(|old| *old != video) {
        let _ = std::fs::remove_file(cover::file_path(old));
    }
    let made = cover::ensure(run.home, run.folder, run.manifest, clip)
        .and_then(|file| Ok(std::fs::copy(file, cover::file_path(video))?));
    if let Err(error) = made {
        tracing::warn!(clip = clip.id, "the cover was not made: {error:#}");
    }
}

/// What to tell when the picture is smaller than `size` needs. `own_captions`: the text and graphics are drawn at the size of the frame.
fn small_picture_warning(picture: &Picture, size: Size, own_captions: bool) -> String {
    if own_captions {
        return format!(
            "The text and graphics are drawn at {}, so they are extra sharp. The original video's picture is only {} x {}, the biggest it has, so the video itself is only as sharp as that.",
            size.label(),
            picture.width,
            picture.height
        );
    }
    format!(
        "The original video's picture is only {} x {}, smaller than {} needs, so it was enlarged and may look a little soft. It is the biggest picture the original has.",
        picture.width,
        picture.height,
        size.label()
    )
}

/// Draws the captions of `clip` as wide as the frame of this export (2160 for 4K), in the style and at the frame rate of the usual pictures (`usual`: their
/// folder, whose list `drawn` says both), and returns the folder they are in. The text, the title and the end card are drawn at that size, not enlarged from 1080.
fn draw_big(run: &Run, clip: &ClipFile, drawn: &CaptionList, pictures: &captions::BigPictures) -> Result<PathBuf> {
    let file = run.files.get(&clip.id).ok_or_else(|| anyhow::anyhow!("the file of the clip {} is not known", clip.id))?;
    let options = captions::Options {
        content_type: run.content_type(),
        style: drawn.style.as_deref(),
        fps: drawn.fps.map(|fps| fps.round() as u32),
    };
    captions::run_big(run.home, run.folder, std::slice::from_ref(file), &options, run.size)?;
    Ok(pictures.of(&clip.id))
}

/// Runs `render` with the folder of the caption pictures an export of `clip` is made from: the usual ones, or (for an export that draws its own, see
/// [`draws_own_captions`]) pictures drawn for it now, which are taken away when `render` is done, whether it finished, failed or was stopped.
fn with_captions<T>(run: &Run, clip: &ClipFile, (usual, list): (&Path, &CaptionList), render: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    if !draws_own_captions(run.options.mode, run.size) {
        return render(usual);
    }
    let pictures = captions::BigPictures::new(run.folder, run.size);
    let drawn = draw_big(run, clip, list, &pictures)?;
    render(&drawn)
}

fn export_one(
    run: &Run,
    clip: &ClipFile,
    record: Option<Record>,
    target: &Path,
    on_event: &mut dyn FnMut(Event),
) -> Result<Exported> {
    let (folder, options) = (run.folder, run.options);
    let captions = folder.join(CAPTIONS_FOLDER).join(&clip.id);
    if !captions.join("list.json").is_file() {
        return Err(Problem::new(
            Code::NoCaptions,
            format!("The clip {} has no caption pictures yet.", clip.id),
        )
        .fix("Draw the captions first.")
        .about(clip.id.clone())
        .into());
    }
    let (reach_from, reach_to) = reach(clip, run.manifest.info.duration);
    let found = part_for(folder, run.manifest, reach_from, reach_to, run.size.width())?;
    let source_start = found.source_start;
    let censor = Censor::for_clip(run.home, clip)?;
    let usual_list = read_captions_stamped(&captions)?;
    let print = fingerprint(run, clip, &censor, (&found.file, source_start), &captions, &usual_list)?;
    let finished = |status, report: Report, warning, mix_took, render_took| Exported {
        id: clip.id.clone(),
        file: target.to_path_buf(),
        status,
        mix_took,
        render_took,
        report,
        warning,
    };

    let record_file = record_path(folder, &clip.id, (options.mode, options.songs(), run.size));
    if let Some(record) = record.filter(|record| {
        !options.force
            && record.fingerprint == print
            && record.report.passed()
            && record
                .file
                .metadata()
                .is_ok_and(|meta| meta.len() == record.report.bytes)
    }) {
        if record.file == target {
            return Ok(finished(
                Status::Unchanged,
                record.report,
                record.warning,
                Duration::ZERO,
                Duration::ZERO,
            ));
        }
        if !target.exists() {
            std::fs::rename(&record.file, target)?;
            let renamed = Record {
                file: target.to_path_buf(),
                ..record
            };
            paths::write_atomic(&record_file, &serde_json::to_string_pretty(&renamed)?)?;
            return Ok(finished(
                Status::Renamed,
                renamed.report,
                renamed.warning,
                Duration::ZERO,
                Duration::ZERO,
            ));
        }
    }

    on_event(Event::Mixing);
    let picture = probe(&found.file, source_start)?;
    // What was downloaded is the biggest picture the original has (a taller one is fetched where there is one), so a picture too
    // small for the size is not turned away: it is enlarged, and the person is told.
    let warning = (!run.size.picture_fills(picture.width, picture.height))
        .then(|| small_picture_warning(&picture, run.size, draws_own_captions(options.mode, run.size)));
    if let Some(text) = &warning {
        tracing::warn!(
            clip = clip.id,
            width = picture.width,
            height = picture.height,
            size = run.size.label(),
            "{text}"
        );
    }
    let (rendered, mix_took) = with_captions(run, clip, (&captions, &usual_list.0), |drawn_in| paths::in_scratch_dir("export-sound", |scratch| {
        let started = Instant::now();
        let sound = scratch.join("sound.wav");
        mix_for_export(
            &aligned(clip, &picture),
            &run.library,
            &run.audio,
            &sound,
            &censor,
        )?;
        let mix_took = started.elapsed();
        let inputs = Inputs {
            clip,
            picture: &picture,
            captions: Some(drawn_in),
            sound: &sound,
            out: target,
            mode: options.mode,
            size: run.size,
        };
        Ok((
            render(run.home, &inputs, run.cancel, &mut |progress| {
                on_event(Event::Rendering(progress))
            })?,
            mix_took,
        ))
    }))?;
    paths::write_atomic(
        &record_file,
        &serde_json::to_string_pretty(&Record {
            fingerprint: print,
            file: target.to_path_buf(),
            report: rendered.report.clone(),
            warning: warning.clone(),
        })?,
    )?;
    Ok(finished(
        Status::Rendered,
        rendered.report,
        warning,
        mix_took,
        rendered.took,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{read_captions, Cancel};
    use crate::process::scratch;

    const FINAL: (Mode, Songs, Size) = (Mode::Final, Songs::With, Size::P1080);

    #[test]
    fn a_clean_export_has_no_music_any_other_keeps_it_and_the_card_goes_next_to_the_video() {
        let mut clip = crate::clips::tests::made();
        let home = scratch("export-song-home");
        crate::music::testing::own_songs(&home, "export-song-music", &[("one", "First Song", Some("Ann"), "hype")]);
        clip.set_music(crate::clips::Music::new("one")).unwrap();
        assert!(posting(&clip, Mode::Final, Songs::Clean).music.is_none());
        assert!(posting(&clip, Mode::Final, Songs::With).music.is_some());
        assert!(posting(&clip, Mode::Preview, Songs::With).music.is_some());
        assert!(clip.music.is_some(), "the clip itself is not changed");

        let folder = scratch("export-song");
        let (video, renamed) = (folder.join("The title.mp4"), folder.join("A newer title.mp4"));
        let text = card::for_clip(&home, &clip).unwrap().text;
        song_file(&video, None, card::for_clip(&home, &clip)).unwrap();
        let file = folder.join("The title - song.txt");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{text}\n"));
        // A renamed video takes its card with it; a clip with no card now has none.
        song_file(&renamed, Some(&video), card::for_clip(&home, &clip)).unwrap();
        assert!(!file.exists() && folder.join("A newer title - song.txt").is_file());
        song_file(&renamed, None, None).unwrap();
        assert!(!folder.join("A newer title - song.txt").exists());
    }

    #[test]
    fn a_picture_too_small_for_the_size_is_a_plain_warning_not_a_refusal() {
        let picture = Picture {
            file: "p.mp4".into(),
            source_start: 0.0,
            width: 1920,
            height: 804,
            fps: (24, 1),
            first_frame_at: 0.0,
            colour: crate::export::source::Colour::standard(),
        };
        assert!(!Size::P1080.picture_fills(picture.width, picture.height));
        let text = small_picture_warning(&picture, Size::P1080, false);
        assert!(
            text.contains("1920 x 804") && text.contains("1080p") && text.contains("enlarged"),
            "{text}"
        );
        // A record saved before there were warnings still reads.
        let old: Record = serde_json::from_str(
            r#"{"fingerprint":"f","file":"a.mp4","report":{"width":1080,"height":1920,"fps":24.0,"frames":1,"seconds":1.0,"has_audio":true,"lufs":0.0,"peak":0.0,"bytes":1,"problems":[]}}"#,
        )
        .unwrap();
        assert_eq!(old.warning, None);
    }

    #[test]
    fn a_title_becomes_a_file_name_a_mac_allows() {
        let name = |text: &str| file_stem(text, "clip-3");
        assert_eq!(
            name("Speed Finds Caged Tigers in GTA 6 and Gets Mad"),
            "Speed Finds Caged Tigers in GTA 6 and Gets Mad"
        );
        assert_eq!(name("Why: \"never\" quit?  /  ever"), "Why never quit ever");
        assert_eq!(name("...  "), "clip-3");
        let long = "word ".repeat(40);
        assert!(name(&long).chars().count() <= 90 && name(&long).ends_with("word"));
        assert_eq!(
            file_stem("Two lines of a title", "x"),
            "Two lines of a title"
        );
    }

    #[test]
    fn a_hostile_title_cannot_make_a_path_a_hidden_file_a_flag_or_a_name_too_long_for_the_disk() {
        for (title, expected) in [
            ("../../../etc/passwd", "etc passwd"),
            ("..", "clip-3"),
            ("a\0b", "a b"),
            ("--exec touch x", "exec touch x"),
            (".hidden", "hidden"),
            ("evil\u{202E}gpj.exe", "evil gpj.exe"),
            ("C:\\Windows\\system32", "C Windows system32"),
        ] {
            assert_eq!(file_stem(title, "clip-3"), expected, "{title:?}");
        }
        // 90 letters of Japanese or emoji are 270 or 360 bytes: more than a file name can be.
        for letter in ['日', '🎮', '\u{1D400}'] {
            let name = file_stem(&letter.to_string().repeat(90), "clip-3");
            assert!(
                name.len() <= MOST_NAME_BYTES && !name.is_empty(),
                "{letter}: {} bytes",
                name.len()
            );
            let longest = format!("{name} 12 (4K) (preview).mp4");
            assert!(longest.len() <= 255, "{letter}: {} bytes", longest.len());
        }
        // The file can really be made.
        let dir = scratch("export-hostile");
        std::fs::write(
            dir.join(format!("{}.mp4", file_stem(&"日".repeat(90), "x"))),
            "x",
        )
        .unwrap();
    }

    #[test]
    fn a_clip_keeps_its_name_and_another_with_the_same_title_gets_a_number() {
        let dir = scratch("export-names");
        let mut taken = HashSet::new();
        let first = file_name(&dir, "Same", FINAL, &taken, None);
        assert_eq!(first, dir.join("Same.mp4"));
        taken.insert(first.clone());
        let second = file_name(&dir, "Same", FINAL, &taken, None);
        assert_eq!(second, dir.join("Same 2.mp4"));
        // A file that is there already and is not this clip's own is not overwritten; this clip's own is reused.
        std::fs::write(&second, "x").unwrap();
        assert_eq!(
            file_name(&dir, "Same", FINAL, &HashSet::new(), Some(&second)),
            dir.join("Same.mp4")
        );
        std::fs::write(dir.join("Same.mp4"), "x").unwrap();
        assert_eq!(
            file_name(&dir, "Same", FINAL, &HashSet::new(), Some(&second)),
            second
        );
        assert_eq!(
            file_name(
                &dir,
                "Same",
                (Mode::Preview, Songs::With, Size::P1080),
                &HashSet::new(),
                None
            ),
            dir.join("Same (preview).mp4")
        );
        assert_eq!(
            file_name(
                &dir,
                "Same",
                (Mode::Preview, Songs::With, Size::P2160),
                &HashSet::new(),
                None
            ),
            dir.join("Same (4K) (preview).mp4")
        );
        assert_eq!(
            file_name(
                &dir,
                "Same",
                (Mode::Final, Songs::With, Size::P720),
                &HashSet::new(),
                None
            ),
            dir.join("Same (720p).mp4")
        );
        // A clean export is named as such, so that both can be in one folder.
        assert_eq!(
            file_name(&dir, "Same", (Mode::Final, Songs::Clean, Size::P1080), &HashSet::new(), None),
            dir.join("Same (clean).mp4")
        );
        assert_ne!(
            record_path(&dir, "c1", FINAL),
            record_path(&dir, "c1", (Mode::Final, Songs::Clean, Size::P1080))
        );
    }

    fn ffmpeg_ok(args: &[&str]) -> bool {
        crate::intake::media::tool("ffmpeg").is_ok_and(|ffmpeg| {
            std::process::Command::new(ffmpeg)
                .args(["-v", "error", "-y"])
                .args(args)
                .status()
                .is_ok_and(|status| status.success())
        })
    }

    /// The average brightness (16 black to 235 white) of each frame of a video.
    fn brightness(video: &Path) -> Vec<f64> {
        let out = std::process::Command::new(crate::intake::media::tool("ffmpeg").unwrap())
            .args(["-v", "error", "-i"])
            .arg(video)
            .args([
                "-vf",
                "scale=16:16:flags=area,format=gray",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap();
        out.stdout
            .chunks(256)
            .map(|frame| frame.iter().map(|&p| f64::from(p)).sum::<f64>() / frame.len() as f64)
            .collect()
    }

    /// A picture where a layout switch lands on a camera cut.
    /// Before the cut the left half is lit and the first layout shows it, after it the right half is lit and the second layout shows
    /// that: a frame in the wrong layout shows the dark half, so every frame of the clip must be bright.
    #[test]
    fn no_frame_is_blank_where_the_layout_switches_with_the_camera_cut() {
        use crate::clips::{Part, Rect, Span};
        use crate::intake::{Kind, Section, VideoInfo};
        let (home, folder) = (scratch("export-switch-home"), scratch("export-switch"));
        let (clips_folder, captions, sections) = (
            folder.join(clips::CLIPS_FOLDER),
            folder
                .join(CAPTIONS_FOLDER)
                .join("3-that-was-wild-honestly"),
            folder.join("sections"),
        );
        for dir in [&clips_folder, &captions, &sections] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let path = |dir: &Path, name: &str| dir.join(name).to_str().unwrap().to_string();
        // The camera cuts 13 seconds in.
        let made_all = ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=1920x1080:r=25:d=30,drawbox=x=0:y=0:w=960:h=1080:color=white:t=fill:enable='lt(t,13)',drawbox=x=960:y=0:w=960:h=1080:color=white:t=fill:enable='gte(t,13)'",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            &path(&sections, "s.mp4"),
        ]) && ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=300:duration=30",
            "-c:a",
            "aac",
            &path(&folder, "audio.m4a"),
        ]) && ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=black@0.0:s=1080x1920,format=rgba",
            "-frames:v",
            "1",
            &path(&captions, "blank.png"),
        ]);
        if !made_all {
            return;
        }
        std::fs::write(
            captions.join("list.json"),
            json!({"frames": [{"start": 0.0, "end": 6.0, "file": "blank.png"}]}).to_string(),
        )
        .unwrap();

        let mut clip = crate::clips::tests::made();
        clip.video.width = 1920;
        clip.video.height = 1080;
        // The clip starts between two frames, as a clip does.
        clip.kept = vec![Span {
            start: 10.003,
            end: 16.003,
        }];
        clip.cuts.clear();
        clip.words.clear();
        let part = |start, x| Part {
            start,
            layout: "speaker_focus".into(),
            crop: [
                (
                    "picture".to_string(),
                    Rect {
                        x,
                        y: 0,
                        width: 606,
                        height: 1080,
                    },
                ),
                (
                    "focus".to_string(),
                    Rect {
                        x: x + 200,
                        y: 200,
                        width: 200,
                        height: 300,
                    },
                ),
            ]
            .into(),
            speaker: None,
            picked: false,
            faces: Vec::new(),
            backdrop: None,
            burned: Vec::new(),
        };
        clip.parts = vec![part(10.003, 100), part(13.0, 1100)];
        let zone = json!({"x": 60, "y": 1400, "width": 960, "height": 300});
        clip.layout_settings.insert(
            "speaker_focus".into(),
            serde_json::from_value(json!({
                "placement": {"picture": {"x": 0, "y": 0, "width": 1080, "height": 1920}},
                "safe_zones": {"title": zone, "captions": zone},
            }))
            .unwrap(),
        );
        clips::save(&clips_folder.join("3-that-was-wild-honestly.json"), &clip).unwrap();

        let manifest = Manifest {
            info: VideoInfo {
                width: 1920,
                height: 1080,
                fps: 25.0,
                duration: 30.0,
                kind: Kind::Link,
                ..crate::clips::tests::info()
            },
            audio: Some("audio.m4a".into()),
            speech: "speech.wav".into(),
            sections: vec![Section {
                start: 0.0,
                end: 30.0,
                max_height: 1080,
                min_height: 0,
                file: "sections/s.mp4".into(),
                source_start: 0.0,
                match_score: 1.0,
            }],
        };
        std::fs::write(
            folder.join("video.json"),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        let out = folder.join("out");
        for (mode, songs) in [(Mode::Preview, Songs::With), (Mode::Final, Songs::With), (Mode::Final, Songs::Clean)] {
            let done = run(
                &home,
                &folder,
                &manifest,
                &Options {
                    mode,
                    songs,
                    size: Some(Size::P720),
                    out: Some(&out),
                    clip: None,
                    only: &[],
                    force: true,
                },
                &Cancel::default(),
                &mut |_| {},
            )
            .unwrap();
            assert!(done[0].report.passed(), "{:?}", done[0].report.problems);
            let lit = brightness(&done[0].file);
            assert_eq!(lit.len(), 150);
            // Frame 75 is the first of the second layout. Every frame shows a lit half, the ones at the switch above all.
            let dim: Vec<(usize, f64)> = lit
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, light)| light < 200.0)
                .collect();
            assert!(dim.is_empty(), "{mode:?}: dark frames {dim:?}");
        }
    }

    #[test]
    fn only_a_final_export_at_a_big_size_draws_its_own_captions_and_fingerprints_it() {
        assert_eq!(captions_drawn_at(Mode::Final, Size::P2160), Some(2160));
        for (mode, size) in [(Mode::Final, Size::P1080), (Mode::Final, Size::P720), (Mode::Preview, Size::P2160), (Mode::Draft, Size::P2160), (Mode::Preview, Size::P1080)] {
            assert_eq!(captions_drawn_at(mode, size), None, "{mode:?} {size:?}: made, and fingerprinted, as it always was");
            assert!(!draws_own_captions(mode, size));
        }
        assert!(draws_own_captions(Mode::Final, Size::P2160));
    }

    /// A video folder with one planned clip, its usual caption list, and what an export at 4K needs to draw its captions again.
    fn big_export(name: &str, style: &str) -> (PathBuf, PathBuf, ClipFile, crate::intake::Manifest) {
        let (home, folder) = (scratch(&format!("{name}-home")), scratch(&format!("{name}-video")));
        let clip = crate::captions::tests::planned();
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        clips::save(&folder.join(clips::CLIPS_FOLDER).join(format!("{}.json", clip.id)), &clip).unwrap();
        let usual = folder.join(CAPTIONS_FOLDER).join(&clip.id);
        std::fs::create_dir_all(&usual).unwrap();
        std::fs::write(usual.join("blank.png"), "x").unwrap();
        std::fs::write(usual.join("list.json"), format!(r#"{{"frames":[{{"start":0,"end":1,"file":"blank.png"}}],"width":1080,"style":"{style}","fps":25.0}}"#)).unwrap();
        (home, folder, clip, crate::chat::session::tests::manifest())
    }

    #[test]
    fn the_big_caption_pictures_are_drawn_for_a_final_4k_export_and_are_gone_after_a_success_a_failed_draw_and_a_stop() {
        let (home, folder, clip, manifest) = big_export("big-pictures", "minimal");
        let options = Options { mode: Mode::Final, songs: Songs::With, size: Some(Size::P2160), out: None, clip: None, only: &[], force: false };
        let cancel = Cancel::default();
        let make = |size: Size| Run {
            home: &home,
            folder: &folder,
            manifest: &manifest,
            size,
            files: HashMap::from([(clip.id.clone(), folder.join(clips::CLIPS_FOLDER).join(format!("{}.json", clip.id)))]),
            library: Library::open(&home).unwrap(),
            audio: PathBuf::new(),
            settings: String::new(),
            options: &options,
            cancel: &cancel,
            content_type: Default::default(),
        };
        let usual = folder.join(CAPTIONS_FOLDER).join(&clip.id);
        let big = folder.join(captions::big_folder(Size::P2160));
        // A success: the render is given pictures drawn at 2160, and they are gone when it is done.
        let seen = with_captions(&make(Size::P2160), &clip, (&usual, &read_captions(&usual).unwrap()), |drawn| {
            let list = read_captions(drawn)?;
            Ok((list.width, list.style, list.fps, drawn.starts_with(&big)))
        })
        .unwrap();
        assert_eq!(seen, (Some(2160), Some("minimal".to_string()), Some(25.0), true));
        assert!(!big.exists(), "nothing is left after a success");
        // A render that fails or is stopped (it gives its error back): the pictures are gone.
        let stopped = with_captions(&make(Size::P2160), &clip, (&usual, &read_captions(&usual).unwrap()), |drawn| {
            assert!(drawn.join("list.json").is_file());
            Err::<(), _>(anyhow::anyhow!("stopped"))
        });
        assert!(stopped.is_err());
        assert!(!big.exists(), "nothing is left after a stop");
        // A draw that fails after it began (a style that does not exist, so the program stops after the clip's file was written): nothing is left.
        let (home2, folder2, clip2, manifest2) = big_export("big-pictures-failing", "no-such-style");
        let options2 = Options { mode: Mode::Final, songs: Songs::With, size: Some(Size::P2160), out: None, clip: None, only: &[], force: false };
        let run2 = Run {
            home: &home2,
            folder: &folder2,
            manifest: &manifest2,
            size: Size::P2160,
            files: HashMap::from([(clip2.id.clone(), folder2.join(clips::CLIPS_FOLDER).join(format!("{}.json", clip2.id)))]),
            library: Library::open(&home2).unwrap(),
            audio: PathBuf::new(),
            settings: String::new(),
            options: &options2,
            cancel: &cancel,
            content_type: Default::default(),
        };
        let usual2 = folder2.join(CAPTIONS_FOLDER).join(&clip2.id);
        let failed = with_captions(&run2, &clip2, (&usual2, &read_captions(&usual2).unwrap()), |_| Ok(()));
        assert!(failed.is_err());
        assert!(!folder2.join(captions::big_folder(Size::P2160)).exists(), "nothing is left after a failed draw");
        // Another size, or a preview, is given the usual pictures and draws nothing.
        let untouched = with_captions(&make(Size::P1080), &clip, (&usual, &read_captions(&usual).unwrap()), |drawn| Ok(drawn.to_path_buf())).unwrap();
        assert_eq!(untouched, usual);
        assert!(!big.exists());
        // What an export cut off in the middle left is swept at the start of the next.
        std::fs::create_dir_all(big.join(".clips")).unwrap();
        captions::sweep_big(&folder);
        assert!(!big.exists());
    }

}
