//! Changes to the clips of a video that the model has no part in: a new look for all of them, the camera of a gaming
//! video, and more clips from the picks that are already made.
//!
//! Each works on the clip files of the video's work folder and leaves the rest to `make::run`, which plans, draws and
//! renders again only what the change touches. So changing the captions of every clip never asks the model anything.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::captions;
use crate::clips::{self, Cleanup, ClipFile, Music, Part, Rect, SwearMode};
use crate::layouts::plan::FACECAM_LAYOUT;
use crate::layouts::run::{clip_files, confirmed_camera, CAMERA_LAYOUTS};
use crate::layouts::slot;
use crate::music::{self, select};
use crate::picks;
use crate::problem::{Code, Problem};
use crate::recipes::PresetMusic;
use crate::results;
use crate::speech;
use crate::studio::{self, StyleChoice};
use crate::tools;

/// What "Show more clips" adds each time.
pub const MORE_CLIPS: usize = 5;
/// The layout the person picks to have the engine choose for each clip.
pub const AUTO: &str = "auto";
const CAMERA_FILE: &str = "camera.json";
/// What the app asked for when the video was found, kept so that later work on the video follows it.
const FIND_FILE: &str = "find-options.json";

/// Which way the person answered the camera question for a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraChoice {
    /// The box is where the camera is.
    Box,
    /// There is no camera worth showing: the whole picture on blur.
    Blur,
}

fn bad(message: impl Into<String>, fix: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).fix(fix).into()
}

/// A layout or caption style for the menus: its name for the engine and for people.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// The text with its first letter in capitals: "first reaction" -> "First reaction".
pub fn capitalised(text: &str) -> String {
    let mut letters = text.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn choice(id: &str) -> Choice {
    Choice {
        id: id.to_string(),
        label: capitalised(&id.replace(['_', '-'], " ")),
    }
}

/// The layouts a person can pick, "Automatic" first.
pub fn layout_choices() -> Vec<Choice> {
    std::iter::once(Choice {
        id: AUTO.into(),
        label: "Automatic".into(),
    })
    .chain(
        slot::all()
            .iter()
            .filter(|layout| layout.listed())
            .map(|layout| choice(layout.name())),
    )
    .collect()
}

/// The caption styles there are: the ones that come with the caption library, and the person's own.
pub fn style_choices(home: &Path) -> Vec<Choice> {
    let json_only = |folder: PathBuf| -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "json")
            })
            .filter_map(|entry| {
                entry
                    .path()
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
            })
            .collect()
    };
    let mut all = tools::captions_dir()
        .map(|dir| json_only(dir.join("styles")))
        .unwrap_or_default();
    all.extend(json_only(home.join(captions::STYLES_FOLDER)));
    // The kinds of video's own styles first, then the rest by name.
    all.sort_by_key(|name| {
        (
            !["speaker_colour", "bold"].contains(&name.as_str()),
            name.clone(),
        )
    });
    all.dedup();
    all.iter().map(|name| choice(name)).collect()
}

/// What the person changed about the look of every clip. A field left out is left as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Restyle {
    /// A layout, or [`AUTO`] to have the engine choose for each clip.
    pub layout: Option<String>,
    pub style: Option<String>,
    pub sounds_on: Option<bool>,
    pub sounds_volume: Option<f64>,
    /// What to do about swear words in every clip. The clip files keep the words as said, so this can be changed back.
    pub swears: Option<SwearMode>,
    /// A look from Style Studio for the clips (see `studio`): the layout, captions, effects and music it chooses. Refused together with
    /// `layout` or `style`, which it would only contradict.
    pub studio: Option<StyleChoice>,
    /// Whether the clips have a song: `false` takes the song off every clip, `true` gives each clip that has none a song of the person's music
    /// folder, chosen as for a new video (see [`songs_for`]). A clip that is so already is not touched. Refused together with `studio`, which says
    /// what the music is itself.
    pub music: Option<bool>,
    /// Whether the clips open with their best moment (the hook, for gaming videos): `true` puts it on every clip, `false` takes it off every clip. A
    /// clip with no room for a lead plays from its beginning either way. Refused together with `studio`, which says how the clips start itself.
    pub hook: Option<bool>,
    /// Whether the 18+ parts of the clips (nudity or sexual content the model found in the frames of a gaming clip) are blurred: `true` blurs them on every clip that
    /// has some, `false` shows them. A clip with none is not touched. A look from Style Studio does not say, so it can be given with one.
    pub blur_mature: Option<bool>,
    /// Only this clip, by its id, instead of every clip of the video.
    pub clip: Option<String>,
}

/// Writes the new caption style, and for "automatic" the clearing of the layouts, into every clip file (or the one clip asked for). Returns the
/// layout to plan every clip with (none for "automatic": each is planned as it was at the start). A look from Style Studio is put on each clip
/// here as well, for a video of `kind`, and its layout is the one returned.
pub fn restyle(folder: &Path, home: &Path, change: &Restyle, kind: &str) -> Result<Option<String>> {
    if let Some(style) = &change.style {
        if !style_choices(home).iter().any(|known| &known.id == style) {
            return Err(bad(
                format!("\"{style}\" is not a caption style."),
                "Pick one from the list.",
            ));
        }
    }
    let layout = change.layout.as_deref().filter(|layout| *layout != AUTO);
    if let Some(name) = layout.filter(|name| slot::find(name).is_none()) {
        return Err(bad(
            format!("\"{name}\" is not a layout."),
            "Pick one from the list.",
        ));
    }
    let built = change
        .studio
        .as_ref()
        .map(|choice| choice.build(kind))
        .transpose()?;
    if built.is_some() && (change.layout.is_some() || change.style.is_some()) {
        return Err(bad(
            "A look from Style Studio already says the layout and the caption style.",
            "Change those in Style Studio, or leave them out.",
        ));
    }
    if built.is_some() && change.music.is_some() {
        return Err(bad(
            "A look from Style Studio already says whether the clips have music.",
            "Change the music in Style Studio, or leave it out.",
        ));
    }
    if built.is_some() && change.hook.is_some() {
        return Err(bad(
            "A look from Style Studio already says how the clips start.",
            "Change the start in Style Studio, or leave it out.",
        ));
    }
    let mut styler = built
        .clone()
        .zip(change.studio.as_ref())
        .map(|(built, choice)| studio::Styler::new(home, built, choice))
        .transpose()?;
    let mut files = clip_files(folder)?;
    if let Some(id) = &change.clip {
        files.retain(|file| file.file_stem().is_some_and(|stem| stem == id.as_str()));
        if files.is_empty() {
            return Err(bad(
                "That clip is not there.",
                "Open the video again and pick a clip from it.",
            ));
        }
    }
    // A frame with the streamer's face in it is not made up for a clip of a stream that has no camera (the clip would be shown whole instead).
    if built
        .as_ref()
        .and_then(|built| built.layout.as_deref())
        .is_some_and(|layout| CAMERA_LAYOUTS.contains(&layout))
        && crate::gaming::camera::saved(folder).is_some_and(|stream| stream.none)
        && files
            .iter()
            .any(|file| clips::load(file).is_ok_and(|clip| confirmed_camera(&clip).is_none()))
    {
        return Err(bad(
            "This stream has no streamer camera in it, so a frame with the face in it is not possible.",
            "Pick another frame, for example Game only or Game centred.",
        ));
    }
    // The songs are chosen before any clip is written, so that with no song to choose from every clip is left as it was.
    let mut songs = match change.music {
        Some(true) => songs_for(home, folder, &files)?,
        _ => BTreeMap::new(),
    };
    for file in files {
        let mut clip = clips::load(&file)?;
        let before = clip.clone();
        if let Some(style) = &change.style {
            clip.captions.style.clone_from(style);
        }
        if let Some(swears) = change.swears {
            clip.captions.swears = swears;
        }
        if change.layout.as_deref() == Some(AUTO) {
            forget_layout(&mut clip);
        }
        if let Some(styler) = &mut styler {
            styler.put_on(&mut clip)?;
        }
        if change.music == Some(false) {
            clip.clear_music()?;
        }
        if let Some(song) = songs.remove(&file) {
            clip.set_music(song)?;
        }
        if let Some(on) = change.hook {
            clip.set_hook(on)?;
        }
        if let Some(on) = change.blur_mature {
            clip.set_blur_mature(on)?;
        }
        if clip != before {
            clips::save(&file, &clip)?;
        }
    }
    Ok(layout
        .map(str::to_string)
        .or_else(|| built.and_then(|built| built.layout)))
}

/// A song for each clip of `files` that has none, by its file, for turning the music on: the song `clipkit music auto` would choose (by the
/// clip's mood, another than the songs the video's clips have while one is left), and as loud and with the rise the clip's style gave it when
/// the clip was made, when its style says (a style keeps that on the recipe). Refused when a clip needs a song and there is none to choose from.
/// Nothing is written here.
fn songs_for(home: &Path, folder: &Path, files: &[PathBuf]) -> Result<BTreeMap<PathBuf, Music>> {
    let library = music::Library::open(home)?;
    let mut used = Vec::new();
    for file in clip_files(folder)? {
        used.extend(clips::load(&file)?.music.iter().flat_map(Music::used));
    }
    let mut songs = BTreeMap::new();
    for file in files {
        let clip = clips::load(file)?;
        if clip.music.is_some() {
            continue;
        }
        let styled: Option<PresetMusic> = clip
            .recipe
            .as_ref()
            .and_then(|recipe| recipe.music.clone())
            .and_then(|kept| serde_json::from_value(kept).ok());
        let song = match styled {
            Some(styled) => styled.bed(home, &library, &clip, &used),
            None => select::bed_for(home, &library, &clip, select::mood_of(&clip), &used),
        }
        .ok_or_else(select::no_song)?;
        used.extend(song.used());
        songs.insert(file.clone(), song);
    }
    Ok(songs)
}

/// Puts a clip back to "not planned yet", so that planning chooses its layout again. A layout a person picked is not touched
/// by this: only what the planner chose goes.
fn forget_layout(clip: &mut ClipFile) {
    let start = clip
        .parts
        .first()
        .map_or(clip.kept[0].start, |part| part.start);
    clip.parts = vec![Part {
        start,
        layout: "auto".into(),
        crop: BTreeMap::new(),
        speaker: None,
        picked: false,
        faces: Vec::new(),
        backdrop: None,
        burned: Vec::new(),
    }];
}

/// Where the camera of a gaming video is, as the person said, or that there is none worth showing. Every clip is put back to
/// "not planned yet" so that it is planned again with it; a box is kept in the clip files and is used as it is.
pub fn set_camera(folder: &Path, camera: Option<Rect>) -> Result<Option<&'static str>> {
    for file in clip_files(folder)? {
        let mut clip = clips::load(&file)?;
        if let Some(rect) = camera {
            if rect.width == 0
                || rect.height == 0
                || rect.x + rect.width > clip.video.width
                || rect.y + rect.height > clip.video.height
            {
                return Err(bad(
                    "That box is not inside the picture.",
                    "Draw it again on the picture.",
                ));
            }
            let settings = clip
                .layout_settings
                .entry(FACECAM_LAYOUT.into())
                .or_default();
            settings.insert("facecam".into(), json!(rect));
            settings.insert("confirmed".into(), json!(true));
            forget_layout(&mut clip);
        }
        clips::save(&file, &clip)?;
    }
    let choice = if camera.is_some() {
        CameraChoice::Box
    } else {
        CameraChoice::Blur
    };
    crate::paths::write_atomic(&folder.join(CAMERA_FILE), &serde_json::to_string(&choice)?)?;
    // With no camera, every clip is planned as full frame on blur.
    Ok(camera.is_none().then_some(slot::FALLBACK))
}

/// How the person answered the camera question, if they have.
pub fn camera_choice(folder: &Path) -> Option<CameraChoice> {
    crate::paths::read_json(&folder.join(CAMERA_FILE))
}

/// The camera a gaming video's clips agree on: the one a person confirmed, else the first the engine found, and whether
/// it was confirmed. `None` while no clip has been planned with a camera.
pub fn camera_of(folder: &Path) -> Result<Option<(Rect, bool)>> {
    for file in clip_files(folder)? {
        let clip = clips::load(&file)?;
        if let Some(rect) = confirmed_camera(&clip) {
            return Ok(Some((rect, true)));
        }
        let found = clip
            .layout_settings
            .get(FACECAM_LAYOUT)
            .and_then(|settings| settings.get("facecam"))
            .and_then(|value| serde_json::from_value(value.clone()).ok());
        if let Some(rect) = found {
            return Ok(Some((rect, false)));
        }
    }
    Ok(None)
}

/// What the app asked for when the video was found.
pub fn remember_find<T: Serialize>(folder: &Path, options: &T) -> Result<()> {
    crate::paths::write_atomic(&folder.join(FIND_FILE), &serde_json::to_string(options)?)
}

pub fn remembered_find<T: serde::de::DeserializeOwned>(folder: &Path) -> Option<T> {
    crate::paths::read_json(&folder.join(FIND_FILE))
}

/// Removes the clips of a video that are not in `keep`, and everything made for them in its work folder: the clip file, the caption
/// pictures, the scans, the previews and pictures for the cards, and the records of what was made. Returns the ids removed.
///
/// A video found again with other picks (another kind, instruction or length) has new clips, and the old ones must not stay beside
/// them: five picks would turn into ten clips. Only the work folder is touched; a finished video in the export folder is the
/// person's and stays, even though the work folder holds its record.
pub fn drop_clips_except(folder: &Path, keep: &[String]) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder.join(clips::CLIPS_FOLDER)) else {
        return Vec::new();
    };
    let stale: Vec<String> = entries
        .filter_map(|entry| {
            entry
                .ok()?
                .file_name()
                .to_str()?
                .strip_suffix(".json")
                .map(str::to_string)
        })
        .filter(|id| !keep.contains(id))
        .collect();
    let captions = folder.join(captions::CAPTIONS_FOLDER);
    for id in &stale {
        let _ = std::fs::remove_file(folder.join(clips::CLIPS_FOLDER).join(format!("{id}.json")));
        let _ = std::fs::remove_dir_all(captions.join(id));
        let _ = std::fs::remove_file(captions.join(".clips").join(format!("{id}.json")));
        // What the quick look while editing made for the clip.
        let _ = std::fs::remove_dir_all(folder.join(captions::DRAFT_FOLDER).join(id));
        let _ = std::fs::remove_file(
            folder
                .join(captions::DRAFT_FOLDER)
                .join(".clips")
                .join(format!("{id}.json")),
        );
        let _ = std::fs::remove_dir_all(folder.join(crate::preview::DRAFTS_FOLDER).join(id));
        let _ = std::fs::remove_dir_all(folder.join(crate::studio::copy::FOLDER).join(id));
        crate::matte::remove(folder, id);
        let _ = std::fs::remove_file(
            folder
                .join(results::POSTERS_FOLDER)
                .join(format!("{id}.jpg")),
        );
        // Each scan, and the facecam found in it, is named for its clip.
        remove_named(&folder.join(crate::layouts::scan::SCANS_FOLDER), id, |_| {});
        // A record says which file was made for the clip. A preview is in the work folder and goes with it; a finished video
        // is somewhere else, and only the record of it goes.
        remove_named(
            &folder.join(crate::export::batch::EXPORTS_FOLDER),
            id,
            |record| {
                let made = crate::paths::read_json::<serde_json::Value>(record)
                    .and_then(|value| value["file"].as_str().map(PathBuf::from));
                if let Some(file) = made.filter(|file| file.starts_with(folder)) {
                    let _ = std::fs::remove_file(file);
                }
            },
        );
    }
    stale
}

/// Removes the files in `dir` named `<id>.<something>`, after `before_removing` has seen each.
fn remove_named(dir: &Path, id: &str, before_removing: impl Fn(&Path)) {
    let prefix = format!("{id}.");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        {
            before_removing(&path);
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How many clips "Show more clips" will show: the picks that are not shown as clips (`shown` is how many clip cards the
/// Results screen has), which are the picks that were not made into clips and the clips that were started and not finished.
/// Counting from what the screen shows keeps the button's number true to the page.
pub fn more_available(folder: &Path, shown: usize) -> usize {
    let Ok(transcript) = speech::saved(folder) else {
        return 0;
    };
    let Ok(found) = picks::saved(folder, &transcript) else {
        return 0;
    };
    found.picks.len().saturating_sub(shown)
}

/// The ids of the clips whose files are there and that are not shown (`shown` holds the ids of the clip cards): they were
/// started by a "Show more clips" that was stopped, failed or cut short by the app closing, and not finished.
fn started_ids(folder: &Path, shown: &HashSet<String>) -> Vec<String> {
    clip_files(folder)
        .unwrap_or_default()
        .iter()
        .filter_map(|file| file.file_stem().map(|id| id.to_string_lossy().into_owned()))
        .filter(|id| !shown.contains(id))
        .collect()
}

/// Decides which clips "Show more clips" makes and returns their ids. Clips that were started and not finished come first, and
/// then no new picks are taken: a clip that was started is never left out of the count or the page. Otherwise it makes clip files
/// for the next [`MORE_CLIPS`] picks, the best of those left. Either way the clips are laid out, captioned and rendered by the next
/// `make::run`, which is told to touch these clips only: the clips already shown are not downloaded for, drawn or rendered again.
pub fn more(
    home: &Path,
    folder: &Path,
    shown: &HashSet<String>,
    cleanup: Cleanup,
) -> Result<Vec<String>> {
    let made = clip_files(folder)?.len();
    let started = started_ids(folder, shown);
    if !started.is_empty() {
        tracing::info!(
            started = started.len(),
            shown = shown.len(),
            clip_files = made,
            "show more: finishing the clips that were started, before adding new ones"
        );
        return Ok(started);
    }
    let manifest = crate::intake::open(folder)?;
    let transcript = speech::saved(folder)?;
    let found = picks::saved(folder, &transcript)?;
    let next: Vec<picks::Pick> = found
        .picks
        .iter()
        .skip(made)
        .take(MORE_CLIPS)
        .cloned()
        .collect();
    if next.is_empty() {
        return Err(bad(
            "There are no more clips to show.",
            "This video's other moments were not good enough to pick.",
        ));
    }
    tracing::info!(
        picks = found.picks.len(),
        shown = shown.len(),
        clip_files = made,
        taking = next.len(),
        "show more: no clip was left unfinished, taking the next picks"
    );
    let added = clips::make_ranked(
        home,
        folder,
        &manifest.info,
        &transcript,
        &next,
        made + 1,
        found.content_type(),
        cleanup,
    )?;
    Ok(added.clips.into_iter().map(|clip| clip.id).collect())
}

/// What the clips of a video do about swear words: all of them do the same, so the first one says. As said when there are none.
pub fn swears_of(folder: &Path) -> Result<SwearMode> {
    clip_files(folder)?
        .first()
        .map_or(Ok(SwearMode::Show), |file| {
            Ok(clips::load(file)?.captions.swears)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::process::scratch;

    fn folder_with_clip(label: &str) -> (PathBuf, PathBuf) {
        let folder = scratch(label);
        let file = folder.join(clips::CLIPS_FOLDER).join("1-kai.json");
        let mut clip = made();
        clip.parts[0].layout = "speaker_focus".into();
        clips::save(&file, &clip).unwrap();
        (folder, file)
    }

    #[test]
    fn a_frame_with_the_face_in_it_is_refused_for_a_stream_with_no_camera_in_plain_words() {
        let (folder, file) = folder_with_clip("adjust-no-camera");
        let home = scratch("adjust-no-camera-home");
        let mut choice = StyleChoice::defaults("gaming");
        choice.set("music", "none");
        let studio = |choice: &StyleChoice| Restyle {
            studio: Some(choice.clone()),
            ..Default::default()
        };
        // A stream whose camera was looked for and is not there.
        let none = crate::gaming::camera::StreamCamera {
            camera: crate::gaming::visual::Camera {
                x: 0.0,
                y: 0.0,
                width: 0.2,
                height: 0.2,
            },
            votes: 0,
            probes: 3,
            none: true,
            cutout: false,
            face: None,
            round: false,
        };
        crate::gaming::camera::save(&folder, &none).unwrap();
        let before = clips::load(&file).unwrap();
        for frame in ["split", "flip", "pip"] {
            choice.set("frame", frame);
            let problem =
                Problem::of(&restyle(&folder, &home, &studio(&choice), "gaming").unwrap_err());
            assert!(
                problem.message.contains("no streamer camera"),
                "{frame}: {}",
                problem.message
            );
            assert!(problem.fix.unwrap().contains("Game only"));
        }
        assert_eq!(
            clips::load(&file).unwrap(),
            before,
            "a clip is not touched when the look is refused"
        );
        // The frames that need no camera are fine.
        for frame in ["solo", "centered", "wide"] {
            choice.set("frame", frame);
            restyle(&folder, &home, &studio(&choice), "gaming").unwrap();
        }
    }

    #[test]
    fn a_studio_look_is_put_on_every_clip_or_the_one_asked_for_and_refused_whole_when_it_cannot_be_made(
    ) {
        let (folder, file) = folder_with_clip("adjust-studio");
        let other = folder.join(clips::CLIPS_FOLDER).join("2-other.json");
        std::fs::copy(&file, &other).unwrap();
        let home = scratch("adjust-studio-home");
        let mut choice = StyleChoice::default();
        // No music, so that nothing depends on the songs of the machine the test runs on.
        choice.set("music", "none");
        let studio = |choice: &StyleChoice, clip: Option<&str>| Restyle {
            studio: Some(choice.clone()),
            clip: clip.map(str::to_string),
            ..Default::default()
        };
        let before = clips::load(&file).unwrap();
        // One clip.
        let layout = restyle(&folder, &home, &studio(&choice, Some("2-other")), "podcast").unwrap();
        assert_eq!(
            layout.as_deref(),
            Some("band_on_black"),
            "the layout is planned by the next run"
        );
        assert!(clips::load(&other).unwrap().recipe.is_some());
        assert_eq!(
            clips::load(&file).unwrap(),
            before,
            "the other clip is not touched"
        );
        // All of them, with another look: the first clip gets it, the second changes to it.
        choice.set("look", "bw");
        choice.set("frame", "solo");
        let layout = restyle(&folder, &home, &studio(&choice, None), "podcast").unwrap();
        assert_eq!(layout.as_deref(), Some("speaker_focus"));
        for path in [&file, &other] {
            let clip = clips::load(path).unwrap();
            assert_eq!(clip.recipe.as_ref().unwrap().name, "studio");
            assert!(clip
                .effects
                .iter()
                .any(|effect| effect.text("name") == Some("bw")));
        }
        // Refused: not built yet, not for the kind of video, a layout beside it, a clip that is not there. Nothing is written.
        let written = (clips::load(&file).unwrap(), clips::load(&other).unwrap());
        // Whichever option of the list is still to be built (the list moves as options are switched on; with none left, there is nothing to refuse).
        let waiting = studio::catalog()
            .groups()
            .flat_map(|group| group.options.iter().map(move |option| (group, option)))
            .find(|(_, option)| {
                !option.is_ready() && option.applies.iter().any(|kind| kind == "podcast")
            });
        if let Some((group, option)) = waiting {
            let mut waiting = choice.clone();
            waiting.set(&group.id, &option.id);
            let problem = Problem::of(
                &restyle(&folder, &home, &studio(&waiting, None), "podcast").unwrap_err(),
            );
            assert!(
                problem.message.starts_with("Not ready yet: "),
                "{}",
                problem.message
            );
        }
        assert!(restyle(&folder, &home, &studio(&choice, None), "gaming").is_err());
        let with_layout = Restyle {
            layout: Some("speaker_focus".into()),
            ..studio(&choice, None)
        };
        assert!(restyle(&folder, &home, &with_layout, "podcast").is_err());
        assert!(restyle(
            &folder,
            &home,
            &studio(&choice, Some("3-nobody")),
            "podcast"
        )
        .is_err());
        assert_eq!(
            written,
            (clips::load(&file).unwrap(), clips::load(&other).unwrap())
        );
    }

    #[test]
    fn clips_that_are_replaced_go_with_everything_made_for_them_but_never_the_exported_videos() {
        let (folder, old) = folder_with_clip("adjust-drop");
        let kept = folder.join(clips::CLIPS_FOLDER).join("2-kept.json");
        std::fs::copy(&old, &kept).unwrap();
        let export_folder = scratch("adjust-drop-export");
        let finished = export_folder.join("Old clip.mp4");
        std::fs::write(&finished, "the person's video").unwrap();
        let preview = folder.join("previews/Old clip (preview).mp4");
        let write = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(preview.clone(), "preview");
        write(
            folder.join("exports/1-kai.preview.json"),
            &json!({"fingerprint": "f", "file": preview}).to_string(),
        );
        write(
            folder.join("exports/1-kai.final.json"),
            &json!({"fingerprint": "f", "file": finished}).to_string(),
        );
        write(folder.join("exports/2-kept.final.json"), "{}");
        write(folder.join("captions/1-kai/0001.png"), "x");
        write(folder.join("captions/.clips/1-kai.json"), "{}");
        write(folder.join("captions/2-kept/0001.png"), "x");
        write(folder.join("posters/1-kai.jpg"), "x");
        write(folder.join("layout-scans/1-kai.json"), "{}");
        write(folder.join("layout-scans/1-kai.facecam.json"), "{}");
        write(folder.join("layout-scans/2-kept.json"), "{}");

        assert_eq!(
            drop_clips_except(&folder, &["2-kept".to_string()]),
            vec!["1-kai".to_string()]
        );
        for gone in [
            "clips/1-kai.json",
            "previews/Old clip (preview).mp4",
            "exports/1-kai.preview.json",
            "exports/1-kai.final.json",
            "captions/1-kai",
            "captions/.clips/1-kai.json",
            "posters/1-kai.jpg",
            "layout-scans/1-kai.json",
            "layout-scans/1-kai.facecam.json",
        ] {
            assert!(!folder.join(gone).exists(), "{gone} should be gone");
        }
        for stays in [
            "clips/2-kept.json",
            "exports/2-kept.final.json",
            "captions/2-kept/0001.png",
            "layout-scans/2-kept.json",
        ] {
            assert!(folder.join(stays).exists(), "{stays} should stay");
        }
        assert_eq!(
            std::fs::read_to_string(&finished).unwrap(),
            "the person's video",
            "a finished video in the export folder is never touched"
        );
        // Nothing to drop the second time; and asking to keep none drops the rest.
        assert!(drop_clips_except(&folder, &["2-kept".to_string()]).is_empty());
        assert_eq!(drop_clips_except(&folder, &[]), vec!["2-kept".to_string()]);
        assert!(drop_clips_except(&scratch("adjust-drop-nothing"), &[]).is_empty());
    }

    #[test]
    fn clips_started_and_not_finished_are_finished_before_any_new_pick_is_taken() {
        let (folder, first) = folder_with_clip("adjust-more-unfinished");
        let second = folder.join(clips::CLIPS_FOLDER).join("2-started.json");
        std::fs::copy(&first, &second).unwrap();
        let third = folder.join(clips::CLIPS_FOLDER).join("3-started.json");
        std::fs::copy(&first, &third).unwrap();
        let home = scratch("adjust-more-home");
        let shown = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<HashSet<_>>();
        // Only clip 1 is shown: the other two are the ones started. The video has no transcript or picks here, so taking a new
        // pick would fail: it is the started clips that are finished, and no clip is added.
        assert_eq!(
            more(&home, &folder, &shown(&["1-kai"]), Cleanup::default()).unwrap(),
            ["2-started", "3-started"]
        );
        assert_eq!(clip_files(&folder).unwrap().len(), 3, "no clip was added");
        assert_eq!(
            more_available(&folder, 1),
            0,
            "no picks to count without a transcript"
        );
        // Once they are shown nothing is left started, so the next one takes new picks (and needs the video).
        assert!(more(
            &home,
            &folder,
            &shown(&["1-kai", "2-started", "3-started"]),
            Cleanup::default()
        )
        .is_err());
    }

    #[test]
    fn a_new_style_is_written_into_every_clip_and_automatic_forgets_the_layout() {
        let (folder, file) = folder_with_clip("adjust-restyle");
        let home = scratch("adjust-home");
        let named = restyle(
            &folder,
            &home,
            &Restyle {
                style: Some("glow".into()),
                layout: Some("band_on_black".into()),
                ..Default::default()
            },
            "podcast",
        );
        // The caption library may not be installed where the tests run; the checks that do not need it still hold.
        if let Ok(layout) = named {
            assert_eq!(layout.as_deref(), Some("band_on_black"));
            assert_eq!(clips::load(&file).unwrap().captions.style, "glow");
            assert_eq!(
                clips::load(&file).unwrap().parts[0].layout,
                "speaker_focus",
                "a named layout is planned by the next run, not written here"
            );
        }
        assert_eq!(
            restyle(
                &folder,
                &home,
                &Restyle {
                    layout: Some(AUTO.into()),
                    ..Default::default()
                },
                "podcast"
            )
            .unwrap(),
            None
        );
        assert_eq!(clips::load(&file).unwrap().parts[0].layout, "auto");
        let problem = Problem::of(
            &restyle(
                &folder,
                &home,
                &Restyle {
                    layout: Some("nope".into()),
                    ..Default::default()
                },
                "podcast",
            )
            .unwrap_err(),
        );
        assert_eq!(problem.code, Code::BadInput);
        let problem = Problem::of(
            &restyle(
                &folder,
                &home,
                &Restyle {
                    style: Some("nope".into()),
                    ..Default::default()
                },
                "podcast",
            )
            .unwrap_err(),
        );
        assert_eq!(problem.code, Code::BadInput);
    }

    /// A video's work folder with two clips and no music, and the two clip files.
    fn folder_with_two_clips(label: &str) -> (PathBuf, [PathBuf; 2]) {
        let (folder, file) = folder_with_clip(label);
        let other = folder.join(clips::CLIPS_FOLDER).join("2-other.json");
        let mut second = clips::load(&file).unwrap();
        second.id = "2-other".into();
        clips::save(&other, &second).unwrap();
        (folder, [file, other])
    }

    /// The change the Music switch asks for.
    fn music_switch(on: bool) -> Restyle {
        Restyle {
            music: Some(on),
            ..Default::default()
        }
    }

    #[cfg(feature = "private-music")]
    #[test]
    fn music_on_gives_each_clip_with_none_a_song_of_the_folder_and_music_off_takes_them_off_and_the_same_again_changes_nothing(
    ) {
        let (folder, files) = folder_with_two_clips("adjust-music");
        let home = scratch("adjust-music-home");
        crate::music::testing::own_songs(
            &home,
            "adjust-music-songs",
            &[
                ("one", "One", Some("Ann"), "funny"),
                ("two", "Two", Some("Bo"), "funny"),
            ],
        );
        let beds = || files.clone().map(|file| clips::load(&file).unwrap().music);
        let written = || {
            files
                .clone()
                .map(|file| std::fs::read_to_string(file).unwrap())
        };
        // Off for clips that have no song: nothing is written.
        let bare = written();
        restyle(&folder, &home, &music_switch(false), "podcast").unwrap();
        assert_eq!(written(), bare);
        // On for one clip: it gets a song for its mood, at the mood's level; the other is not touched.
        let one = Restyle {
            clip: Some("2-other".into()),
            ..music_switch(true)
        };
        assert_eq!(
            restyle(&folder, &home, &one, "podcast").unwrap(),
            None,
            "the layouts stay as they are"
        );
        let [first, second] = beds();
        let second = second.unwrap();
        assert_eq!(
            (first, second.mood, second.level),
            (None, Some(music::Mood::Funny), music::Mood::Funny.level())
        );
        // On for all: the clip that has a song keeps it, the other gets the song the video has not used yet.
        restyle(&folder, &home, &music_switch(true), "podcast").unwrap();
        let [first, kept] = beds();
        assert_eq!(kept.as_ref(), Some(&second));
        assert_ne!(first.unwrap().track, second.track);
        // On again: every clip has a song, so nothing is written.
        let with_songs = written();
        restyle(&folder, &home, &music_switch(true), "podcast").unwrap();
        assert_eq!(written(), with_songs);
        // Off: no clip has a song, as an edit that can be undone; off again writes nothing.
        restyle(&folder, &home, &music_switch(false), "podcast").unwrap();
        assert_eq!(beds(), [None, None]);
        let mut undone = clips::load(&files[1]).unwrap();
        undone.undo().unwrap();
        assert_eq!(undone.music, Some(second));
        let without = written();
        restyle(&folder, &home, &music_switch(false), "podcast").unwrap();
        assert_eq!(written(), without);
    }

    #[test]
    fn music_on_with_no_song_to_choose_from_is_refused_before_anything_changes() {
        let (folder, files) = folder_with_two_clips("adjust-music-none");
        // No music folder is set in this home.
        let home = scratch("adjust-music-none-home");
        // The first clip has a song from before, the second has none and would need one.
        let mut first = clips::load(&files[0]).unwrap();
        first.set_music(Music::new("old-song")).unwrap();
        clips::save(&files[0], &first).unwrap();
        let written = || {
            files
                .clone()
                .map(|file| std::fs::read_to_string(file).unwrap())
        };
        let before = written();
        let with_swears = Restyle {
            swears: Some(SwearMode::StarBleep),
            ..music_switch(true)
        };
        let problem = Problem::of(&restyle(&folder, &home, &with_swears, "podcast").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert_eq!(
            problem.message,
            "There is no song to choose from: no music folder is set, or it has no songs."
        );
        assert_eq!(written(), before, "the swear words are not changed either");
        // The clip that has its song already asks for none: on for it alone is done, and changes nothing.
        let one = Restyle {
            clip: Some("1-kai".into()),
            ..music_switch(true)
        };
        restyle(&folder, &home, &one, "podcast").unwrap();
        assert_eq!(written(), before);
        // Off needs no song.
        restyle(&folder, &home, &music_switch(false), "podcast").unwrap();
        assert!(clips::load(&files[0]).unwrap().music.is_none());
    }

    #[cfg(feature = "private-music")]
    #[test]
    fn a_song_given_back_is_as_the_clips_look_had_it_and_a_look_and_the_music_switch_together_are_refused(
    ) {
        // A look is put on with the songs of the home in use.
        crate::process::with_home("adjust-music-look", || {
            let home = crate::paths::home();
            crate::music::testing::own_songs(
                &home,
                "adjust-music-look-songs",
                &[("one", "One", Some("Ann"), "funny")],
            );
            let (folder, file) = folder_with_clip("adjust-music-look-video");
            let mut choice = StyleChoice::default();
            choice.set("music", "rise");
            let look = Restyle {
                studio: Some(choice),
                ..Default::default()
            };
            restyle(&folder, &home, &look, "podcast").unwrap();
            let styled = clips::load(&file).unwrap();
            let bed = styled.music.clone().unwrap();
            assert!(bed.rise.is_some(), "the look's song rises at the end");
            // Off takes the song off and leaves the rest of the look; on gives the song back as the look had it.
            restyle(&folder, &home, &music_switch(false), "podcast").unwrap();
            let off = clips::load(&file).unwrap();
            assert!(off.music.is_none());
            assert_eq!(
                (&off.recipe, &off.effects, &off.captions),
                (&styled.recipe, &styled.effects, &styled.captions)
            );
            restyle(&folder, &home, &music_switch(true), "podcast").unwrap();
            assert_eq!(clips::load(&file).unwrap().music, Some(bed));
            // Both in one change: the look says the music itself, so it is refused and nothing is written.
            let before = std::fs::read_to_string(&file).unwrap();
            let both = Restyle {
                music: Some(false),
                ..look
            };
            let problem = Problem::of(&restyle(&folder, &home, &both, "podcast").unwrap_err());
            assert_eq!(
                problem.message,
                "A look from Style Studio already says whether the clips have music."
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        });
    }

    /// The change the Hook switch asks for.
    fn hook_switch(on: bool) -> Restyle {
        Restyle {
            hook: Some(on),
            ..Default::default()
        }
    }

    #[test]
    fn the_hook_switch_puts_best_moment_first_on_every_clip_or_takes_it_off_every_clip_and_undo_takes_it_back(
    ) {
        let (folder, files) = folder_with_two_clips("adjust-hook");
        let home = scratch("adjust-hook-home");
        let hooks = || {
            files.clone().map(|file| {
                clips::load(&file)
                    .unwrap()
                    .recipe
                    .is_some_and(|recipe| recipe.best_first)
            })
        };
        assert_eq!(hooks(), [false, false]);
        // On for every clip, without asking the model: the moment each clip has stays, and a clip with none gets the one the rules choose.
        let mut first = clips::load(&files[0]).unwrap();
        let moment = first.best_moment;
        first.best_moment = None;
        clips::save(&files[0], &first).unwrap();
        restyle(&folder, &home, &hook_switch(true), "gaming").unwrap();
        assert_eq!(hooks(), [true, true]);
        let (one, two) = (
            clips::load(&files[0]).unwrap(),
            clips::load(&files[1]).unwrap(),
        );
        assert_eq!(
            one.best_moment.map(|moment| moment.by),
            Some(clips::MomentBy::Rules)
        );
        assert_eq!(two.best_moment, moment);
        // The same again changes nothing: no new step.
        let steps = || {
            files
                .clone()
                .map(|file| clips::load(&file).unwrap().steps.len())
        };
        let after_on = steps();
        restyle(&folder, &home, &hook_switch(true), "gaming").unwrap();
        assert_eq!(steps(), after_on);
        // Off for every clip, with the moments kept so that on again is the same.
        restyle(&folder, &home, &hook_switch(false), "gaming").unwrap();
        assert_eq!(hooks(), [false, false]);
        assert_eq!(clips::load(&files[1]).unwrap().best_moment, moment);
        assert!(clips::load(&files[1]).unwrap().lead().is_none());
        let after_off = steps();
        restyle(&folder, &home, &hook_switch(false), "gaming").unwrap();
        assert_eq!(steps(), after_off);
        // Undo takes the last change back.
        let mut undone = clips::load(&files[1]).unwrap();
        assert!(undone.undo().unwrap().is_some());
        assert!(undone.recipe.is_some_and(|recipe| recipe.best_first));
        // Only the clip asked for, when one is.
        let one_clip = Restyle {
            clip: files[0]
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned()),
            ..hook_switch(true)
        };
        restyle(&folder, &home, &one_clip, "gaming").unwrap();
        assert_eq!(hooks(), [true, false]);
        // A look from Style Studio already says how the clips start, so both together are refused and nothing is written.
        let before = std::fs::read_to_string(&files[1]).unwrap();
        let both = Restyle {
            studio: Some(StyleChoice::defaults("gaming")),
            ..hook_switch(false)
        };
        let problem = Problem::of(&restyle(&folder, &home, &both, "gaming").unwrap_err());
        assert_eq!(
            problem.message,
            "A look from Style Studio already says how the clips start."
        );
        assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), before);
    }

    #[test]
    fn the_blur_switch_turns_the_blur_of_the_18_plus_parts_off_and_on_for_every_clip_that_has_some_and_touches_no_other(
    ) {
        let (folder, files) = folder_with_two_clips("adjust-blur");
        let home = scratch("adjust-blur-home");
        // Only the first clip has 18+ parts.
        let mut first = clips::load(&files[0]).unwrap();
        first.mature = vec![clips::Mature {
            start: 10.0,
            end: 11.0,
            kind: "nudity".into(),
            reason: "bare".into(),
        }];
        clips::save(&files[0], &first).unwrap();
        let blurs = || {
            files
                .clone()
                .map(|file| clips::load(&file).unwrap().blurs_mature())
        };
        let written = |file: &PathBuf| std::fs::read_to_string(file).unwrap();
        assert_eq!(blurs(), [true, false]);
        let other = written(&files[1]);
        let switch = |on: bool| Restyle {
            blur_mature: Some(on),
            ..Default::default()
        };
        restyle(&folder, &home, &switch(false), "gaming").unwrap();
        assert_eq!(blurs(), [false, false]);
        assert_eq!(clips::load(&files[0]).unwrap().blur_mature, Some(false));
        // The clip with none is not written at all; the same again changes nothing.
        assert_eq!(written(&files[1]), other);
        let off = written(&files[0]);
        restyle(&folder, &home, &switch(false), "gaming").unwrap();
        assert_eq!(written(&files[0]), off);
        restyle(&folder, &home, &switch(true), "gaming").unwrap();
        assert_eq!(blurs(), [true, false]);
        assert_eq!(written(&files[1]), other);
        // Off is one step, and undo takes it back.
        restyle(&folder, &home, &switch(false), "gaming").unwrap();
        let mut undone = clips::load(&files[0]).unwrap();
        assert!(undone.undo().unwrap().is_some());
        assert!(undone.blurs_mature());
        // A look from Style Studio does not say whether the 18+ parts are blurred, so both can be given together and the look leaves the blur as it is.
        let both = Restyle {
            studio: Some(StyleChoice::defaults("gaming")),
            blur_mature: Some(true),
            ..Default::default()
        };
        restyle(&folder, &home, &both, "gaming").unwrap();
        assert!(clips::load(&files[0]).unwrap().blurs_mature());
        let studio_only = Restyle {
            studio: Some(StyleChoice::defaults("gaming")),
            ..Default::default()
        };
        restyle(&folder, &home, &switch(false), "gaming").unwrap();
        restyle(&folder, &home, &studio_only, "gaming").unwrap();
        assert_eq!(clips::load(&files[0]).unwrap().blur_mature, Some(false));
        assert!(!clips::load(&files[0]).unwrap().mature.is_empty());
    }

    #[test]
    fn the_swear_choice_is_written_into_every_clip_and_read_back_from_them() {
        let (folder, file) = folder_with_clip("adjust-swears");
        let other = folder.join(clips::CLIPS_FOLDER).join("2-other.json");
        let mut second = clips::load(&file).unwrap();
        second.id = "2-other".into();
        clips::save(&other, &second).unwrap();
        let home = scratch("adjust-swears-home");
        assert_eq!(swears_of(&folder).unwrap(), SwearMode::Show);
        restyle(
            &folder,
            &home,
            &Restyle {
                swears: Some(SwearMode::StarBleep),
                ..Default::default()
            },
            "podcast",
        )
        .unwrap();
        assert_eq!(
            [&file, &other].map(|file| clips::load(file).unwrap().captions.swears),
            [SwearMode::StarBleep; 2]
        );
        assert_eq!(swears_of(&folder).unwrap(), SwearMode::StarBleep);
        // Going back loses nothing: the words are as they were said.
        restyle(
            &folder,
            &home,
            &Restyle {
                swears: Some(SwearMode::Show),
                ..Default::default()
            },
            "podcast",
        )
        .unwrap();
        assert_eq!(clips::load(&file).unwrap().words, made().words);
        assert_eq!(swears_of(&folder).unwrap(), SwearMode::Show);
    }

    #[test]
    fn a_camera_box_is_kept_in_the_clips_and_a_box_outside_the_picture_is_refused() {
        let (folder, file) = folder_with_clip("adjust-camera");
        assert_eq!(camera_of(&folder).unwrap(), None);
        let rect = Rect {
            x: 10,
            y: 20,
            width: 300,
            height: 200,
        };
        assert_eq!(set_camera(&folder, Some(rect)).unwrap(), None);
        assert_eq!(camera_choice(&folder), Some(CameraChoice::Box));
        assert_eq!(camera_of(&folder).unwrap(), Some((rect, true)));
        assert_eq!(clips::load(&file).unwrap().parts[0].layout, "auto");
        let outside = Rect {
            x: 0,
            y: 0,
            width: 99_999,
            height: 10,
        };
        assert_eq!(
            Problem::of(&set_camera(&folder, Some(outside)).unwrap_err()).code,
            Code::BadInput
        );
        assert_eq!(
            set_camera(&folder, None).unwrap(),
            Some("full_frame_on_blur")
        );
        assert_eq!(camera_choice(&folder), Some(CameraChoice::Blur));
    }

    #[test]
    fn the_layout_menu_starts_with_automatic() {
        let choices = layout_choices();
        assert_eq!(
            (choices[0].id.as_str(), choices[0].label.as_str()),
            ("auto", "Automatic")
        );
        assert!(choices
            .iter()
            .any(|choice| choice.id == "facecam_above_gameplay"
                && choice.label == "Facecam above gameplay"));
    }

    #[test]
    fn the_layout_menu_leaves_out_the_frames_of_a_gaming_video() {
        let choices = layout_choices();
        for name in crate::layouts::slot::GAMING_FRAMES {
            assert!(
                !choices.iter().any(|choice| choice.id == name),
                "{name} is in the plain menu of layouts"
            );
        }
    }
}
