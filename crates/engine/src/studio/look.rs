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
use super::choice::{resolve, Blocked};
use super::copy;
use crate::clips::{
    self, ClipFile, Framing, Group, NoLead, Pad, Part, Recipe, Several, Shape, Span, Zoom,
};
use crate::export::batch::reach;
use crate::export::Size;
use crate::intake::{self, Manifest};
use crate::layouts::plan::Shots;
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
    /// How round the corners of a picture with rounded corners are, in pixels on the frame: the plan for rounded corners is the plan without them, with this on
    /// each piece that has no roundness of its own (a card's window and a round window keep theirs). The window makes it.
    pub corner_radius: u32,
    /// The pictures that ship with the app for a background of the list, by the option's id (`head`), as files the window can ask to show.
    pub art: BTreeMap<String, String>,
    /// How much of the clip its matte is too poor to draw with (0 to 1), for a clip whose look is drawn with one: all of it when the matte could not be made.
    /// The window says so in plain words when that is most of the clip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matte_poor: Option<f64>,
    /// For a gaming clip: its title as the title box draws it, the words and the sticker of the emoji at the end (the hook the model wrote has the emoji as a character, which the box's
    /// font cannot draw). The clip's own recipe has them when it was made as a gaming clip; a style put on it in the studio makes them the same way.
    pub gaming_title: Option<GamingTitle>,
    /// What "Best moment first" would show before this clip (seconds of the video): the clip's own best moment, or the one the rules would choose for a clip that has none
    /// (what putting the style on it does). `None` when nothing can play first, and `no_lead` says why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<Span>,
    /// Why nothing can play first on this clip, in a plain sentence for the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_lead: Option<String>,
}

/// The words of a gaming clip's title box and the sticker at its end (`Title::Bar`'s `text` and `emoji`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GamingTitle {
    pub text: Option<String>,
    pub emoji: Option<String>,
    /// The clip has no title the box can draw (it is in letters the box has no font for): no title is drawn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

/// One frame of a clip's picture for the stills of the studio screen, and who is a person in it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Frame {
    pub file: PathBuf,
    /// The frame's matte, a picture of the same shape that is white where a person is and see-through elsewhere; none when nobody can be cut out of it
    /// cleanly (a still is then drawn as the look falls back).
    pub matte: Option<PathBuf>,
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

/// The ready options of a group for a kind of video, each with what it does.
fn ready<'a>(
    kind: &'a str,
    group: &str,
) -> impl Iterator<Item = (&'static str, &'static super::catalog::Mapping)> + 'a {
    catalog()
        .group(group)
        .into_iter()
        .flat_map(|group| group.options.iter())
        .filter(move |option| {
            option.is_ready() && option.applies.iter().any(|applies| applies == kind)
        })
        .filter_map(move |option| {
            Some((option.id.as_str(), resolve(option.maps_to.as_ref()?, kind)))
        })
}

/// The card layouts of the templates of the list, which show every shot whole in their window.
fn card_layouts(kind: &str) -> Vec<&'static str> {
    let mut names = Vec::new();
    for group in catalog().groups() {
        for option in group.options.iter().filter(|option| {
            option.is_ready() && option.applies.iter().any(|applies| applies == kind)
        }) {
            let card = option
                .maps_to
                .as_ref()
                .and_then(|mapping| resolve(mapping, kind).template.as_ref())
                .and_then(clips::Template::layout);
            if let Some(name) = card.filter(|name| !names.contains(name)) {
                names.push(name);
            }
        }
    }
    names
}

/// What a plan key asks for (see [`frame_key`]): the one-person frame's layout and frame, and the choice for each number of people it names; a card's layout
/// by its own name. `None` for a key that names nothing of the list.
fn wanted_of(kind: &str, key: &str) -> Option<Wanted> {
    if card_layouts(kind).contains(&key) {
        let whole = Several {
            two: Some(Group::Whole),
            three: Some(Group::Whole),
            four: Some(Group::Whole),
        };
        return Some(Wanted {
            key: key.to_string(),
            layout: key.to_string(),
            frame: None,
            several: whole,
        });
    }
    let mut pieces = key.strip_prefix("frame:")?.split('+');
    // A gaming frame that has a layout of its own for a blurred background is planned with it under the frame's name and `~blur`.
    let named = pieces.next()?;
    let (named, blurred) = named
        .strip_suffix(BLURRED)
        .map_or((named, false), |id| (id, true));
    let (_, frame) = ready(kind, "frame").find(|(id, _)| *id == named)?;
    let layout = if blurred {
        frame
            .layout_with_blur
            .clone()
            .filter(|_| kind != "podcast")?
    } else {
        frame.layout.clone()?
    };
    let mut several = Several::default();
    for piece in pieces {
        let people: usize = piece.get(..1)?.parse().ok()?;
        let (_, mapping) =
            ready(kind, &group_of(people)).find(|(id, _)| piece.get(1..) == Some(*id))?;
        match people {
            2 => several.two = mapping.two,
            3 => several.three = mapping.three,
            4 => several.four = mapping.four,
            _ => return None,
        }
    }
    Some(Wanted {
        key: key.to_string(),
        layout,
        frame: frame.frame,
        several,
    })
}

/// What a gaming frame's name ends with in a plan key when the background is the blurred video and the frame has a layout for that.
const BLURRED: &str = "~blur";

/// The layout that is the game's own picture alone: it fills the frame when the captions are off or over the picture.
const GAME_ALONE: &str = "game_only";

/// The name of the one-person frame `frame` in a plan key, for a choice whose background is `bg` (see [`BLURRED`]). A podcast's blur is behind every frame
/// and changes no plan.
fn frame_name(kind: &str, frame: &str, bg: &str) -> String {
    let own_blur = kind != "podcast"
        && bg == "blur"
        && ready(kind, "frame")
            .any(|(id, mapping)| id == frame && mapping.layout_with_blur.is_some());
    if own_blur {
        format!("{frame}{BLURRED}")
    } else {
        frame.to_string()
    }
}

/// The plan keys the window needs first for a clip that has shots with `people` in them (2, 3, 4): the key of `choice` (the clip's own, or the usual one),
/// that choice with each other option of the one-person frame and of each group the clip has shots for (what the option tiles show), and the cards. Any
/// other key is asked for when it is needed (`look` with `keys`).
fn first_keys(kind: &str, choice: &super::StyleChoice, people: &[usize]) -> Vec<String> {
    let groups: Vec<(usize, String)> = people
        .iter()
        .map(|count| (*count, group_of(*count)))
        .collect();
    let key_with = |changed: Option<(&str, &str)>| {
        let pick = |group: &str| {
            changed
                .filter(|(name, _)| *name == group)
                .map(|(_, option)| option.to_string())
                .or_else(|| choice.get(group).map(str::to_string))
                .unwrap_or_default()
        };
        let picks: Vec<(usize, String)> = groups
            .iter()
            .map(|(count, group)| (*count, pick(group)))
            .collect();
        frame_key(
            &frame_name(kind, &pick("frame"), &pick("bg")),
            &picks
                .iter()
                .map(|(count, option)| (*count, option.as_str()))
                .collect::<Vec<_>>(),
        )
    };
    let mut keys = vec![key_with(None)];
    // (On a gaming video the background is part of a frame's plan: the tiles of the background step need the key of the other background too.)
    let background = (kind != "podcast").then(|| "bg".to_string());
    for group in std::iter::once("frame".to_string())
        .chain(background)
        .chain(groups.iter().map(|(_, group)| group.clone()))
    {
        for (option, _) in ready(kind, &group) {
            let key = key_with(Some((&group, option)));
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys.extend(card_layouts(kind).into_iter().map(String::from));
    keys.retain(|key| wanted_of(kind, key).is_some());
    keys
}

/// The recipe a plan is made for: the clip's own, with the shape, padding and frame the plan is for.
fn recipe_for(
    clip: &ClipFile,
    shape: Shape,
    pad: Pad,
    frame: Option<Framing>,
    several: Several,
) -> Recipe {
    let mut recipe = clip.recipe.clone().unwrap_or_else(|| {
        serde_json::from_value(serde_json::json!({"name": "studio"})).expect("a bare recipe reads")
    });
    recipe.size = Some(shape);
    recipe.pad = Some(pad);
    recipe.frame = frame;
    recipe.several = several;
    recipe
}

/// What the switch "Best moment first" would play before `clip`, or why nothing could, in a sentence for the person: the clip as it is with the switch on, and a moment chosen
/// by the rules when it has none (the restyle does the same, `recipes::apply_recorded`).
fn preview_lead(clip: &ClipFile) -> (Option<Span>, Option<String>) {
    let mut on = clip.clone();
    on.lead_framed = None;
    on.recipe
        .get_or_insert_with(|| {
            serde_json::from_value(serde_json::json!({"name": "studio"}))
                .expect("a bare recipe reads")
        })
        .best_first = true;
    if on.best_moment.is_none() {
        on.best_moment = clips::choose_best_moment(&on, None, None);
    }
    match on.lead_or_why() {
        Ok(span) => (Some(span), None),
        Err(why) => (None, Some(no_lead_in_words(why).to_string())),
    }
}

/// Why a clip plays from its beginning although its style says best moment first, in a sentence for the person.
fn no_lead_in_words(why: NoLead) -> &'static str {
    match why {
        NoLead::Off => "This clip's style plays it from the beginning.",
        NoLead::NoMoment => "This clip has no best moment that can be shown first, so it plays from the beginning.",
        NoLead::ShortClip => "This clip is too short to open with its best moment, so it plays from the beginning.",
        NoLead::Cut => "A cut runs through this clip's best moment, so it plays from the beginning.",
        NoLead::NoRoom => "The part of this clip that holds its best moment is under 5 seconds long, so there is no room to open on it and it plays from the beginning.",
        NoLead::Length => "This clip's best moment is too short or too long to open on, so it plays from the beginning.",
        NoLead::AtStart => "This clip's best moment is already at its start, so it plays from the beginning.",
        NoLead::TooLong => "This clip is too long to open with its best moment as well (a video is a minute at most), so it plays from the beginning.",
    }
}

/// Why a frame that shows the streamer's camera cannot show this clip, in words for the person: the clip has no camera, or the camera is too small or cut
/// in it to fill the frame (the planner's own reasons are written for the log and say nothing to a person). `None` for another frame, or one that was used.
fn camera_missing(
    layout: &str,
    report: &crate::layouts::plan::Report,
    has_camera: bool,
) -> Option<String> {
    if !CAMERA_LAYOUTS.contains(&layout) || report.seconds.contains_key(layout) {
        return None;
    }
    Some(if has_camera {
        "The streamer's camera is too small, or cut off, in this clip to fill this frame. Pick another frame.".to_string()
    } else {
        "There is no streamer camera in this clip, so a frame with the face in it is not possible for it. Pick another frame.".to_string()
    })
}

impl From<crate::layouts::plan::Plan> for Planned {
    fn from(plan: crate::layouts::plan::Plan) -> Self {
        Self {
            uncut: uncut_of(&plan.report),
            parts: plan.parts,
            zooms: plan.zooms,
            layout_settings: plan.layout_settings,
        }
    }
}

/// The shots a plan shows whole because the people could not be cut out, by group of the list.
fn uncut_of(report: &crate::layouts::plan::Report) -> BTreeMap<String, Shots> {
    report
        .groups
        .iter()
        .filter(|(_, shots)| shots.uncut > 0)
        .map(|(people, shots)| (group_of(*people), *shots))
        .collect()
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
        Err(error) => PictureFound {
            picture: None,
            picture_missing: Some(Problem::of(&error).message),
        },
    }
}

/// Finds the picture of `clip` and plans it for the window: with `keys` the plans asked for (see [`frame_key`]), without them the ones the window needs
/// first (`first_keys`, round the choice the clip was styled with, or the usual one).
pub fn look(
    folder: &Path,
    manifest: &Manifest,
    mut clip: ClipFile,
    kind: &str,
    keys: Option<&[String]>,
) -> Look {
    let home = paths::home();
    let found = picture_of(folder, manifest, &clip);
    let mut plans = BTreeMap::new();
    let mut shaped: BTreeMap<String, BTreeMap<String, Planned>> = BTreeMap::new();
    let mut unplanned = BTreeMap::new();
    let mut groups: BTreeMap<String, Shots> = BTreeMap::new();
    let mut moments: BTreeMap<String, f64> = BTreeMap::new();
    let mut corner_radius = 0;
    // The choice the clip has, as the list has it now.
    let own = clip
        .studio_choice
        .as_ref()
        .and_then(|choice| serde_json::from_value::<super::StyleChoice>(choice.clone()).ok())
        .map(|choice| choice.as_on(&clip));
    match Replanner::new(&home, folder, manifest, &clip) {
        Ok(planner) => {
            // Which shots the clip has (with two, three, four people together) is the same whatever the frame.
            let counted = planner.people();
            // (A gaming video has one frame for every shot: a face in the game is no second person to cut out.)
            let people: Vec<usize> = if kind == "podcast" {
                counted.groups.keys().copied().collect()
            } else {
                Vec::new()
            };
            groups = counted
                .groups
                .iter()
                .filter(|(count, _)| people.contains(count))
                .map(|(people, shots)| {
                    (
                        group_of(*people),
                        Shots {
                            shots: shots.shots,
                            uncut: 0,
                        },
                    )
                })
                .collect();
            moments = counted
                .group_moments
                .iter()
                .map(|(people, (at, _))| {
                    (
                        if *people < 2 {
                            "frame".to_string()
                        } else {
                            group_of(*people)
                        },
                        *at,
                    )
                })
                .collect();
            corner_radius = planner.corner_radius();
            let keys: Vec<String> = keys.map_or_else(
                || {
                    first_keys(
                        kind,
                        &own.clone()
                            .unwrap_or_else(|| super::StyleChoice::defaults(kind)),
                        &people,
                    )
                },
                <[String]>::to_vec,
            );
            // Each key at every shape and padding it is made for. Only the usual frame's plan is kept whole.
            // For each job: the key of the plan, and where it goes: `None` for the usual frame's plan (kept whole), else its key in `shaped`.
            let mut asked: Vec<(String, String, Option<String>)> = Vec::new();
            let mut jobs: Vec<Job> = Vec::new();
            for key in &keys {
                let Some(Wanted {
                    key,
                    layout,
                    frame,
                    several,
                }) = wanted_of(kind, key)
                else {
                    unplanned.insert(key.clone(), "This is not a frame of the list.".to_string());
                    continue;
                };
                // The full-screen frame always fills the frame; any other is planned with the captions under the picture, and again (as `{size}|{pad}|whole`) with
                // them off or over it, when a window has them over itself and the pieces of several people fill the frame.
                // (A gaming frame is a layout that puts the captions where the choice says; only the game alone fills the frame when they are off or over it.)
                let ways: &[bool] =
                    if frame == Some(Framing::Solo) || (frame.is_none() && layout != GAME_ALONE) {
                        &[false]
                    } else {
                        &[false, true]
                    };
                // A window frame is for the tall frame only (`StyleChoice::conflict`).
                let windowed = frame.is_some_and(|frame| frame.window().is_some());
                for &whole in ways {
                    for shape in Shape::ALL.into_iter().filter(|&shape| {
                        !layout_for_no_other_shape(&layout, shape)
                            && (!windowed || shape == Shape::Tall)
                    }) {
                        // Planned once edge to edge and once with padding: rounded corners change nothing of a plan but its corners, which the window puts on
                        // itself (`corner_radius`).
                        for pad in [Pad::None, Pad::Padded] {
                            let usual = is_usual(shape, pad) && !whole;
                            let mut recipe = recipe_for(&clip, shape, pad, frame, several);
                            recipe.captions.off = whole;
                            recipe.captions.place = Some(clips::CaptionPlace::Below);
                            jobs.push(Job {
                                recipe,
                                layout: layout.clone(),
                                lean: !usual,
                            });
                            asked.push((
                                key.clone(),
                                layout.clone(),
                                (!usual).then(|| {
                                    format!(
                                        "{}|{}{}",
                                        shape.label(),
                                        pad.name(),
                                        if whole { "|whole" } else { "" }
                                    )
                                }),
                            ));
                        }
                    }
                }
            }
            for ((key, layout, shaped_at), made) in asked.into_iter().zip(planner.plan_all(&jobs)) {
                match (made, shaped_at) {
                    (Ok(plan), None) => {
                        // A frame that shows the streamer needs the streamer's camera: without one it is not possible for this clip, and the window switches it off.
                        if let Some(reason) =
                            camera_missing(&layout, &plan.report, planner.has_camera())
                        {
                            unplanned.insert(key.clone(), reason);
                        }
                        plans.insert(key, plan.into());
                    }
                    (Ok(plan), Some(at)) => {
                        shaped.entry(at).or_default().insert(key, lean(plan));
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
            let usual = super::StyleChoice::defaults(kind);
            for key in keys.map_or_else(
                || first_keys(kind, own.as_ref().unwrap_or(&usual), &[]),
                <[String]>::to_vec,
            ) {
                unplanned.insert(key, message.clone());
            }
        }
    }
    let gaming_title = (kind == "gaming").then(|| {
        let own = crate::gaming::style::for_clip("", &clip).1;
        // As the title box draws it: its swear words starred when the clip's are.
        let censor = crate::clips::Censor::for_clip(&crate::paths::home(), &clip).ok();
        GamingTitle {
            text: own.title.map(|text| {
                censor
                    .as_ref()
                    .map_or_else(|| text.clone(), |censor| censor.shown(&text))
            }),
            emoji: own.emoji,
            off: own.untitled,
        }
    });
    // The choice the clip was styled with is handed over as the list has it now (a choice from before the frames by shot reads as the one that looks the same,
    // and how the clip starts is what the clip itself has).
    if let Some(read) = own.and_then(|read| serde_json::to_value(read).ok()) {
        clip.studio_choice = Some(read);
    }
    let blocked = GROUPS
        .into_iter()
        .filter(|group| !groups.contains_key(*group))
        .flat_map(|group| {
            catalog()
                .group(group)
                .into_iter()
                .flat_map(|found| found.options.iter())
                .map(move |option| Blocked {
                    group: group.to_string(),
                    option: option.id.clone(),
                    reason: format!(
                        "This clip has no shot with {} people on screen.",
                        people_in_words(group)
                    ),
                    fix: String::new(),
                })
        })
        .collect();
    // The app's own background pictures, where the window can ask to show them (put in the home folder when they are not there).
    let art = [("head", super::art::HEAD)]
        .into_iter()
        .filter_map(|(id, name)| {
            Some((
                id.to_string(),
                super::art::file(&crate::paths::home(), name)
                    .ok()?
                    .display()
                    .to_string(),
            ))
        })
        .collect();
    let matte_poor = crate::matte::of(folder, &clip).poor_share();
    let (lead, no_lead) = preview_lead(&clip);
    Look {
        lead,
        no_lead,
        art,
        matte_poor,
        fps: crate::captions::fps_of(&manifest.info),
        clip,
        found,
        plans,
        unplanned,
        groups,
        moments,
        blocked,
        shaped,
        gaming_title,
        corner_radius,
    }
}

/// The groups of the list for the shots with several people.
const GROUPS: [&str; 3] = ["frame2", "frame3", "frame4"];

/// A plan holding only what the window draws the frame from (no backdrop, no burned-in text).
fn lean(plan: crate::layouts::plan::Plan) -> Planned {
    let mut made: Planned = plan.into();
    for part in &mut made.parts {
        (part.backdrop, part.burned) = (None, Vec::new());
    }
    made
}

/// The frame the plans are kept whole for: the tall one with no padding.
fn is_usual(shape: Shape, pad: Pad) -> bool {
    (shape, pad) == (Shape::Tall, Pad::None)
}

pub fn picture_for_video(key: &str, clip: &str) -> Result<PictureFound> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    Ok(picture_of(
        &folder,
        &manifest,
        &clips::load(&one_clip(&folder, clip)?)?,
    ))
}

/// The same for a clip of a video of the library, by the video's key and the clip's id (or the start of it).
pub fn look_for_video(key: &str, clip: &str, kind: &str, keys: Option<&[String]>) -> Result<Look> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    Ok(look(
        &folder,
        &manifest,
        clips::load(&one_clip(&folder, clip)?)?,
        kind,
        keys,
    ))
}

/// The small copy of a clip's picture that the window can play, made now if it is not there (a few seconds): for a clip whose picture `look` says is not
/// `playable`.
pub fn preview_copy_for_video(key: &str, clip: &str) -> Result<Picture> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    let clip = clips::load(&one_clip(&folder, clip)?)?;
    let span = reach(&clip, manifest.info.duration);
    let found = part_for(&folder, &manifest, span.0, span.1, Size::default().width())?;
    let original = Picture {
        file: found.file,
        source_start: found.source_start,
        playable: false,
    };
    copy::preview_copy(&folder, &clip.id, &original, span)
}

/// One frame of a clip's picture as a small JPEG file, the one shown `at` seconds of the whole video, made now if it is not there: what the small stills
/// of the studio screen are drawn from. Kept beside the preview copy, and removed with it.
pub fn frame_for_video(key: &str, clip: &str, at: f64) -> Result<Frame> {
    let folder = crate::results::folder_of(key);
    let manifest = intake::open(&folder)?;
    let clip = clips::load(&one_clip(&folder, clip)?)?;
    let span = reach(&clip, manifest.info.duration);
    let found = part_for(&folder, &manifest, span.0, span.1, Size::default().width())?;
    let original = Picture {
        file: found.file,
        source_start: found.source_start,
        playable: false,
    };
    let frame = copy::frame(&folder, &clip.id, &original, at.clamp(span.0, span.1))?;
    // The frame's matte goes with it (who is a person in it), for the stills of the looks that put words behind the speaker or a line round them. A frame
    // that has none (nobody in it, no Vision) is drawn without, and the stills say so by showing the look as it falls back.
    let matte = crate::matte::still(&frame, (clip.video.width, clip.video.height)).unwrap_or_else(
        |error| {
            tracing::warn!(
                error = format!("{error:#}"),
                "no matte for a still: the look is drawn as it falls back"
            );
            None
        },
    );
    Ok(Frame { file: frame, matte })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::StyleChoice;

    #[test]
    fn the_look_says_what_would_play_first_on_a_clip_or_why_nothing_can() {
        let mut clip = crate::clips::tests::made();
        clip.recipe = None;
        // A clip with a best moment of its own, a few seconds in: it is what plays with the switch on, and the file is as it was.
        let start = clip.kept[0].start;
        clip.kept = vec![Span {
            start,
            end: start + 30.0,
        }];
        clip.cuts.clear();
        clip.best_moment = Some(clips::BestMoment {
            start: start + 12.0,
            end: start + 18.0,
            by: clips::MomentBy::Model,
        });
        let (lead, why) = preview_lead(&clip);
        assert_eq!(
            (lead, why),
            (
                Some(Span {
                    start: start + 12.0,
                    end: start + 18.0
                }),
                None
            )
        );
        assert!(clip.recipe.is_none() && clip.best_moment.is_some());
        // One that begins at the clip's start, one that is too short, one that is cut away and a clip with none to choose, each in its own words.
        clip.best_moment = Some(clips::BestMoment {
            start: start + 3.0,
            end: start + 9.0,
            by: clips::MomentBy::Model,
        });
        assert_eq!(
            preview_lead(&clip).1.as_deref(),
            Some(
                "This clip's best moment is already at its start, so it plays from the beginning."
            )
        );
        clip.best_moment = Some(clips::BestMoment {
            start: start + 12.0,
            end: start + 14.5,
            by: clips::MomentBy::Model,
        });
        assert!(preview_lead(&clip)
            .1
            .unwrap()
            .contains("too short or too long"));
        clip.best_moment = Some(clips::BestMoment {
            start: start + 40.0,
            end: start + 46.0,
            by: clips::MomentBy::Model,
        });
        assert!(preview_lead(&clip)
            .1
            .unwrap()
            .starts_with("A cut runs through"));
        clip.best_moment = None;
        clip.words.clear();
        if let Some(card) = clip.scorecard.as_mut() {
            (card.punchlines, card.peak_at, card.joke) = (Vec::new(), None, None);
        }
        assert!(preview_lead(&clip).1.unwrap().contains("no best moment"));
        // A short clip with a moment of its own is too short for it.
        clip.best_moment = Some(clips::BestMoment {
            start: start + 7.0,
            end: start + 13.0,
            by: clips::MomentBy::Model,
        });
        clip.kept = vec![Span {
            start,
            end: start + 19.0,
        }];
        assert!(preview_lead(&clip).1.unwrap().contains("too short to open"));
    }

    #[test]
    fn a_clip_with_no_best_moment_is_shown_the_one_the_rules_would_choose_for_it() {
        let mut clip = crate::clips::tests::made();
        let start = clip.kept[0].start;
        clip.kept = vec![Span {
            start,
            end: start + 30.0,
        }];
        clip.cuts.clear();
        clip.best_moment = None;
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.6);
        clip.scorecard.as_mut().unwrap().punchlines.clear();
        let (lead, why) = preview_lead(&clip);
        let lead = lead.unwrap_or_else(|| panic!("the rules found no moment: {why:?}"));
        assert!(
            lead.start <= start + 18.0 && lead.end >= start + 18.0,
            "{lead:?} does not hold the peak"
        );
        assert!(clip.best_moment.is_none(), "the clip is not changed");
    }

    #[test]
    fn a_frame_with_the_camera_in_it_is_switched_off_in_plain_words_when_the_plan_did_not_use_it() {
        let mut report = crate::layouts::plan::Report::default();
        report.seconds.insert("full_frame_on_blur".into(), 20.0);
        report.fallbacks.push(crate::layouts::plan::Fallback {
            at: 3.0,
            wanted: "facecam_above_gameplay".into(),
            reason: "the crop would be enlarged 3.42 times, more than the 3.00 allowed".into(),
        });
        let without = camera_missing("facecam_above_gameplay", &report, false).unwrap();
        assert!(without.contains("no streamer camera"), "{without}");
        let small = camera_missing("game_box_with_camera", &report, true).unwrap();
        assert!(
            small.contains("too small") && !small.contains("3.42"),
            "{small}"
        );
        // A frame that was used, and one that has no camera in it, say nothing.
        report.seconds.insert("facecam_above_gameplay".into(), 20.0);
        assert_eq!(
            camera_missing("facecam_above_gameplay", &report, true),
            None
        );
        assert_eq!(camera_missing("full_frame_on_blur", &report, false), None);
    }

    #[test]
    fn a_key_names_a_one_person_frame_and_the_choice_for_each_number_of_people() {
        let stacked = wanted_of("podcast", "frame:solo+2stacked").unwrap();
        assert_eq!(
            (
                stacked.layout.as_str(),
                stacked.frame,
                stacked.several.two,
                stacked.several.three
            ),
            (
                "speaker_focus",
                Some(Framing::Solo),
                Some(Group::Stacked),
                None
            )
        );
        let grid = wanted_of("podcast", "frame:centered+2side+4grid").unwrap();
        assert_eq!(
            (grid.layout.as_str(), grid.several.two, grid.several.four),
            ("band_on_black", Some(Group::Side), Some(Group::Grid))
        );
        assert_eq!(
            wanted_of("podcast", "frame:tall").unwrap().several,
            Several::default()
        );
        assert_eq!(
            wanted_of("podcast", "post_card").unwrap().several.two,
            Some(Group::Whole)
        );
        assert_eq!(
            frame_key("tall", &[(2, "pip"), (3, "whole")]),
            "frame:tall+2pip+3whole"
        );
        // What is not in the list is no plan: an option of another group, a number nobody chooses for, a gaming frame, a layout by its name.
        for wrong in [
            "frame:solo+2grid",
            "frame:solo+5speaker",
            "frame:split",
            "frame:wobble",
            "speaker_focus",
            "facecam_above_gameplay",
            "",
        ] {
            assert_eq!(wanted_of("podcast", wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_gaming_frame_is_a_layout_by_its_name_and_a_blurred_one_has_a_key_of_its_own() {
        let layout =
            |key: &str| wanted_of("gaming", key).map(|wanted| (wanted.layout, wanted.frame));
        for (key, name) in [
            ("frame:split", "facecam_above_gameplay"),
            ("frame:flip", "gameplay_above_facecam"),
            ("frame:solo", "game_only"),
            ("frame:pip", "game_with_window"),
            ("frame:centered", "band_on_black"),
            ("frame:centered~blur", "full_frame_on_blur"),
            ("frame:wide~blur", "full_frame_on_blur"),
            ("post_card", "post_card"),
        ] {
            assert_eq!(layout(key), Some((name.to_string(), None)), "{key}");
        }
        // A frame with no layout for a blurred background has no such key, and a podcast's blur is behind every frame and changes no plan.
        assert_eq!(layout("frame:split~blur"), None);
        assert_eq!(wanted_of("podcast", "frame:centered~blur"), None);
        // The first plans: the usual frame and each other one; with a blurred background chosen, the frames that have a layout for it under their own key.
        let usual = StyleChoice::defaults("gaming");
        let first = first_keys("gaming", &usual, &[]);
        assert_eq!(first[0], "frame:split");
        for key in [
            "frame:solo",
            "frame:flip",
            "frame:pip",
            "frame:centered",
            "frame:wide",
            "post_card",
        ] {
            assert!(first.contains(&key.to_string()), "{key}: {first:?}");
        }
        let mut blurred = usual.clone();
        (blurred.frame, blurred.bg) = ("wide".into(), "blur".into());
        let first = first_keys("gaming", &blurred, &[]);
        assert_eq!(first[0], "frame:wide~blur");
        assert!(
            first.contains(&"frame:centered~blur".to_string())
                && first.contains(&"frame:split".to_string()),
            "{first:?}"
        );
        assert_eq!(frame_name("podcast", "centered", "blur"), "centered");
        // With a black background chosen, the tiles of the background step still need the plan of a blurred one for the frame in use, and the other way round.
        (blurred.frame, blurred.bg) = ("wide".into(), "black".into());
        let first = first_keys("gaming", &blurred, &[]);
        assert!(
            first[0] == "frame:wide" && first.contains(&"frame:wide~blur".to_string()),
            "{first:?}"
        );
        (blurred.frame, blurred.bg) = ("centered".into(), "blur".into());
        assert!(first_keys("gaming", &blurred, &[]).contains(&"frame:centered".to_string()));
        // A podcast's blur is behind every frame and asks for no plan of its own.
        assert!(
            !first_keys("podcast", &StyleChoice::defaults("podcast"), &[])
                .iter()
                .any(|key| key.contains("~blur"))
        );
    }

    #[test]
    fn the_first_plans_are_the_choice_and_each_option_one_press_away_not_every_mix() {
        let usual = StyleChoice::default();
        // A clip with one person in every shot: the six frames, and the cards.
        assert_eq!(
            first_keys("podcast", &usual, &[]),
            [
                "frame:centered",
                "frame:solo",
                "frame:tall",
                "frame:square",
                "frame:close",
                "frame:head",
                "post_card",
                "news_card"
            ]
        );
        // With shots of two people: the choice, the five other frames with its choice for two, and the four other choices for two.
        let two = first_keys("podcast", &usual, &[2]);
        assert_eq!(two.len(), 1 + 5 + 4 + 2);
        assert_eq!(two[0], "frame:centered+2whole");
        assert!(
            two.contains(&"frame:solo+2whole".to_string())
                && two.contains(&"frame:centered+2stacked".to_string())
                && !two.contains(&"frame:solo+2stacked".to_string())
        );
        // Shots of two, three and four: 1 + 5 + 4 + 2 + 2 + 2 keys, where every mix would be 270.
        let all = first_keys("podcast", &usual, &[2, 3, 4]);
        assert_eq!(all.len(), 1 + 5 + 4 + 2 + 2 + 2);
        assert_eq!(all[0], "frame:centered+2whole+3speaker+4speaker");
        let mut once = all.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), all.len());
        assert!(all.iter().all(|key| wanted_of("podcast", key).is_some()));
    }
}
