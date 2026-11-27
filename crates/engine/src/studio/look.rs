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
use crate::clips::{self, ClipFile, Part, Zoom};
use crate::export::batch::reach;
use crate::export::Size;
use crate::intake::{self, Manifest};
use crate::layouts::run::{clip_files, replan, select_clips};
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
}

/// The layouts the list's ready options of a kind of video use, with and without a blurred background.
fn layouts_of(kind: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for group in catalog().groups() {
        for option in group.options.iter().filter(|option| {
            option.is_ready() && option.applies.iter().any(|applies| applies == kind)
        }) {
            let Some(mapping) = &option.maps_to else {
                continue;
            };
            for name in [&mapping.layout, &mapping.layout_with_blur]
                .into_iter()
                .flatten()
            {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
    }
    names
}

/// Plans `clip` with each layout of the list, and finds its picture.
pub fn look(folder: &Path, manifest: &Manifest, clip: ClipFile, kind: &str) -> Look {
    let home = paths::home();
    let (from, to) = reach(&clip, manifest.info.duration);
    let (picture, picture_missing) =
        match part_for(folder, manifest, from, to, Size::default().width()) {
            Ok(found) => (
                Some(Picture {
                    file: found.file,
                    source_start: found.source_start,
                }),
                None,
            ),
            Err(error) => (None, Some(Problem::of(&error).message)),
        };
    let mut plans = BTreeMap::new();
    let mut unplanned = BTreeMap::new();
    for layout in layouts_of(kind) {
        match replan(&home, folder, manifest, &clip, &layout) {
            Ok(plan) => {
                plans.insert(
                    layout,
                    Planned {
                        parts: plan.parts,
                        zooms: plan.zooms,
                        layout_settings: plan.layout_settings,
                    },
                );
            }
            Err(error) => {
                unplanned.insert(layout, Problem::of(&error).message);
            }
        }
    }
    Look {
        clip,
        picture,
        picture_missing,
        plans,
        unplanned,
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
        // The facecam layout is for gaming videos only.
        assert!(!layouts.contains(&"facecam_above_gameplay".to_string()));
        let mut once = layouts.clone();
        once.dedup();
        assert_eq!(once, layouts);
    }
}
