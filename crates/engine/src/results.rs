//! What the Results screen draws for one video: its clip cards, the sizes it can be exported at, the camera question for a
//! gaming video, and more. Built from the library (which cards are ticked, where the files are) and the clip files (the
//! scores, the reason, the words), so a past video reopens at once, with no transcript made again.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::adjust::{self, capitalised, Choice};
use crate::clips::{self, ClipFile, Rect, SwearMode};
use crate::cover;
use crate::export::batch;
use crate::export::size::{self, Size};
use crate::export::{Mode, Songs};
use crate::intake::{self, media};
use crate::layouts::run::clip_files;
use crate::layouts::scan::part_for;
use crate::library::{ClipRow, Library, VideoSummary};
use crate::paths;
use crate::picks::{Category, Scores};
use crate::problem::{Code, Problem};
use crate::process;
use crate::runner::JobView;
use crate::speech;

/// Clips whose shown score is this much or more (a "Banger") start ticked.
pub const TICK_FROM: f32 = 8.0;
/// The folder of a video's work folder with a picture from each clip's preview.
pub(crate) const POSTERS_FOLDER: &str = "posters";
/// Where the previews of a video's clips are made.
pub const PREVIEWS_FOLDER: &str = "previews";
const FRAME_FILE: &str = "facecam-frame.jpg";

#[derive(Debug, Clone, Serialize)]
pub struct ExportedFile {
    /// "720p", "1080p" or "4K".
    pub size: String,
    pub path: PathBuf,
}

/// One clip card.
#[derive(Debug, Clone, Serialize)]
pub struct Card {
    pub id: String,
    pub title: String,
    /// The raw total the clips are ranked by.
    pub total: f64,
    /// What the card shows: the total on the fixed curve of `picks/curve.json`, out of 10. Never ranks differently from `total`.
    pub shown: f64,
    /// The word beside it: "Weak" under 5, "Good", "Strong" from 7, "Banger" from 8.
    pub label: String,
    pub category: String,
    pub category_label: String,
    pub reason: String,
    pub scores: Option<Scores>,
    /// What moved the score besides the five ratings: points and a plain reason each. Empty when the picks do not say.
    pub adjustments: Vec<crate::picks::Adjustment>,
    pub seconds: f64,
    pub risky: bool,
    /// Words in the clip the speech model was unsure of.
    pub doubtful_words: usize,
    pub length_note: Option<String>,
    /// What the clip's first sentence is ("question", "quote"...), when the picks say.
    pub hook_type: Option<String>,
    /// Who would send the clip to whom, and why, when the picks say.
    pub share_reason: Option<String>,
    /// "short" or "long", when the picks say.
    pub length_kind: Option<String>,
    /// The name of the style preset on the clip ("podcast_punch"), if it has one.
    pub recipe: Option<String>,
    pub preview: Option<PathBuf>,
    /// Changes whenever the preview is made again, so that a window that has the old one in its cache asks for the new.
    pub preview_version: u64,
    pub poster: Option<PathBuf>,
    pub layout: String,
    pub style: String,
    pub sounds_on: bool,
    /// Whether the clip has a song under it.
    pub music_on: bool,
    /// Whether the clip opens with its best moment (the hook): its style says so. Whether it really has a lead is up to its length and where the moment is.
    pub hook_on: bool,
    /// The 18+ parts of the clip (nudity or sexual content in the frames, as the model said): empty for a clip with none, and for one made before they were recorded.
    pub mature: Vec<crate::clips::Mature>,
    /// Whether those parts are blurred in the clip's reel (the clip has some and its blur is not turned off).
    pub blur_mature: bool,
    /// What the clip does about swear words: "show", "star", "star_mute" or "star_bleep".
    pub swears: SwearMode,
    pub ticked: bool,
    pub exported: Vec<ExportedFile>,
    /// The song to add in Instagram, where to start it and how loud, when the clip has music.
    pub song: Option<crate::music::card::Card>,
    /// The Instagram cover (a JPG), when it is made and is of the clip as it is now.
    pub cover: Option<PathBuf>,
    /// Changes whenever the cover is made again, so that a window that has the old one in its cache asks for the new.
    pub cover_version: u64,
    /// The Instagram post caption, when the clip has one.
    pub post: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SizeOption {
    pub id: String,
    pub label: &'static str,
    pub is_default: bool,
    /// Whether the video's own picture is big enough to fill this size. 4K is offered to videos that are not that big (the text and graphics are
    /// drawn at 4K), and the screen says in plain words that the video itself is only as sharp as the original.
    pub picture_fills: bool,
}

/// A gaming video's camera, for the person to confirm, move or say there is none. Boxes are in pixels of the video.
#[derive(Debug, Clone, Serialize)]
pub struct FacecamAsk {
    pub frame: PathBuf,
    pub video_width: u32,
    pub video_height: u32,
    /// Where the camera is thought to be; none when no clean one was found.
    #[serde(rename = "box")]
    pub box_: Option<Rect>,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Results {
    pub video: VideoSummary,
    pub job: Option<JobView>,
    pub clips: Vec<Card>,
    pub more_available: usize,
    pub sizes: Vec<SizeOption>,
    pub facecam: Option<FacecamAsk>,
    pub export_folder: PathBuf,
    /// The thinking model that picked the clips, by name ("Sonnet"), when it is known.
    pub picked_with: Option<String>,
    /// What the AI cost for this video: the thinking model, and the speech service when it is a cloud one.
    pub cost: crate::costs::VideoCost,
    /// The downloaded video was cleared to free up space: the clips can be looked at, but an edit or an export has to download the
    /// video again first.
    pub picture_cleared: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Choices {
    pub layouts: Vec<Choice>,
    pub styles: Vec<Choice>,
    pub categories: Vec<Choice>,
}

pub fn choices() -> Choices {
    let categories = Category::ALL
        .iter()
        .map(|category| Choice {
            id: category.name().to_string(),
            label: capitalised(&category.label()),
        })
        .collect();
    Choices {
        layouts: adjust::layout_choices(),
        styles: adjust::style_choices(&paths::home()),
        categories,
    }
}

/// The folder a video's files are kept in. A key that is not one the engine gives a video (the window sent it, so it could be
/// `../..`) is a folder that does not exist, so that whatever is asked of it finds nothing and fails.
pub fn folder_of(key: &str) -> PathBuf {
    paths::videos_dir().join(if intake::is_key(key) {
        key
    } else {
        "no-such-video"
    })
}

/// Brings the library's list of a video's clips up to date with its clip files and the files that were made for them: a clip
/// with no clip file any more (the video was found again with other picks) is forgotten.
/// A clip is ticked when it first appears, if its score is high enough, and never again by this.
pub fn sync_clips(key: &str, folder: &Path) -> Result<()> {
    let library = Library::open()?;
    let Ok(files) = clip_files(folder) else {
        return Ok(());
    };
    let manifest = intake::open(folder).ok();
    let songs = crate::settings::load().export_songs;
    let home = crate::paths::home();
    let mut ids = Vec::new();
    for file in files {
        let clip = clips::load(&file)?;
        ids.push(clip.id.clone());
        let card = clip.scorecard.as_ref();
        library.upsert_clip(
            key,
            &clip.id,
            &clip.hook.lines.join(" "),
            card.map_or(0.0, |card| f64::from(card.total)),
            card.and_then(|card| card.category).map(Category::name),
            card.is_some_and(|card| crate::picks::score_look(&home, card.total).0 >= TICK_FROM),
        )?;
        if let Some(preview) =
            batch::exported_file(folder, &clip.id, (Mode::Preview, Songs::With), Size::default())
        {
            let poster = poster_path(folder, &clip.id);
            library.set_preview(
                key,
                &clip.id,
                &preview,
                poster.is_file().then_some(poster.as_path()),
            )?;
        }
        for size in manifest
            .as_ref()
            .map_or_else(Vec::new, |manifest| size::available(&manifest.info))
        {
            // The file the person's own choice (see the settings) makes, else the other one if that is the one there is.
            let done = [songs, songs.other()]
                .into_iter()
                .find_map(|songs| batch::exported_file(folder, &clip.id, (Mode::Final, songs), size));
            if let Some(done) = done {
                library.set_exported(key, &clip.id, size.label(), &done)?;
            }
        }
    }
    for row in library
        .clips(key)?
        .into_iter()
        .filter(|row| !ids.contains(&row.id))
    {
        library.forget_clip(key, &row.id)?;
    }
    Ok(())
}

fn poster_path(folder: &Path, id: &str) -> PathBuf {
    folder.join(POSTERS_FOLDER).join(format!("{id}.jpg"))
}

/// Takes a picture from a finished preview, for the card to show before it is played (small: 640 high). Returns where it is.
///
/// For a gaming clip (`clip`) the picture is the frame of the reel at its striking second, and the clip's full-size cover (1080 x 1920, the same frame) is made
/// from the preview too, where the cover is kept ([`cover`]); a cover that cannot be made is not an error of the poster.
pub fn make_poster(folder: &Path, id: &str, preview: &Path, clip: Option<&ClipFile>) -> Result<PathBuf> {
    let poster = poster_path(folder, id);
    if let Some(parent) = poster.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(clip) = clip.filter(|clip| crate::gaming::is_gaming_clip(clip)) {
        let made = crate::gaming::cover::poster_from_reel(preview, clip, &poster);
        if made.is_ok() {
            if let Err(error) = make_reel_cover(folder, clip, preview) {
                tracing::warn!("the cover of a gaming clip could not be made from its preview: {error:#}");
            }
            return Ok(poster);
        }
        // (A reel the frame cannot be taken from at that second: the plain poster below.)
    }
    let mut command = Command::new(media::tool("ffmpeg")?);
    command
        .args(media::OPEN_ONLY)
        .args(["-y", "-v", "error", "-ss", "1.0", "-i"])
        .arg(preview)
        .args(["-frames:v", "1", "-vf", "scale=-2:640", "-q:v", "4"])
        .arg(&poster);
    let out = process::run(&mut command, None, Duration::from_secs(60))?;
    if !out.success {
        return Err(
            Problem::new(Code::BadFile, "Could not take a picture from the preview.")
                .detail(out.last_error_line())
                .into(),
        );
    }
    Ok(poster)
}

/// Writes the full-size cover of the gaming clip `clip` from a frame of its finished reel `reel` (see [`crate::gaming::cover`]), and notes what it was made from.
fn make_reel_cover(folder: &Path, clip: &ClipFile, reel: &Path) -> Result<PathBuf> {
    let file = cover::path(folder, &clip.id);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::gaming::cover::from_reel(reel, clip, &file)?;
    cover::remember(folder, clip)?;
    Ok(file)
}

/// The clip `id` of the video `key`, from its clip file.
fn clip_of(key: &str, id: &str) -> Result<ClipFile> {
    if !crate::clips::is_plain_name(id) {
        return Err(Problem::new(Code::BadInput, "That is not the name of a clip.").into());
    }
    clips::load(&folder_of(key).join(clips::CLIPS_FOLDER).join(format!("{id}.json")))
}

/// Makes the Instagram cover of a clip when it is not made yet or the clip changed since (see [`cover`]). Returns where it is.
///
/// A gaming clip's cover is a 1080 x 1920 frame of its reel at the striking second (the camera, the game and the title as they are), made from the preview;
/// the source picture with the hook over a face is for the other clips, and for a gaming clip that has no preview yet.
pub fn make_cover(key: &str, id: &str) -> Result<PathBuf> {
    let folder = folder_of(key);
    let clip = clip_of(key, id)?;
    if crate::gaming::is_gaming_clip(&clip) {
        if let Some(file) = cover::current(&folder, &clip) {
            return Ok(file);
        }
        let preview = Library::open().ok().and_then(|library| library.clip(key, id).ok().flatten()).and_then(|row| row.preview).filter(|file| file.is_file());
        if let Some(preview) = preview {
            return make_reel_cover(&folder, &clip, &preview);
        }
    }
    cover::ensure(&paths::home(), &folder, &intake::open(&folder)?, &clip)
}

/// Copies the cover of a clip to `dest`, which a person chose in a save dialog. Only a picture file is written.
pub fn save_cover(key: &str, id: &str, dest: &Path) -> Result<()> {
    let is_picture = dest
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "jpg" | "jpeg"));
    if !is_picture || dest.is_dir() {
        return Err(Problem::new(Code::BadInput, "A cover is saved as a .jpg file.").fix("Choose a file name that ends in .jpg.").into());
    }
    let made = make_cover(key, id)?;
    std::fs::copy(made, dest)?;
    Ok(())
}

fn layout_of(clip: &ClipFile) -> String {
    let mut names: Vec<&str> = clip.parts.iter().map(|part| part.layout.as_str()).collect();
    names.dedup();
    match names.as_slice() {
        [one] => (*one).to_string(),
        _ => "mixed".to_string(),
    }
}

/// Words the speech model was unsure of that the captions still show as they were heard.
fn doubtful_words(clip: &ClipFile) -> usize {
    clip.words
        .iter()
        .filter(|word| {
            word.doubtful()
                && word.fix.is_none()
                && clip
                    .kept
                    .iter()
                    .any(|span| word.start >= span.start - 1e-6 && word.end <= span.end + 1e-6)
        })
        .count()
}

fn card(clip: &ClipFile, row: &ClipRow, folder: &Path) -> Card {
    let scorecard = clip.scorecard.as_ref();
    let category = scorecard.and_then(|card| card.category);
    let preview = row.preview.clone().filter(|file| file.is_file());
    let version = |file: &PathBuf| {
        file.metadata()
            .ok()?
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|since| since.as_millis() as u64)
    };
    let preview_version = preview.as_ref().and_then(version).unwrap_or(0);
    let cover = cover::current(folder, clip);
    let total = scorecard.map_or(0.0, |card| card.total);
    let (shown, label) = crate::picks::score_look(&paths::home(), total);
    Card {
        id: clip.id.clone(),
        title: clip.hook.lines.join(" "),
        total: f64::from(total),
        shown: f64::from(shown),
        label: label.to_string(),
        category: category.map_or_else(String::new, |category| category.name().to_string()),
        category_label: category
            .map_or_else(String::new, |category| capitalised(&category.label())),
        reason: scorecard
            .map(|card| card.reason.clone())
            .unwrap_or_default(),
        scores: scorecard.and_then(|card| card.scores),
        adjustments: scorecard.map(|card| card.adjustments.clone()).unwrap_or_default(),
        seconds: clip.seconds(),
        risky: scorecard.is_some_and(|card| card.risky),
        doubtful_words: doubtful_words(clip),
        length_note: scorecard.and_then(|card| card.length_note.clone()),
        hook_type: scorecard
            .and_then(|card| card.hook_type)
            .map(|hook| hook.name().to_string()),
        share_reason: scorecard.and_then(|card| card.share_reason.clone()),
        length_kind: scorecard
            .and_then(|card| card.length_kind)
            .map(|kind| kind.name().to_string()),
        recipe: clip.recipe.as_ref().map(|recipe| recipe.name.clone()),
        preview,
        preview_version,
        poster: row.poster.clone().filter(|file| file.is_file()),
        layout: layout_of(clip),
        style: clip.captions.style.clone(),
        sounds_on: clip.sounds.on,
        music_on: clip.music.is_some(),
        hook_on: clip.recipe.as_ref().is_some_and(|recipe| recipe.best_first),
        mature: clip.mature.clone(),
        blur_mature: clip.blurs_mature(),
        swears: clip.captions.swears,
        ticked: row.ticked,
        exported: row
            .exported
            .iter()
            .filter(|(_, file)| file.is_file())
            .map(|(size, path)| ExportedFile {
                size: size.clone(),
                path: path.clone(),
            })
            .collect(),
        song: crate::music::card::for_clip(&paths::home(), clip),
        cover_version: cover.as_ref().and_then(version).unwrap_or(0),
        cover,
        post: clip.post.clone(),
    }
}

/// The sizes the video can be exported at, smallest first, with the one that is chosen unless the person says otherwise.
fn sizes_of(folder: &Path) -> Vec<SizeOption> {
    let Ok(manifest) = intake::open(folder) else {
        return Vec::new();
    };
    let chosen = size::choose(&manifest.info, None).ok();
    let info = &manifest.info;
    size::available(info)
        .into_iter()
        .map(|size| SizeOption {
            id: size.width().to_string(),
            label: size.label(),
            is_default: Some(size) == chosen,
            picture_fills: size.picture_fills(info.width, info.height),
        })
        .collect()
}

/// A picture from the video with the camera on it, and where the camera is thought to be. None until the clips of a gaming
/// video have been laid out.
fn facecam_of(folder: &Path, video: &VideoSummary) -> Result<Option<FacecamAsk>> {
    if video.content_type.as_deref() != Some("gaming") {
        return Ok(None);
    }
    let files = clip_files(folder)?;
    let first = clips::load(&files[0])?;
    // Until every clip is laid out there is nothing to ask.
    let all_planned = files.iter().all(|file| {
        clips::load(file).is_ok_and(|clip| clip.parts.iter().all(|part| part.layout != "auto"))
    });
    let found = adjust::camera_of(folder)?;
    let chose_blur = adjust::camera_choice(folder) == Some(adjust::CameraChoice::Blur);
    if !all_planned && found.is_none() && !chose_blur {
        return Ok(None);
    }
    let manifest = intake::open(folder)?;
    let (from, to) = (first.kept[0].start, first.kept[first.kept.len() - 1].end);
    let frame = folder.join(FRAME_FILE);
    if !frame.is_file() {
        let part = part_for(folder, &manifest, from, to, 1080)?;
        let mut command = Command::new(media::tool("ffmpeg")?);
        command
            .args(media::OPEN_ONLY)
            .args([
                "-y",
                "-v",
                "error",
                "-ss",
                &format!("{:.2}", ((from + to) / 2.0 - part.file_from).max(0.0)),
                "-i",
            ])
            .arg(&part.file)
            .args(["-frames:v", "1", "-q:v", "3"])
            .arg(&frame);
        let out = process::run(&mut command, None, Duration::from_secs(60))?;
        if !out.success {
            return Err(
                Problem::new(Code::BadFile, "Could not take a picture from the video.")
                    .detail(out.last_error_line())
                    .into(),
            );
        }
    }
    Ok(Some(FacecamAsk {
        frame,
        video_width: first.video.width,
        video_height: first.video.height,
        box_: found.map(|(rect, _)| rect),
        confirmed: chose_blur || found.is_some_and(|(_, confirmed)| confirmed),
    }))
}

/// The clips of a video that have a card on the Results screen: the ones with a finished preview.
fn cards_of(library: &Library, key: &str, folder: &Path) -> Result<Vec<Card>> {
    let mut cards = Vec::new();
    for row in library.clips(key)? {
        // A clip with no preview yet has no card.
        if !row.preview.as_ref().is_some_and(|file| file.is_file()) {
            continue;
        }
        let Ok(clip) = clips::load(
            &folder
                .join(clips::CLIPS_FOLDER)
                .join(format!("{}.json", row.id)),
        ) else {
            continue;
        };
        cards.push(card(&clip, &row, folder));
    }
    Ok(cards)
}

/// The ids of the clips that have a card, which is what "Show more clips" goes by to know which clips are made and which were
/// started and not finished.
pub fn shown_ids(key: &str) -> Result<HashSet<String>> {
    let library = Library::open()?;
    Ok(cards_of(&library, key, &folder_of(key))?
        .into_iter()
        .map(|card| card.id)
        .collect())
}

/// One clip in the list of every clip of every video ("My clips"): enough to show it and to open it, read from the library alone
/// (no clip file is read), so that the list is quick however many videos there are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipListing {
    pub video_key: String,
    pub video_title: String,
    /// When the video last changed, in Unix seconds: "newest" goes by it.
    pub video_updated_at: i64,
    pub content_type: Option<String>,
    /// The clip's id inside its video; with `video_key` it is the clip's address (`/clips/<video_key>.<id>`).
    pub id: String,
    pub title: String,
    /// The raw total the clips are ranked by.
    pub total: f64,
    /// The score a person sees, out of 10, and its word ("Banger").
    pub shown: f64,
    pub label: String,
    pub category: Option<String>,
    pub preview: Option<PathBuf>,
    pub poster: Option<PathBuf>,
    /// How many sizes the clip has been exported at.
    pub exported: usize,
}

/// Every clip that has a preview, of every video, best first within each video and the videos newest first.
pub fn all_clips() -> Result<Vec<ClipListing>> {
    let library = Library::open()?;
    let home = paths::home();
    let mut videos = library.videos()?;
    videos.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let mut listed = Vec::new();
    for video in videos {
        for row in library.clips(&video.key)? {
            // As on the video's own screen: a clip with no preview yet has no card.
            let preview = row.preview.clone().filter(|file| file.is_file());
            if preview.is_none() {
                continue;
            }
            let (shown, label) = crate::picks::score_look(&home, row.total as f32);
            listed.push(ClipListing {
                video_key: video.key.clone(),
                video_title: video.title.clone(),
                video_updated_at: video.updated_at,
                content_type: video.content_type.clone(),
                id: row.id,
                title: row.title,
                total: row.total,
                shown: f64::from(shown),
                label: label.to_string(),
                category: row.category,
                preview,
                poster: row.poster.filter(|file| file.is_file()),
                exported: row.exported.iter().filter(|(_, file)| file.is_file()).count(),
            });
        }
    }
    Ok(listed)
}

/// Everything about a video for the Results screen. `job` is the job running for it, which the runner knows.
pub fn open(key: &str, job: Option<JobView>) -> Result<Results> {
    let library = Library::open()?;
    let video = library.video(key)?.ok_or_else(|| {
        Problem::new(Code::BadInput, "That video is not in the library.")
            .fix("Go back to Home and find clips again.")
    })?;
    let folder = folder_of(key);
    let cards = cards_of(&library, key, &folder)?;
    // A picture that cannot be taken must not hide the clips.
    let facecam = facecam_of(&folder, &video).unwrap_or(None);
    let making = job.as_ref().is_some_and(|job| !job.state.is_finished());
    // While clips are being made the ones not made yet are not "more": the count would only be wrong until they are.
    let more_available = if making {
        0
    } else {
        adjust::more_available(&folder, cards.len())
    };
    tracing::debug!(
        key,
        cards = cards.len(),
        more_available,
        making,
        "results opened"
    );
    Ok(Results {
        more_available,
        sizes: sizes_of(&folder),
        facecam,
        export_folder: batch::default_folder(&video.title),
        picked_with: crate::picks::last_model(&folder),
        cost: crate::costs::of_video(&folder),
        picture_cleared: !making && !cards.is_empty() && crate::storage::needs_download(key),
        video,
        job,
        clips: cards,
    })
}

/// The size a clip is exported at when it is going to Instagram (and when no other is chosen): 1080p, or the most the video offers when it cannot do
/// that. Never 4K, which is wider than Instagram takes.
pub fn post_size(key: &str) -> Result<String> {
    let manifest = intake::open(&folder_of(key))?;
    Ok(size::choose(&manifest.info, None)?.width().to_string())
}

/// What an export for posting made of a clip: the video, the cover next to it, and the second of the video the cover shows (used when the cover
/// picture cannot be sent and a frame of the video stands in for it).
#[derive(Debug, Clone)]
pub struct PostFiles {
    pub file: PathBuf,
    pub cover: Option<PathBuf>,
    pub cover_second: f64,
}

/// Where the last export of a clip (at the size and with the music choice of the settings, as `post_size` says) is, with its cover.
/// Fails in plain words when the clip has not been exported.
pub fn post_files(key: &str, id: &str) -> Result<PostFiles> {
    let folder = folder_of(key);
    let manifest = intake::open(&folder)?;
    let size = size::choose(&manifest.info, None)?;
    let songs = crate::settings::load().export_songs;
    let file = batch::exported_file(&folder, id, (Mode::Final, songs), size).ok_or_else(|| {
        Problem::new(Code::Unexpected, "The clip was exported, but its file cannot be found.").fix("Export the clip again.")
    })?;
    let clip = clip_of(key, id)?;
    // A gaming reel's cover is a frame of the reel, at its striking second. The other covers are made from the source picture, so no second of
    // the reel is the cover: the first second shows the speaker with the hook title over them.
    let seconds = if crate::gaming::is_gaming_clip(&clip) { crate::gaming::cover::cover_second(&clip) } else { 1.0 };
    let seconds = seconds.min((clip.kept.iter().map(|span| span.seconds()).sum::<f64>() / 2.0).max(0.0));
    Ok(PostFiles { cover: Some(cover::file_path(&file)).filter(|cover| cover.is_file()), file, cover_second: seconds.max(0.0) })
}

/// What a clip was like when it went out, in the few facts that can explain how a Reel did: kept with the post, so that it is still known once the clip
/// is deleted (see `clipkit_instagram::lessons`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipFacts {
    pub title: String,
    pub seconds: f64,
    pub music_on: bool,
    /// The clip opens with its best moment (the hook).
    pub hook_on: bool,
    /// "podcast" or "gaming" (or what the library says the video is); none when that is not known.
    pub kind: Option<String>,
    /// The name of the caption look ("podcast_punch").
    pub caption_look: String,
    /// The style preset on the clip, when it has one.
    pub template: Option<String>,
    pub language: Option<String>,
}

/// The facts of the clip `id` of the video `key` as it is now. Fails when the clip or its file is gone.
pub fn clip_facts(key: &str, id: &str) -> Result<ClipFacts> {
    let clip = clip_of(key, id)?;
    let kind = if crate::gaming::is_gaming_clip(&clip) {
        Some("gaming".to_string())
    } else {
        Library::open().ok().and_then(|library| library.video(key).ok().flatten()).and_then(|video| video.content_type)
    };
    Ok(facts_of(&clip, kind, crate::settings::load().export_songs))
}

/// `songs` is the export setting: with "clean" the song is not in the exported file even when the clip has one chosen.
fn facts_of(clip: &ClipFile, kind: Option<String>, songs: Songs) -> ClipFacts {
    ClipFacts {
        title: clip.hook.lines.join(" "),
        seconds: clip.seconds(),
        music_on: clip.music.is_some() && songs == Songs::With,
        hook_on: clip.recipe.as_ref().is_some_and(|recipe| recipe.best_first),
        kind,
        caption_look: clip.captions.style.clone(),
        template: clip.recipe.as_ref().map(|recipe| recipe.name.clone()),
        language: Some(clip.video.language.clone()).filter(|language| !language.is_empty()),
    }
}

/// Where an export of a video's clips would go now, for the export dialog to show before anything is made.
#[derive(Debug, Clone, Serialize)]
pub struct ExportPlace {
    /// The export folder of the settings.
    pub root: PathBuf,
    /// The video's own folder inside it, which holds a folder for each clip.
    pub folder: PathBuf,
    /// In plain words, why nothing can be saved there; none when it can.
    pub problem: Option<String>,
}

pub fn export_place(key: &str) -> Result<ExportPlace> {
    let video = Library::open()?.video(key)?.ok_or_else(|| {
        Problem::new(Code::BadInput, "That video is not in the library.")
            .fix("Go back to Home and find clips again.")
    })?;
    let folder = batch::default_folder(&video.title);
    Ok(ExportPlace {
        root: crate::settings::load().export_folder(),
        problem: batch::folder_problem(&folder),
        folder,
    })
}

/// The words said in a video so far; empty while there is no transcript yet (a video whose clips are being made opens before its
/// words are written, and that is not a failure).
pub fn transcript_text(key: &str) -> Result<String> {
    let transcript = match speech::saved(&folder_of(key)) {
        Ok(transcript) => transcript,
        Err(error) if Problem::of(&error).code == Code::NoTranscript => return Ok(String::new()),
        Err(error) => return Err(error),
    };
    Ok(transcript
        .sentences
        .iter()
        .map(|sentence| sentence.text.trim())
        .collect::<Vec<_>>()
        .join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::ClipWord;
    use crate::process::{scratch, with_home};

    #[test]
    fn every_clip_of_every_video_is_listed_with_its_address_parts_and_clips_without_a_preview_are_left_out() {
        with_home("results-all-clips", || {
            let library = Library::open().unwrap();
            let file = paths::home().join("preview.mp4");
            std::fs::write(&file, b"x").unwrap();
            library.upsert_video("youtube-old", "https://youtu.be/old", "Old", None, (60.0, 1920, 1080)).unwrap();
            library.upsert_clip("youtube-old", "1-first", "First", 6.0, Some("funny"), true).unwrap();
            library.set_preview("youtube-old", "1-first", &file, None).unwrap();
            library.upsert_clip("youtube-old", "2-not-made", "Not made", 5.0, None, false).unwrap();
            library.upsert_video("youtube-new", "https://youtu.be/new", "New", None, (60.0, 1920, 1080)).unwrap();
            library.upsert_clip("youtube-new", "1-other", "Other", 7.0, None, true).unwrap();
            library.set_preview("youtube-new", "1-other", &file, None).unwrap();
            let listed = all_clips().unwrap();
            let mut found: Vec<(String, String)> = listed.iter().map(|clip| (clip.video_key.clone(), clip.id.clone())).collect();
            found.sort();
            assert_eq!(found, vec![("youtube-new".to_string(), "1-other".to_string()), ("youtube-old".to_string(), "1-first".to_string())]);
            let first = listed.iter().find(|clip| clip.id == "1-first").unwrap();
            assert_eq!((first.video_title.as_str(), first.category.as_deref(), first.exported), ("Old", Some("funny"), 0));
            assert!(first.shown > 0.0 && !first.label.is_empty());
        });
    }

    #[test]
    fn a_gaming_clips_poster_is_small_and_its_cover_is_full_size_both_of_the_striking_second_and_other_clips_keep_the_plain_poster() {
        let Ok(ffmpeg) = media::tool("ffmpeg") else { return };
        let folder = scratch("results-cover");
        // A 12 second reel of 1080 x 1920, as the preview of a clip is.
        let reel = folder.join("reel.mp4");
        let made_reel = Command::new(ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=1080x1920:rate=5:duration=12", "-pix_fmt", "yuv420p"])
            .arg(&reel)
            .status()
            .unwrap();
        assert!(made_reel.success());
        let mut gaming = crate::gaming::cover::tests::clip(true, Some(114.0), None);
        gaming.id = "1-gaming".into();
        let poster = make_poster(&folder, &gaming.id, &reel, Some(&gaming)).unwrap();
        assert_eq!(crate::gaming::cover::image_size(&poster), (360, 640));
        let cover_file = cover::path(&folder, &gaming.id);
        assert_eq!(crate::gaming::cover::image_size(&cover_file), (1080, 1920));
        // The cover is current for the clip it was made from, and not for one whose title changed.
        assert_eq!(cover::current(&folder, &gaming), Some(cover_file.clone()));
        let mut retitled = gaming.clone();
        retitled.hook.lines = vec!["A new title".into()];
        assert_eq!(cover::current(&folder, &retitled), None);
        // A clip that is not a gaming clip has the plain small poster and no cover made from its preview.
        let mut talk = made();
        talk.id = "2-talk".into();
        let poster = make_poster(&folder, &talk.id, &reel, Some(&talk)).unwrap();
        assert_eq!(crate::gaming::cover::image_size(&poster), (360, 640));
        assert!(!cover::path(&folder, &talk.id).exists());
    }

    #[test]
    fn a_key_from_the_window_cannot_point_out_of_the_videos_folder() {
        with_home("results-key", || {
            for bad in ["..", "../..", "../../../etc", "/etc", "a/../..", "", "a\0b"] {
                assert_eq!(
                    folder_of(bad),
                    paths::videos_dir().join("no-such-video"),
                    "{bad:?}"
                );
            }
            assert_eq!(
                folder_of("youtube-abc"),
                paths::videos_dir().join("youtube-abc")
            );
            // A key that leads out of the folder reads nothing, and a video with no transcript yet has no words, which is not a failure.
            assert_eq!(transcript_text("../../../../etc").unwrap(), "");
            assert_eq!(transcript_text("youtube-abc").unwrap(), "");
        });
    }

    #[test]
    fn a_card_says_what_a_person_decides_by_and_counts_only_doubtful_words_that_show() {
        let mut clip = made();
        let doubtful = |at: f64, confidence: f32| ClipWord {
            text: "word".into(),
            start: at,
            end: at + 0.2,
            confidence,
            fix: None,
        };
        let (start, end) = (clip.kept[0].start, clip.kept[0].end);
        // Inside the clip and unsure; unsure but cut out; sure.
        clip.words = vec![
            doubtful(start + 0.1, 0.3),
            doubtful(end + 0.1, 0.1),
            doubtful(start + 0.2, 0.9),
        ];
        let row = ClipRow {
            video_key: "k".into(),
            id: clip.id.clone(),
            title: "t".into(),
            total: 8.0,
            category: None,
            ticked: true,
            preview: None,
            poster: None,
            exported: vec![("1080p".into(), "/no/such/file.mp4".into())],
        };
        let card = card(&clip, &row, Path::new("/nowhere"));
        assert_eq!(card.doubtful_words, 1);
        // The card keeps the raw total the clips are ranked by, and shows it on the curve with its word.
        assert_eq!(card.total, 7.8_f32 as f64);
        assert_eq!((card.shown, card.label.as_str()), (9.5, "Banger"));
        assert!(card.ticked && card.preview.is_none());
        // A clip with no music has no song to add; one with a song of the music folder has its card.
        assert!(card.song.is_none() && !card.music_on);
        // The hook is on for a clip whose style opens with its best moment, and off for one that plays from its beginning.
        assert!(!card.hook_on);
        let mut hooked = clip.clone();
        hooked.recipe = Some(serde_json::from_value(serde_json::json!({"name": "x", "best_first": true})).unwrap());
        assert!(super::card(&hooked, &row, Path::new("/nowhere")).hook_on);
        // A clip with no 18+ part has none and no blur; one with parts says them and whether they are blurred.
        assert!(card.mature.is_empty() && !card.blur_mature);
        let mut adult = clip.clone();
        adult.mature = vec![crate::clips::Mature { start: 10.0, end: 11.0, kind: "nudity".into(), reason: "bare".into() }];
        let shown = super::card(&adult, &row, Path::new("/nowhere"));
        assert!(shown.mature.len() == 1 && shown.blur_mature);
        adult.blur_mature = Some(false);
        let shown = super::card(&adult, &row, Path::new("/nowhere"));
        assert!(shown.mature.len() == 1 && !shown.blur_mature);
        #[cfg(feature = "private-music")]
        with_home("results-card-song", || {
            crate::music::testing::own_songs(&paths::home(), "results-card-songs", &[("one", "Love Me Not", Some("Ann"), "hype")]);
            clip.music = Some(crate::clips::Music::new("one"));
            let with_song = super::card(&clip, &row, Path::new("/nowhere"));
            assert!(with_song.music_on);
            assert_eq!(with_song.song.unwrap().song.title, "Love Me Not");
        });
        assert!(
            card.exported.is_empty(),
            "a file that is gone is not shown as exported"
        );
        assert_eq!(card.layout, "auto");
        assert_eq!(capitalised("first reaction"), "First reaction");
    }

    #[test]
    fn the_facts_of_a_clip_are_what_explains_how_its_reel_did() {
        let clip = made();
        let plain = super::facts_of(&clip, Some("podcast".into()), Songs::With);
        assert!(!plain.music_on && !plain.hook_on && plain.template.is_none());
        assert_eq!(plain.kind.as_deref(), Some("podcast"));
        assert_eq!(plain.caption_look, clip.captions.style);
        assert!((plain.seconds - clip.seconds()).abs() < 1e-9);
        let mut hooked = clip.clone();
        hooked.recipe = Some(serde_json::from_value(serde_json::json!({"name": "podcast_punch", "best_first": true})).unwrap());
        hooked.music = Some(crate::clips::Music::new("one"));
        let facts = super::facts_of(&hooked, None, Songs::With);
        assert!(facts.hook_on && facts.music_on);
        assert!(!super::facts_of(&hooked, None, Songs::Clean).music_on, "a clean export has no song, whatever the clip has chosen");
        assert_eq!(facts.template.as_deref(), Some("podcast_punch"));
    }

    #[test]
    fn a_clip_whose_file_is_gone_is_forgotten_when_the_clips_are_synced() {
        with_home("results-sync", || {
            let library = Library::open().unwrap();
            library
                .upsert_video(
                    "youtube-abc",
                    "https://youtu.be/abc",
                    "A talk",
                    None,
                    (600.0, 1920, 1080),
                )
                .unwrap();
            let folder = folder_of("youtube-abc");
            let clip = made();
            clips::save(
                &folder
                    .join(clips::CLIPS_FOLDER)
                    .join(format!("{}.json", clip.id)),
                &clip,
            )
            .unwrap();
            library
                .upsert_clip("youtube-abc", "9-old-pick", "Old", 8.0, None, true)
                .unwrap();
            sync_clips("youtube-abc", &folder).unwrap();
            let ids: Vec<String> = library
                .clips("youtube-abc")
                .unwrap()
                .into_iter()
                .map(|row| row.id)
                .collect();
            assert_eq!(ids, vec![clip.id]);
        });
    }

    #[test]
    fn a_video_that_is_not_in_the_library_is_a_plain_problem_and_a_known_one_lists_its_ready_clips_only(
    ) {
        with_home("results-open", || {
            assert_eq!(
                Problem::of(&open("youtube-nope", None).unwrap_err()).code,
                Code::BadInput
            );
            let library = Library::open().unwrap();
            library
                .upsert_video(
                    "youtube-abc",
                    "https://youtu.be/abc",
                    "A talk",
                    None,
                    (600.0, 1920, 1080),
                )
                .unwrap();
            let folder = folder_of("youtube-abc");
            let clip = made();
            clips::save(
                &folder
                    .join(clips::CLIPS_FOLDER)
                    .join(format!("{}.json", clip.id)),
                &clip,
            )
            .unwrap();
            sync_clips("youtube-abc", &folder).unwrap();
            // Not rendered yet, so no card.
            let results = open("youtube-abc", None).unwrap();
            assert!(results.clips.is_empty());
            assert_eq!(results.video.clips, 1);
            let preview = scratch("results-preview").join("p.mp4");
            std::fs::write(&preview, "x").unwrap();
            library
                .set_preview("youtube-abc", &clip.id, &preview, None)
                .unwrap();
            let results = open("youtube-abc", None).unwrap();
            assert_eq!(results.clips.len(), 1);
            assert_eq!(results.clips[0].preview.as_deref(), Some(preview.as_path()));
            assert!(results.facecam.is_none());
        });
    }

    #[test]
    fn a_playlist_posing_as_a_preview_cannot_make_the_poster_reach_the_network() {
        if media::tool("ffmpeg").is_err() {
            return;
        }
        let (listener, playlist) = media::hostile_playlist("results-playlist");
        let folder = playlist.parent().unwrap().to_path_buf();
        assert!(make_poster(&folder, "evil", &playlist, None).is_err());
        assert!(
            listener.accept().is_err(),
            "ffmpeg followed the playlist to the network"
        );
    }
}
