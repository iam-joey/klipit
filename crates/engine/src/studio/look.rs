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
use super::copy;
use crate::clips::{self, ClipFile, Framing, Pad, Part, Recipe, Shape, Zoom};
use crate::export::batch::reach;
use crate::export::Size;
use crate::intake::{self, Manifest};
use crate::layouts::run::{clip_files, select_clips, Replanner};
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

/// A clip, ready to be drawn in the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Look {
    /// The clip file as it is saved now: the words, the title, what it looks like.
    pub clip: ClipFile,
    /// None when the video was cleared to free up space: the window then says so.
    pub picture: Option<Picture>,
    /// Why there is no picture, in words for the person.
    pub picture_missing: Option<String>,
    /// Every layout the list can use for this kind of video, planned for this clip, by layout name.
    pub plans: BTreeMap<String, Planned>,
    /// The layouts that could not be planned for this clip, with the reason in words for the person.
    pub unplanned: BTreeMap<String, String>,
    /// The same plans for each shape and padding of the frame the person can pick, by `"{size}|{pad}"` (`9:16`, `1:1` or `4:5`, and `none`, `padded` or
    /// `rounded`), except the usual `9:16|none` that `plans` holds. They hold only what the window draws the frame from: each part's start, layout, faces,
    /// speaker and crops, the zooms, and each layout's placements, zones, corners and rings (`layout_settings`).
    pub shaped: BTreeMap<String, BTreeMap<String, Planned>>,
}

/// The key a frame that shows several people has in `plans` and `shaped`: the plan of the clip with that frame, which is made of `two_up`,
/// `picture_in_picture` or `three_up` where the shot has the people and of the usual frame everywhere else.
pub fn frame_key(frame: Framing) -> Option<String> {
    frame.shows_several().then(|| format!("frame:{}", serde_json::to_value(frame).ok().and_then(|value| value.as_str().map(str::to_string)).unwrap_or_default()))
}

/// What a plan key plans: the layout the clip is otherwise shown in, and the frame that is wanted of it.
fn plan_of_key(key: &str) -> (&str, Option<Framing>) {
    match key.strip_prefix("frame:") {
        Some("split") => (USUAL, Some(Framing::Split)),
        Some("pip") => (USUAL, Some(Framing::Pip)),
        Some("trio") => (USUAL, Some(Framing::Trio)),
        _ => (key, None),
    }
}

/// The frame a clip that has no frame of its own is otherwise shown in.
const USUAL: &str = "band_on_black";
/// The layouts that are made for the 9:16 frame only: they are planned there and nowhere else.
const TALL_ONLY: [&str; 3] = ["post_card", "news_card", "facecam_above_gameplay"];

/// The plans the list's ready options of a kind of video lead to: the layouts they name (with and without a blurred background, and the card
/// layouts of the templates), and `frame:split`, `frame:pip` and `frame:trio` for the frames that show several people.
fn layouts_of(kind: &str) -> Vec<String> {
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
            let mapping = match (kind, &mapping.podcast) {
                ("podcast", Some(own)) => &**own,
                _ => mapping,
            };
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

/// Only what the window draws the frame from, which is much less than a plan (the backdrop of each part is most of it).
fn lean(plan: crate::layouts::plan::Plan) -> Planned {
    Planned {
        parts: plan
            .parts
            .into_iter()
            .map(|part| Part { backdrop: None, burned: Vec::new(), ..part })
            .collect(),
        zooms: plan.zooms,
        layout_settings: plan.layout_settings,
    }
}

/// Plans `clip` with each layout of the list, and finds its picture.
pub fn look(folder: &Path, manifest: &Manifest, clip: ClipFile, kind: &str) -> Look {
    let home = paths::home();
    let (from, to) = reach(&clip, manifest.info.duration);
    let (picture, picture_missing) =
        match part_for(folder, manifest, from, to, Size::default().width()) {
            Ok(found) => (
                Some(Picture {
                    playable: copy::plays_as_it_is(&paths::videos_dir(), &found.file),
                    file: found.file,
                    source_start: found.source_start,
                }),
                None,
            ),
            Err(error) => (None, Some(Problem::of(&error).message)),
        };
    let mut plans = BTreeMap::new();
    let mut shaped: BTreeMap<String, BTreeMap<String, Planned>> = BTreeMap::new();
    let mut unplanned = BTreeMap::new();
    match Replanner::new(&home, folder, manifest, &clip) {
        Ok(planner) => {
            for key in layouts_of(kind) {
                let (layout, frame) = plan_of_key(&key);
                for shape in [Shape::Tall, Shape::Square, Shape::Portrait] {
                    for pad in [Pad::None, Pad::Padded, Pad::Rounded] {
                        let usual = (shape, pad) == (Shape::Tall, Pad::None);
                        if !usual && TALL_ONLY.contains(&layout) {
                            continue;
                        }
                        match planner.plan(&recipe_for(&clip, shape, pad, frame), layout) {
                            Ok(plan) if usual => {
                                plans.insert(key.clone(), Planned { parts: plan.parts, zooms: plan.zooms, layout_settings: plan.layout_settings });
                            }
                            Ok(plan) => {
                                shaped.entry(format!("{}|{}", shape.label(), pad_name(pad))).or_default().insert(key.clone(), lean(plan));
                            }
                            Err(error) if usual => {
                                unplanned.insert(key.clone(), Problem::of(&error).message);
                            }
                            Err(_) => {}
                        }
                    }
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
    Look {
        clip,
        picture,
        picture_missing,
        plans,
        unplanned,
        shaped,
    }
}

/// How a padding is written in the keys of `shaped`.
fn pad_name(pad: Pad) -> &'static str {
    match pad {
        Pad::None => "none",
        Pad::Padded => "padded",
        Pad::Rounded => "rounded",
    }
}

/// The same for a clip of a video of the library, by the video's key and the clip's id (or the start of it).
pub fn look_for_video(key: &str, clip: &str, kind: &str) -> Result<Look> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    let files = select_clips(clip_files(&folder)?, Some(clip))?;
    let [file] = files.as_slice() else {
        return Err(Problem::new(
            crate::problem::Code::BadInput,
            "That is more than one clip: say which with more of its name.",
        )
        .into());
    };
    Ok(look(&folder, &manifest, clips::load(file)?, kind))
}

/// The small copy of a clip's picture that the window can play, made now if it is not there (a few seconds): for a clip whose picture `look` says is not
/// `playable`.
pub fn preview_copy_for_video(key: &str, clip: &str) -> Result<Picture> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    let files = select_clips(clip_files(&folder)?, Some(clip))?;
    let [file] = files.as_slice() else {
        return Err(Problem::new(crate::problem::Code::BadInput, "That is more than one clip: say which with more of its name.").into());
    };
    let clip = clips::load(file)?;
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
