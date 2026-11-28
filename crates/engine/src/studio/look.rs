//! What the studio screen draws its live preview from: a clip as it is saved, where its picture is, and how each layout of the list would
//! place that clip. The screen draws the clip's own picture, words and title itself, so that changing an option shows at once; this is
//! only the part it cannot know, the rectangles. They come from the planner that makes the finished clip (`layouts::run::replan`, which
//! reads the clip's saved scan, and makes it first when there is none or it is out of date: the same scan the clip's own planning keeps), so that
//! there is no second layout rule in the window. The clip file is not written.
//!
//! A plan is made for each one-person frame of the list, with each choice for the shots with two, three and four people that the clip really has
//! ([`frame_key`]); the groups it has no shots for are said to be not for it ([`Look::groups`], [`Look::blocked`]), so that the window offers a frame for two
//! people only where two people are on screen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::catalog::catalog;
use super::choice::Blocked;
use super::copy;
use crate::clips::{self, ClipFile, Framing, Group, Pad, Part, Recipe, Several, Shape, Zoom};
use crate::export::batch::reach;
use crate::export::Size;
use crate::intake::{self, Manifest};
use crate::layouts::plan::Shots;
use crate::layouts::run::{one_clip, Job, Replanner};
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
    /// The shots this plan could not show the way it was asked (the people too small to cut out) and shows whole, by the group of the list (`frame2`...):
    /// how many, of how many such shots. Empty when every shot is as asked.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub uncut: BTreeMap<String, Shots>,
}

/// The group of the list that says how a shot with `people` in it is shown.
fn group_of(people: usize) -> String {
    format!("frame{}", people.clamp(2, 4))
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
    /// The video's frames a second, to the nearest whole: the window draws a move at a cut in whole frames, as the export does.
    pub fps: u32,
    /// Every layout the list can use for this kind of video, planned for this clip, by layout name.
    pub plans: BTreeMap<String, Planned>,
    /// The layouts that could not be planned for this clip, with the reason in words for the person.
    pub unplanned: BTreeMap<String, String>,
    /// The shots of the clip with two, three and four people on screen together, by the group of the list that says how they are shown (`frame2`, `frame3`,
    /// `frame4`): a group that is not here has no such shot in this clip, and the window does not offer it.
    pub groups: BTreeMap<String, Shots>,
    /// For each of those groups, and for `frame` (a shot with one person), a moment of the video (seconds) in the middle of the clip's longest shot with that
    /// many people: where the window takes the picture it shows that group's options with. A clip with no such shot has none, and the usual moment is used.
    pub moments: BTreeMap<String, f64>,
    /// The options that are not for this clip, with the reason in words for the person: every option of a group the clip has no shots for.
    pub blocked: Vec<Blocked>,
    /// The same plans for each shape and padding of the frame the person can pick, by `"{size}|{pad}"` (`9:16`, `1:1` or `4:5`, and `none`, `padded`,
    /// `rounded` or `corners`), except the usual `9:16|none` that `plans` holds. They hold only what the window draws the frame from: each part's start, layout, faces,
    /// speaker and crops, the zooms, and each layout's placements, zones, corners and rings (`layout_settings`). All of them plan the captions under the picture;
    /// `"{size}|{pad}|whole"` has the solo frame's plan (`speaker_focus`) for captions that are off or over the picture, when the picture fills the frame.
    pub shaped: BTreeMap<String, BTreeMap<String, Planned>>,
}

/// The key of the plan of a one-person frame (`frame`, an option of the list's first group) with a choice for each group the clip has shots for (`picks`: the
/// number of people and the option, in order): `frame:solo`, `frame:solo+2stacked`, `frame:tall+2pip+3whole`. The window makes the same key from a choice.
pub fn frame_key(frame: &str, picks: &[(usize, &str)]) -> String {
    let mut key = format!("frame:{frame}");
    for (people, option) in picks {
        key.push_str(&format!("+{people}{option}"));
    }
    key
}

/// The frame a clip that has no frame of its own is otherwise shown in.
const USUAL: &str = "band_on_black";

/// Whether the layout is not made for `shape` (`Layout::shapes`): it is planned on the shapes it is made for and nowhere else.
fn layout_for_no_other_shape(layout: &str, shape: Shape) -> bool {
    crate::layouts::slot::find(layout).is_some_and(|found| !found.shapes().contains(&shape))
}

/// A plan to make: its key, the layout the clip is otherwise shown in, the one-person frame, and the choice for each number of people.
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    key: String,
    layout: String,
    frame: Option<Framing>,
    several: Several,
}

/// What an option of a kind of video does: its mapping, or the part that says what it is for podcasts.
fn mapping_for<'a>(kind: &str, mapping: &'a super::catalog::Mapping) -> &'a super::catalog::Mapping {
    match (kind, &mapping.podcast) {
        ("podcast", Some(own)) => own,
        _ => mapping,
    }
}

/// The plans the list's ready options of a kind of video lead to, for a clip that has shots with `people` in them (2, 3, 4): each one-person frame with each
/// choice for those shots, and the card layouts of the templates (which show every shot whole).
fn plans_of(kind: &str, people: &[usize]) -> Vec<Wanted> {
    let catalog = catalog();
    let ready = |group: &str| {
        catalog.group(group).into_iter().flat_map(|group| group.options.iter()).filter(|option| option.is_ready() && option.applies.iter().any(|applies| applies == kind)).filter_map(move |option| Some((option.id.as_str(), mapping_for(kind, option.maps_to.as_ref()?))))
    };
    // Every way of choosing for the groups the clip has: one list of (people, option id, what it is) for each.
    let mut combos: Vec<(Vec<(usize, &str)>, Several)> = vec![(Vec::new(), Several::default())];
    for &count in people {
        let options: Vec<_> = ready(&group_of(count)).collect();
        combos = combos
            .iter()
            .flat_map(|(picks, several)| {
                options.iter().map(move |(id, mapping)| {
                    let mut picks = picks.clone();
                    picks.push((count, *id));
                    let mut several = *several;
                    match count {
                        2 => several.two = mapping.two,
                        3 => several.three = mapping.three,
                        _ => several.four = mapping.four,
                    }
                    (picks, several)
                })
            })
            .collect();
    }
    let mut wanted: Vec<Wanted> = Vec::new();
    for (frame, mapping) in ready("frame") {
        let Some(layout) = &mapping.layout else { continue };
        for (picks, several) in &combos {
            wanted.push(Wanted { key: frame_key(frame, picks), layout: layout.clone(), frame: mapping.frame, several: *several });
        }
    }
    // A card shows the whole picture in its window, in every shot.
    let whole = Several { two: Some(Group::Whole), three: Some(Group::Whole), four: Some(Group::Whole) };
    for group in catalog.groups() {
        for option in group.options.iter().filter(|option| option.is_ready() && option.applies.iter().any(|applies| applies == kind)) {
            let card = option.maps_to.as_ref().and_then(|mapping| mapping_for(kind, mapping).template.as_ref()).and_then(clips::Template::layout);
            if let Some(name) = card.filter(|name| wanted.iter().all(|other| other.key != *name)) {
                wanted.push(Wanted { key: name.to_string(), layout: name.to_string(), frame: None, several: whole });
            }
        }
    }
    wanted
}

/// The recipe a plan is made for: the clip's own, with the shape, padding and frame the plan is for.
fn recipe_for(clip: &ClipFile, shape: Shape, pad: Pad, frame: Option<Framing>, several: Several) -> Recipe {
    let mut recipe = clip.recipe.clone().unwrap_or_else(|| serde_json::from_value(serde_json::json!({"name": "studio"})).expect("a bare recipe reads"));
    recipe.size = Some(shape);
    recipe.pad = Some(pad);
    recipe.frame = frame;
    recipe.several = several;
    recipe
}

impl From<crate::layouts::plan::Plan> for Planned {
    fn from(plan: crate::layouts::plan::Plan) -> Self {
        Self { uncut: uncut_of(&plan.report), parts: plan.parts, zooms: plan.zooms, layout_settings: plan.layout_settings }
    }
}

/// The shots a plan shows whole because the people could not be cut out, by group of the list.
fn uncut_of(report: &crate::layouts::plan::Report) -> BTreeMap<String, Shots> {
    report.groups.iter().filter(|(_, shots)| shots.uncut > 0).map(|(people, shots)| (group_of(*people), *shots)).collect()
}

/// How many people a group of the list is for, in words.
fn people_in_words(group: &str) -> &'static str {
    match group {
        "frame2" => "two",
        "frame3" => "three",
        _ => "four",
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

/// Plans `clip` with each frame of the list, and finds its picture.
pub fn look(folder: &Path, manifest: &Manifest, mut clip: ClipFile, kind: &str) -> Look {
    let home = paths::home();
    let found = picture_of(folder, manifest, &clip);
    let mut plans = BTreeMap::new();
    let mut shaped: BTreeMap<String, BTreeMap<String, Planned>> = BTreeMap::new();
    let mut unplanned = BTreeMap::new();
    let mut groups: BTreeMap<String, Shots> = BTreeMap::new();
    let mut moments: BTreeMap<String, f64> = BTreeMap::new();
    match Replanner::new(&home, folder, manifest, &clip) {
        Ok(planner) => {
            // Which shots the clip has (with two, three, four people together) is the same whatever the frame: any plan says.
            let counted = planner.plan_all(&[Job { recipe: recipe_for(&clip, Shape::Tall, Pad::None, None, Several::default()), layout: USUAL.to_string(), lean: true }]).pop().and_then(Result::ok);
            let people: Vec<usize> = counted.iter().flat_map(|plan| plan.report.groups.keys().copied()).collect();
            groups = counted.iter().flat_map(|plan| plan.report.groups.iter()).map(|(people, shots)| (group_of(*people), Shots { shots: shots.shots, uncut: 0 })).collect();
            moments = counted.iter().flat_map(|plan| plan.report.group_moments.iter()).map(|(people, (at, _))| (if *people < 2 { "frame".to_string() } else { group_of(*people) }, *at)).collect();
            // Every frame at every shape and padding it is made for. Only the usual frame's plan is kept whole.
            // For each job: the key of the plan, and where it goes: `None` for the usual frame's plan (kept whole), else its key in `shaped`.
            // ...and the key in `shaped` of the same plan with rounded corners.
            let wanted = plans_of(kind, &people);
            let mut asked: Vec<(String, Option<String>, String)> = Vec::new();
            let mut jobs: Vec<Job> = Vec::new();
            for Wanted { key, layout, frame, several } in &wanted {
                // The full-screen frame always fills the frame; any other is planned with the captions under the picture, and again (as `{size}|{pad}|whole`) with
                // them off or over it, when a window has them over itself and the pieces of several people fill the frame.
                let ways: &[bool] = if *frame == Some(Framing::Solo) || frame.is_none() { &[false] } else { &[false, true] };
                // A window frame is for the tall frame only (`StyleChoice::conflict`).
                let windowed = frame.is_some_and(|frame| frame.window().is_some());
                for &whole in ways {
                    for shape in Shape::ALL.into_iter().filter(|&shape| !layout_for_no_other_shape(layout, shape) && (!windowed || shape == Shape::Tall)) {
                        // Planned once edge to edge and once with padding: rounded corners change nothing of a plan but its corners (see `round_twin`).
                        for pad in [Pad::None, Pad::Padded] {
                            let usual = is_usual(shape, pad) && !whole;
                            let mut recipe = recipe_for(&clip, shape, pad, *frame, *several);
                            recipe.captions.off = whole;
                            recipe.captions.place = Some(clips::CaptionPlace::Below);
                            jobs.push(Job { recipe, layout: layout.clone(), lean: !usual });
                            let at = |pad: Pad| format!("{}|{}{}", shape.label(), pad.name(), if whole { "|whole" } else { "" });
                            asked.push((key.clone(), (!usual).then(|| at(pad)), at(round_twin(pad))));
                        }
                    }
                }
            }
            let radius = planner.corner_radius();
            for ((key, shaped_at, round_at), made) in asked.into_iter().zip(planner.plan_all(&jobs)) {
                if let Ok(plan) = &made {
                    shaped.entry(round_at).or_default().insert(key.clone(), rounded(plan, radius));
                }
                match (made, shaped_at) {
                    (Ok(plan), None) => {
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
            for wanted in plans_of(kind, &[]) {
                unplanned.insert(wanted.key, message.clone());
            }
        }
    }
    // The choice the clip was styled with, as the list has it now (a choice from before the frames by shot reads as the one that looks the same).
    if let Some(choice) = clip.studio_choice.take() {
        clip.studio_choice = Some(serde_json::from_value::<super::StyleChoice>(choice.clone()).ok().and_then(|read| serde_json::to_value(read).ok()).unwrap_or(choice));
    }
    let blocked = GROUPS
        .into_iter()
        .filter(|group| !groups.contains_key(*group))
        .flat_map(|group| {
            catalog().group(group).into_iter().flat_map(|found| found.options.iter()).map(move |option| Blocked {
                group: group.to_string(),
                option: option.id.clone(),
                reason: format!("This clip has no shot with {} people on screen.", people_in_words(group)),
                fix: String::new(),
            })
        })
        .collect();
    Look {
        fps: crate::captions::fps_of(&manifest.info),
        clip,
        found,
        plans,
        unplanned,
        groups,
        moments,
        blocked,
        shaped,
    }
}

/// The groups of the list for the shots with several people.
const GROUPS: [&str; 3] = ["frame2", "frame3", "frame4"];

/// The padding that differs from `pad` only in rounded corners: its plan is the same but for the corners.
fn round_twin(pad: Pad) -> Pad {
    if pad.has_room() { Pad::Rounded } else { Pad::Corners }
}

/// The plan with the corners of its pictures rounded, holding only what the window draws the frame from.
fn rounded(plan: &crate::layouts::plan::Plan, radius: u32) -> Planned {
    let mut made = Planned { parts: plan.parts.clone(), zooms: plan.zooms.clone(), layout_settings: plan.layout_settings.clone(), uncut: uncut_of(&plan.report) };
    for part in &mut made.parts {
        (part.backdrop, part.burned) = (None, Vec::new());
    }
    crate::layouts::plan::round_corners(&mut made.layout_settings, radius);
    made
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
    fn the_plans_are_each_one_person_frame_with_each_choice_for_the_shots_the_clip_has() {
        // A clip with one person in every shot: the five frames, and the cards.
        let alone: Vec<String> = plans_of("podcast", &[]).into_iter().map(|wanted| wanted.key).collect();
        assert_eq!(alone, ["frame:solo", "frame:tall", "frame:square", "frame:close", "frame:centered", "post_card", "news_card"]);
        // With shots of two people: each frame with each of the five choices for them.
        let two = plans_of("podcast", &[2]);
        assert_eq!(two.len(), 5 * 5 + 2);
        let stacked = two.iter().find(|wanted| wanted.key == "frame:solo+2stacked").unwrap();
        assert_eq!((stacked.layout.as_str(), stacked.frame, stacked.several.two, stacked.several.three), ("speaker_focus", Some(Framing::Solo), Some(Group::Stacked), None));
        // With two and four: every pair of choices, the key in the order of the people.
        let both = plans_of("podcast", &[2, 4]);
        assert_eq!(both.len(), 5 * 5 * 3 + 2);
        let grid = both.iter().find(|wanted| wanted.key == "frame:centered+2side+4grid").unwrap();
        assert_eq!((grid.layout.as_str(), grid.several.two, grid.several.four), ("band_on_black", Some(Group::Side), Some(Group::Grid)));
        assert_eq!(frame_key("tall", &[(2, "pip"), (3, "whole")]), "frame:tall+2pip+3whole");
        // The facecam layout is for gaming videos only, and every key is there once.
        assert!(both.iter().all(|wanted| wanted.layout != "facecam_above_gameplay"));
        let mut keys: Vec<&str> = both.iter().map(|wanted| wanted.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), both.len());
    }
}
