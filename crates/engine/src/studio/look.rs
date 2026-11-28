//! What the studio screen draws its live preview from: a clip as it is saved, where its picture is, and how each layout of the list would
//! place that clip. The screen draws the clip's own picture, words and title itself, so that changing an option shows at once; this is
//! only the part it cannot know, the rectangles. They come from the planner that makes the finished clip (`layouts::run::replan`, which
//! reads the clip's saved scan, and makes it first when there is none or it is out of date: the same scan the clip's own planning keeps), so that
//! there is no second layout rule in the window. The clip file is not written.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::catalog::catalog;
use super::choice::resolve;
use super::copy;
use crate::clips::{self, ClipFile, Framing, Pad, Part, Recipe, Shape, Zoom};
use crate::export::batch::reach;
use crate::export::Size;
use crate::intake::{self, Manifest};
use crate::layouts::run::{one_clip, Job, Replanner, CAMERA_LAYOUTS};
use crate::layouts::scan::part_for;
use crate::paths;
use crate::problem::Problem;

/// The picture the preview is drawn from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Picture {
    /// The video file, in the video's work folder.
    pub file: PathBuf,
    /// The moment of the whole video that plays at this file's time zero: a clip's times are seconds of the whole video.
    pub source_start: f64,
    /// Whether the window can play `file` as it is. When not (AV1, a file outside the videos folder...), `preview_copy_for_video` makes a small
    /// copy it can play.
    pub playable: bool,
}

/// How one layout places the clip: what the finished clip file would hold after the clip is made again with it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Planned {
    pub parts: Vec<Part>,
    pub zooms: Vec<Zoom>,
    pub layout_settings: BTreeMap<String, BTreeMap<String, Value>>,
}

/// Where the picture of a clip is and whether the window can play it, without the planning: what `look` says of its picture, a moment sooner, so that the window can
/// start the small copy at once for a picture it cannot play.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PictureFound {
    /// None when the video was cleared to free up space: the window then says so.
    pub picture: Option<Picture>,
    /// Why there is no picture, in words for the person.
    pub picture_missing: Option<String>,
}

/// A clip, ready to be drawn in the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Look {
    /// The clip file as it is saved now: the words, the title, what it looks like.
    pub clip: ClipFile,
    /// Where the picture is (`picture` and `picture_missing` in the JSON).
    #[serde(flatten)]
    pub found: PictureFound,
    /// Every layout the list can use for this kind of video, planned for this clip, by layout name.
    pub plans: BTreeMap<String, Planned>,
    /// The layouts that could not be planned for this clip, with the reason in words for the person.
    pub unplanned: BTreeMap<String, String>,
    /// The same plans for each shape and padding of the frame the person can pick, by `"{size}|{pad}"` (`9:16`, `1:1` or `4:5`, and `none`, `padded` or
    /// `rounded`), except the usual `9:16|none` that `plans` holds. They hold only what the window draws the frame from: each part's start, layout, faces,
    /// speaker and crops, the zooms, and each layout's placements, zones, corners and rings (`layout_settings`). All of them plan the captions under the picture;
    /// `"{size}|{pad}|whole"` has the solo frame's plan (`speaker_focus`) for captions that are off or over the picture, when the picture fills the frame.
    pub shaped: BTreeMap<String, BTreeMap<String, Planned>>,
    /// For a gaming clip: its title as the title box draws it, the words and the sticker of the emoji at the end (the hook the model wrote has the emoji as a character, which the box's
    /// font cannot draw). The clip's own recipe has them when it was made as a gaming clip; a style put on it in the studio makes them the same way.
    pub gaming_title: Option<GamingTitle>,
}

/// The words of a gaming clip's title box and the sticker at its end (`Title::Bar`'s `text` and `emoji`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GamingTitle {
    pub text: Option<String>,
    pub emoji: Option<String>,
}

/// The key a frame that shows several people has in `plans` and `shaped`: the plan of the clip with that frame, which is made of `two_up`,
/// `picture_in_picture` or `three_up` where the shot has the people and of the usual frame everywhere else.
pub fn frame_key(frame: Framing) -> Option<String> {
    frame.shows_several().then(|| format!("frame:{}", frame.name()))
}

/// What a plan key plans: the layout the clip is otherwise shown in, and the frame that is wanted of it.
fn plan_of_key(key: &str) -> (&str, Option<Framing>) {
    match key.strip_prefix("frame:").and_then(Framing::from_name).filter(|frame| frame.shows_several()) {
        Some(frame) => (USUAL, Some(frame)),
        None => (key, None),
    }
}

/// The frame a clip that has no frame of its own is otherwise shown in.
const USUAL: &str = "band_on_black";

/// The layout whose picture fills the frame when the captions are off or over the picture (`Recipe::captions_on_picture`): the solo frame of a podcast, the game's
/// own picture of a gaming video.
pub(super) fn whole_frame_layout(kind: &str) -> &'static str {
    if kind == "gaming" { "game_only" } else { "speaker_focus" }
}

/// Whether the layout is not made for `shape` (`Layout::shapes`): it is planned on the shapes it is made for and nowhere else.
fn layout_for_no_other_shape(layout: &str, shape: Shape) -> bool {
    crate::layouts::slot::find(layout).is_some_and(|found| !found.shapes().contains(&shape))
}

/// The plans the list's ready options of a kind of video lead to: the layouts they name (with and without a blurred background, and the card
/// layouts of the templates), and `frame:split`, `frame:pip` and `frame:trio` for the frames that show several people.
pub(super) fn layouts_of(kind: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: String| {
        if !names.contains(&name) {
            names.push(name);
        }
    };
    for group in catalog().groups() {
        for option in group.options.iter().filter(|option| {
            option.is_ready() && option.applies.iter().any(|applies| applies == kind)
        }) {
            let Some(mapping) = &option.maps_to else {
                continue;
            };
            let mapping = resolve(mapping, kind);
            for name in [&mapping.layout, &mapping.layout_with_blur].into_iter().flatten() {
                add(name.clone());
            }
            if let Some(name) = mapping.template.as_ref().and_then(clips::Template::layout) {
                add(name.to_string());
            }
            if let Some(key) = mapping.frame.and_then(frame_key) {
                add(key);
            }
        }
    }
    names
}

/// The recipe a plan is made for: the clip's own, with the shape, padding and frame the plan is for.
fn recipe_for(clip: &ClipFile, shape: Shape, pad: Pad, frame: Option<Framing>) -> Recipe {
    let mut recipe = clip.recipe.clone().unwrap_or_else(|| serde_json::from_value(serde_json::json!({"name": "studio"})).expect("a bare recipe reads"));
    recipe.size = Some(shape);
    recipe.pad = Some(pad);
    recipe.frame = frame;
    recipe
}

/// Why a frame that shows the streamer's camera cannot show this clip, in words for the person: the clip has no camera, or the picture would have to be
/// blown up too far, or the like (what the planner said when it showed the whole picture instead). `None` for another frame, or one that was used.
fn camera_missing(layout: &str, report: &crate::layouts::plan::Report, has_camera: bool) -> Option<String> {
    if !CAMERA_LAYOUTS.contains(&layout) || report.seconds.contains_key(layout) {
        return None;
    }
    Some(if has_camera {
        let why = report.fallbacks.first().map(|fallback| fallback.reason.as_str()).unwrap_or("it does not fit");
        format!("This frame cannot show this clip: {why}.")
    } else {
        "There is no streamer camera in this clip, so a frame with the face in it is not possible for it. Pick another frame.".to_string()
    })
}

impl From<crate::layouts::plan::Plan> for Planned {
    fn from(plan: crate::layouts::plan::Plan) -> Self {
        Self { parts: plan.parts, zooms: plan.zooms, layout_settings: plan.layout_settings }
    }
}

/// Where the picture of `clip` is, and whether the window can play it; or why there is none, in words for the person.
fn picture_of(folder: &Path, manifest: &Manifest, clip: &ClipFile) -> PictureFound {
    let (from, to) = reach(clip, manifest.info.duration);
    match part_for(folder, manifest, from, to, Size::default().width()) {
        Ok(found) => PictureFound {
            picture: Some(Picture {
                playable: copy::plays_as_it_is(&paths::videos_dir(), &found.file),
                file: found.file,
                source_start: found.source_start,
            }),
            picture_missing: None,
        },
        Err(error) => PictureFound { picture: None, picture_missing: Some(Problem::of(&error).message) },
    }
}

/// Plans `clip` with each layout of the list, and finds its picture.
pub fn look(folder: &Path, manifest: &Manifest, clip: ClipFile, kind: &str) -> Look {
    let home = paths::home();
    let found = picture_of(folder, manifest, &clip);
    let mut plans = BTreeMap::new();
    let mut shaped: BTreeMap<String, BTreeMap<String, Planned>> = BTreeMap::new();
    let mut unplanned = BTreeMap::new();
    match Replanner::new(&home, folder, manifest, &clip) {
        Ok(planner) => {
            // Every layout at every shape and padding it is made for. Only the usual frame's plan is kept whole.
            // For each job: the key of the plan, and where it goes: `None` for the usual frame's plan (kept whole), else its key in `shaped`.
            let mut asked: Vec<(String, Option<String>)> = Vec::new();
            let mut jobs: Vec<Job> = Vec::new();
            for key in layouts_of(kind) {
                let (layout, frame) = plan_of_key(&key);
                // The solo frame (`speaker_focus`) fills the frame when the captions are off or over the picture: planned that way too, as `{size}|{pad}|whole`.
                let ways: &[bool] = if layout == whole_frame_layout(kind) { &[false, true] } else { &[false] };
                for &whole in ways {
                    for shape in Shape::ALL.into_iter().filter(|&shape| !layout_for_no_other_shape(layout, shape)) {
                        for pad in [Pad::None, Pad::Padded, Pad::Rounded] {
                            let usual = is_usual(shape, pad) && !whole;
                            let mut recipe = recipe_for(&clip, shape, pad, frame);
                            recipe.captions.off = whole;
                            recipe.captions.place = Some(clips::CaptionPlace::Below);
                            jobs.push(Job { recipe, layout: layout.to_string(), lean: !usual });
                            asked.push((key.clone(), (!usual).then(|| format!("{}|{}{}", shape.label(), pad.name(), if whole { "|whole" } else { "" }))));
                        }
                    }
                }
            }
            for ((key, shaped_at), made) in asked.into_iter().zip(planner.plan_all(&jobs)) {
                match (made, shaped_at) {
                    (Ok(plan), None) => {
                        // A frame that shows the streamer needs the streamer's camera: without one it is not possible for this clip, and the window switches it off.
                        if let Some(reason) = camera_missing(&key, &plan.report, planner.has_camera()) {
                            unplanned.insert(key.clone(), reason);
                        }
                        plans.insert(key, plan.into());
                    }
                    (Ok(plan), Some(at)) => {
                        shaped.entry(at).or_default().insert(key, plan.into());
                    }
                    (Err(error), None) => {
                        unplanned.insert(key, Problem::of(&error).message);
                    }
                    (Err(_), Some(_)) => {}
                }
            }
        }
        Err(error) => {
            let message = Problem::of(&error).message;
            for key in layouts_of(kind) {
                unplanned.insert(key, message.clone());
            }
        }
    }
    let gaming_title = (kind == "gaming").then(|| {
        let own = crate::gaming::style::for_clip("", &clip).1;
        GamingTitle { text: own.title, emoji: own.emoji }
    });
    Look {
        clip,
        found,
        plans,
        unplanned,
        shaped,
        gaming_title,
    }
}

/// The frame the plans are kept whole for: the tall one with no padding.
fn is_usual(shape: Shape, pad: Pad) -> bool {
    (shape, pad) == (Shape::Tall, Pad::None)
}

pub fn picture_for_video(key: &str, clip: &str) -> Result<PictureFound> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    Ok(picture_of(&folder, &manifest, &clips::load(&one_clip(&folder, clip)?)?))
}

/// The same for a clip of a video of the library, by the video's key and the clip's id (or the start of it).
pub fn look_for_video(key: &str, clip: &str, kind: &str) -> Result<Look> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    Ok(look(&folder, &manifest, clips::load(&one_clip(&folder, clip)?)?, kind))
}

/// The small copy of a clip's picture that the window can play, made now if it is not there (a few seconds): for a clip whose picture `look` says is not
/// `playable`.
pub fn preview_copy_for_video(key: &str, clip: &str) -> Result<Picture> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    let clip = clips::load(&one_clip(&folder, clip)?)?;
    let span = reach(&clip, manifest.info.duration);
    let found = part_for(&folder, &manifest, span.0, span.1, Size::default().width())?;
    let original = Picture { file: found.file, source_start: found.source_start, playable: false };
    copy::preview_copy(&folder, &clip.id, &original, span)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layouts_to_plan_are_the_ones_the_ready_options_name() {
        let layouts = layouts_of("podcast");
        for wanted in [
            "speaker_focus",
            "band_on_black",
            "full_frame_on_blur",
            "full_frame_on_dark",
        ] {
            assert!(layouts.contains(&wanted.to_string()), "{layouts:?}");
        }
        // The frames that show several people, the card layouts of the templates and the others are all planned for the preview.
        for wanted in ["frame:split", "frame:pip", "frame:trio", "post_card", "news_card"] {
            assert!(layouts.contains(&wanted.to_string()), "{wanted}: {layouts:?}");
        }
        // The facecam layout is for gaming videos only.
        assert!(!layouts.contains(&"facecam_above_gameplay".to_string()));
        assert_eq!(plan_of_key("frame:pip"), ("band_on_black", Some(Framing::Pip)));
        assert_eq!(plan_of_key("speaker_focus"), ("speaker_focus", None));
        assert_eq!(frame_key(Framing::Trio).as_deref(), Some("frame:trio"));
        assert_eq!(frame_key(Framing::Solo), None);
        let mut once = layouts.clone();
        once.dedup();
        assert_eq!(once, layouts);
    }
}
