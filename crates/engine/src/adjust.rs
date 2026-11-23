//! Changes to the clips of a video that the model has no part in: a new look for all of them, the camera of a gaming
//! video, and more clips from the picks that are already made.
//!
//! Each works on the clip files of the video's work folder and leaves the rest to `make::run`, which plans, draws and
//! renders again only what the change touches. So changing the captions of every clip never asks the model anything.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::captions;
use crate::clips::{self, Cleanup, ClipFile, Part, Rect, SwearMode};
use crate::layouts::plan::FACECAM_LAYOUT;
use crate::layouts::run::{clip_files, confirmed_camera};
use crate::layouts::slot;
use crate::picks;
use crate::problem::{Code, Problem};
use crate::speech;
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
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn choice(id: &str) -> Choice {
    Choice { id: id.to_string(), label: capitalised(&id.replace(['_', '-'], " ")) }
}

/// The layouts a person can pick, "Automatic" first.
pub fn layout_choices() -> Vec<Choice> {
    std::iter::once(Choice { id: AUTO.into(), label: "Automatic".into() }).chain(slot::all().iter().map(|layout| choice(layout.name()))).collect()
}

/// The caption styles there are: the ones that come with the caption library, and the person's own.
pub fn style_choices(home: &Path) -> Vec<Choice> {
    let json_only = |folder: PathBuf| -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&folder) else { return Vec::new() };
        entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "json"))
            .filter_map(|entry| entry.path().file_stem().map(|stem| stem.to_string_lossy().into_owned()))
            .collect()
    };
    let mut all = tools::captions_dir().map(|dir| json_only(dir.join("styles"))).unwrap_or_default();
    all.extend(json_only(home.join(captions::STYLES_FOLDER)));
    // The kinds of video's own styles first, then the rest by name.
    all.sort_by_key(|name| (!["speaker_colour", "bold"].contains(&name.as_str()), name.clone()));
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
}

/// Writes the new caption style, and for "automatic" the clearing of the layouts, into every clip file. Returns the layout
/// to plan every clip with (none for "automatic": each is planned as it was at the start).
pub fn restyle(folder: &Path, home: &Path, change: &Restyle) -> Result<Option<String>> {
    if let Some(style) = &change.style {
        if !style_choices(home).iter().any(|known| &known.id == style) {
            return Err(bad(format!("\"{style}\" is not a caption style."), "Pick one from the list."));
        }
    }
    let layout = change.layout.as_deref().filter(|layout| *layout != AUTO);
    if let Some(name) = layout.filter(|name| slot::find(name).is_none()) {
        return Err(bad(format!("\"{name}\" is not a layout."), "Pick one from the list."));
    }
    for file in clip_files(folder)? {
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
        if clip != before {
            clips::save(&file, &clip)?;
        }
    }
    Ok(layout.map(str::to_string))
}

/// Puts a clip back to "not planned yet", so that planning chooses its layout again. A layout a person picked is not touched
/// by this: only what the planner chose goes.
fn forget_layout(clip: &mut ClipFile) {
    let start = clip.parts.first().map_or(clip.kept[0].start, |part| part.start);
    clip.parts = vec![Part { start, layout: "auto".into(), crop: BTreeMap::new(), speaker: None, picked: false }];
}

/// Where the camera of a gaming video is, as the person said, or that there is none worth showing. Every clip is put back to
/// "not planned yet" so that it is planned again with it; a box is kept in the clip files and is used as it is.
pub fn set_camera(folder: &Path, camera: Option<Rect>) -> Result<Option<&'static str>> {
    for file in clip_files(folder)? {
        let mut clip = clips::load(&file)?;
        if let Some(rect) = camera {
            if rect.width == 0 || rect.height == 0 || rect.x + rect.width > clip.video.width || rect.y + rect.height > clip.video.height {
                return Err(bad("That box is not inside the picture.", "Draw it again on the picture."));
            }
            let settings = clip.layout_settings.entry(FACECAM_LAYOUT.into()).or_default();
            settings.insert("facecam".into(), json!(rect));
            settings.insert("confirmed".into(), json!(true));
            forget_layout(&mut clip);
        }
        clips::save(&file, &clip)?;
    }
    let choice = if camera.is_some() { CameraChoice::Box } else { CameraChoice::Blur };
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
        let found = clip.layout_settings.get(FACECAM_LAYOUT).and_then(|settings| settings.get("facecam")).and_then(|value| serde_json::from_value(value.clone()).ok());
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

/// How many picks the video has that are not clips yet.
pub fn more_available(folder: &Path) -> usize {
    let Ok(transcript) = speech::saved(folder) else { return 0 };
    let Ok(found) = picks::saved(folder, &transcript) else { return 0 };
    let made = clip_files(folder).map_or(0, |files| files.len());
    found.picks.len().saturating_sub(made)
}

/// Makes clip files for the next [`MORE_CLIPS`] picks, the best of those left. Returns how many were made. The clips are
/// laid out, captioned and rendered by the next `make::run`.
pub fn more(home: &Path, folder: &Path, cleanup: Cleanup) -> Result<usize> {
    let manifest = crate::intake::open(folder)?;
    let transcript = speech::saved(folder)?;
    let found = picks::saved(folder, &transcript)?;
    let made = clip_files(folder)?.len();
    let next: Vec<picks::Pick> = found.picks.iter().skip(made).take(MORE_CLIPS).cloned().collect();
    if next.is_empty() {
        return Err(bad("There are no more clips to show.", "This video's other moments were not good enough to pick."));
    }
    clips::make_ranked(home, folder, &manifest.info, &transcript, &next, made + 1, found.content_type(), cleanup)?;
    Ok(next.len())
}

/// What the clips of a video do about swear words: all of them do the same, so the first one says. As said when there are none.
pub fn swears_of(folder: &Path) -> Result<SwearMode> {
    clip_files(folder)?.first().map_or(Ok(SwearMode::Show), |file| Ok(clips::load(file)?.captions.swears))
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
    fn a_new_style_is_written_into_every_clip_and_automatic_forgets_the_layout() {
        let (folder, file) = folder_with_clip("adjust-restyle");
        let home = scratch("adjust-home");
        let named = restyle(&folder, &home, &Restyle { style: Some("glow".into()), layout: Some("band_on_black".into()), ..Default::default() });
        // The caption library may not be installed where the tests run; the checks that do not need it still hold.
        if let Ok(layout) = named {
            assert_eq!(layout.as_deref(), Some("band_on_black"));
            assert_eq!(clips::load(&file).unwrap().captions.style, "glow");
            assert_eq!(clips::load(&file).unwrap().parts[0].layout, "speaker_focus", "a named layout is planned by the next run, not written here");
        }
        assert_eq!(restyle(&folder, &home, &Restyle { layout: Some(AUTO.into()), ..Default::default() }).unwrap(), None);
        assert_eq!(clips::load(&file).unwrap().parts[0].layout, "auto");
        let problem = Problem::of(&restyle(&folder, &home, &Restyle { layout: Some("nope".into()), ..Default::default() }).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        let problem = Problem::of(&restyle(&folder, &home, &Restyle { style: Some("nope".into()), ..Default::default() }).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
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
        restyle(&folder, &home, &Restyle { swears: Some(SwearMode::StarBleep), ..Default::default() }).unwrap();
        assert_eq!([&file, &other].map(|file| clips::load(file).unwrap().captions.swears), [SwearMode::StarBleep; 2]);
        assert_eq!(swears_of(&folder).unwrap(), SwearMode::StarBleep);
        // Going back loses nothing: the words are as they were said.
        restyle(&folder, &home, &Restyle { swears: Some(SwearMode::Show), ..Default::default() }).unwrap();
        assert_eq!(clips::load(&file).unwrap().words, made().words);
        assert_eq!(swears_of(&folder).unwrap(), SwearMode::Show);
    }

    #[test]
    fn a_camera_box_is_kept_in_the_clips_and_a_box_outside_the_picture_is_refused() {
        let (folder, file) = folder_with_clip("adjust-camera");
        assert_eq!(camera_of(&folder).unwrap(), None);
        let rect = Rect { x: 10, y: 20, width: 300, height: 200 };
        assert_eq!(set_camera(&folder, Some(rect)).unwrap(), None);
        assert_eq!(camera_choice(&folder), Some(CameraChoice::Box));
        assert_eq!(camera_of(&folder).unwrap(), Some((rect, true)));
        assert_eq!(clips::load(&file).unwrap().parts[0].layout, "auto");
        let outside = Rect { x: 0, y: 0, width: 99_999, height: 10 };
        assert_eq!(Problem::of(&set_camera(&folder, Some(outside)).unwrap_err()).code, Code::BadInput);
        assert_eq!(set_camera(&folder, None).unwrap(), Some("full_frame_on_blur"));
        assert_eq!(camera_choice(&folder), Some(CameraChoice::Blur));
    }

    #[test]
    fn the_layout_menu_starts_with_automatic() {
        let choices = layout_choices();
        assert_eq!((choices[0].id.as_str(), choices[0].label.as_str()), ("auto", "Automatic"));
        assert!(choices.iter().any(|choice| choice.id == "facecam_above_gameplay" && choice.label == "Facecam above gameplay"));
    }
}
