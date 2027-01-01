//! The quick look: a clip as it is now, in a second or two, small, for the editing loop.
//!
//! The finished video of a clip takes ten to thirty seconds to render (one pass over every frame, at the best quality the Mac can
//! afford). While someone is editing, or while the chat editor is changing the clip, that is far too long. So the look is made
//! another way, from the same clip file and the same planner as the export:
//!
//! * it is **small**, 540 x 960, with an encoder that costs a fraction of the clip's own length (x264 `ultrafast`; the Mac's
//!   hardware encoder where the ffmpeg in use has no x264). The caption pictures are drawn at that size too, which is several times
//!   cheaper than drawing them big and shrinking them;
//! * it is made in **pieces** of at most about three seconds ([`pieces`]), each made by two ffmpeg jobs of its own, several pieces at once.
//!   The first job makes the piece's *picture* from the source (decoded, cut, cropped, scaled and placed by its layout, which is most of the
//!   work); the second makes the piece from that (effects, look, captions, the look's encoder). Both are named by a fingerprint of the job and
//!   of the files it reads, and kept: an edit makes again only what it touches (a zoom at twelve seconds changes one piece and none of the
//!   pictures; a look or a new caption style all the pieces and none of the pictures; a cut, a crop or a layout, the pictures it changes);
//! * the sound is made once for the clip's kept parts and its sounds, kept by a fingerprint of those, and made while the pictures are;
//! * the pieces and the sound are **joined without being encoded again** (`-c copy`), which takes a fraction of a second.
//!
//! The export is not touched: it is still the one pass at full quality, started only when a person asks for the finished video.
//! The look is what the export would show, with these differences (see `docs/fast-preview.md`): it is 540 x 960; its caption
//! pictures are drawn at that size and not scaled from 1080 x 1920, so letters differ in the last pixel; it is encoded for speed, not
//! quality; and its sound is the export's mix as AAC (for a clip with no sounds on it, the same voice levelled in one pass: within half a
//! decibel of the export's).

pub mod pieces;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use serde::Serialize;
use serde_json::json;

use crate::captions;
use crate::clips::{self, Censor, ClipFile};
use crate::export::batch::{file_stamp, reach, sounds_fingerprint};
use crate::export::plan::{self, CaptionList, Stage, Window};
use crate::export::source::{aligned, frame_spans, lead_span, probe, total_frames, Picture};
use crate::export::{encode, read_captions, Cancel, Mode, Settings, Size};
use crate::intake::media::{guard_inputs, tool, OPEN_ONLY};
use crate::intake::{fnv1a, Manifest};
use crate::layouts::run::one_clip;
use crate::layouts::scan::part_for;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::run;
use crate::sounds::{self, mix_for_look, mix_voice, source_audio, Library, Quick};
use pieces::{Lengths, PictureHashes};

/// The folder of a video's work folder that holds the quick looks: one folder for each clip, with its pieces, its sound and `draft.mp4`.
pub const DRAFTS_FOLDER: &str = "drafts";
/// The file the pieces are joined into, in the clip's folder there.
pub const LOOK_FILE: &str = "draft.mp4";
/// Changes whenever a change to the engine would change what a piece or the sound is made of, so that the old ones are not used.
const VERSION: u32 = 1;
/// The most the pieces and sounds kept for a clip may take; the oldest unused go first. A piece is a few hundred kilobytes.
const KEEP_BYTES: u64 = 256 * 1024 * 1024;
/// What stands for a file that is only named when the job runs.
const OUT: &str = "{out}";
const LISTING: &str = "{listing}";
const BASE: &str = "{base}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// 540 x 960 unless said otherwise; 720p and 1080p are made the same way, from the usual caption pictures.
    pub size: Size,
}

impl Default for Options {
    fn default() -> Self {
        Self { size: Size::P540 }
    }
}

/// How long each step took, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Timings {
    /// Drawing the caption pictures again (zero when they were current).
    pub captions: f64,
    /// Making the sound (zero when it was kept); it runs while the others do.
    pub sound: f64,
    /// Making the pieces that were not there, side by side.
    pub pieces: f64,
    /// Joining the pieces and the sound.
    pub join: f64,
    /// All of it, from the call to the file.
    pub total: f64,
}

/// The quick look of one clip.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Preview {
    pub clip: String,
    /// The video to play: the same file every time (`version` says when it is a new one).
    pub file: PathBuf,
    /// Changes whenever the video does, so that a window that has the old one in its cache asks again.
    pub version: String,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub pieces: usize,
    /// How many of them were made now; the others were kept from before.
    pub made: usize,
    /// How many pictures of pieces were made now (the first stage, which is most of the work): an edit that does not touch the crop, the
    /// layout or the cuts makes none.
    pub bases_made: usize,
    pub captions_redrawn: bool,
    pub sound_kept: bool,
    /// Nothing about the clip had changed since the last look, so the file is as it was.
    pub unchanged: bool,
    pub timings: Timings,
}

/// How many frames the finished look has: the lead when the clip opens with its best moment, the clip, and its end card.
fn video_frames(clip: &ClipFile, picture: &Picture) -> i64 {
    let lead = lead_span(clip, picture).map_or(0, |lead| lead.span.count);
    total_frames(&frame_spans(clip, picture)) + lead + plan::recipe_frames(clip, picture.fps_value()).card
}

/// One look of a clip is made at a time: two made side by side (the chat and a button, say) would write the same files.
fn one_at_a_time(work: &Path) -> std::sync::Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, std::sync::Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    locks.entry(work.to_path_buf()).or_default().clone()
}

fn secs(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 1000.0).round() / 1000.0
}

/// A picture file's details, kept while it is unchanged: asking ffprobe is a tenth of a second at every look.
fn picture_of(file: &Path, source_start: f64) -> Result<Picture> {
    static KNOWN: OnceLock<Mutex<HashMap<String, Picture>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Mutex::default);
    let stamp = format!("{}|{:x}", file_stamp(file), source_start.to_bits());
    if let Some(picture) = known.lock().ok().and_then(|list| list.get(&stamp).cloned()) {
        return Ok(picture);
    }
    let picture = probe(file, source_start)?;
    if let Ok(mut list) = known.lock() {
        list.insert(stamp, picture.clone());
    }
    Ok(picture)
}

/// The key frames of the picture file, as numbers of frames of it, which is what pieces are cut on (see [`pieces::split`]). Empty when
/// they cannot be read: the pieces are then cut on a plain grid, which is only a little slower.
fn keyframes_of(picture: &Picture) -> Vec<i64> {
    static KNOWN: OnceLock<Mutex<HashMap<String, Vec<i64>>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Mutex::default);
    let stamp = file_stamp(&picture.file);
    if let Some(found) = known.lock().ok().and_then(|list| list.get(&stamp).cloned()) {
        return found;
    }
    let mut command = Command::new(match tool("ffprobe") {
        Ok(program) => program,
        Err(_) => return Vec::new(),
    });
    command
        .args(OPEN_ONLY)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time,flags",
            "-of",
            "csv=p=0",
        ])
        .arg(&picture.file);
    let Ok(out) = run(&mut command, None, Duration::from_secs(60)) else {
        return Vec::new();
    };
    let mut frames: Vec<i64> = out
        .stdout
        .lines()
        .filter_map(|line| {
            let (time, flags) = line.split_once(',')?;
            let time: f64 = time.parse().ok()?;
            flags
                .contains('K')
                .then(|| ((time - picture.first_frame_at) * picture.fps_value()).round() as i64)
        })
        .collect();
    frames.sort_unstable();
    frames.dedup();
    if let Ok(mut list) = known.lock() {
        list.insert(stamp, frames.clone());
    }
    frames
}

/// Makes the quick look of the clip whose file name starts with `clip`, and returns it. Anything that is still right from an earlier
/// look is used; a call with nothing changed does no work but a few checks of files.
pub fn render(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    clip: &str,
    options: &Options,
    cancel: &Cancel,
) -> Result<Preview> {
    render_file(home, folder, manifest, &one_clip(folder, clip)?, options, cancel)
}

/// The same for the clip file `file` (one of the video's, as the chat editor has it open).
pub fn render_file(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    file: &Path,
    options: &Options,
    cancel: &Cancel,
) -> Result<Preview> {
    let clip = &clips::load(file)?;
    let started = Instant::now();
    let settings = Settings::load(home)?;
    let size = options.size;
    let fps_whole = captions::fps_of(&manifest.info);
    // The picture is the one the final video is cut from, so that the look shows the same frames.
    let (from, to) = reach(clip, manifest.info.duration);
    let found = part_for(folder, manifest, from, to, Size::default().width())?;
    let picture = picture_of(&found.file, found.source_start)?;
    let fps = picture.fps_value();
    let frames = video_frames(clip, &picture);
    if frames == 0 {
        return Err(
            Problem::new(Code::BadFile, "The clip has nothing left in it.")
                .about(clip.id.clone())
                .into(),
        );
    }
    let work = folder.join(DRAFTS_FOLDER).join(&clip.id);
    std::fs::create_dir_all(&work)?;
    let turn = one_at_a_time(&work);
    let _own = turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    let mut timings = Timings::default();
    let (sound, captions_dir, redrawn, list) = std::thread::scope(|scope| -> Result<_> {
        // The sound does not wait for the pictures: its fingerprint does not include them.
        let offline = crate::model::Offline::current();
        let (picture_ref, work_ref) = (&picture, &work);
        let sound = scope.spawn(move || {
            let _offline = offline.enter();
            sound_for(home, &source_audio(folder, manifest), clip, picture_ref, work_ref)
        });
        let began = Instant::now();
        let (captions_dir, redrawn) = ensure_captions(home, folder, file, clip, size, fps_whole, cancel)?;
        if redrawn {
            timings.captions = secs(began.elapsed());
        }
        let list = read_captions(&captions_dir)?;
        let sound = sound.join().map_err(|_| {
            Problem::new(Code::Unexpected, "The sound of the look could not be made.")
        })??;
        Ok((sound, captions_dir, redrawn, list))
    })?;
    timings.sound = secs(sound.took);
    cancel.check()?;

    let matte = crate::matte::of(folder, clip);
    let material = Material {
        clip,
        picture: &picture,
        captions: &captions_dir,
        list: &list,
        matte: matte.for_picture(clip, &picture),
        sound: &sound,
        work: &work,
        settings: &settings,
        size,
        keyframes: &keyframes_of(&picture),
        encoders: encode::encoders()?,
    };
    let made = make_look(&material, cancel)?;
    timings.pieces = made.pieces_took;
    timings.join = made.join_took;
    timings.total = secs(started.elapsed());

    let preview = Preview {
        clip: clip.id.clone(),
        file: made.file,
        version: made.version,
        seconds: frames as f64 / fps,
        width: size.width(),
        height: size.frame_height(clip.shape()),
        pieces: made.pieces,
        made: made.made,
        bases_made: made.bases_made,
        captions_redrawn: redrawn,
        sound_kept: sound.kept,
        unchanged: made.unchanged,
        timings,
    };
    tracing::info!(
        clip = preview.clip,
        size = size.label(),
        pieces = preview.pieces,
        made = preview.made,
        bases_made = preview.bases_made,
        captions_redrawn = preview.captions_redrawn,
        sound_kept = preview.sound_kept,
        unchanged = preview.unchanged,
        captions_secs = timings.captions,
        sound_secs = timings.sound,
        pieces_secs = timings.pieces,
        join_secs = timings.join,
        total_secs = timings.total,
        "quick look made"
    );
    Ok(preview)
}

/// The same for a video of the library, by its key (what the app's window knows it by) and a clip's id or the start of it. `size` is
/// 540, 720 or 1080 (540 when not given).
pub fn render_for_video(
    key: &str,
    clip: &str,
    size: Option<&str>,
    cancel: &Cancel,
) -> Result<Preview> {
    let folder = crate::results::folder_of(key);
    let manifest = crate::intake::open(&folder)?;
    let options = Options {
        size: size.map(Size::parse_look).transpose()?.unwrap_or_default(),
    };
    render(&paths::home(), &folder, &manifest, clip, &options, cancel)
}

/// One ffmpeg job of a piece, with [`OUT`], [`LISTING`] and [`BASE`] standing for the files made for the job, and the file it makes.
struct Job {
    key: String,
    file: PathBuf,
    args: Vec<String>,
    /// The text of the list of caption pictures, when the job lays them over the picture.
    listing: Option<String>,
    /// The same for the pictures that go behind the speaker.
    behind: Option<String>,
}

/// What one piece is: where it falls in the clip and the two jobs that make it. The first makes its picture (cut, cropped, scaled and
/// placed) from the source, which is most of the work and does not depend on effects, looks or captions; the second makes the piece
/// from that. A change that only touches the second makes the second again, and the base is as it was.
struct Piece {
    window: Window,
    /// The picture of the piece; none for the end card, which is not cut from the source.
    base: Option<Job>,
    piece: Job,
}

/// Everything a look is made from, found.
struct Material<'a> {
    clip: &'a ClipFile,
    picture: &'a Picture,
    /// The folder of the caption pictures, and the list of which is on screen when.
    captions: &'a Path,
    list: &'a CaptionList,
    /// The clip's matte, when its style draws with one and it has one.
    matte: Option<&'a crate::matte::Held>,
    sound: &'a Sound,
    /// The clip's folder in [`DRAFTS_FOLDER`], where the pieces are kept.
    work: &'a Path,
    settings: &'a Settings,
    size: Size,
    /// The key frames of the picture, as frames of its file.
    keyframes: &'a [i64],
    encoders: plan::Encoders,
}

/// The pieces of the look and the jobs that make them, with their names.
fn plan_pieces(material: &Material) -> Result<Vec<Piece>> {
    let Material {
        clip,
        picture,
        captions,
        list,
        matte,
        settings,
        size,
        encoders,
        ..
    } = *material;
    let fps = picture.fps_value();
    let lengths = Lengths::new(
        settings.draft.piece_seconds,
        settings.draft.shortest_piece_seconds,
        fps,
    );
    let hashes = PictureHashes::read(captions, list)?;
    let files = format!(
        "{}|{:x}",
        file_stamp(&picture.file),
        picture.source_start.to_bits()
    );
    let spans = frame_spans(clip, picture);
    let lead = lead_span(clip, picture);
    let lead_frames = lead.map_or(0, |lead| lead.span.count);
    let video_frames = lead_frames + total_frames(&spans);
    let held = plan::recipe_frames(clip, fps);
    // The opening and the fade to black are drawn on the pieces at the ends of the video, which must hold all of each; the end card is a
    // piece of its own.
    // A dissolve or a slide at a cut is drawn from the frames on both sides of it: the piece before such a cut runs on until the move is over.
    let (cut_frames, cut_reach) = plan::held_cuts(clip, &spans, fps);
    let clip_windows = pieces::hold_cuts(pieces::split(&spans, lengths, material.keyframes), &cut_frames, cut_reach);
    // With a lead the video's first frames are the lead's, and its pieces are cut from the lead alone: no piece holds both the lead and the clip's start,
    // which are far apart in the picture file. The opening is drawn on the lead's first piece; the clip's pieces are as they would be without a lead,
    // moved by its length (so what a piece shows, and its name, do not depend on it).
    let mut windows = match lead {
        None => pieces::hold_end(pieces::hold_start(clip_windows, held.opening), held.closing),
        Some(lead) => pieces::hold_start(pieces::split(&[lead.span], lengths, material.keyframes), held.opening)
            .into_iter()
            .chain(
                pieces::hold_end(clip_windows, held.closing)
                    .into_iter()
                    .map(|window| Window { from: window.from + lead_frames, to: window.to + lead_frames }),
            )
            .collect(),
    };
    if held.card > 0 {
        windows.push(Window {
            from: video_frames,
            to: video_frames + held.card,
        });
    }
    // The clip's folder is `<video folder>/drafts/<clip>`: the assets of its overlays are the video's.
    let assets = material.work.parent().and_then(Path::parent).map(|folder| folder.join(crate::export::overlays::FOLDER));
    windows
        .into_iter()
        .map(|window| {
            let wanted = |stage, base| plan::Wanted {
                assets: assets.as_deref(),
                clip,
                picture,
                captions: Some((captions, list)),
                matte: matte.map(crate::matte::Held::standing),
                sound: None,
                window: Some(window),
                stage,
                base,
                out: Path::new(OUT),
                listing_path: Path::new(LISTING),
                mode: Mode::Draft,
                size,
                encoders,
            };
            if window.from >= video_frames {
                let job = plan::build(&wanted(Stage::Whole, None), settings)?;
                let key = pieces::key(
                    VERSION,
                    &job.args,
                    &card_picture(clip, captions, list),
                    "card",
                );
                return Ok(Piece {
                    window,
                    base: None,
                    piece: Job {
                        file: material.work.join(format!("{key}.mp4")),
                        key,
                        args: job.args,
                        listing: None,
                        behind: None,
                    },
                });
            }
            let made = plan::build(&wanted(Stage::Base, None), settings)?;
            let base_key = pieces::key(VERSION, &made.args, "", &files);
            let job = plan::build(&wanted(Stage::Finish, Some(Path::new(BASE))), settings)?;
            let shown = plan::captions_in(list, fps, window);
            // (A piece drawn with the clip's matte is another piece when the matte is another.)
            let drawn_with = format!("{}{}", hashes.runs(&shown, fps), matte.map_or_else(String::new, |matte| format!(";matte{}", matte.print())));
            let key = pieces::key(VERSION, &job.args, &drawn_with, &base_key);
            Ok(Piece {
                window,
                base: Some(Job {
                    file: material.work.join(format!("{base_key}.base.mp4")),
                    key: base_key,
                    args: made.args,
                    listing: None,
                    behind: None,
                }),
                piece: Job {
                    file: material.work.join(format!("{key}.mp4")),
                    key,
                    args: job.args,
                    listing: job.listing,
                    behind: job.behind,
                },
            })
        })
        .collect()
}

/// What the picture on the end card holds, for the name of its piece: the text the captions drew, or the logo.
fn card_picture(clip: &ClipFile, captions: &Path, list: &CaptionList) -> String {
    let image = clip
        .recipe
        .as_ref()
        .and_then(|recipe| recipe.ending.card.as_ref())
        .and_then(|card| card.image.as_ref().map(PathBuf::from))
        .or_else(|| list.endcard.as_ref().map(|name| captions.join(name)));
    image
        .and_then(|path| std::fs::read(path).ok())
        .map_or_else(String::new, |bytes| format!("{:016x}", fnv1a(&bytes)))
}

/// What making the look came to.
struct Made {
    file: PathBuf,
    version: String,
    pieces: usize,
    made: usize,
    bases_made: usize,
    unchanged: bool,
    pieces_took: f64,
    join_took: f64,
}

/// Makes the pieces that are not there yet and joins all of them with the sound.
fn make_look(material: &Material, cancel: &Cancel) -> Result<Made> {
    let all = plan_pieces(material)?;
    let (work, sound) = (material.work, material.sound);
    let todo: Vec<&Piece> = all
        .iter()
        .filter(|piece| !piece.piece.file.is_file())
        .collect();
    let began = Instant::now();
    let bases_made = make_pieces(&todo, work, material.settings.draft.parallel, cancel)?;
    let pieces_took = secs(began.elapsed());
    // What is used again is not the oldest to go when the folder is cleared out.
    for piece in &all {
        touch(&piece.piece.file);
        if let Some(base) = &piece.base {
            touch(&base.file);
        }
    }

    let version = format!(
        "{:016x}",
        fnv1a(
            format!(
                "{VERSION}|{}|{}|{}",
                material.size.width(),
                sound.key,
                all.iter()
                    .map(|piece| piece.piece.key.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            )
            .as_bytes()
        )
    );
    let out = work.join(LOOK_FILE);
    let record = work.join("draft.json");
    let unchanged = out.is_file()
        && paths::read_json::<serde_json::Value>(&record)
            .is_some_and(|saved| saved["key"] == json!(version));
    let began = Instant::now();
    if !unchanged {
        let in_order: Vec<&Path> = all.iter().map(|piece| piece.piece.file.as_path()).collect();
        let fps = material.picture.fps_value();
        let frames = video_frames(material.clip, material.picture);
        join(&in_order, &sound.file, frames as f64 / fps, &out)?;
        paths::write_atomic(
            &record,
            &json!({"key": version, "pieces": all.len()}).to_string(),
        )?;
    }
    let join_took = secs(began.elapsed());
    touch(&sound.file);
    let keep: HashSet<PathBuf> = all
        .iter()
        .flat_map(|piece| {
            [
                Some(piece.piece.file.clone()),
                piece.base.as_ref().map(|base| base.file.clone()),
            ]
        })
        .flatten()
        .chain([sound.file.clone(), out.clone(), record])
        .collect();
    prune(work, &keep, KEEP_BYTES);
    Ok(Made {
        file: out,
        version,
        pieces: all.len(),
        made: todo.len(),
        bases_made,
        unchanged,
        pieces_took,
        join_took,
    })
}

/// The caption pictures the look is laid over with, drawn again when they are not those of the clip as it is. The small look uses
/// pictures drawn at its own size; a bigger one the usual pictures. Returns the folder and whether they were drawn now.
fn ensure_captions(
    home: &Path,
    folder: &Path,
    file: &Path,
    clip: &ClipFile,
    size: Size,
    fps: u32,
    cancel: &Cancel,
) -> Result<(PathBuf, bool)> {
    let draft = size == Size::P540;
    let kind = if draft {
        captions::DRAFT_FOLDER
    } else {
        captions::CAPTIONS_FOLDER
    };
    let dir = folder.join(kind).join(&clip.id);
    let current = if draft {
        captions::draft_current(folder, clip, Some(fps))
    } else {
        captions::current(folder, clip, None, Some(fps))
    };
    if current {
        return Ok((dir, false));
    }
    let content_type = crate::effects::content_type_of(folder);
    let options = captions::Options {
        content_type: &content_type,
        style: None,
        fps: Some(fps),
        // (A look drawn with the clip's matte has it made here the first time, which can be stopped.)
        cancel: Some(cancel),
    };
    let files = [file.to_path_buf()];
    if draft {
        captions::run_draft(home, folder, &files, &options)?;
    } else {
        captions::run(home, folder, &files, &options, &mut |_| {})?;
    }
    Ok((dir, true))
}

/// The clip's sound, as made or as kept.
struct Sound {
    file: PathBuf,
    key: String,
    kept: bool,
    took: Duration,
}

/// The sound track of the clip as AAC, made when what it is made from is not what a track kept before was made from.
fn sound_for(
    home: &Path,
    audio: &Path,
    clip: &ClipFile,
    picture: &Picture,
    work: &Path,
) -> Result<Sound> {
    let began = Instant::now();
    let library = Library::open(home)?;
    let heard = crate::music::Library::open(home)?.heard(clip);
    let clip = &heard;
    let censor = Censor::for_clip(home, clip)?;
    let moved = aligned(clip, picture);
    let voice_only = sounds::voice_only(clip, &censor);
    // The bed is part of the sound: which track and how it sits, the track's file, and how long the end card is that it plays over.
    let music = clip
        .music
        .as_ref()
        .map(|music| {
            let file =
                crate::music::Library::open(home).and_then(|library| library.file(&music.track))?;
            Ok::<_, anyhow::Error>(json!([music, file_stamp(&file), clip.end_card_seconds()]))
        })
        .transpose()?;
    let mut made_from = json!({
        "v": VERSION,
        "voice_only": voice_only,
        "kept": moved.kept,
        "sounds": sounds_fingerprint(&library, clip)?,
        "effects": clip.effect_cues(),
        "covered": censor.fingerprint(clip),
        "music": music,
        "audio": file_stamp(audio),
    });
    // The lead is in the sound's name only when it plays, so that the sound of every other clip keeps the name it had.
    if let Some(lead) = moved.lead() {
        made_from["lead"] = json!([lead.start, lead.end]);
    }
    if let Some(voice) = clip.voice {
        made_from["voice"] = json!(voice);
    }
    // How long the sound fades out at the end is the style's to say (a gaming clip's soft landing): a track made with another is another track.
    if let Some(fade) = clip.recipe.as_ref().and_then(|recipe| recipe.ending.audio_fade) {
        made_from["closing"] = json!(fade);
    }
    let key = format!("{:016x}", fnv1a(made_from.to_string().as_bytes()));
    let file = work.join(format!("{key}.m4a"));
    if file.is_file() {
        return Ok(Sound {
            file,
            key,
            kept: true,
            took: began.elapsed(),
        });
    }
    let partial = work.join(format!("{key}.part.m4a"));
    // A look is made in a few passes: the voice alone in one, anything with a bed or sounds on it in the export's mix without the listening
    // that a look does not need.
    with_known_level(&moved, audio, work, |level| {
        if voice_only {
            mix_voice(&moved, audio, &partial, &censor, level)
        } else {
            mix_for_look(&moved, &library, audio, &partial, &censor, Quick { level })
        }
    })?;
    std::fs::rename(&partial, &file)?;
    Ok(Sound {
        file,
        key,
        kept: false,
        took: began.elapsed(),
    })
}

/// What was learned about how loud a clip's voice is, for the next look to use.
#[derive(serde::Serialize, serde::Deserialize)]
struct Level {
    audio: String,
    kept: Vec<clips::Span>,
    #[serde(default)]
    voice: Option<clips::Voice>,
    filter: String,
}

/// Whether a voice measured with `old` kept can stand for one with `new` kept: only cuts since, and not many (what is left is as loud
/// as it was, since the loudness that counts is measured over the parts that are loud enough to be speech).
fn same_voice(old: &[clips::Span], new: &[clips::Span]) -> bool {
    let inside = |span: &clips::Span| {
        old.iter()
            .any(|kept| span.start >= kept.start - 0.05 && span.end <= kept.end + 0.05)
    };
    let seconds = |spans: &[clips::Span]| spans.iter().map(clips::Span::seconds).sum::<f64>();
    new.iter().all(inside) && seconds(new) >= 0.7 * seconds(old)
}

/// Runs `make` with the loudness of the clip's voice as learned by an earlier look, when what was learned still holds for this clip (see
/// [`same_voice`]), and keeps what `make` learned when it had to listen.
fn with_known_level(
    clip: &ClipFile,
    audio: &Path,
    work: &Path,
    make: impl FnOnce(Option<&str>) -> Result<String>,
) -> Result<()> {
    let record = work.join("level.json");
    let stamp = file_stamp(audio);
    let known = paths::read_json::<Level>(&record)
        .filter(|saved| saved.audio == stamp && saved.voice == clip.voice && same_voice(&saved.kept, &clip.kept));
    let filter = make(known.as_ref().map(|saved| saved.filter.as_str()))?;
    if known.is_none() {
        let saved = Level {
            audio: stamp,
            kept: clip.kept.clone(),
            voice: clip.voice,
            filter,
        };
        paths::write_atomic(&record, &serde_json::to_string(&saved)?)?;
    }
    Ok(())
}

/// Makes each of `todo` (and the base it is made from, where that is not there), up to `parallel` at a time. Returns how many bases
/// were made.
fn make_pieces(todo: &[&Piece], work: &Path, parallel: usize, cancel: &Cancel) -> Result<usize> {
    let next = AtomicUsize::new(0);
    let bases = AtomicUsize::new(0);
    let failure: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..parallel.clamp(1, todo.len().max(1)) {
            scope.spawn(|| loop {
                if failure.lock().is_ok_and(|failed| failed.is_some()) {
                    return;
                }
                let Some(piece) = todo.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    return;
                };
                let began = Instant::now();
                let made = (|| -> Result<()> {
                    let base = match &piece.base {
                        Some(base) if !base.file.is_file() => {
                            make_job(base, None, piece.window, work, cancel)?;
                            bases.fetch_add(1, Ordering::Relaxed);
                            Some(base.file.as_path())
                        }
                        Some(base) => Some(base.file.as_path()),
                        None => None,
                    };
                    make_job(&piece.piece, base, piece.window, work, cancel)
                })();
                match made {
                    Ok(()) => tracing::debug!(
                        from = piece.window.from,
                        frames = piece.window.to - piece.window.from,
                        secs = secs(began.elapsed()),
                        "piece made"
                    ),
                    Err(error) => {
                        if let Ok(mut failed) = failure.lock() {
                            failed.get_or_insert(error);
                        }
                        return;
                    }
                }
            });
        }
    });
    match failure.into_inner() {
        Ok(Some(error)) => Err(error),
        _ => Ok(bases.into_inner()),
    }
}

/// Runs one job of a piece. `base` is the file a finishing job is made from.
fn make_job(
    job: &Job,
    base: Option<&Path>,
    window: Window,
    work: &Path,
    cancel: &Cancel,
) -> Result<()> {
    let partial = work.join(format!("{}.part", job.key));
    let listing = work.join(format!("{}.ffconcat", job.key));
    if let Some(text) = &job.listing {
        std::fs::write(&listing, text)?;
    }
    let behind = plan::behind_listing(&listing);
    if let Some(text) = &job.behind {
        std::fs::write(&behind, text)?;
    }
    let behind_name = plan::behind_listing(Path::new(LISTING)).display().to_string();
    let args: Vec<String> = job
        .args
        .iter()
        .map(|arg| match (arg.as_str(), base) {
            (OUT, _) => partial.display().to_string(),
            (LISTING, _) => listing.display().to_string(),
            (name, _) if name == behind_name => behind.display().to_string(),
            (BASE, Some(base)) => base.display().to_string(),
            _ => arg.to_string(),
        })
        .collect();
    let plan = plan::Plan {
        args,
        listing: None,
        behind: None,
        frames: window.to - window.from,
        extra_seconds: 0.0,
    };
    let made = encode::run_plan(&plan, cancel, &mut |_| {});
    let _ = std::fs::remove_file(&listing);
    let _ = std::fs::remove_file(&behind);
    if made.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    made?;
    std::fs::rename(&partial, &job.file)?;
    Ok(())
}

/// An ffconcat line for a file.
fn quoted(path: &Path) -> Result<String> {
    let text = path.display().to_string();
    if text.chars().any(char::is_control) {
        return Err(Problem::new(
            Code::Unexpected,
            "A piece of the look has a name that cannot be used.",
        )
        .into());
    }
    Ok(format!("file '{}'", text.replace('\'', "'\\''")))
}

/// Joins the pieces and the sound into `out` without encoding anything again.
fn join(pieces: &[&Path], sound: &Path, seconds: f64, out: &Path) -> Result<()> {
    let list = out.with_extension("ffconcat");
    let mut text = String::from("ffconcat version 1.0\n");
    for piece in pieces {
        text.push_str(&quoted(piece)?);
        text.push('\n');
    }
    std::fs::write(&list, text)?;
    let partial = paths::partial(out);
    let mut args: Vec<String> = [
        "-hide_banner",
        "-nostdin",
        "-y",
        "-v",
        "error",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ]
    .map(String::from)
    .to_vec();
    args.push(list.display().to_string());
    args.extend(["-i".into(), sound.display().to_string()]);
    let mut args = guard_inputs(&args);
    args.extend(
        [
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c",
            "copy",
            "-t",
            &format!("{seconds:.6}"),
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ]
        .map(String::from),
    );
    args.push(partial.display().to_string());
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(&args);
    let done = run(&mut command, None, Duration::from_secs(120));
    let _ = std::fs::remove_file(&list);
    let done = done?;
    if !done.success {
        let _ = std::fs::remove_file(&partial);
        return Err(Problem::new(
            Code::Unexpected,
            "The pieces of the look could not be joined.",
        )
        .detail(done.last_error_line())
        .into());
    }
    paths::finish(out)?;
    Ok(())
}

/// Marks a file as used now, so that clearing out the oldest does not take it.
fn touch(file: &Path) {
    if let Ok(open) = std::fs::OpenOptions::new().write(true).open(file) {
        let _ = open.set_modified(SystemTime::now());
    }
}

/// Removes what is not in `keep` from the clip's folder, oldest first, until what is left is no more than `limit` bytes.
/// Pieces and sounds of an earlier state of the clip stay as long as there is room, so that an undo finds them.
fn prune(work: &Path, keep: &HashSet<PathBuf>, limit: u64) {
    let Ok(entries) = std::fs::read_dir(work) else {
        return;
    };
    let mut others: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0;
    for entry in entries.filter_map(|entry| entry.ok()) {
        let (path, Ok(meta)) = (entry.path(), entry.metadata()) else {
            continue;
        };
        total += meta.len();
        if !keep.contains(&path) {
            others.push((
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                meta.len(),
                path,
            ));
        }
    }
    others.sort();
    for (_, bytes, path) in others {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= bytes;
        }
    }
}

#[cfg(test)]
mod tests;
