//! Exporting every clip of a video: best first, only what changed, named from the hook title.
//!
//! A finished clip has a folder of its own inside the video's folder, named with its title ("Kai waited"), which holds its video,
//! cover, caption and song card (see [`clip_folder`]). Previews are not sorted so. When a clip's title changes its files go to the
//! new folder, and what was there before is taken away only where it is still exactly what Clipkit wrote (see [`retire`]): a file
//! the person changed or put there, a folder with anything in it, and everything in another export folder stay.
//!
//! A final export is made one of two ways (see [`Songs`]): with the clip's song mixed under the voice, ready to post (the default; a preview
//! has the bed too), or clean, the voice alone, for the song to be added in Instagram's own music picker. Either way the card that names the
//! song goes in the folder as a small text file next to the video (see [`write_sides`]); a clean video's name ends in " (clean)", so that both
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
use super::{
    read_captions_stamped, render, Cancel, CaptionList, Inputs, Mode, Progress, Settings, Songs,
};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    fingerprint: String,
    file: PathBuf,
    report: Report,
    #[serde(default)]
    warning: Option<String>,
    /// The cover, caption and song card written next to the video, as they were written (none in a record of an older version).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sides: Vec<Side>,
    /// The clip's own folder the video was put in (none for a preview, and in a record of an older version, whose files lie loose).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<PathBuf>,
}

/// A file that goes with an exported video (its cover, caption or song card) as Clipkit wrote it: its size and a number made of
/// what is in it. Only a file that is still this one is ever taken away, so that one the person has changed since stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Side {
    file: PathBuf,
    bytes: u64,
    print: String,
}

impl Side {
    fn of(file: &Path) -> Option<Side> {
        let content = std::fs::read(file).ok()?;
        Some(Side {
            file: file.to_path_buf(),
            bytes: content.len() as u64,
            print: format!("{:016x}", fnv1a(&content)),
        })
    }

    /// Whether the file is there as it was written.
    fn untouched(&self) -> bool {
        Side::of(&self.file).is_some_and(|now| now == *self)
    }
}

/// The folder all videos go in unless the person chose another: `~/Movies/<the product's folder name>` on a Mac; elsewhere `exports` in the data
/// folder when that was chosen (a Docker volume, a server: the videos are with everything else there), or `~/Videos/<the product's folder name>`.
pub fn movies_folder() -> PathBuf {
    exports_in(
        paths::Os::THIS,
        &paths::user_home(),
        paths::chosen_home().as_deref(),
        crate::brand::folder(),
    )
}

/// [`movies_folder`] for a system `os`, a user's `home`, and the data folder when one was chosen (`CLIPKIT_HOME`, `CLIPKIT_DATA_DIR`).
pub fn exports_in(os: paths::Os, home: &Path, chosen: Option<&Path>, folder: &str) -> PathBuf {
    match (os, chosen) {
        (paths::Os::Mac, _) => home.join("Movies").join(folder),
        (_, Some(data)) => data.join("exports"),
        _ => home.join("Videos").join(folder),
    }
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

/// Whether two paths are one file or folder on the disk, however they are written: a Mac's disk does not tell "Kai waited" from
/// "Kai Waited", and a folder can be reached through a link. Paths written alike are the same also when nothing is there.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    a == b
        || matches!((a.metadata(), b.metadata()), (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
}

/// The files of one exported clip: the video, then its cover, caption and song card, which are named after it.
fn files_of(video: &Path) -> [PathBuf; 4] {
    [
        video.to_path_buf(),
        cover::file_path(video),
        post::file_path(video),
        song_path(video),
    ]
}

/// Whether `file` is in the video's folder `out`: loose in it (an older version's) or in a clip's folder inside it.
fn in_video_folder(out: &Path, file: &Path) -> bool {
    file.ancestors()
        .skip(1)
        .take(2)
        .any(|folder| same_file(folder, out))
}

/// The clips' folders Clipkit made for this video so far (in any size, with the song or clean), each with the clip it is for.
fn claimed_folders(folder: &Path) -> HashMap<PathBuf, String> {
    let mut claimed = HashMap::new();
    for entry in std::fs::read_dir(folder.join(EXPORTS_FOLDER))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((id, _)) = name.split_once('.').filter(|_| name.ends_with(".json")) else {
            continue;
        };
        if let Some(made) =
            paths::read_json::<Record>(&entry.path()).and_then(|record| record.folder)
        {
            claimed.insert(made, id.to_string());
        }
    }
    claimed
}

/// The folder of one finished clip inside the video's folder `out`: its title, the name its files have too, with a number after it
/// when another clip has that folder (now: `taken`, or from an earlier export: `claimed`). A clip so keeps its folder from one
/// export to the next, at every size.
fn clip_folder(
    out: &Path,
    stem: &str,
    id: &str,
    claimed: &HashMap<PathBuf, String>,
    taken: &HashSet<PathBuf>,
) -> PathBuf {
    (1..)
        .map(|number| {
            out.join(if number == 1 {
                stem.to_string()
            } else {
                format!("{stem} {number}")
            })
        })
        .find(|dir| !taken.contains(dir) && claimed.get(dir).map_or(true, |owner| owner == id))
        .expect("a name is free sometime")
}

/// Writes what goes with the video `video` next to it: the caption and the song card (what to add in Instagram) when the clip has
/// them, and its cover. Returns them as written, for the record. One the clip has no more is taken away only when it is the very
/// file Clipkit wrote there (`before`). A cover that cannot be made is logged and the clip is exported all the same.
fn write_sides(
    video: &Path,
    before: Option<&Record>,
    caption: Option<&str>,
    song: Option<&str>,
    cover: Result<PathBuf>,
) -> Result<Vec<Side>> {
    let [_, cover_at, caption_at, song_at] = files_of(video);
    let mut sides = Vec::new();
    for (file, text) in [(caption_at, caption), (song_at, song)] {
        match text {
            Some(text) => {
                paths::write_atomic(&file, &format!("{}\n", text.trim_end()))?;
                sides.extend(Side::of(&file));
            }
            None => {
                let ours = before.is_some_and(|record| {
                    record
                        .sides
                        .iter()
                        .any(|side| same_file(&side.file, &file) && side.untouched())
                });
                if ours {
                    let _ = std::fs::remove_file(&file);
                }
            }
        }
    }
    match cover.and_then(|made| Ok(std::fs::copy(made, &cover_at)?)) {
        Ok(_) => sides.extend(Side::of(&cover_at)),
        Err(error) => tracing::warn!("the cover was not made: {error:#}"),
    }
    Ok(sides)
}

/// Notes in the record of an export what was written next to the video and the clip's folder it is in.
fn note_sides(record_file: &Path, sides: Vec<Side>, folder: Option<PathBuf>) -> Result<()> {
    if let Some(record) = paths::read_json::<Record>(record_file) {
        paths::write_atomic(
            record_file,
            &serde_json::to_string_pretty(&Record {
                sides,
                folder,
                ..record
            })?,
        )?;
    }
    Ok(())
}

/// Takes away what a clip was exported as before (`before`), now that its video is at `now` in the video's folder `out`: under a
/// new title, or loose in the video's folder as older versions left it. What goes is only what is still exactly what Clipkit wrote:
/// the video by its size, a cover, caption or card by what is in it (as the record says, or the same as the one just written at
/// the new place). A file the person changed or put there stays. The clip's old folder goes when it is the one Clipkit made for it
/// and nothing is left in it. Nothing is touched that is the new export itself under another spelling, or that is in another
/// place than this video's folder (the export folder was changed: the old exports stay where they are).
fn retire(before: &Record, now: &Path, out: &Path) {
    if !in_video_folder(out, &before.file) {
        return;
    }
    let (old, new) = (files_of(&before.file), files_of(now));
    if !same_file(&old[0], &new[0])
        && old[0]
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() == before.report.bytes)
    {
        let _ = std::fs::remove_file(&old[0]);
    }
    for (old, new) in old.iter().zip(&new).skip(1) {
        if !old.is_file() || same_file(old, new) {
            continue;
        }
        let as_written = before
            .sides
            .iter()
            .any(|side| side.file == *old && side.untouched());
        let same_as_new = || {
            std::fs::read(old)
                .ok()
                .zip(std::fs::read(new).ok())
                .is_some_and(|(old, new)| old == new)
        };
        if as_written || same_as_new() {
            let _ = std::fs::remove_file(old);
        }
    }
    let made = before
        .folder
        .as_deref()
        .filter(|folder| before.file.parent() == Some(*folder));
    let Some(folder) = made.filter(|folder| {
        !same_file(folder, out) && now.parent().map_or(true, |kept| !same_file(folder, kept))
    }) else {
        return;
    };
    // Finder's own note of how the folder was shown is not something in the folder.
    let only_finders = std::fs::read_dir(folder).is_ok_and(|mut entries| {
        entries.all(|entry| entry.is_ok_and(|entry| entry.file_name() == ".DS_Store"))
    });
    if only_finders {
        let _ = std::fs::remove_file(folder.join(".DS_Store"));
        // Refused by the Mac when anything is in it.
        let _ = std::fs::remove_dir(folder);
    }
}

/// Whether the Mac's permissions let this program write in `folder`.
fn may_write(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn access(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> std::ffi::c_int;
    }
    const WRITE_AND_ENTER: std::ffi::c_int = 2 | 1;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a C string that lives through the call, which only reads it.
    unsafe { access(path.as_ptr(), WRITE_AND_ENTER) == 0 }
}

/// Why finished clips cannot be saved in `folder`, in plain words; `None` when they can. A folder that is not there yet is not made:
/// it is judged by the nearest folder above it that is there. The permissions are asked first, and where they refuse nothing is
/// touched. Where they allow, an empty file is made in that folder and removed at once, since the Mac's own guard of some folders
/// (Desktop, Documents, another disk) shows only when a file is really made.
pub fn folder_problem(folder: &Path) -> Option<String> {
    let there = folder
        .ancestors()
        .find(|part| part.symlink_metadata().is_ok())?;
    if !there.is_dir() {
        return Some(if there == folder {
            "This is a file, not a folder.".to_string()
        } else {
            format!(
                "{} is a file, so a folder cannot be made inside it.",
                there.display()
            )
        });
    }
    let refused = || {
        Some(if there == folder {
            format!(
                "{} is not allowed to save files in this folder.",
                crate::brand::name()
            )
        } else {
            format!(
                "{} is not allowed to make a folder inside {}.",
                crate::brand::name(),
                there.display()
            )
        })
    };
    if !may_write(there) {
        return refused();
    }
    let probe = there.join(format!(
        ".{}-can-save-{}",
        crate::brand::folder().to_lowercase(),
        std::process::id()
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            None
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
        Err(_) => refused(),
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
        if mode == Mode::Preview {
            " (preview)"
        } else {
            ""
        },
        if songs == Songs::Clean {
            " (clean)"
        } else {
            ""
        }
    );
    (1..)
        .map(|number| {
            dir.join(if number == 1 {
                format!("{stem}{suffix}.mp4")
            } else {
                format!("{stem} {number}{suffix}.mp4")
            })
        })
        .find(|path| {
            !taken.contains(path) && (!path.exists() || own.is_some_and(|own| same_file(path, own)))
        })
        .expect("a name is free sometime")
}

/// Each mode, music choice and size of a clip has its own record, so that exporting at one size leaves the others as they are.
fn record_path(folder: &Path, id: &str, (mode, songs, size): (Mode, Songs, Size)) -> PathBuf {
    let size = if size == Size::default() {
        String::new()
    } else {
        format!(".{}", size.width())
    };
    folder.join(EXPORTS_FOLDER).join(format!(
        "{id}.{}{}{size}.json",
        mode.name(),
        if songs == Songs::Clean { ".clean" } else { "" }
    ))
}

/// The file made for a clip in a mode, music choice and size, when it was made and is still there.
pub fn exported_file(
    folder: &Path,
    id: &str,
    (mode, songs): (Mode, Songs),
    size: Size,
) -> Option<PathBuf> {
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
        self.content_type
            .get_or_init(|| crate::effects::content_type_of(self.folder))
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
    // Only a clip that opens with its best moment says so (and which), so that no other clip is made again; the switch itself is in its recipe.
    if let Some(lead) = clip.lead() {
        whole["lead"] = json!([lead.start, lead.end]);
    }
    // Only a clip whose 18+ parts are blurred says so (and where), so that no other clip is made again.
    if clip.blurs_mature() {
        whole["mature"] = json!(clip.mature);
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
    // A clip whose look is drawn with its matte (words behind the speaker, a line round them) is made again when the matte is another.
    if let Some(matte) = crate::matte::of(run.folder, clip).held() {
        whole["matte"] = json!(matte.print());
    }
    // The same for a style preset's recipe (the opening, the end card and what the layout needs of it); a logo is told apart by its size and time.
    if let Some(recipe) = &clip.recipe {
        // A switch that plays nothing (a short clip, a moment at the start or cut) makes the video the style off makes: it is not told as on.
        whole["recipe"] = if recipe.best_first && clip.lead().is_none() {
            json!(crate::clips::Recipe {
                best_first: false,
                ..recipe.clone()
            })
        } else {
            json!(recipe)
        };
        if let Some(name) = &list.endcard {
            whole["endcard"] = json!(file_stamp(&captions.join(name)));
        }
        if let Some(image) = recipe
            .ending
            .card
            .as_ref()
            .and_then(|card| card.image.as_ref())
        {
            whole["logo"] = json!(file_stamp(Path::new(image)));
        }
        // The watermark logo is drawn into the caption pictures (and its stamp is in what they are drawn from), and a replaced file is told apart here too.
        if let Some(image) = recipe
            .ending
            .logo
            .as_ref()
            .and_then(|logo| logo.image.as_ref())
        {
            whole["watermark"] = json!(file_stamp(Path::new(image)));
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

    // A finished clip goes in a folder of its own, which it keeps from one export to the next.
    let claimed = if options.mode == Mode::Final {
        claimed_folders(folder)
    } else {
        HashMap::new()
    };
    let mut folders = HashSet::new();
    // Names are given in the order of the clips' numbers, so that a clip keeps its name from one run to the next.
    let mut taken = HashSet::new();
    let mut jobs: Vec<(ClipFile, Option<Record>, PathBuf)> = Vec::new();
    for clip in clips.drain(..) {
        let kind = (options.mode, options.songs(), size);
        let record = paths::read_json::<Record>(&record_path(folder, &clip.id, kind));
        let stem = file_stem(&clip.hook.lines.join(" "), &clip.id);
        let dir = if options.mode == Mode::Final {
            let dir = clip_folder(&out, &stem, &clip.id, &claimed, &folders);
            folders.insert(dir.clone());
            dir
        } else {
            out.clone()
        };
        // The file of the last export is this clip's own, to be written over, only while it is the file Clipkit made: one the person
        // put in its place under that name is theirs, and the clip gets the next free name.
        let own = record
            .as_ref()
            .filter(|record| {
                record
                    .file
                    .metadata()
                    .is_ok_and(|meta| meta.len() == record.report.bytes)
            })
            .map(|record| record.file.as_path());
        let name = file_name(&dir, &stem, kind, &taken, own);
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
        let before = record.clone();
        // A finished clip last exported in another place (the export folder was changed since) is made anew here: what is there stays.
        let record = record
            .filter(|record| options.mode != Mode::Final || in_video_folder(&out, &record.file));
        let exported = export_one(
            &run,
            &posting(&songs.heard(&clip), options.mode, options.songs()),
            record,
            &target,
            on_event,
        )?;
        if options.mode == Mode::Final {
            // A gaming clip's cover is a frame of the finished reel (the camera, the game and the title box as they are), not the source
            // picture with the hook over a face. It is made in the video's folder and copied next to the export, and the first is not kept.
            let reel_cover = crate::gaming::is_gaming_clip(&clip)
                .then(|| run.folder.join(format!("{}-reel-cover.jpg", clip.id)));
            let sides = write_sides(
                &exported.file,
                before.as_ref(),
                clip.post.as_deref().map(str::trim),
                card::for_clip(run.home, &clip)
                    .map(|card| card.text)
                    .as_deref(),
                match &reel_cover {
                    Some(made) => crate::gaming::cover::from_reel(&exported.file, &clip, made)
                        .map(|()| made.clone()),
                    None => cover::ensure(run.home, run.folder, run.manifest, &clip),
                },
            );
            if let Some(made) = &reel_cover {
                let _ = std::fs::remove_file(made);
            }
            let sides = sides?;
            note_sides(
                &record_path(folder, &clip.id, (options.mode, options.songs(), size)),
                sides,
                exported.file.parent().map(Path::to_path_buf),
            )?;
            // Last, when the new files are written and noted.
            if let Some(old) = &before {
                retire(old, &exported.file, &out);
            }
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
    let stem = video
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    video.with_file_name(format!("{stem} - song.txt"))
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
fn draw_big(
    run: &Run,
    clip: &ClipFile,
    drawn: &CaptionList,
    pictures: &captions::BigPictures,
) -> Result<PathBuf> {
    let file = run
        .files
        .get(&clip.id)
        .ok_or_else(|| anyhow::anyhow!("the file of the clip {} is not known", clip.id))?;
    let options = captions::Options {
        content_type: run.content_type(),
        style: drawn.style.as_deref(),
        fps: drawn.fps.map(|fps| fps.round() as u32),
        cancel: Some(run.cancel),
    };
    captions::run_big(
        run.home,
        run.folder,
        std::slice::from_ref(file),
        &options,
        run.size,
    )?;
    Ok(pictures.of(&clip.id))
}

/// Runs `render` with the folder of the caption pictures an export of `clip` is made from: the usual ones, or (for an export that draws its own, see
/// [`draws_own_captions`]) pictures drawn for it now, which are taken away when `render` is done, whether it finished, failed or was stopped.
fn with_captions<T>(
    run: &Run,
    clip: &ClipFile,
    (usual, list): (&Path, &CaptionList),
    render: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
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
    let print = fingerprint(
        run,
        clip,
        &censor,
        (&found.file, source_start),
        &captions,
        &usual_list,
    )?;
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
        // The same file under another spelling (only the size of the title's letters changed, on a disk that does not tell them apart;
        // or the folder is reached through a link) is the clip's file already: it takes the new spelling where the disk keeps one.
        let same = same_file(&record.file, target);
        // A file that cannot be moved there (another disk) is made again there.
        if (same || !target.exists())
            && target
                .parent()
                .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
            && std::fs::rename(&record.file, target).is_ok()
        {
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
    let matte = crate::matte::of(folder, clip);
    let matte = matte.for_picture(clip, &picture);
    // What was downloaded is the biggest picture the original has (a taller one is fetched where there is one), so a picture too
    // small for the size is not turned away: it is enlarged, and the person is told.
    let warning = (!run.size.picture_fills(picture.width, picture.height)).then(|| {
        small_picture_warning(
            &picture,
            run.size,
            draws_own_captions(options.mode, run.size),
        )
    });
    if let Some(text) = &warning {
        tracing::warn!(
            clip = clip.id,
            width = picture.width,
            height = picture.height,
            size = run.size.label(),
            "{text}"
        );
    }
    let (rendered, mix_took) = with_captions(run, clip, (&captions, &usual_list.0), |drawn_in| {
        paths::in_scratch_dir("export-sound", |scratch| {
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
                matte: matte.map(crate::matte::Held::standing),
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
        })
    })?;
    paths::write_atomic(
        &record_file,
        &serde_json::to_string_pretty(&Record {
            fingerprint: print,
            file: target.to_path_buf(),
            report: rendered.report.clone(),
            warning: warning.clone(),
            sides: Vec::new(),
            folder: None,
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
    fn finished_videos_go_where_each_system_keeps_a_users_videos() {
        use crate::paths::Os;
        let home = Path::new("/home/me");
        assert_eq!(
            exports_in(Os::Mac, home, None, "Clipkit"),
            Path::new("/home/me/Movies/Clipkit")
        );
        assert_eq!(
            exports_in(Os::Mac, home, Some(Path::new("/data")), "Clipkit"),
            Path::new("/home/me/Movies/Clipkit"),
            "a Mac keeps its way"
        );
        assert_eq!(
            exports_in(Os::Other, home, None, "Clipkit"),
            Path::new("/home/me/Videos/Clipkit")
        );
        assert_eq!(
            exports_in(Os::Other, home, Some(Path::new("/data")), "Clipkit"),
            Path::new("/data/exports")
        );
    }

    #[cfg(feature = "private-music")]
    #[test]
    fn a_clean_export_has_no_music_any_other_keeps_it_and_the_card_goes_next_to_the_video() {
        let mut clip = crate::clips::tests::made();
        let home = scratch("export-song-home");
        crate::music::testing::own_songs(
            &home,
            "export-song-music",
            &[("one", "First Song", Some("Ann"), "hype")],
        );
        clip.set_music(crate::clips::Music::new("one")).unwrap();
        assert!(posting(&clip, Mode::Final, Songs::Clean).music.is_none());
        assert!(posting(&clip, Mode::Final, Songs::With).music.is_some());
        assert!(posting(&clip, Mode::Preview, Songs::With).music.is_some());
        assert!(clip.music.is_some(), "the clip itself is not changed");

        let folder = scratch("export-song");
        let video = folder.join("The title.mp4");
        let text = card::for_clip(&home, &clip).unwrap().text;
        let no_cover = || Err(anyhow::anyhow!("no cover in this test"));
        let sides =
            write_sides(&video, None, Some("The caption"), Some(&text), no_cover()).unwrap();
        let (caption, song) = (
            folder.join("The title - caption.txt"),
            folder.join("The title - song.txt"),
        );
        assert_eq!(std::fs::read_to_string(&song).unwrap(), format!("{text}\n"));
        assert_eq!(std::fs::read_to_string(&caption).unwrap(), "The caption\n");
        assert_eq!(
            sides
                .iter()
                .map(|side| side.file.clone())
                .collect::<Vec<_>>(),
            [caption.clone(), song.clone()]
        );
        // A clip with no card now has none: the one Clipkit wrote goes. One the person has changed since is theirs and stays.
        let before = record(&video, 0, sides, None);
        write_sides(&video, Some(&before), Some("The caption"), None, no_cover()).unwrap();
        assert!(!song.exists() && caption.is_file());
        let sides = write_sides(&video, None, None, Some(&text), no_cover()).unwrap();
        std::fs::write(&song, "my own note of the song").unwrap();
        write_sides(
            &video,
            Some(&record(&video, 0, sides, None)),
            None,
            None,
            no_cover(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&song).unwrap(),
            "my own note of the song"
        );
        // And one that was there with no record of it (an older version's, or the person's) is not taken away either.
        write_sides(&video, None, None, None, no_cover()).unwrap();
        assert!(song.is_file() && caption.is_file());
    }

    /// A record of an export of `bytes` bytes at `file`, with what was written next to it and the clip's folder.
    fn record(file: &Path, bytes: u64, sides: Vec<Side>, folder: Option<&Path>) -> Record {
        let mut record: Record = serde_json::from_str(
            r#"{"fingerprint":"f","file":"a.mp4","report":{"width":1080,"height":1920,"fps":24.0,"frames":1,"seconds":1.0,"has_audio":true,"lufs":0.0,"peak":0.0,"bytes":1,"problems":[]}}"#,
        )
        .unwrap();
        record.file = file.to_path_buf();
        record.report.bytes = bytes;
        record.sides = sides;
        record.folder = folder.map(Path::to_path_buf);
        record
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
            file_name(
                &dir,
                "Same",
                (Mode::Final, Songs::Clean, Size::P1080),
                &HashSet::new(),
                None
            ),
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
        let Some((home, folder, manifest)) = switching_video("export-switch") else {
            return;
        };
        let out = folder.join("out");
        for (mode, songs) in [
            (Mode::Preview, Songs::With),
            (Mode::Final, Songs::With),
            (Mode::Final, Songs::Clean),
        ] {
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
            // Only a finished clip is sorted into a folder of its own.
            assert_eq!(
                done[0].file.parent() == Some(out.as_path()),
                mode == Mode::Preview
            );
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

    /// A video folder with one clip that can really be exported (see the test above for its picture); `None` where there is no ffmpeg.
    fn switching_video(name: &str) -> Option<(PathBuf, PathBuf, Manifest)> {
        use crate::clips::{Part, Rect, Span};
        use crate::intake::{Kind, Section, VideoInfo};
        let (home, folder) = (scratch(&format!("{name}-home")), scratch(name));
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
            return None;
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
        Some((home, folder, manifest))
    }

    /// The files under `folder`, as paths from it, sorted.
    fn tree(folder: &Path) -> Vec<String> {
        fn walk(folder: &Path, from: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, from, found);
                } else {
                    found.push(path.strip_prefix(from).unwrap().display().to_string());
                }
            }
        }
        let mut found = Vec::new();
        walk(folder, folder, &mut found);
        found.sort();
        found
    }

    #[test]
    fn a_clip_folder_is_named_with_the_title_and_a_clip_keeps_its_own() {
        let (out, none) = (Path::new("/m/The video"), HashSet::new());
        let mut claimed = HashMap::new();
        assert_eq!(
            clip_folder(out, "Kai waited", "1-kai", &claimed, &none),
            out.join("Kai waited")
        );
        // Another clip with the same title, in this export or an earlier one, gets a number; the clip the folder was made for keeps it.
        assert_eq!(
            clip_folder(
                out,
                "Kai waited",
                "2-kai",
                &claimed,
                &HashSet::from([out.join("Kai waited")])
            ),
            out.join("Kai waited 2")
        );
        claimed.insert(out.join("Kai waited"), "1-kai".to_string());
        claimed.insert(out.join("Kai waited 2"), "2-kai".to_string());
        assert_eq!(
            clip_folder(out, "Kai waited", "1-kai", &claimed, &none),
            out.join("Kai waited")
        );
        assert_eq!(
            clip_folder(out, "Kai waited", "2-kai", &claimed, &none),
            out.join("Kai waited 2")
        );
        assert_eq!(
            clip_folder(out, "Kai waited", "3-kai", &claimed, &none),
            out.join("Kai waited 3")
        );
        // The folders made so far are read from the records of the exports, at every size; an older version's record names none.
        let video = scratch("export-claimed");
        let write = |name: &str, record: &Record| {
            paths::write_atomic(
                &video.join(EXPORTS_FOLDER).join(name),
                &serde_json::to_string(record).unwrap(),
            )
            .unwrap()
        };
        write(
            "1-kai.final.json",
            &record(
                &out.join("Kai waited/Kai waited.mp4"),
                5,
                Vec::new(),
                Some(&out.join("Kai waited")),
            ),
        );
        write(
            "2-kai.final.clean.720.json",
            &record(
                &out.join("Kai waited 2/Kai waited (720p) (clean).mp4"),
                5,
                Vec::new(),
                Some(&out.join("Kai waited 2")),
            ),
        );
        write(
            "3-old.final.json",
            &record(&out.join("Old.mp4"), 5, Vec::new(), None),
        );
        assert_eq!(claimed_folders(&video), claimed);
    }

    /// An export as Clipkit wrote it in `folder`: the video (five bytes), its cover, caption and song card, and the record of it.
    fn written(folder: &Path, title: &str, recorded_folder: bool) -> Record {
        std::fs::create_dir_all(folder).unwrap();
        let files = files_of(&folder.join(format!("{title}.mp4")));
        std::fs::write(&files[0], "12345").unwrap();
        for (file, text) in files
            .iter()
            .skip(1)
            .zip(["the cover", "the caption", "the song"])
        {
            std::fs::write(file, text).unwrap();
        }
        let sides = files
            .iter()
            .skip(1)
            .map(|file| Side::of(file).unwrap())
            .collect();
        record(&files[0], 5, sides, recorded_folder.then_some(folder))
    }

    #[test]
    fn what_clipkit_wrote_goes_with_a_new_title_but_never_a_file_the_person_changed_or_put_there_or_a_folder_with_anything_in_it(
    ) {
        let out = scratch("export-retire");
        let now = written(&out.join("New title"), "New title", true).file;
        // All as it was written: the files go, and the folder made for the clip with them (Finder's own note does not count).
        let old = written(&out.join("Old title"), "Old title", true);
        std::fs::write(out.join("Old title/.DS_Store"), "finder").unwrap();
        retire(&old, &now, &out);
        assert!(!out.join("Old title").exists());
        // A caption the person edited (the one they post from), a video they put in its place and a file of their own all stay, and the folder with them.
        let kept = written(&out.join("Edited"), "Edited", true);
        std::fs::write(out.join("Edited/Edited - caption.txt"), "my caption").unwrap();
        std::fs::write(out.join("Edited/my notes.txt"), "mine").unwrap();
        retire(&kept, &now, &out);
        assert_eq!(
            tree(&out.join("Edited")),
            ["Edited - caption.txt", "my notes.txt"]
        );
        assert_eq!(
            std::fs::read_to_string(out.join("Edited/Edited - caption.txt")).unwrap(),
            "my caption"
        );
        let own = written(&out.join("Own film"), "Own film", true);
        std::fs::write(&own.file, "the person's own edit").unwrap();
        retire(&own, &now, &out);
        assert_eq!(tree(&out.join("Own film")), ["Own film.mp4"]);
        // An edit that leaves the caption as long as it was is still an edit.
        let same_length = written(&out.join("Typo"), "Typo", true);
        std::fs::write(out.join("Typo/Typo - caption.txt"), "The caption").unwrap();
        retire(&same_length, &now, &out);
        assert_eq!(tree(&out.join("Typo")), ["Typo - caption.txt"]);
        // An older version's export, loose in the video's folder with no note of what was written: the video goes by its size, the others
        // only where they are the same as the ones at the new place. The video's folder and the other loose files stay.
        let mut loose = written(&out, "Loose", false);
        loose.sides.clear();
        let new_files = files_of(&now);
        assert_eq!(
            std::fs::read(&new_files[2]).unwrap(),
            std::fs::read(out.join("Loose - caption.txt")).unwrap()
        );
        std::fs::write(out.join("Loose - cover.jpg"), "another cover").unwrap();
        std::fs::write(out.join("Loose - song.txt"), "my own note of the song").unwrap();
        std::fs::write(out.join("Another clip.mp4"), "12345").unwrap();
        retire(&loose, &now, &out);
        assert_eq!(
            tree(&out)
                .into_iter()
                .filter(|name| !name.contains('/'))
                .collect::<Vec<_>>(),
            ["Another clip.mp4", "Loose - cover.jpg", "Loose - song.txt"]
        );
        // A folder Clipkit did not make for the clip (none in the record, or another one) is never taken away, though it is left empty.
        for recorded in [None, Some(out.join("Some other folder"))] {
            let mut plain = written(&out.join("Desktop things"), "Old", false);
            plain.folder = recorded;
            retire(&plain, &now, &out);
            assert!(
                out.join("Desktop things").is_dir() && tree(&out.join("Desktop things")).is_empty()
            );
        }
        // The clip's own files, exported again where they were, are not touched.
        let again = written(&out.join("New title"), "New title", true);
        retire(&again, &now, &out);
        assert_eq!(tree(&out.join("New title")).len(), 4);
    }

    #[test]
    fn the_new_export_is_never_taken_for_the_old_one_under_another_spelling_and_another_export_folder_is_left_alone(
    ) {
        let root = scratch("export-retire-spelling");
        let out = root.join("video");
        // The same file through a link to the video's folder.
        let before = written(&out.join("Kai waited"), "Kai waited", true);
        let link = root.join("link");
        std::os::unix::fs::symlink(&out, &link).unwrap();
        let through_link = link.join("Kai waited/Kai waited.mp4");
        assert!(same_file(&before.file, &through_link) && before.file != through_link);
        retire(&before, &through_link, &link);
        assert_eq!(tree(&out).len(), 4, "nothing of the new export is gone");
        // The same file with other letter sizes, on a disk that does not tell them apart (a Mac's usual disk).
        let other_case = out.join("KAI WAITED/KAI WAITED.mp4");
        if other_case.exists() {
            assert!(same_file(&before.file, &other_case));
            retire(&before, &other_case, &out);
            assert_eq!(tree(&out).len(), 4, "nothing of the new export is gone");
        }
        // And a file that is only named alike is not the same file.
        let other = written(&out.join("Kai left"), "Kai left", true);
        assert!(
            !same_file(&before.file, &other.file)
                && !same_file(&before.file, &out.join("Not there.mp4"))
        );
        // What was exported in another export folder stays there, all of it, when the clip is exported in a new place.
        let new_place = root.join("new place/video");
        let now = written(&new_place.join("Kai waited"), "Kai waited", true).file;
        assert!(
            !in_video_folder(&new_place, &before.file)
                && in_video_folder(&out, &before.file)
                && in_video_folder(&out, &out.join("Loose.mp4"))
        );
        retire(&before, &now, &new_place);
        assert_eq!(tree(&out.join("Kai waited")).len(), 4);
    }

    #[test]
    fn a_folder_that_cannot_be_saved_in_is_told_in_plain_words_and_nothing_is_left_behind() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("export-folder-problem");
        assert_eq!(folder_problem(&root), None);
        // A folder that is not there yet is fine when it can be made, and it is not made by asking.
        assert_eq!(folder_problem(&root.join("new/deeper")), None);
        assert!(
            !root.join("new").exists() && tree(&root).is_empty(),
            "nothing is left behind"
        );
        std::fs::write(root.join("a file"), "x").unwrap();
        assert!(folder_problem(&root.join("a file"))
            .unwrap()
            .contains("a file, not a folder"));
        assert!(folder_problem(&root.join("a file/inside"))
            .unwrap()
            .contains("is a file"));
        let locked = root.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        if may_write(&locked) {
            // Root (a container) may write anywhere: a folder that is locked is only locked for someone else.
            return;
        }
        assert!(may_write(&root));
        assert!(folder_problem(&locked)
            .unwrap()
            .contains("not allowed to save files in this folder"));
        assert!(folder_problem(&locked.join("new"))
            .unwrap()
            .contains("not allowed to make a folder inside"));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_finished_clip_has_its_own_folder_and_moves_with_a_new_title_without_losing_anything_of_the_persons(
    ) {
        let Some((home, folder, manifest)) = switching_video("export-folders") else {
            return;
        };
        let file = folder
            .join(clips::CLIPS_FOLDER)
            .join("3-that-was-wild-honestly.json");
        let titled = |title: &str| {
            let mut clip = clips::load(&file).unwrap();
            clip.hook.lines = vec![title.to_string()];
            clip.post = Some("The caption".into());
            clips::save(&file, &clip).unwrap();
        };
        let (out, elsewhere) = (folder.join("out"), folder.join("another export folder"));
        let export = |out: &Path, force| {
            run(
                &home,
                &folder,
                &manifest,
                &Options {
                    mode: Mode::Final,
                    songs: Songs::With,
                    size: Some(Size::P720),
                    out: Some(out),
                    clip: None,
                    only: &[],
                    force,
                },
                &Cancel::default(),
                &mut |_| {},
            )
            .unwrap()
            .remove(0)
        };
        // Without the cover, which this made-up video may or may not get.
        let files = |out: &Path| {
            tree(out)
                .into_iter()
                .filter(|name| !name.ends_with("- cover.jpg"))
                .collect::<Vec<_>>()
        };
        let recorded = || {
            exported_file(
                &folder,
                "3-that-was-wild-honestly",
                (Mode::Final, Songs::With),
                Size::P720,
            )
        };

        titled("Kai waited");
        let first = export(&out, false);
        assert_eq!(first.file, out.join("Kai waited/Kai waited (720p).mp4"));
        assert_eq!(
            files(&out),
            [
                "Kai waited/Kai waited (720p) - caption.txt",
                "Kai waited/Kai waited (720p).mp4"
            ]
        );
        // What is recorded, and so what the Results screen and everything else opens, is the file in the folder.
        assert_eq!(recorded(), Some(first.file.clone()));
        // Exported again as it is: the same folder, nothing made again.
        assert_eq!(export(&out, false).status, Status::Unchanged);

        // A new title, the video as it was: the video moves to the new folder. The caption the person edited since, and a file of their own, stay in the old one.
        std::fs::write(
            out.join("Kai waited/Kai waited (720p) - caption.txt"),
            "The caption I post",
        )
        .unwrap();
        std::fs::write(out.join("Kai waited/my notes.txt"), "mine").unwrap();
        titled("Kai left");
        let renamed = export(&out, false);
        assert_eq!(
            (renamed.status, renamed.file.clone()),
            (Status::Renamed, out.join("Kai left/Kai left (720p).mp4"))
        );
        assert_eq!(
            files(&out),
            [
                "Kai left/Kai left (720p) - caption.txt",
                "Kai left/Kai left (720p).mp4",
                "Kai waited/Kai waited (720p) - caption.txt",
                "Kai waited/my notes.txt"
            ]
        );
        assert_eq!(
            std::fs::read_to_string(out.join("Kai waited/Kai waited (720p) - caption.txt"))
                .unwrap(),
            "The caption I post"
        );
        std::fs::remove_dir_all(out.join("Kai waited")).unwrap();

        // Only the size of the title's letters changes and the video is made again: on a Mac's disk that is the same file, and it is there afterwards.
        titled("KAI LEFT");
        let shouted = export(&out, true);
        assert_eq!(shouted.status, Status::Rendered);
        assert_eq!(shouted.file.metadata().unwrap().len(), shouted.report.bytes);
        assert_eq!(recorded(), Some(shouted.file.clone()));
        assert_eq!(files(&out).len(), 2, "{:?}", files(&out));

        // The person put a film of their own where the clip's video was, under its name: the next export does not write over it.
        std::fs::write(&shouted.file, "the person's own film").unwrap();
        let beside = export(&out, false);
        assert_eq!(beside.status, Status::Rendered);
        assert_eq!(beside.file.file_name().unwrap(), "KAI LEFT 2 (720p).mp4");
        assert_eq!(
            std::fs::read_to_string(&shouted.file).unwrap(),
            "the person's own film"
        );
        std::fs::remove_file(&shouted.file).unwrap();

        // As an older version left it: loose in the video's folder with no note of what was written, next to a file of the person's and another clip's video.
        let record_file = record_path(&folder, &beside.id, (Mode::Final, Songs::With, Size::P720));
        let loose = out.join("Kai came back (720p).mp4");
        std::fs::rename(&beside.file, &loose).unwrap();
        std::fs::rename(post::file_path(&beside.file), post::file_path(&loose)).unwrap();
        std::fs::write(song_path(&loose), "a card with no song of the clip's").unwrap();
        std::fs::remove_dir_all(beside.file.parent().unwrap()).unwrap();
        let mut record: Record = paths::read_json(&record_file).unwrap();
        (record.file, record.sides, record.folder) = (loose.clone(), Vec::new(), None);
        paths::write_atomic(&record_file, &serde_json::to_string(&record).unwrap()).unwrap();
        std::fs::write(out.join("Another clip.mp4"), "not exported again").unwrap();
        std::fs::write(out.join("my notes.txt"), "mine").unwrap();
        titled("Kai came back");
        let moved = export(&out, false);
        assert_eq!(moved.status, Status::Renamed);
        // The loose video and its caption (the same as the new one) are gone; a card that is not what Clipkit would write, and all else, stay.
        let in_folder = [
            "Another clip.mp4",
            "Kai came back (720p) - song.txt",
            "Kai came back/Kai came back (720p) - caption.txt",
            "Kai came back/Kai came back (720p).mp4",
            "my notes.txt",
        ];
        assert_eq!(files(&out), in_folder);

        // Another export folder is chosen: the clip is made there, and everything in the old place stays as it is.
        let there = export(&elsewhere, false);
        assert_eq!(
            (there.status, there.file.clone()),
            (
                Status::Rendered,
                elsewhere.join("Kai came back/Kai came back (720p).mp4")
            )
        );
        assert_eq!(files(&out), in_folder);
        assert_eq!(
            files(&elsewhere),
            [
                "Kai came back/Kai came back (720p) - caption.txt",
                "Kai came back/Kai came back (720p).mp4"
            ]
        );
        assert_eq!(recorded(), Some(there.file));
    }

    #[test]
    fn only_a_final_export_at_a_big_size_draws_its_own_captions_and_fingerprints_it() {
        assert_eq!(captions_drawn_at(Mode::Final, Size::P2160), Some(2160));
        for (mode, size) in [
            (Mode::Final, Size::P1080),
            (Mode::Final, Size::P720),
            (Mode::Preview, Size::P2160),
            (Mode::Draft, Size::P2160),
            (Mode::Preview, Size::P1080),
        ] {
            assert_eq!(
                captions_drawn_at(mode, size),
                None,
                "{mode:?} {size:?}: made, and fingerprinted, as it always was"
            );
            assert!(!draws_own_captions(mode, size));
        }
        assert!(draws_own_captions(Mode::Final, Size::P2160));
    }

    /// A video folder with one planned clip, its usual caption list, and what an export at 4K needs to draw its captions again.
    fn big_export(
        name: &str,
        style: &str,
    ) -> (PathBuf, PathBuf, ClipFile, crate::intake::Manifest) {
        let (home, folder) = (
            scratch(&format!("{name}-home")),
            scratch(&format!("{name}-video")),
        );
        let clip = crate::captions::tests::planned();
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        clips::save(
            &folder
                .join(clips::CLIPS_FOLDER)
                .join(format!("{}.json", clip.id)),
            &clip,
        )
        .unwrap();
        let usual = folder.join(CAPTIONS_FOLDER).join(&clip.id);
        std::fs::create_dir_all(&usual).unwrap();
        std::fs::write(usual.join("blank.png"), "x").unwrap();
        std::fs::write(usual.join("list.json"), format!(r#"{{"frames":[{{"start":0,"end":1,"file":"blank.png"}}],"width":1080,"style":"{style}","fps":25.0}}"#)).unwrap();
        (home, folder, clip, crate::chat::session::tests::manifest())
    }

    #[test]
    fn the_big_caption_pictures_are_drawn_for_a_final_4k_export_and_are_gone_after_a_success_a_failed_draw_and_a_stop(
    ) {
        let (home, folder, clip, manifest) = big_export("big-pictures", "minimal");
        let options = Options {
            mode: Mode::Final,
            songs: Songs::With,
            size: Some(Size::P2160),
            out: None,
            clip: None,
            only: &[],
            force: false,
        };
        let cancel = Cancel::default();
        let make = |size: Size| Run {
            home: &home,
            folder: &folder,
            manifest: &manifest,
            size,
            files: HashMap::from([(
                clip.id.clone(),
                folder
                    .join(clips::CLIPS_FOLDER)
                    .join(format!("{}.json", clip.id)),
            )]),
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
        let seen = with_captions(
            &make(Size::P2160),
            &clip,
            (&usual, &read_captions(&usual).unwrap()),
            |drawn| {
                let list = read_captions(drawn)?;
                Ok((list.width, list.style, list.fps, drawn.starts_with(&big)))
            },
        )
        .unwrap();
        assert_eq!(
            seen,
            (Some(2160), Some("minimal".to_string()), Some(25.0), true)
        );
        assert!(!big.exists(), "nothing is left after a success");
        // A render that fails or is stopped (it gives its error back): the pictures are gone.
        let stopped = with_captions(
            &make(Size::P2160),
            &clip,
            (&usual, &read_captions(&usual).unwrap()),
            |drawn| {
                assert!(drawn.join("list.json").is_file());
                Err::<(), _>(anyhow::anyhow!("stopped"))
            },
        );
        assert!(stopped.is_err());
        assert!(!big.exists(), "nothing is left after a stop");
        // A draw that fails after it began (a style that does not exist, so the program stops after the clip's file was written): nothing is left.
        let (home2, folder2, clip2, manifest2) =
            big_export("big-pictures-failing", "no-such-style");
        let options2 = Options {
            mode: Mode::Final,
            songs: Songs::With,
            size: Some(Size::P2160),
            out: None,
            clip: None,
            only: &[],
            force: false,
        };
        let run2 = Run {
            home: &home2,
            folder: &folder2,
            manifest: &manifest2,
            size: Size::P2160,
            files: HashMap::from([(
                clip2.id.clone(),
                folder2
                    .join(clips::CLIPS_FOLDER)
                    .join(format!("{}.json", clip2.id)),
            )]),
            library: Library::open(&home2).unwrap(),
            audio: PathBuf::new(),
            settings: String::new(),
            options: &options2,
            cancel: &cancel,
            content_type: Default::default(),
        };
        let usual2 = folder2.join(CAPTIONS_FOLDER).join(&clip2.id);
        let failed = with_captions(
            &run2,
            &clip2,
            (&usual2, &read_captions(&usual2).unwrap()),
            |_| Ok(()),
        );
        assert!(failed.is_err());
        assert!(
            !folder2.join(captions::big_folder(Size::P2160)).exists(),
            "nothing is left after a failed draw"
        );
        // Another size, or a preview, is given the usual pictures and draws nothing.
        let untouched = with_captions(
            &make(Size::P1080),
            &clip,
            (&usual, &read_captions(&usual).unwrap()),
            |drawn| Ok(drawn.to_path_buf()),
        )
        .unwrap();
        assert_eq!(untouched, usual);
        assert!(!big.exists());
        // What an export cut off in the middle left is swept at the start of the next.
        std::fs::create_dir_all(big.join(".clips")).unwrap();
        captions::sweep_big(&folder);
        assert!(!big.exists());
    }

    #[test]
    fn an_export_is_made_again_for_a_lead_or_a_moved_one_and_never_for_a_moment_that_does_not_play()
    {
        let (home, folder, clip, manifest) = big_export("lead-print", "minimal");
        let options = Options {
            mode: Mode::Final,
            songs: Songs::With,
            size: None,
            out: None,
            clip: None,
            only: &[],
            force: false,
        };
        let cancel = Cancel::default();
        let run = Run {
            home: &home,
            folder: &folder,
            manifest: &manifest,
            size: Size::P1080,
            files: HashMap::new(),
            library: Library::open(&home).unwrap(),
            audio: PathBuf::new(),
            settings: String::new(),
            options: &options,
            cancel: &cancel,
            content_type: Default::default(),
        };
        let usual = folder.join(CAPTIONS_FOLDER).join(&clip.id);
        let listed = (read_captions(&usual).unwrap(), 0);
        let print = |clip: &ClipFile| {
            fingerprint(
                &run,
                clip,
                &Censor::none(),
                (Path::new("/none/picture.mp4"), 0.0),
                &usual,
                &listed,
            )
            .unwrap()
        };
        let mut clip = clip;
        clip.kept = vec![clips::Span {
            start: 10.0,
            end: 30.0,
        }];
        clip.cuts.clear();
        clip.recipe = Some(serde_json::from_value(json!({"name": "x"})).unwrap());
        let plain = print(&clip);
        // A moment the style does not play, and a style that plays nothing for lack of a moment, make the export it was.
        clip.best_moment = Some(clips::BestMoment {
            start: 20.0,
            end: 26.0,
            by: clips::MomentBy::Manual,
        });
        assert_eq!(print(&clip), plain);
        clip.best_moment = None;
        clip.recipe.as_mut().unwrap().best_first = true;
        assert!(clip.lead().is_none());
        assert_eq!(print(&clip), plain);
        // Playing, it is another export; a moved moment is another again; and the switch off again gives the first.
        clip.best_moment = Some(clips::BestMoment {
            start: 20.0,
            end: 26.0,
            by: clips::MomentBy::Manual,
        });
        assert!(clip.lead().is_some());
        let leading = print(&clip);
        assert_ne!(leading, plain);
        clip.best_moment = Some(clips::BestMoment {
            start: 21.0,
            end: 27.0,
            by: clips::MomentBy::Manual,
        });
        assert_ne!(print(&clip), leading);
        clip.recipe.as_mut().unwrap().best_first = false;
        assert_eq!(print(&clip), plain);
        // A clip with 18+ parts that are blurred is another export; with the blur off, or none of them, it is the export it was.
        clip.mature = vec![clips::Mature {
            start: 12.0,
            end: 13.0,
            kind: "nudity".into(),
            reason: "bare".into(),
        }];
        let blurred = print(&clip);
        assert_ne!(blurred, plain);
        clip.mature[0].start = 12.5;
        assert_ne!(print(&clip), blurred);
        clip.blur_mature = Some(false);
        assert_eq!(print(&clip), plain);
    }
}
