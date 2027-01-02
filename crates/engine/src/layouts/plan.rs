//! The layout plan: how each part of a clip fills the vertical frame.
//!
//! The clip is cut into stretches, each of which sits in one camera shot and
//! shows one person (when the layout follows people). Each stretch gets a layout
//! (the one the person picked, or the one chosen for the kind of video), a crop
//! for each piece of the picture, and the zoom that hides the jump cuts. A
//! stretch that the layout cannot show falls back to the whole picture on blur,
//! and the reason is kept. Nothing here reads or writes a file: the plan is
//! made from a clip and its scan and handed back to be written into the clip file.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::active::{self, Said, Who};
use super::kinds::band_on_black::BandOnBlack;
use super::kinds::full_frame_on_dark::FullFrameOnDark;
use super::kinds::grid_of_four::GridOfFour;
use super::kinds::side_by_side::SideBySide;
use super::kinds::picture_in_picture::PictureInPicture;
use super::kinds::speaker_focus::SpeakerFocus;
use super::kinds::three_up::ThreeUp;
use super::kinds::two_up::TwoUp;
use super::{backdrop, burned};
use super::frames::median;
use super::kinds::full_frame_on_blur::FullFrameOnBlur;
use super::scan::{Face, Scan, TextBox};
use super::settings::{self, Settings, Tuning};
use super::slot::{
    self, Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH, FALLBACK,
};
use super::tracks::{self, Person, Point};
use crate::clips::{Background, ClipFile, Framing, Group, Pad, Part, Rect, Recipe, Several, Shape, Zoom};
use crate::speech::speakers::Voice;
use crate::problem::{Code, Problem};

/// The name the facecam layout goes by in clip files.
pub const FACECAM_LAYOUT: &str = "facecam_above_gameplay";
/// A stretch that follows a person is never cut shorter than this when the person drifts out of the crop.
const LEAST_STRETCH: f64 = 1.0;
/// With the picture over the whole frame, a stretch is aimed at where the face is over its first moments (not at the middle of the whole shot, which a person
/// who moves is far from at the start), and the face keeps this share of its own size as room round it inside the crop.
const AIM_AHEAD: f64 = 1.5 * LEAST_STRETCH;
const AIM_WINDOWS: [f64; 4] = [AIM_AHEAD, LEAST_STRETCH, 0.5 * LEAST_STRETCH, 0.2];
const FACE_MARGIN: f64 = 0.05;
/// ...and it is looked at from this long after a stretch starts, so that a face too big for its room cannot move the crop on again and again.
const LOOK_AFTER: f64 = 0.5;
/// Shots that cannot be framed and are over within this (a transition, a flash) are shown as what is before them: another framing for a moment looks like
/// a fault.
const GLANCE: f64 = 1.0;
/// A zoom smaller than this is not worth making.
const LEAST_ZOOM: f64 = 1.04;

/// The streamer's camera as far as the plan is concerned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraBox {
    /// Its border, in pixels of the clip's video.
    pub rect: Rect,
    /// A person said this is the camera, so it is not searched for again.
    pub confirmed: bool,
    /// The streamer is cut out and laid over the game (see [`Camera::cutout`]).
    pub cutout: bool,
}

/// What the plan came to, for people to read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    /// Seconds of the clip each layout shows.
    pub seconds: BTreeMap<String, f64>,
    /// Stretches that fell back to the whole picture on blur, and why.
    pub fallbacks: Vec<Fallback>,
    /// Things only a person can settle.
    pub asks: Vec<Problem>,
    pub parts: usize,
    /// The most any crop is blown up by.
    pub most_enlarged: f64,
    /// The shots with several people in them, by how many (2, 3, and 4 for four or more): how many there are, and how many of them could not be shown
    /// the way the clip's style asks (the people too small to cut out) and show the whole shot.
    pub groups: BTreeMap<usize, Shots>,
    /// For each number of people (1 for a shot with one person or nobody, then 2, 3 and 4 as above), the longest shot with that many: the moment in its middle (seconds of the source video) and how long it is. A picture
    /// of how such a shot would look is taken there.
    pub group_moments: BTreeMap<usize, (f64, f64)>,
}

/// The shots of a clip with one number of people in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Shots {
    pub shots: usize,
    pub uncut: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fallback {
    /// The time in the source video the stretch starts at.
    pub at: f64,
    pub wanted: String,
    pub reason: String,
}

/// The parts, zooms and layout settings to write into a clip file.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub parts: Vec<Part>,
    pub zooms: Vec<Zoom>,
    pub layout_settings: BTreeMap<String, BTreeMap<String, Value>>,
    /// What it was planned for; written on the clip next to the rest.
    pub planned_for: PlannedFor,
    pub report: Report,
}

/// Where the plan reads from: the clip's scan, the camera (for gaming clips), and what was asked.
pub struct Inputs<'a> {
    pub scan: &'a Scan,
    pub settings: &'a Settings,
    pub content_type: &'a str,
    /// The camera found for a gaming clip, or the one a person confirmed. `None` is "no clean facecam".
    pub camera: Option<CameraBox>,
    /// A layout the person picked for the whole clip.
    pub layout: Option<&'a str>,
    /// Whether a camera is needed: when it is and none is given, the plan asks for one.
    pub wants_camera: bool,
    /// Who talks when, as the speech service told the voices apart; empty when it did not.
    pub voices: &'a [Voice],
}

/// A stretch of the clip in one camera shot.
struct Atom {
    start: f64,
    end: f64,
    shot: usize,
}

/// A stretch with one layout and one crop.
struct Stretch {
    start: f64,
    end: f64,
    shot: usize,
    layout: &'static dyn Layout,
    view: Shown,
    fit: Fit,
    speaker: Option<String>,
    /// Made at the limits of a cut-out (`Layouts::cutout`).
    cut: bool,
}

/// What the layout was shown, kept so that it can be asked again.
#[derive(Clone, Copy)]
struct Shown {
    focus: Option<Area>,
    partner: Option<Area>,
    third: Option<Area>,
    fourth: Option<Area>,
    camera: Option<Camera>,
}

impl Shown {
    /// Nobody in particular: the picture as it is.
    fn nobody(camera: Option<Camera>) -> Self {
        Self { focus: None, partner: None, third: None, fourth: None, camera }
    }
}

/// What a plan reads that does not depend on the style it is made for: who said each word, the people of each camera shot, and the colour grids
/// of the scan. The studio plans one clip dozens of ways and works these out once.
pub struct Shared {
    said: Vec<Said>,
    people: BTreeMap<usize, Vec<Person>>,
    tones: backdrop::Tones,
    /// The settings a plan is made with, for each shape, padding and whole-frame there has been a plan for (the zones are the only thing that differs): made once,
    /// from the settings the first such plan is given, which are those of the clip's one scan (as `people` already assumes).
    tuned: std::sync::Mutex<Vec<(Tuning, std::sync::Arc<Settings>)>>,
}

impl Shared {
    pub fn of(clip: &ClipFile, scan: &Scan, settings: &Settings, voices: &[Voice]) -> Self {
        let mut people: BTreeMap<usize, Vec<Person>> = BTreeMap::new();
        for atom in atoms(clip, scan) {
            people.entry(atom.shot).or_insert_with(|| {
                let (from, to) = scan.shot_span(atom.shot);
                tracks::people(scan, from, to, &settings.people)
            });
        }
        Self {
            said: active::said(&clip.words, voices),
            people,
            tones: backdrop::Tones::of(scan),
            tuned: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// `settings` with the zones of a clip of `shape` whose picture has `pad` round it (see [`settings::Layouts::for_look`]), made the first time it is asked for.
    fn tuned(&self, settings: &Settings, tuning: Tuning) -> std::sync::Arc<Settings> {
        let mut made = self.tuned.lock().expect("planning does not panic");
        if let Some((_, found)) = made.iter().find(|(key, _)| *key == tuning) {
            return found.clone();
        }
        let tuned = std::sync::Arc::new(Settings { layouts: settings.layouts.for_look(tuning), ..settings.clone() });
        made.push((tuning, tuned.clone()));
        tuned
    }
}

pub fn plan(clip: &ClipFile, inputs: &Inputs) -> Plan {
    plan_with(clip, inputs, &Shared::of(clip, inputs.scan, inputs.settings, inputs.voices), false)
}

/// The plan, made with what `Shared::of` worked out once. `lean`: the parts get no backdrop and no burned-in text, which are most of a plan and
/// which the studio's preview does not draw its frames from.
pub fn plan_with(clip: &ClipFile, inputs: &Inputs, shared: &Shared, lean: bool) -> Plan {
    let whole = Look::of(clip).whole;
    let plan = plan_once(clip, inputs, shared, lean, whole);
    if !whole || plan.report.fallbacks.is_empty() {
        return plan;
    }
    // A picture that fills the frame is blown up more (a low-resolution video cannot take it): when that makes shots fall back to the blurred frame that the
    // usual solo picture does not, the clip keeps the usual one, with the room under it, as it was before.
    let usual = plan_once(clip, inputs, shared, lean, false);
    if usual.report.fallbacks.len() < plan.report.fallbacks.len() {
        usual
    } else {
        plan
    }
}

/// The shots of a clip with two, three and four people on screen together, and a moment in the longest piece of each kind of shot (see `Report::groups`
/// and `Report::group_moments`): what a plan would say of them, without making one.
pub fn people_in_shots(clip: &ClipFile, scan: &Scan, settings: &Settings, shared: &Shared) -> Report {
    let mut report = Report::default();
    let mut shots: BTreeMap<usize, usize> = BTreeMap::new();
    let used = used_of_shots(clip, scan);
    for atom in atoms(clip, scan) {
        let first_of_shot = !shots.contains_key(&atom.shot);
        let count = *shots.entry(atom.shot).or_insert_with(|| present(shared.people.get(&atom.shot).map_or(&[][..], Vec::as_slice), used[&atom.shot], settings.scan.face_fps).here.len());
        report.count(count, &atom, first_of_shot);
    }
    report
}

/// The stretch of each camera shot that the clip uses: from the start of its first kept piece of the shot to the end of its last. Who is in the shot is
/// worked out over that (the rest of a long shot may hold other people).
fn used_of_shots(clip: &ClipFile, scan: &Scan) -> BTreeMap<usize, (f64, f64)> {
    let mut used: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
    for atom in atoms(clip, scan) {
        let span = used.entry(atom.shot).or_insert((atom.start, atom.end));
        *span = (span.0.min(atom.start), span.1.max(atom.end));
    }
    used
}

impl Report {
    /// Notes a piece of a camera shot with `people` in it (`first_of_shot`: the first piece of that shot in the clip).
    fn count(&mut self, people: usize, atom: &Atom, first_of_shot: bool) {
        if people >= 2 && first_of_shot {
            self.groups.entry(people.min(4)).or_default().shots += 1;
        }
        // Under 1: the longest piece of a shot with one person, or nobody, in it.
        let longest = self.group_moments.entry(people.clamp(1, 4)).or_insert((0.0, 0.0));
        if atom.end - atom.start > longest.1 {
            *longest = ((atom.start + atom.end) / 2.0, atom.end - atom.start);
        }
    }
}

fn plan_once(clip: &ClipFile, inputs: &Inputs, shared: &Shared, lean: bool, fill: bool) -> Plan {
    let scan = inputs.scan;
    let size = (f64::from(scan.width), f64::from(scan.height));
    // The zones are those of the clip's shape, with the card's padding when it has one: the layouts read nothing else of either.
    let look = Look::of(clip);
    let tuning = Tuning { shape: look.shape, room: look.pad.has_room(), whole: fill, window: look.frame.and_then(Framing::window), cutout: false, inset: look.frame.and_then(Framing::inset), bare: fill && inputs.content_type == "gaming" };
    let tuned = shared.tuned(inputs.settings, tuning);
    let settings = &*tuned;
    // The same with the limits of people cut out of a shot with several in it.
    let cut = shared.tuned(inputs.settings, Tuning { cutout: true, ..tuning });
    // Everything is worked out in pixels of the part that was scanned; the file gets pixels of the video.
    let to_video = f64::from(clip.video.width) / size.0;
    let camera = inputs
        .camera
        .map(|camera| camera_in(scan, Area::from(camera.rect).scaled(1.0 / to_video), camera.cutout));
    let mut report = Report::default();
    let (said, people) = (&shared.said, &shared.people);
    let mut stretches: Vec<Stretch> = Vec::new();
    // Who is in each camera shot, and the shots that could not be shown as asked.
    let mut shots: BTreeMap<usize, Present> = BTreeMap::new();
    let mut uncut = std::collections::BTreeSet::new();
    let used = used_of_shots(clip, scan);
    // The pieces since the last that could be framed, and why each could not; `true` for one with nobody in it.
    let mut unframed: Vec<(Atom, Fallback, bool)> = Vec::new();
    // A title card of the source's own is not to be cropped: the clean look shows the whole picture while one is on.
    let cards = if clip.clean() { title_cards(scan) } else { Vec::new() };
    for atom in split_at(atoms(clip, scan), &cards) {
        let people = people.get(&atom.shot).map_or(&[][..], Vec::as_slice);
        let wanted = preferred(clip, inputs, atom.start, camera.is_some());
        let ground = Ground { atom: &atom, people, said, size, camera, settings, groups: inputs.content_type != "gaming" };
        // A shot with several people in it is shown the way the style says for that many; a shot with one person, and any shot of a clip with no such
        // choice, in the clip's usual frame. Who is in a camera shot is worked out once for the whole shot, so that the pieces a jump cut makes of it
        // are all shown the same way.
        let first_of_shot = !shots.contains_key(&atom.shot);
        let Present { here, seldom } = shots.entry(atom.shot).or_insert_with(|| present(people, used[&atom.shot], settings.scan.face_fps)).clone();
        let chosen = look.several.of(here.len()).zip(slot::find(&wanted));
        report.count(here.len(), &atom, first_of_shot);
        let made = if let Some((group, layout)) = chosen {
            let noted = report.fallbacks.len();
            let made = grouped(group, &here, &ground, &Ground { settings: &cut, ..ground }, layout, &mut report.fallbacks);
            // A shot counts once as not shown the way it was asked, however many pieces of it are in the clip.
            if report.fallbacks.len() > noted && uncut.insert(atom.shot) {
                report.groups.entry(here.len().min(4)).or_default().uncut += 1;
            }
            made
        } else if let (false, false, [alone], Some(layout)) = (look.several.is_empty(), seldom, here.as_slice(), slot::find(&wanted)) {
            // One person in the shot, in a clip whose style says how the shots with several are shown: the one-person frame on that person, when whatever else
            // was taken for a face is small or over them (a picture on the wall, someone far behind). Someone of a size who is only found now and then (a
            // face in profile) is still there: the picture follows whoever talks, as it always did.
            stretches_of(layout, &Ground { people: std::slice::from_ref(&people[*alone]), ..ground }, &mut report.fallbacks)
        } else {
            // A frame with several people (of a clip from before the choice by shot) is used only where that many are on screen together; anywhere else the usual frame is.
            let several = look.frame.and_then(|frame| several(frame, &ground, &mut report.fallbacks));
            match (several, slot::find(&wanted)) {
                (Some(made), _) => Ok(made),
                (None, Some(layout)) => stretches_of(layout, &ground, &mut report.fallbacks),
                (None, None) => Err(format!("there is no layout called \"{wanted}\"")),
            }
        };
        let middle = (atom.start + atom.end) / 2.0;
        let card = cards.iter().find(|card| card.from <= middle && middle < card.to);
        if made.is_ok() {
            show_unframed(&mut unframed, &mut stretches, &mut report.fallbacks, size, settings);
        }
        match made {
            // (No fallback is noted: the usual picture would crop the card as well, and `plan_with` counts those.)
            Ok(made) if card.is_some_and(|card| made.iter().any(|stretch| card.cut_by(stretch))) => stretches.push(whole(&atom, size, settings)),
            Ok(made) => stretches.extend(made),
            Err(reason) => {
                let nobody = card.is_none() && people.iter().all(|person| person.usual(atom.start, atom.end).is_none());
                let fallback = Fallback { at: atom.start, wanted, reason };
                unframed.push((atom, fallback, nobody));
            }
        }
    }
    show_unframed(&mut unframed, &mut stretches, &mut report.fallbacks, size, settings);
    settle(&mut stretches, size, (settings, &cut), &mut report);
    let zones = zones_of(&stretches, settings);
    let (parts, zooms) = (
        parts_of(clip, &stretches, people, (scan, &shared.tones), to_video, &settings.layouts, lean),
        if clip.clean() { punched(clip, &stretches, to_video) } else { zooms_of(clip, &stretches, scan) },
    );
    let layout_settings = layout_settings_of(&stretches, &zones, inputs.camera, &look, &settings.layouts);
    let planned_for = PlannedFor { version: PLAN_VERSION, look };
    if inputs.wants_camera && camera.is_none() {
        report.asks.push(
            Problem::new(
                Code::NoFacecam,
                format!("No clean facecam was found in clip {}.", clip.id),
            )
            .fix("Draw a box around the streamer's camera.")
            .about(clip.id.clone()),
        );
    }
    for stretch in &stretches {
        *report
            .seconds
            .entry(stretch.layout.name().to_string())
            .or_default() += stretch.end - stretch.start;
        report.most_enlarged = report.most_enlarged.max(stretch.fit.enlargement);
    }
    report.parts = parts.len();
    Plan {
        parts,
        zooms,
        layout_settings,
        planned_for,
        report,
    }
}

/// Puts the pieces of `run`, which could not be framed, after `stretches`. A run with nobody in it that is over in less than `GLANCE` keeps the
/// framing of who was talking before it: a transition or a glance of the source's own, and a change of layout for so short a time is a flash. Any
/// other is shown whole, each of its pieces.
fn show_unframed(run: &mut Vec<(Atom, Fallback, bool)>, stretches: &mut Vec<Stretch>, fallbacks: &mut Vec<Fallback>, size: (f64, f64), settings: &Settings) {
    let mut end = stretches.last().filter(|last| last.layout.name() == SpeakerFocus.name()).map(|last| last.end);
    let mut long = 0.0;
    for (atom, _, nobody) in run.iter() {
        // A piece after a jump cut does not go on from the one before it.
        end = end.filter(|end| *nobody && (atom.start - end).abs() < 1e-6).map(|_| atom.end);
        long += atom.end - atom.start;
    }
    match (end, stretches.last_mut()) {
        (Some(end), Some(last)) if long < GLANCE => {
            last.end = end;
            run.clear();
        }
        _ => {
            for (atom, fallback, _) in run.drain(..) {
                fallbacks.push(fallback);
                stretches.push(whole(&atom, size, settings));
            }
        }
    }
}

/// The layout wanted at `time`: the one a person picked for the clip or for the part, else the one chosen for the kind of video.
fn preferred(clip: &ClipFile, inputs: &Inputs, time: f64, has_camera: bool) -> String {
    if let Some(name) = inputs.layout {
        return name.to_string();
    }
    // A frame that shows the picture in one piece is its layout.
    if let Some(recipe) = &clip.recipe {
        if let Some(name) = recipe.frame.and_then(|frame| single_layout(frame, recipe.bg == Some(Background::Blur))) {
            return name.to_string();
        }
    }
    if let Some(part) = picked_part(clip, time) {
        return part.layout.clone();
    }
    let name = match inputs.content_type {
        "gaming" if has_camera => FACECAM_LAYOUT,
        // No camera in the stream: the whole game on a dark canvas with the title above it (nothing is blurred, nothing is covered).
        "gaming" => "full_frame_on_dark",
        _ => "speaker_focus",
    };
    name.to_string()
}

/// The layout of a frame that shows the picture in one piece (`blur`: with a blurred copy of it behind).
fn single_layout(frame: Framing, blur: bool) -> Option<&'static str> {
    match (frame, blur) {
        // The window frames are the solo crop in a window (`settings::Zones::window_height`).
        (Framing::Solo | Framing::Tall | Framing::Square | Framing::Close | Framing::Head, _) => Some(SpeakerFocus.name()),
        (Framing::Centered, false) => Some(BandOnBlack.name()),
        (Framing::Wide, false) => Some(FullFrameOnDark.name()),
        (Framing::Centered | Framing::Wide, true) => Some(FALLBACK),
        _ => None,
    }
}

/// What a clip's style says about the frame, for planning: the shape, the card's padding, and the frame wanted. A clip with no style has the
/// usual ones, and its plan is as it always was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub shape: Shape,
    pub pad: Pad,
    #[serde(default)]
    pub frame: Option<Framing>,
    /// The captions are off, or over the picture (see `Recipe::captions_on_picture`): the solo picture fills the frame. Written on a clip only when it is so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
    /// How the shots with two, three and four people in them are shown. Written on a clip only when its style says.
    #[serde(default, skip_serializing_if = "Several::is_empty_ref")]
    pub several: Several,
}

impl Look {
    pub fn of(clip: &ClipFile) -> Self {
        Self::of_recipe(clip.recipe.as_ref())
    }

    pub fn of_recipe(recipe: Option<&Recipe>) -> Self {
        recipe.map_or_else(Self::default, |recipe| Self {
            shape: recipe.shape(),
            pad: recipe.padding(),
            frame: recipe.frame,
            whole: recipe.fills_frame(),
            several: recipe.several,
        })
    }
}

/// What a clip's layouts were planned for, kept on the clip file (and in no render's fingerprint): the version of the planning and the look of
/// the frame. A clip planned by an older version, or for another look than its style says now, is planned again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PlannedFor {
    pub version: u32,
    pub look: Look,
}

/// The version of the planning: raised when a plan holds something an older one lacked, so that clips planned before are planned again (1: the room
/// for the title, the captions and a sticker is kept in each layout's settings).
const PLAN_VERSION: u32 = 1;

/// What a clip says it was planned for when its parts stand as they are for `recipe`: a clip that says so is not planned again.
pub fn planned_for(recipe: Option<&Recipe>) -> PlannedFor {
    PlannedFor { version: PLAN_VERSION, look: Look::of_recipe(recipe) }
}

/// Whether the clip's layouts were planned for what its style says about the frame (its shape, padding and frame): they are not when the
/// style was put on after they were planned, or changed since.
pub fn planned_for_style(clip: &ClipFile, recipe: Option<&Recipe>) -> bool {
    let wanted = Look::of_recipe(recipe);
    clip.planned_for.is_some_and(|planned| planned.version == PLAN_VERSION && planned.look == wanted)
}

/// The layout that most of the clip is shown with now, of those that show the picture in one piece: what a plan for a new shape or padding
/// keeps as the clip's usual frame.
pub fn usual_layout(clip: &ClipFile) -> &'static str {
    [SpeakerFocus.name(), BandOnBlack.name(), FullFrameOnDark.name(), FALLBACK]
        .into_iter()
        .max_by_key(|name| clip.parts.iter().filter(|part| part.layout == *name).count())
        .filter(|name| clip.parts.iter().any(|part| part.layout == *name))
        .unwrap_or(BandOnBlack.name())
}

/// Where the room for a sticker starts (a share of the frame's height: under the app's own marks at the top), and the least height it is worth having.
const STICKER_TOP: f64 = 140.0 / 1920.0;
const STICKER_LEAST: f64 = 230.0 / 1920.0;
/// How far hair reaches over a face's box (a share of its height).
const HAIR: f64 = 0.3;

/// The part a person picked the layout of, that holds `time`.
fn picked_part(clip: &ClipFile, time: f64) -> Option<&Part> {
    clip.parts
        .iter()
        .rfind(|part| part.start <= time + 1e-6)
        .filter(|part| part.picked)
}

/// The kept stretches of the clip, cut at each camera cut.
fn atoms(clip: &ClipFile, scan: &Scan) -> Vec<Atom> {
    let mut atoms = Vec::new();
    // In the order of the video, not of the clip: the parts of the layout hold from one moment of the video to the next.
    let mut kept = clip.kept.clone();
    kept.sort_by(|a, b| a.start.total_cmp(&b.start));
    for span in &kept {
        let mut from = span.start;
        for &cut in scan
            .cuts
            .iter()
            .filter(|&&cut| cut > span.start + 1e-6 && cut < span.end - 1e-6)
        {
            atoms.push(Atom {
                start: from,
                end: cut,
                shot: scan.shot_at(from),
            });
            from = cut;
        }
        atoms.push(Atom {
            start: from,
            end: span.end,
            shot: scan.shot_at(from),
        });
    }
    atoms
}

/// Lines of text at least this tall (a share of the picture's height) and wide (of its width) are a title card's, not a caption's or a logo's.
const CARD_TALL: f32 = 0.08;
const CARD_WIDE: f32 = 0.25;
/// A line seen at one place in this share of the looks read for text, or more, is part of the set (a sign, a poster), not a card.
const CARD_SET: f64 = 0.35;
/// With fewer looks than this there is no telling a card from the set.
const CARD_LOOKS: usize = 6;
/// A card is taken to be on this long before the first look that shows it and after the last (they are a second apart), and to start
/// or end at a camera cut this near.
const CARD_PAD: f64 = 0.75;
const CARD_SNAP: f64 = 1.5;

/// A title card the source puts on its own picture: when, in seconds of the source, and where its lines are, in pixels of the scanned video.
struct Card {
    from: f64,
    to: f64,
    lines: Vec<Area>,
}

impl Card {
    /// Whether the picture of `stretch` leaves out any of the card.
    fn cut_by(&self, stretch: &Stretch) -> bool {
        stretch.fit.crops.get("picture").is_some_and(|crop| self.lines.iter().any(|line| crop.holds(line) < 0.95))
    }
}

/// The title cards of the scanned video: large text that is there in two looks in a row (a second or more) and is not there most of the
/// time. Found only where text can be read (`Sample::texts`).
fn title_cards(scan: &Scan) -> Vec<Card> {
    let looks: Vec<_> = scan.samples.iter().filter_map(|sample| Some((sample.t, sample.texts.as_ref()?))).collect();
    if looks.len() < CARD_LOOKS {
        return Vec::new();
    }
    let (width, height) = (scan.width as f32, scan.height as f32);
    let middle = |line: &TextBox| (line.x + line.width / 2.0, line.y + line.height / 2.0);
    let of_the_set = |line: &TextBox| {
        let here = middle(line);
        let seen = looks
            .iter()
            .filter(|(_, lines)| lines.iter().any(|other| (middle(other).0 - here.0).abs() < 0.1 * width && (middle(other).1 - here.1).abs() < 0.1 * height))
            .count();
        seen as f64 >= CARD_SET * looks.len() as f64
    };
    let big: Vec<(f64, Vec<Area>)> = looks
        .iter()
        .map(|&(t, lines)| {
            let lines = lines
                .iter()
                .filter(|line| line.height >= CARD_TALL * height && line.width >= CARD_WIDE * width && !of_the_set(line))
                .map(|line| Area::new(f64::from(line.x), f64::from(line.y), f64::from(line.width), f64::from(line.height)))
                .collect();
            (t, lines)
        })
        .collect();
    let near_cut = |t: f64| scan.cuts.iter().copied().filter(|cut| (cut - t).abs() <= CARD_SNAP).min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()));
    big.split(|(_, lines)| lines.is_empty())
        .filter(|run| run.len() >= 2)
        .map(|run| {
            let (first, last) = (run[0].0, run[run.len() - 1].0);
            Card {
                from: near_cut(first).filter(|cut| *cut <= first).unwrap_or(first - CARD_PAD),
                to: near_cut(last).filter(|cut| *cut >= last).unwrap_or(last + CARD_PAD),
                lines: run.iter().flat_map(|(_, lines)| lines.iter().copied()).collect(),
            }
        })
        .collect()
}

/// `atoms`, cut as well where a card comes on and goes off; no piece shorter than a glance is made of it.
fn split_at(atoms: Vec<Atom>, cards: &[Card]) -> Vec<Atom> {
    const LEAST: f64 = 0.3;
    let mut pieces = Vec::new();
    for atom in atoms {
        let mut from = atom.start;
        for edge in cards.iter().flat_map(|card| [card.from, card.to]) {
            if edge > from + LEAST && edge < atom.end - LEAST {
                pieces.push(Atom { start: from, end: edge, shot: atom.shot });
                from = edge;
            }
        }
        pieces.push(Atom { start: from, ..atom });
    }
    pieces
}

/// The camera with the face seen in it.
fn camera_in(scan: &Scan, border: Area, cutout: bool) -> Camera {
    let inside: Vec<&Face> = scan
        .samples
        .iter()
        .flat_map(|sample| sample.faces.iter())
        .filter(|face| {
            let (x, y) = face.centre();
            x > border.x && x < border.right() && y > border.y && y < border.bottom()
        })
        .collect();
    let of = |value: fn(&Face) -> f32| {
        median(
            &mut inside
                .iter()
                .map(|face| f64::from(value(face)))
                .collect::<Vec<f64>>(),
        )
    };
    let face = (!inside.is_empty()).then(|| {
        Area::new(
            of(|face| face.x),
            of(|face| face.y),
            of(|face| face.width),
            of(|face| face.height),
        )
    });
    Camera {
        border,
        face,
        subtitles: subtitle_span(scan, border),
        cutout,
    }
}

/// The span of the picture, left to right, that the game's subtitles take in the scanned clip: where lines of two words or more, wide
/// enough to be a sentence, sit in the lower part of the picture near its middle (a HUD's numbers, a score or a name tag are not subtitles)
/// outside the camera. The most that most of them need: the 10th to the 90th percentile of the lines' edges, so that one stray line
/// does not widen it; `None` when fewer than two looks have a subtitle.
fn subtitle_span(scan: &Scan, camera: Area) -> Option<(f64, f64)> {
    let (width, height) = (f64::from(scan.width), f64::from(scan.height));
    let mut lefts: Vec<f64> = Vec::new();
    let mut rights: Vec<f64> = Vec::new();
    for sample in &scan.samples {
        let Some(lines) = &sample.texts else { continue };
        let own: Vec<(f64, f64)> = lines
            .iter()
            .filter(|line| line.words >= 2 && f64::from(line.width) >= 0.10 * width && line.width >= 3.0 * line.height)
            .filter(|line| {
                let (cx, cy) = (f64::from(line.x + line.width / 2.0), f64::from(line.y + line.height / 2.0));
                cy >= 0.55 * height
                    && (0.28 * width..=0.72 * width).contains(&cx)
                    && !(cx > camera.x && cx < camera.right() && cy > camera.y && cy < camera.bottom())
            })
            .map(|line| (f64::from(line.x), f64::from(line.x + line.width)))
            .collect();
        if own.is_empty() {
            continue;
        }
        lefts.push(own.iter().map(|l| l.0).fold(f64::MAX, f64::min));
        rights.push(own.iter().map(|l| l.1).fold(0.0, f64::max));
    }
    if lefts.len() < 2 {
        return None;
    }
    let percentile = |values: &mut Vec<f64>, p: f64| {
        values.sort_by(f64::total_cmp);
        values[((values.len() - 1) as f64 * p).round() as usize]
    };
    Some((percentile(&mut lefts, 0.1), percentile(&mut rights, 0.9)))
}

/// What a stretch of one camera shot is made from: the shot, the people found in it, what they said, the picture's size, the camera and the settings.
#[derive(Clone, Copy)]
struct Ground<'a> {
    atom: &'a Atom,
    people: &'a [Person],
    said: &'a [Said],
    size: (f64, f64),
    camera: Option<Camera>,
    settings: &'a Settings,
    /// Whether a shot with a group of people in it is framed by who talks. Not in a gaming video: its faces are the game's characters.
    groups: bool,
}

impl Ground<'_> {
    /// How `layout` shows `shown` from `start` to `end`, or why it cannot.
    fn stretch(&self, layout: &'static dyn Layout, (start, end): (f64, f64), shown: Shown, speaker: Option<String>, allow_zoom: bool) -> Result<Stretch, Reason> {
        let (size, settings) = (self.size, self.settings);
        let fit = layout.fit(&View {
            width: size.0,
            height: size.1,
            focus: shown.focus,
            partner: shown.partner,
            third: shown.third,
            fourth: shown.fourth,
            camera: shown.camera,
            allow_zoom,
            settings: &settings.layouts,
        })?;
        // A title that would sit over a face is a layout that has no room for it.
        if !allow_zoom && !layout.title_clear(&fit, &settings.layouts) {
            return Err(Reason::NoRoom);
        }
        Ok(Stretch {
            start,
            end,
            shot: self.atom.shot,
            layout,
            view: shown,
            fit,
            speaker,
            cut: settings.layouts.cutout,
        })
    }

    /// The face of `person` as a box over `span`, in pixels of the picture.
    fn box_at(&self, person: usize, (from, to): (f64, f64)) -> Option<Area> {
        self.people[person].usual(from, to).map(|point| box_of(&point))
    }
}

/// The stretches `layout` makes of the shot, or why it cannot. Where several people are in the shot, who is shown (one, two, the whole
/// group) is decided beat by beat ([`active::beats`]); a beat that cannot be shown as wanted is shown wide, and noted in `notes`.
fn stretches_of(layout: &'static dyn Layout, ground: &Ground, notes: &mut Vec<Fallback>) -> Result<Vec<Stretch>, String> {
    let Ground { atom, people, said, size, camera, settings, groups } = *ground;
    let show = |layout: &'static dyn Layout,
                start: f64,
                end: f64,
                (focus, partner): (Option<Area>, Option<Area>),
                speaker: Option<String>|
     -> Result<Stretch, Reason> {
        ground.stretch(layout, (start, end), Shown { focus, partner, ..Shown::nobody(camera) }, speaker, true)
    };
    // A layout that shows the whole picture still frames who is talking when the shot holds a group.
    // In a wide window: whoever is most in the shot, who is the one shown close when the shot is not shown whole.
    let lead = (layout.follows_person() && settings.layouts.zones.wide_window() && !people.is_empty())
        .then(|| (0..people.len()).max_by(|a, b| people[*a].share.total_cmp(&people[*b].share)).expect("there are people"));
    let framing_people = if lead.is_some() {
        false
    } else if layout.follows_person() {
        people.len() >= 2
    } else {
        groups && layout.frames_groups() && people.len() >= GROUP_FROM
    };
    // A window stays a window through the clip: a shot with nobody in it, or one it cannot show close, is the middle of the picture in the window.
    let windowed = layout.follows_person() && settings.layouts.zones.windowed();
    let middle = |start: f64, end: f64| show(&SpeakerFocus, start, end, (None, None), None);
    let result = (|| -> Result<Vec<Stretch>, Reason> {
        if layout.follows_person() && people.is_empty() {
            return if windowed { Ok(vec![middle(atom.start, atom.end)?]) } else { Err(Reason::NoFace) };
        }
        // A wide window shows a shot with several people in it whole, as the camera has it: nobody is cut out of a two-shot. One person (and whatever else was
        // taken for a face now and then, or over that person) is shown close.
        if lead.is_some() {
            let span = (atom.start, atom.end);
            let mut there: Vec<Area> = Vec::new();
            for person in (0..people.len()).filter(|&person| presence(&people[person], span, settings.scan.face_fps) >= TOGETHER) {
                if let Some(face) = ground.box_at(person, span).filter(|face| there.iter().all(|other| !other.overlaps(face))) {
                    there.push(face);
                }
            }
            if there.len() >= 2 {
                return Ok(vec![middle(atom.start, atom.end)?]);
            }
        }
        if !framing_people && !layout.follows_person() {
            return Ok(vec![show(layout, atom.start, atom.end, (None, None), None)?]);
        }
        let beats = if framing_people {
            active::beats(
                people,
                said,
                (atom.start, atom.end),
                &settings.speaker,
            )
        } else {
            vec![active::Beat {
                start: atom.start,
                end: atom.end,
                who: Who::One(lead.unwrap_or(0)),
            }]
        };
        let face_fit = settings.layouts.speaker_focus.face_fit;
        let wide_layout: &'static dyn Layout = if layout.follows_person() { &BandOnBlack } else { layout };
        let mut made = Vec::new();
        for beat in beats {
            let (start, end) = (beat.start, beat.end);
            let label = |person: usize| (people.len() > 1).then(|| position_name(person, people.len()));
            // A layout that follows people crops tall; one that shows the picture in a band crops the band's shape, so that the title
            // and the captions stay where they are through the clip.
            let close = |person: usize| {
                follow(
                    &people[person],
                    (start, end),
                    label(person),
                    &|start, end, face, label| {
                        if layout.follows_person() {
                            show(&SpeakerFocus, start, end, (face, None), label)
                        } else {
                            let part = face.map(|face| band_crop(&face, size, settings));
                            show(layout, start, end, (part, None), label)
                        }
                    },
                    face_fit,
                    settings.layouts.zones.holds_whole_face(),
                )
            };
            // Everyone at once in a window: all of them when one crop holds them, else whoever is most in the shot, close.
            let everyone = || -> Result<Vec<Stretch>, Reason> {
                let all = (0..people.len()).filter_map(|person| ground.box_at(person, (start, end))).reduce(Area::union);
                let most = (0..people.len()).max_by(|a, b| people[*a].share.total_cmp(&people[*b].share)).expect("there are people");
                all.ok_or(Reason::NoFace)
                    .and_then(|all| show(&SpeakerFocus, start, end, (Some(all), None), None))
                    .map(|stretch| vec![stretch])
                    .or_else(|_| close(most))
            };
            let wide = || {
                if windowed {
                    return middle(start, end);
                }
                let focus = (people.len() >= settings.speaker.group)
                    .then(|| cluster(people, (start, end), size, settings))
                    .flatten();
                show(wide_layout, start, end, (focus, None), None)
            };
            let shown = match beat.who {
                Who::One(person) => close(person),
                Who::Pair(top, bottom) => match (
                    people[top].usual(start, end),
                    people[bottom].usual(start, end),
                ) {
                    (Some(first), Some(second)) => show(
                        &TwoUp,
                        start,
                        end,
                        (Some(box_of(&first)), Some(box_of(&second))),
                        Some(format!(
                            "{} and {}",
                            position_name(top, people.len()),
                            position_name(bottom, people.len())
                        )),
                    )
                    .map(|stretch| vec![stretch])
                    .or_else(|_| close(top)),
                    _ => close(top),
                },
                Who::Everyone if windowed => everyone(),
                Who::Everyone => wide().map(|stretch| vec![stretch]),
            };
            match shown {
                Ok(stretches) => made.extend(stretches),
                // A beat that cannot be shown the way it was wanted is shown wide, which shows everyone; the whole atom fails only
                // when even that cannot be done.
                Err(reason) if framing_people => {
                    notes.push(Fallback {
                        at: start,
                        wanted: layout.name().to_string(),
                        reason: reason.to_string(),
                    });
                    made.push(wide()?);
                }
                Err(reason) => return Err(reason),
            }
        }
        Ok(made)
    })();
    let result = match result {
        Err(reason) if windowed => {
            notes.push(Fallback { at: atom.start, wanted: layout.name().to_string(), reason: reason.to_string() });
            middle(atom.start, atom.end).map(|stretch| vec![stretch])
        }
        other => other,
    };
    result.map_err(|reason| reason.to_string())
}

/// A person is on screen for a stretch when their face was found in at least this share of the looks in it.
const TOGETHER: f64 = 0.6;

/// How much of a stretch a person's face was found in, 0 to 1 (faces are looked for `fps` times a second).
fn presence(person: &Person, (start, end): (f64, f64), fps: f64) -> f64 {
    let seen = person
        .track
        .iter()
        .filter(|point| point.t >= start - 1e-6 && point.t < end)
        .count() as f64;
    (seen / ((end - start) * fps).max(1.0)).min(1.0)
}

/// The stretches that show several people at once (`frame`: split, picture in picture or trio) for a stretch of the clip in one camera shot,
/// when that many people are really on screen together in it: two for split and picture in picture, three for trio. `None` when they are not,
/// or when the layout cannot show them as they are, and then the usual frame is used (a second person is never made up).
fn several(frame: Framing, ground: &Ground, notes: &mut Vec<Fallback>) -> Option<Vec<Stretch>> {
    if !frame.shows_several() {
        return None;
    }
    let here = together(frame, ground)?;
    let made = match frame {
        Framing::Pip => picture_in_picture(ground, &here),
        _ => stacked(frame, ground, &here),
    };
    match made {
        Ok(made) => Some(made),
        Err(reason) => {
            notes.push(Fallback {
                at: ground.atom.start,
                wanted: frame.name().to_string(),
                reason: reason.to_string(),
            });
            None
        }
    }
}

/// The people on screen together in the whole shot, most in the shot first, when there are as many as `frame` shows: two for split and picture in
/// picture, exactly three for trio.
fn together(frame: Framing, ground: &Ground) -> Option<Vec<usize>> {
    let (people, span) = (ground.people, (ground.atom.start, ground.atom.end));
    let mut here: Vec<usize> = (0..people.len())
        .filter(|&person| presence(&people[person], span, ground.settings.scan.face_fps) >= TOGETHER)
        .filter(|&person| ground.box_at(person, span).is_some())
        .collect();
    here.sort_by(|a, b| people[*b].share.total_cmp(&people[*a].share));
    let wanted = if frame == Framing::Trio { 3 } else { 2 };
    (here.len() >= wanted && !(frame == Framing::Trio && here.len() > wanted)).then_some(here)
}

/// Whoever talks fills the frame, and the person nearest them in the picture sits in a round window, beat by beat.
fn picture_in_picture(ground: &Ground, here: &[usize]) -> Result<Vec<Stretch>, Reason> {
    let Ground { atom, people, said, camera, settings, .. } = *ground;
    let beats = active::beats(people, said, (atom.start, atom.end), &settings.speaker);
    let mut made = Vec::new();
    for beat in beats {
        let (start, end) = (beat.start, beat.end);
        // With crosstalk, or nobody to be told, the person most in the shot talks.
        let talker = match beat.who {
            Who::One(person) | Who::Pair(person, _) if here.contains(&person) => person,
            _ => here[0],
        };
        let (mx, _) = ground.box_at(talker, (start, end)).ok_or(Reason::NoFace)?.centre();
        // The window shows the person nearest the talker in the picture.
        let other = *here
            .iter()
            .filter(|&&person| person != talker)
            .min_by(|a, b| {
                let near = |person: &&usize| ground.box_at(**person, (start, end)).map_or(f64::MAX, |face| (face.centre().0 - mx).abs());
                near(a).total_cmp(&near(b))
            })
            .ok_or(Reason::NoFace)?;
        let window = ground.box_at(other, (start, end)).ok_or(Reason::NoFace)?;
        let label = Some(format!("{} and {}", position_name(talker, people.len()), position_name(other, people.len())));
        made.extend(follow(
            &people[talker],
            (start, end),
            label,
            &|from, to, face, label| ground.stretch(&PictureInPicture, (from, to), Shown { focus: face, partner: Some(window), ..Shown::nobody(camera) }, label, false),
            settings.layouts.speaker_focus.face_fit,
            false,
        )?);
    }
    Ok(made)
}

/// Two or three people one above the other (split, trio), left to right in the picture as top to bottom, for the whole shot.
fn stacked(frame: Framing, ground: &Ground, here: &[usize]) -> Result<Vec<Stretch>, Reason> {
    let (atom, people, camera) = (ground.atom, ground.people, ground.camera);
    let span = (atom.start, atom.end);
    let wanted = if frame == Framing::Trio { 3 } else { 2 };
    let left = |person: &usize| people[*person].usual(span.0, span.1).map_or(0.0, |point| point.x);
    let mut ids: Vec<usize> = here.iter().copied().take(wanted).collect();
    ids.sort_by(|a, b| left(a).total_cmp(&left(b)));
    let faces: Vec<Area> = ids.iter().map(|&person| ground.box_at(person, span).ok_or(Reason::NoFace)).collect::<Result<_, _>>()?;
    let label = Some(ids.iter().map(|&person| position_name(person, people.len())).collect::<Vec<_>>().join(", "));
    let (layout, third): (&'static dyn Layout, Option<Area>) = if frame == Framing::Trio { (&ThreeUp, Some(faces[2])) } else { (&TwoUp, None) };
    Ok(vec![ground.stretch(layout, span, Shown { focus: Some(faces[0]), partner: Some(faces[1]), third, fourth: None, camera }, label, false)?])
}

/// Who is in a camera shot.
#[derive(Debug, Clone, PartialEq, Default)]
struct Present {
    /// The people on screen together, most in the shot first.
    here: Vec<usize>,
    /// Someone else of a size with them was found, but only now and then (a face in profile, say): not counted, and not ruled out either.
    seldom: bool,
}

/// The people on screen together in a camera shot (`span`: the stretch of it the clip uses), most in the shot first: those whose faces are there for most of it and are
/// of a size with the biggest (a face in a picture on the wall, or someone far behind, is not one of the people of the shot), each once.
fn present(people: &[Person], span: (f64, f64), fps: f64) -> Present {
    // Against whoever was found most often: a short shot has few looks, and those right at a cut are left out.
    let seen = |person: &Person| person.track.iter().filter(|point| point.t >= span.0 - 1e-6 && point.t < span.1).count() as f64;
    // ...and never against more looks than the shot has (a track that holds two heads, one behind the other, has two finds at a look).
    let most = people.iter().map(seen).fold(0.0, f64::max).min(((span.1 - span.0) * fps).max(1.0));
    let often = |person: usize| most > 0.0 && seen(&people[person]) / most >= THERE;
    let mut found: Vec<(usize, Area)> = (0..people.len()).filter_map(|person| Some((person, box_of(&people[person].usual(span.0, span.1)?)))).collect();
    found.sort_by(|a, b| people[b.0].share.total_cmp(&people[a.0].share));
    let tallest = found.iter().filter(|(person, _)| often(*person)).map(|(_, face)| face.height).fold(0.0, f64::max);
    let mut kept: Vec<(usize, Area)> = Vec::new();
    let mut seldom = false;
    // Those found often first, so that a face found now and then is measured against them.
    for (person, face) in found.iter().filter(|(person, _)| often(*person)).chain(found.iter().filter(|(person, _)| !often(*person))) {
        if face.height < tallest * OF_A_SIZE || kept.iter().any(|(_, other)| other.overlaps(face)) {
            continue;
        }
        if often(*person) {
            kept.push((*person, *face));
        } else {
            seldom = true;
        }
    }
    Present { here: kept.into_iter().map(|(person, _)| person).collect(), seldom }
}

/// A person is one of the people of a shot when their face was found this often against whoever was found most in it: the small faces of a wide shot are
/// not found at every look.
const THERE: f64 = 0.4;
/// A face this share of the tallest in the shot, or more, is one of its people.
const OF_A_SIZE: f64 = 0.5;

/// A shot with several people (`here`) shown the way the style says for that many. `cut` is the ground with the limits of a cut-out. When the people cannot
/// be cut out (too small even enlarged as far as a cut-out goes), the shot is shown whole and the reason is noted: never without a word.
fn grouped(group: Group, here: &[usize], ground: &Ground, cut: &Ground, layout: &'static dyn Layout, notes: &mut Vec<Fallback>) -> Result<Vec<Stretch>, String> {
    // A frame that shows the whole picture has always had its own rule for a shot of three or more: the band shows who is talking (a close band, two people,
    // the whole group when they talk over each other), and the picture on a blurred copy stays whole. Speaker only is that rule, unchanged, so that a clip
    // styled before the choice existed looks as it did.
    if group == Group::Speaker && here.len() >= GROUP_FROM && !layout.follows_person() {
        return stretches_of(layout, ground, notes);
    }
    let made = match (group, here.len()) {
        (Group::Speaker, _) => Some(speaker_only(cut, here, layout)),
        (Group::Stacked, 2 | 3) | (Group::Side, 2) | (Group::Grid, 4) => Some(cells(group, cut, here)),
        (Group::Pip, 2) => Some(picture_in_picture(cut, here)),
        // The whole shot, and a choice that is not for this many people.
        _ => None,
    };
    match made {
        Some(Ok(made)) => return Ok(made),
        Some(Err(reason)) => notes.push(Fallback { at: ground.atom.start, wanted: group.name().to_string(), reason: reason.to_string() }),
        None => {}
    }
    whole_shot(ground, layout).map(|stretch| vec![stretch]).map_err(|reason| reason.to_string())
}

/// The whole shot as the camera has it: in the clip's own frame when that shows the whole picture (or is a wide window, which holds it), else as a band.
fn whole_shot(ground: &Ground, layout: &'static dyn Layout) -> Result<Stretch, Reason> {
    let span = (ground.atom.start, ground.atom.end);
    let wide: &'static dyn Layout = if !layout.follows_person() {
        layout
    } else if ground.settings.layouts.zones.wide_window() {
        &SpeakerFocus
    } else {
        &BandOnBlack
    };
    ground.stretch(wide, span, Shown::nobody(ground.camera), None, true)
}

/// Only whoever is talking, in the clip's one-person frame, beat by beat: the picture moves when another of the people talks. With crosstalk, or nobody to
/// be told, it stays on whoever talked last (the person most in the shot, at its start).
fn speaker_only(ground: &Ground, here: &[usize], layout: &'static dyn Layout) -> Result<Vec<Stretch>, Reason> {
    let Ground { atom, people, said, size, camera, settings, .. } = *ground;
    let mut talker = here[0];
    let mut made = Vec::new();
    for beat in active::beats(people, said, (atom.start, atom.end), &settings.speaker) {
        if let Who::One(person) | Who::Pair(person, _) = beat.who {
            if here.contains(&person) {
                talker = person;
            }
        }
        made.extend(follow(
            &people[talker],
            (beat.start, beat.end),
            Some(position_name(talker, people.len())),
            &|from, to, face, label| {
                // A frame that follows people crops tall; one that shows the picture in a band crops the band's shape round the talker.
                let focus = if layout.follows_person() { face } else { face.map(|face| band_crop(&face, size, settings)) };
                let shown: &'static dyn Layout = if layout.follows_person() { &SpeakerFocus } else { layout };
                ground.stretch(shown, (from, to), Shown { focus, ..Shown::nobody(camera) }, label, true)
            },
            settings.layouts.speaker_focus.face_fit,
            settings.layouts.zones.holds_whole_face(),
        )?);
    }
    Ok(made)
}

/// Each person in a cell of their own for the whole shot, left to right in the picture as top to bottom (stacked), left and right (side by side), or row by
/// row (the grid).
fn cells(group: Group, ground: &Ground, here: &[usize]) -> Result<Vec<Stretch>, Reason> {
    let (atom, people) = (ground.atom, ground.people);
    let span = (atom.start, atom.end);
    let left = |person: &usize| people[*person].usual(span.0, span.1).map_or(0.0, |point| point.x);
    let mut ids: Vec<usize> = here.to_vec();
    ids.sort_by(|a, b| left(a).total_cmp(&left(b)));
    let faces: Vec<Area> = ids.iter().map(|&person| ground.box_at(person, span).ok_or(Reason::NoFace)).collect::<Result<_, _>>()?;
    let label = Some(ids.iter().map(|&person| position_name(person, people.len())).collect::<Vec<_>>().join(", "));
    let layout: &'static dyn Layout = match (group, faces.len()) {
        (Group::Side, _) => &SideBySide,
        (Group::Grid, _) => &GridOfFour,
        (_, 3) => &ThreeUp,
        _ => &TwoUp,
    };
    let shown = Shown { focus: faces.first().copied(), partner: faces.get(1).copied(), third: faces.get(2).copied(), fourth: faces.get(3).copied(), camera: ground.camera };
    Ok(vec![ground.stretch(layout, span, shown, label, false)?])
}

/// From this many people a shot is a group, for a layout that shows the whole picture.
const GROUP_FROM: usize = 3;

/// The face of `point` as a box, in pixels of the picture.
fn box_of(point: &Point) -> Area {
    let (x, y, width, height) = point.bounds();
    Area::new(x, y, width, height)
}

/// The part of the picture that shows the people who are active over `span`, with room around them and the shape of a band, when that
/// is clearly less than the whole picture; `None` when it is not.
fn cluster(
    people: &[Person],
    (start, end): (f64, f64),
    size: (f64, f64),
    settings: &Settings,
) -> Option<Area> {
    let moving: Vec<&Person> = people
        .iter()
        .filter(|person| person.motion(start, end) >= settings.speaker.least_active / 2.0)
        .collect();
    let chosen: Vec<&Person> = if moving.is_empty() { people.iter().collect() } else { moving };
    let faces: Vec<Area> = chosen
        .iter()
        .filter_map(|person| person.usual(start, end))
        .map(|point| box_of(&point))
        .collect();
    let left = faces.iter().map(|face| face.x).fold(f64::MAX, f64::min);
    let right = faces.iter().map(Area::right).fold(f64::MIN, f64::max);
    let top = faces.iter().map(|face| face.y).fold(f64::MAX, f64::min);
    let bottom = faces.iter().map(Area::bottom).fold(f64::MIN, f64::max);
    if faces.is_empty() {
        return None;
    }
    let face = faces.iter().map(|face| face.height).fold(0.0, f64::max);
    // The faces with a face's width either side, the head's room above them and the shoulders below, in the shape of the band.
    let wanted = (right - left + 2.0 * face).max((bottom - top + 3.0 * face) * CLUSTER_SHAPE);
    let height = (wanted.max(size.0 * CLUSTER_NARROWEST) / CLUSTER_SHAPE).min(size.1);
    let width = height * CLUSTER_SHAPE;
    if width >= size.0 * CLUSTER_WIDEST {
        return None;
    }
    let (cx, cy) = ((left + right) / 2.0, top + (bottom - top) / 2.0 + face);
    Some(Area::new(
        (cx - width / 2.0).clamp(0.0, size.0 - width).floor(),
        (cy - height / 2.0).clamp(0.0, size.1 - height).floor(),
        (width / 2.0).floor() * 2.0,
        (height / 2.0).floor() * 2.0,
    ))
}

/// The part of the picture a band shows of one person: in the band's shape, as tall as makes the face `BAND_FACE_SHARE` of it, no
/// closer than a face's `max_close` allows, with the face a little above the middle.
fn band_crop(face: &Area, size: (f64, f64), settings: &Settings) -> Area {
    let narrowest = size.0 / settings.layouts.speaker_focus.max_close;
    let wide = (face.height / BAND_FACE_SHARE * CLUSTER_SHAPE).max(narrowest);
    let tall = (wide / CLUSTER_SHAPE).min(size.1);
    let wide = (tall * CLUSTER_SHAPE).min(size.0);
    let tall = wide / CLUSTER_SHAPE;
    let (cx, cy) = face.centre();
    Area::new(
        (cx - wide / 2.0).clamp(0.0, size.0 - wide).floor(),
        (cy - 0.45 * tall).clamp(0.0, size.1 - tall).floor(),
        (wide / 2.0).floor() * 2.0,
        (tall / 2.0).floor() * 2.0,
    )
}

/// How much of a band's height a face is when one person is shown in it.
const BAND_FACE_SHARE: f64 = 0.4;

/// The shape of the part of a wide shot that shows a cluster (width over height), the narrowest it is made (of the picture's width) and
/// the widest, from which it is the whole picture all the same.
const CLUSTER_SHAPE: f64 = 16.0 / 9.0;
const CLUSTER_NARROWEST: f64 = 0.4;
const CLUSTER_WIDEST: f64 = 0.85;

/// The stretches that show one person from `start` to `end`: one crop, moved on only if the face drifts out of it. With `whole` (the picture fills the frame,
/// so a face cut by its edge is plain to see) the crop is aimed at the face's place just after the stretch starts, and the face must stay whole inside it with
/// a little room round it: a face that leaves it moves the crop on at once, and not only after the least stretch.
fn follow(
    person: &Person,
    (start, end): (f64, f64),
    label: Option<String>,
    show: &dyn Fn(f64, f64, Option<Area>, Option<String>) -> Result<Stretch, Reason>,
    face_fit: f64,
    whole: bool,
) -> Result<Vec<Stretch>, Reason> {
    let mut made: Vec<Stretch> = Vec::new();
    let mut from = start;
    while from < end - 1e-6 {
        let aimed = if whole { (from + AIM_AHEAD).min(end) } else { end };
        let usual = person
            .usual(from, aimed)
            .or_else(|| person.usual(from, end))
            .or_else(|| person.usual(f64::MIN, f64::MAX))
            .ok_or(Reason::NoFace)?;
        // With the picture over the whole frame the crop is made for all the places the face is in over the first moments, when one crop can hold them all: over
        // the longest of a few windows that it can, and, a face that moves too much for any, for where the face is at the start.
        let held = |window: f64| {
            person.raw.iter().filter(|point| point.t >= from && point.t < (from + window).min(end)).map(box_of).reduce(Area::union)
        };
        let first = if whole {
            AIM_WINDOWS.iter().find_map(|&window| held(window).and_then(|reach| show(from, end, Some(reach), label.clone()).ok())).map_or_else(|| show(from, end, Some(box_of(&usual)), label.clone()), Ok)?
        } else {
            show(from, end, Some(box_of(&usual)), label.clone())?
        };
        let crop = first.fit.crops["picture"];
        // Aimed again at the same crop, the face is no better held: it stays.
        if whole && made.last().is_some_and(|last| last.fit.crops["picture"] == crop) {
            let last = made.last_mut().expect("there is one");
            last.end = end;
            break;
        }
        let kept = |point: &Point| {
            if whole {
                let face = box_of(point);
                let (room_x, room_y) = (face.width * FACE_MARGIN, face.height * FACE_MARGIN);
                crop.holds(&Area::new(face.x - room_x, face.y - room_y, face.width + 2.0 * room_x, face.height + 2.0 * room_y)) >= 1.0 - 1e-9
            } else {
                crop.holds(&box_of(point)) >= face_fit
            }
        };
        // The first moments of a stretch are looked at too when the picture fills the frame; otherwise a crop may be wrong for the least stretch.
        let looking_from = from + if whole { LOOK_AFTER } else { LEAST_STRETCH };
        let seen = if whole { &person.raw } else { &person.track };
        let mut out = seen.iter().filter(|point| point.t >= looking_from && point.t < end).filter(|point| !kept(point));
        // The points are not in the order of the time, so with the picture over the whole frame it is the earliest of those that left that moves the crop on.
        let left = if whole { out.min_by(|a, b| a.t.total_cmp(&b.t)) } else { out.next() };
        match left {
            Some(point) => {
                made.push(Stretch {
                    end: point.t,
                    ..first
                });
                from = point.t;
            }
            None => {
                made.push(first);
                break;
            }
        }
    }
    Ok(made)
}

/// "left" and "right" for two people, "left", "middle" and "right" for three, otherwise a number.
pub fn position_name(index: usize, count: usize) -> String {
    match (count, index) {
        (2, 0) | (3, 0) => "left".into(),
        (2, 1) | (3, 2) => "right".into(),
        (3, 1) => "middle".into(),
        _ => format!("person {}", index + 1),
    }
}

/// The whole picture on blur, for an atom that nothing else could show.
fn whole(atom: &Atom, size: (f64, f64), settings: &Settings) -> Stretch {
    let view = Shown::nobody(None);
    Stretch {
        start: atom.start,
        end: atom.end,
        shot: atom.shot,
        layout: &FullFrameOnBlur,
        fit: blur_fit(size, settings),
        view,
        speaker: None,
        cut: false,
    }
}

fn blur_fit(size: (f64, f64), settings: &Settings) -> Fit {
    FullFrameOnBlur
        .fit(&View {
            width: size.0,
            height: size.1,
            focus: None,
            partner: None,
            third: None,
            fourth: None,
            camera: None,
            allow_zoom: false,
            settings: &settings.layouts,
        })
        .expect("the fallback never refuses")
}

/// Makes sure each stretch has room for the title and the captions: without a zoom if the title would not be
/// clear of the faces with one, and otherwise it goes to the whole picture on blur. A layout that lets the
/// title sit over a face when there is no room (speaker focus) keeps its stretch; one that cannot place the
/// captions at all falls back. The room a layout leaves is the room its worst stretch leaves, so each
/// stretch that has some leaves some for all of them.
fn settle(stretches: &mut [Stretch], size: (f64, f64), (usual, cut): (&Settings, &Settings), report: &mut Report) {
    for stretch in stretches.iter_mut() {
        let settings = if stretch.cut { cut } else { usual };
        if stretch.layout.title_clear(&stretch.fit, &settings.layouts) {
            continue;
        }
        let view = View {
            width: size.0,
            height: size.1,
            focus: stretch.view.focus,
            partner: stretch.view.partner,
            third: stretch.view.third,
            fourth: stretch.view.fourth,
            camera: stretch.view.camera,
            allow_zoom: false,
            settings: &settings.layouts,
        };
        if let Ok(fit) = stretch.layout.fit(&view) {
            stretch.fit = fit;
        }
        if stretch
            .layout
            .zones(&[&stretch.fit], &settings.layouts)
            .is_none()
        {
            report.fallbacks.push(Fallback {
                at: stretch.start,
                wanted: stretch.layout.name().to_string(),
                reason: Reason::NoRoom.to_string(),
            });
            *stretch = whole(
                &Atom {
                    start: stretch.start,
                    end: stretch.end,
                    shot: stretch.shot,
                },
                size,
                settings,
            );
        }
    }
}

/// The zones of each layout in use.
fn zones_of(stretches: &[Stretch], settings: &Settings) -> BTreeMap<&'static str, Zones> {
    let mut zones = BTreeMap::new();
    for stretch in stretches {
        let name = stretch.layout.name();
        if zones.contains_key(name) {
            continue;
        }
        let fits: Vec<&Fit> = stretches
            .iter()
            .filter(|other| other.layout.name() == name)
            .map(|other| &other.fit)
            .collect();
        if let Some(found) = stretch.layout.zones(&fits, &settings.layouts) {
            zones.insert(name, found);
        }
    }
    zones
}

/// The parts: one for each change of layout, crop or speaker.
fn parts_of(
    clip: &ClipFile,
    stretches: &[Stretch],
    people: &BTreeMap<usize, Vec<Person>>,
    (scan, tones): (&Scan, &backdrop::Tones),
    to_video: f64,
    layouts: &settings::Layouts,
    lean: bool,
) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    // In a wide window each camera shot is a part of its own, so that the faces a part says are those of its shot (captions go in the free space by them).
    let by_shot = layouts.zones.wide_window();
    let mut last_shot = None;
    // Where the picture of each part is on the frame, and which part of the scanned video it is.
    let mut shown: Vec<Option<(Area, Area)>> = Vec::new();
    for stretch in stretches {
        let crop: BTreeMap<String, Rect> = stretch
            .fit
            .crops
            .iter()
            .map(|(name, area)| {
                (
                    name.to_string(),
                    area.scaled(to_video)
                        .to_rect(f64::from(clip.video.width), f64::from(clip.video.height)),
                )
            })
            .collect();
        let faces = faces_on_frame(stretch, people.get(&stretch.shot).map_or(&[], Vec::as_slice), layouts, clip.clean());
        let part = Part {
            start: stretch.start,
            layout: stretch.layout.name().to_string(),
            crop,
            speaker: stretch.speaker.clone(),
            picked: picked_part(clip, stretch.start).is_some(),
            faces: Vec::new(),
            backdrop: None,
            burned: Vec::new(),
        };
        let same_shot = !by_shot || last_shot == Some(stretch.shot);
        last_shot = Some(stretch.shot);
        match parts.last_mut() {
            Some(last)
                if same_shot && (last.layout.as_str(), &last.crop, &last.speaker)
                    == (part.layout.as_str(), &part.crop, &part.speaker) =>
            {
                join_faces(&mut last.faces, faces);
            }
            _ => {
                parts.push(Part { faces, ..part });
                shown.push(
                    stretch
                        .fit
                        .crops
                        .get("picture")
                        .zip(stretch.fit.placement.get("picture"))
                        .map(|(crop, placed)| (*crop, *placed)),
                );
            }
        }
    }
    if let Some(first) = parts.first_mut() {
        first.start = clip.extent().0;
    }
    let ends: Vec<f64> = parts
        .iter()
        .skip(1)
        .map(|part| part.start)
        .chain((!clip.kept.is_empty()).then(|| clip.extent().1))
        .collect();
    for ((part, shown), end) in parts.iter_mut().zip(shown).zip(ends) {
        if let Some((crop, placed)) = shown.filter(|_| !lean) {
            part.backdrop = backdrop::backdrop(scan, tones, part.start, end, &crop, &placed);
            part.burned = burned::burned_in(scan, part.start, end, &crop, &placed);
        }
    }
    parts
}

/// The faces of the people in the camera shot of `stretch`, where they land on the frame while it plays: the box each one's
/// face covered over the stretch (its highest to its lowest), mapped through the picture's crop and placement. Nothing for a
/// layout that shows no one picture. `usual`: where the face mostly was (`usual_box`), not everywhere it ever was; the clean look's
/// words sit right under a chin, and one nod must not send them down the frame for the whole part.
fn faces_on_frame(stretch: &Stretch, people: &[Person], layouts: &settings::Layouts, usual: bool) -> Vec<Rect> {
    let (Some(crop), Some(shown)) = (
        stretch.fit.crops.get("picture"),
        stretch.fit.placement.get("picture"),
    ) else {
        return Vec::new();
    };
    people
        .iter()
        .filter_map(|person| {
            let seen: Vec<Area> = person
                .track
                .iter()
                .filter(|point| point.t >= stretch.start - 1e-6 && point.t < stretch.end)
                .map(|point| {
                    let (x, y, width, height) = point.bounds();
                    Area::new(x, y, width, height)
                })
                .collect();
            let held = if usual { usual_box(&seen) } else { seen.into_iter().reduce(Area::union) };
            held.map(|seen| seen.mapped(crop, shown).to_rect(CANVAS_WIDTH, slot::canvas_height(&layouts.zones)))
        })
        .filter(|face| face.y + face.height > 0 && face.height > 1)
        .collect()
}

/// A face box reaches this share of its height under the chin (it is the model's box, a quarter taller than the face: `vision.rs`).
const UNDER_CHIN: f64 = 0.1;

/// Where a face was most of the time, from its forehead to its chin: the few looks that reached furthest out are left out of each edge.
fn usual_box(seen: &[Area]) -> Option<Area> {
    if seen.is_empty() {
        return None;
    }
    let at = |share: f64, edge: fn(&Area) -> f64| {
        let mut values: Vec<f64> = seen.iter().map(edge).collect();
        values.sort_by(f64::total_cmp);
        values[((values.len() - 1) as f64 * share).round() as usize]
    };
    let (left, top) = (at(0.1, |face| face.x), at(0.1, |face| face.y));
    let (right, chin) = (at(0.85, Area::right), at(0.75, |face| face.bottom() - UNDER_CHIN * face.height));
    Some(Area::new(left, top, right - left, chin - top))
}

/// Adds `more` faces to `into`: one that lies over the same person (most of its width over one already there) widens that one.
fn join_faces(into: &mut Vec<Rect>, more: Vec<Rect>) {
    for face in more {
        let overlap = |other: &Rect| {
            let wide = (face.x + face.width).min(other.x + other.width) as f64
                - face.x.max(other.x) as f64;
            wide / f64::from(face.width.min(other.width)).max(1.0)
        };
        match into.iter_mut().find(|other| overlap(other) > 0.5) {
            Some(other) => {
                let (x, y) = (face.x.min(other.x), face.y.min(other.y));
                let right = (face.x + face.width).max(other.x + other.width);
                let bottom = (face.y + face.height).max(other.y + other.height);
                *other = Rect {
                    x,
                    y,
                    width: right - x,
                    height: bottom - y,
                };
            }
            None => into.push(face),
        }
    }
}

/// The zoom that hides each jump cut: in a little on the first, back out on the next. It is only used where the
/// layout can take it, and a camera cut hides a jump on its own, so the zoom is let go there.
///
/// A whole recording made tight goes by which kept part is playing instead: in on every other one, whatever the camera
/// does. It may be rendered in pieces (`export::split`) that each see only their own stretch of it, and this way a piece
/// starts as the one before it ended.
fn zooms_of(clip: &ClipFile, stretches: &[Stretch], scan: &Scan) -> Vec<Zoom> {
    let stretch_at = |time: f64| {
        stretches
            .iter()
            .rfind(|stretch| stretch.start <= time + 1e-6)
    };
    let mut events: Vec<(f64, Option<usize>)> = stretches
        .iter()
        .map(|stretch| (stretch.start, None))
        .collect();
    events.extend((0..clip.cuts.len()).map(|index| (clip.kept[index + 1].start, Some(index))));
    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.is_some().cmp(&b.1.is_some())));
    let mut zoom = Zooming {
        now: 1.0,
        zooms: Vec::new(),
    };
    let mut shot = stretches.first().map(|stretch| stretch.shot);
    for (at, cut) in events {
        let Some(here) = stretch_at(at) else { continue };
        let room = if here.fit.zoom >= LEAST_ZOOM {
            here.fit.zoom
        } else {
            1.0
        };
        if clip.whole() {
            let part = clip.kept.iter().rposition(|span| span.start <= at + 1e-6).unwrap_or(0) + usize::from(clip.zoomed_in);
            zoom.to(at, if part % 2 == 1 { room } else { 1.0 });
            continue;
        }
        match cut {
            None => {
                // A new stretch: a camera cut lets the zoom go; a change of crop keeps it as far as the crop can take it.
                if shot != Some(here.shot) || room == 1.0 {
                    zoom.to(at, 1.0);
                } else if zoom.now > room {
                    zoom.to(at, room);
                }
                shot = Some(here.shot);
            }
            Some(index) => {
                let camera_cut = scan.shot_at(clip.kept[index].end - 1e-3)
                    != scan.shot_at(clip.kept[index + 1].start);
                if camera_cut || room == 1.0 {
                    zoom.to(at, 1.0);
                } else {
                    zoom.to(at, if zoom.now > 1.0 { 1.0 } else { room });
                }
            }
        }
    }
    zoom.zooms
}

/// A face this share of the picture's height, or more, is close already: a punch-in on it is only a small push.
const CLOSE: f64 = 0.4;
/// How close that push comes.
const SOFT: f64 = 1.08;
/// The most a punch-in may enlarge the video's own pixels on the frame, so that a small video is not made much softer: a 720p video fills a
/// 9:16 frame at 2.67 times, and comes 1.09 closer; a 1080p one (1.78 times) comes all the way.
const MOST_PUSHED: f64 = 2.92;

/// The punch-ins a clip of the clean look brings with it, left on only where the picture can take them: one person in the
/// speaker's frame. One who is close already comes only a little closer.
fn punched(clip: &ClipFile, stretches: &[Stretch], to_video: f64) -> Vec<Zoom> {
    // A frame holds its face with room to spare (`face_fit`), more than the small push takes.
    let most = |stretch: &Stretch| {
        let (Some(face), Some(crop), Some(placed)) = (stretch.view.focus, stretch.fit.crops.get("picture"), stretch.fit.placement.get("picture")) else { return 1.0 };
        if stretch.layout.name() != SpeakerFocus.name() {
            return 1.0;
        }
        // (Never under the small push: a punch that cannot be seen is none.)
        let sharp = (MOST_PUSHED / (placed.width / (crop.width * to_video))).max(SOFT);
        let most = if face.height < CLOSE * crop.height { sharp } else { SOFT };
        (most * 100.0).floor() / 100.0
    };
    let mut edges: Vec<f64> = clip.zooms.iter().map(|step| step.at).chain(stretches.iter().map(|stretch| stretch.start)).collect();
    edges.sort_by(f64::total_cmp);
    let mut zoom = Zooming { now: 1.0, zooms: Vec::new() };
    for at in edges {
        let asked = clip.zooms.iter().rfind(|step| step.at <= at + 1e-6).map_or(1.0, |step| step.zoom);
        let here = stretches.iter().rfind(|stretch| stretch.start <= at + 1e-6);
        zoom.to(at, asked.min(here.map_or(1.0, most)));
    }
    zoom.zooms
}

/// The zoom as it changes through the clip.
struct Zooming {
    now: f64,
    zooms: Vec<Zoom>,
}

impl Zooming {
    /// From `at` the picture is zoomed by `to`, written down only when that is a change.
    fn to(&mut self, at: f64, to: f64) {
        if (self.now - to).abs() < 1e-9 {
            return;
        }
        match self.zooms.last_mut() {
            Some(last) if last.at == at => last.zoom = to,
            _ => self.zooms.push(Zoom { at, zoom: to }),
        }
        self.now = to;
    }
}

/// What each layout used needs besides its crops: where each piece goes on the frame, where the title and the
/// captions may sit, and for the facecam layout the camera. For a clip with a style that changes the frame: how round the corners of each
/// piece are (`corners`, in pixels on the frame, half the width for a circle) and the white ring round a window (`rings`).
fn layout_settings_of(
    stretches: &[Stretch],
    zones: &BTreeMap<&'static str, Zones>,
    camera: Option<CameraBox>,
    look: &Look,
    layouts: &settings::Layouts,
) -> BTreeMap<String, BTreeMap<String, Value>> {
    let height = slot::canvas_height(&layouts.zones);
    let canvas = |area: &Area| {
        serde_json::to_value(area.to_rect(CANVAS_WIDTH, height)).unwrap_or(Value::Null)
    };
    let mut settings: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut zoned = std::collections::BTreeSet::new();
    for stretch in stretches {
        let name = stretch.layout.name().to_string();
        let entry = settings.entry(name.clone()).or_default();
        let most = entry
            .get("enlargement")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(stretch.fit.enlargement);
        entry.insert("enlargement".into(), json!((most * 100.0).round() / 100.0));
        entry.entry("placement".to_string()).or_insert_with(|| {
            Value::Object(
                stretch
                    .fit
                    .placement
                    .iter()
                    .map(|(piece, area)| (piece.to_string(), canvas(area)))
                    .collect(),
            )
        });
        // The room for the title and captions, and where the faces are (for what is put over the picture and must never cover one: the follow badge, a
        // sticker), of a layout's first stretch: they hold for all of its stretches.
        if zoned.insert(name) {
            let faces = faces_of(stretches, stretch.layout.name());
            if let Some(zones) = zones.get(stretch.layout.name()) {
                let mut safe = json!({"title": canvas(&zones.title), "captions": canvas(&zones.captions)});
                if let Some(top) = sticker_zone(&faces, &layouts.zones) {
                    safe["sticker"] = canvas(&top);
                }
                entry.insert("safe_zones".to_string(), safe);
            }
        }
        let corners = corners_of(stretch, look, &layouts.shapes);
        if !corners.is_empty() {
            entry.entry("corners".to_string()).or_insert_with(|| json!(corners));
        }
        if let Some(measures) = stretch.layout.measures() {
            entry.entry("measures".to_string()).or_insert_with(|| json!(measures));
        }
        if stretch.fit.placement.contains_key("window") {
            entry.entry("rings".to_string()).or_insert_with(|| json!({"window": layouts.shapes.window.ring}));
        }
    }
    // The camera belongs to the facecam layout whether or not it was used: a person confirms or moves it there.
    if let Some(camera) = camera {
        let entry = settings.entry(FACECAM_LAYOUT.to_string()).or_default();
        entry.insert(
            "facecam".into(),
            serde_json::to_value(camera.rect).unwrap_or(Value::Null),
        );
        entry.insert("confirmed".into(), json!(camera.confirmed));
    }
    settings
}

/// Where the faces of every stretch that uses `layout` land on the frame, with the boxes that touch joined, so that a face that moves a little
/// is one box.
fn faces_of(stretches: &[Stretch], layout: &str) -> Vec<Area> {
    let mut faces: Vec<Area> = Vec::new();
    for face in stretches.iter().filter(|stretch| stretch.layout.name() == layout).flat_map(|stretch| stretch.fit.clear.iter()) {
        let mut joined = *face;
        // Everything the new box touches becomes part of it.
        while let Some(at) = faces.iter().position(|other| other.overlaps(&joined)) {
            let other = faces.swap_remove(at);
            let (x, y) = (joined.x.min(other.x), joined.y.min(other.y));
            joined = Area::new(x, y, joined.right().max(other.right()) - x, joined.bottom().max(other.bottom()) - y);
        }
        faces.push(joined);
    }
    faces.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    faces
}

/// The room a sticker (the hook box, a poll, a comment) has at the top of the frame, clear of every face and the app's own marks: none when the
/// faces leave too little room (the sticker then sits in the title zone, below the faces).
fn sticker_zone(faces: &[Area], zones: &settings::Zones) -> Option<Area> {
    let height = slot::canvas_height(zones);
    let (top, least) = (height * STICKER_TOP, height * STICKER_LEAST);
    // Hair is above the face's box.
    let highest = faces.iter().map(|face| face.y - HAIR * face.height).fold(height, f64::min);
    let room = highest - f64::from(zones.gap) - top;
    (!faces.is_empty() && room >= least).then(|| {
        let side = f64::from(zones.side);
        Area::new(side, top, CANVAS_WIDTH - 2.0 * side, room)
    })
}

/// How round the corners of each piece of a stretch are: those of a card for each picture when the clip's padding is rounded, a circle for a window, and
/// a card layout's own window.
/// Makes the layout settings of a plan for a picture with square corners those of the same plan with rounded ones (`Pad::is_round`): the two plans differ in
/// nothing else, so the studio plans once for both. A card's window and a round window keep the corners they have.
pub fn round_corners(layout_settings: &mut BTreeMap<String, BTreeMap<String, Value>>, radius: u32) {
    for (name, entry) in layout_settings.iter_mut() {
        if slot::find(name).is_some_and(|layout| layout.window_radius().is_some()) {
            continue;
        }
        let pieces: Vec<String> = entry.get("placement").and_then(Value::as_object).map(|placed| placed.keys().cloned().collect()).unwrap_or_default();
        if pieces.is_empty() {
            continue;
        }
        let corners = entry.entry("corners".to_string()).or_insert_with(|| json!({}));
        for piece in pieces {
            if corners.get(&piece).is_none() {
                corners[piece] = json!(radius);
            }
        }
    }
}

fn corners_of(stretch: &Stretch, look: &Look, shapes: &settings::Shapes) -> BTreeMap<&'static str, u32> {
    // A card has a page of its own with a window of its own roundness; the style's padding and rounded corners are not for it.
    if let Some(radius) = stretch.layout.window_radius() {
        return BTreeMap::from([("picture", radius)]);
    }
    stretch
        .fit
        .placement
        .iter()
        .filter_map(|(piece, area)| match *piece {
            "window" => Some((*piece, (area.width.min(area.height) / 2.0).round() as u32)),
            _ if look.pad.is_round() => Some((*piece, shapes.card.radius)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::layouts::scan::{Face, Key, Sample};

    fn settings() -> Settings {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here")).unwrap()
    }

    fn face(x: f32, y: f32, mouth: f32) -> Face {
        Face {
            x,
            y,
            width: 260.0,
            height: 340.0,
            score: 0.9,
            mouth: Some(mouth),
            look: None,
            blend: None,
        }
    }

    /// A scan of 8 to 20 seconds of a 1920 x 1080 video, five looks a second, with `faces(time)` seen at each look.
    fn scan(cuts: Vec<f64>, faces: impl Fn(f64) -> Vec<Face>) -> Scan {
        let samples = (0..60)
            .map(|look| 8.0 + look as f64 * 0.2)
            .map(|t| Sample {
                t,
                faces: faces(t),
                tone: String::new(),
                texts: None,
            })
            .collect();
        Scan {
            key: Key {
                version: 1,
                file: String::new(),
                from: 0.0,
                to: 0.0,
                settings: 0,
            },
            from: 8.0,
            to: 20.0,
            width: 1920,
            height: 1080,
            cuts,
            samples,
            overlays: Vec::new(),
        }
    }

    /// The clip of the clips tests: kept 9.88-10.42, 10.88-12.62, 14.88-16.12 of a 1920 x 1080 video, in two cuts.
    fn clip() -> ClipFile {
        made()
    }

    fn inputs<'a>(scan: &'a Scan, settings: &'a Settings, content_type: &'a str) -> Inputs<'a> {
        Inputs {
            scan,
            settings,
            content_type,
            camera: None,
            layout: None,
            wants_camera: content_type == "gaming",
            voices: &[],
        }
    }

    #[test]
    fn a_podcast_clip_with_one_person_is_one_part_that_holds_the_face() {
        let (settings, scan) = (
            settings(),
            scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]),
        );
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        assert_eq!(plan.parts.len(), 1);
        let part = &plan.parts[0];
        assert_eq!(
            (part.layout.as_str(), part.start, part.speaker.as_deref()),
            ("speaker_focus", 9.88, None)
        );
        let crop = part.crop["picture"];
        assert_eq!((crop.height, crop.width), (1080, 800));
        assert!(
            crop.x <= 1100 && crop.x + crop.width >= 1360,
            "the face is inside the crop: {crop:?}"
        );
        assert!(plan.report.most_enlarged < 2.5 && plan.report.fallbacks.is_empty());
        assert!(plan.layout_settings["speaker_focus"].contains_key("safe_zones"));
    }

    /// The clip with a style that says `style` (a recipe's frame, size, bg and pad).
    fn styled(style: serde_json::Value) -> ClipFile {
        let mut clip = clip();
        let mut recipe = json!({"name": "studio"});
        recipe.as_object_mut().unwrap().extend(style.as_object().unwrap().clone());
        clip.recipe = Some(serde_json::from_value(recipe).unwrap());
        clip
    }

    #[test]
    fn a_clip_with_no_frame_size_or_padding_is_planned_exactly_as_it_always_was() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        let usual = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        // A style that says nothing about the frame changes nothing: not a part, not a zone, not a note in the settings.
        let plain = plan(&styled(json!({"bg": null})), &inputs(&scan, &settings, "podcast"));
        let asked = |name: &str, entry: &str| usual.layout_settings.get(name).is_some_and(|settings| settings.contains_key(entry));
        assert_eq!((&plain.parts, &plain.zooms, &plain.layout_settings), (&usual.parts, &usual.zooms, &usual.layout_settings));
        assert!(!asked("speaker_focus", "look") && !asked("speaker_focus", "corners") && !asked("speaker_focus", "rings"));
        // The usual numbers: a picture 1080 x 1456 at the top, the captions under it.
        assert_eq!(usual.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 0, "y": 0, "width": 1080, "height": 1456}));
        assert_eq!(usual.layout_settings["speaker_focus"]["safe_zones"]["captions"]["y"], json!(1480));
        // And the explicit 9:16 and no padding are the usual too, apart from the note of what it was planned for.
        let said = plan(&styled(json!({"size": "9:16", "pad": "none"})), &inputs(&scan, &settings, "podcast"));
        assert_eq!(said.layout_settings, usual.layout_settings);
    }

    #[test]
    fn a_square_and_a_4_5_clip_keep_the_picture_the_title_and_the_captions_inside_their_frame() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        for (size, height, layout) in [("1:1", 1080u64, "speaker_focus"), ("4:5", 1350, "speaker_focus"), ("1:1", 1080, "band_on_black"), ("4:5", 1350, "band_on_black")] {
            let clip = styled(json!({"size": size}));
            let mut asked = inputs(&scan, &settings, "podcast");
            asked.layout = Some(layout);
            let plan = plan(&clip, &asked);
            let entry = &plan.layout_settings[layout];
            let at = |value: &Value| (value["x"].as_u64().unwrap(), value["y"].as_u64().unwrap(), value["width"].as_u64().unwrap(), value["height"].as_u64().unwrap());
            let (px, py, pw, ph) = at(&entry["placement"]["picture"]);
            let (tx, ty, tw, th) = at(&entry["safe_zones"]["title"]);
            let (cx, cy, cw, ch) = at(&entry["safe_zones"]["captions"]);
            assert!(px + pw <= 1080 && py + ph <= height, "{size} {layout}: the picture is on the frame");
            assert!(ty + th <= height && cy + ch <= height && tx + tw <= 1080 && cx + cw <= 1080, "{size} {layout}: the zones are on the frame");
            // The headline is above the captions and the captions are under the picture; neither is over the other.
            assert!(ty + th <= cy && cy >= py + ph, "{size} {layout}: title {ty}+{th}, picture {py}+{ph}, captions {cy}");
            assert_eq!(plan.planned_for.look.shape.label(), size);
        }
    }

    #[test]
    fn a_clip_is_planned_again_when_it_was_not_planned_for_its_style_and_the_note_is_not_in_the_layout_settings() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        let mut clip = styled(json!({"size": "1:1"}));
        let made = plan(&clip, &inputs(&scan, &settings, "podcast"));
        // What it was planned for is on the clip, not in the settings of any layout (which a render's fingerprint reads).
        assert!(made.layout_settings.values().all(|entry| !entry.contains_key("look") && !entry.contains_key("faces")));
        assert!(!planned_for_style(&clip, clip.recipe.as_ref()), "a clip with no note is planned");
        clip.planned_for = Some(made.planned_for);
        assert!(planned_for_style(&clip, clip.recipe.as_ref()));
        // Another shape, or an older version of the planning, is planned again.
        assert!(!planned_for_style(&clip, styled(json!({"size": "4:5"})).recipe.as_ref()));
        clip.planned_for = Some(PlannedFor { version: made.planned_for.version + 1, ..made.planned_for });
        assert!(!planned_for_style(&clip, clip.recipe.as_ref()));
        // A clip file with none still reads, and the note is left out of the file when there is none.
        clip.planned_for = None;
        assert!(!serde_json::to_string(&clip).unwrap().contains("planned_for"));
    }

    #[test]
    fn the_settings_tuned_for_a_shape_and_padding_are_made_once_and_are_what_for_look_makes() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        let shared = Shared::of(&clip(), &scan, &settings, &[]);
        let square = Tuning { room: true, ..Tuning::of(Shape::Square) };
        let first = shared.tuned(&settings, square);
        assert!(std::sync::Arc::ptr_eq(&first, &shared.tuned(&settings, square)));
        assert!(!std::sync::Arc::ptr_eq(&first, &shared.tuned(&settings, Tuning { whole: true, ..square })));
        assert!(!std::sync::Arc::ptr_eq(&first, &shared.tuned(&settings, Tuning { shape: Shape::Tall, ..square })));
        assert!(!std::sync::Arc::ptr_eq(&first, &shared.tuned(&settings, Tuning { window: Some(1350), ..square })));
        assert_eq!(*first, Settings { layouts: settings.layouts.for_look(square), ..settings.clone() });
    }

    #[test]
    fn a_card_layout_writes_its_measures_for_the_captions_program_and_no_other_layout_does() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        for (layout, measures) in [
            ("post_card", json!({"pad": 44.0, "gap": 28.0, "avatar": 104.0, "icons": 40.0})),
            ("news_card", json!({"banner": 84.0, "news_gap": 22.0, "ticker": 66.0, "safe_bottom": 330.0})),
        ] {
            let mut asked = inputs(&scan, &settings, "podcast");
            asked.layout = Some(layout);
            assert_eq!(plan(&styled(json!({"bg": null})), &asked).layout_settings[layout]["measures"], measures, "{layout}");
        }
        let made = plan(&styled(json!({"bg": null})), &inputs(&scan, &settings, "podcast"));
        assert!(made.layout_settings.values().all(|entry| !entry.contains_key("measures")));
    }

    #[test]
    fn a_card_layout_writes_the_roundness_of_its_own_window_whatever_the_padding() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        for (layout, radius) in [("post_card", 30), ("news_card", 0)] {
            let mut asked = inputs(&scan, &settings, "podcast");
            asked.layout = Some(layout);
            for style in [json!({"bg": null}), json!({"pad": "rounded"})] {
                let made = plan(&styled(style), &asked);
                assert_eq!(made.layout_settings[layout]["corners"], json!({"picture": radius}), "{layout}");
            }
        }
    }

    #[test]
    fn padding_makes_the_picture_narrower_and_rounded_padding_rounds_its_corners_and_a_window_is_a_circle() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        let mut asked = inputs(&scan, &settings, "podcast");
        asked.layout = Some("band_on_black");
        let padded = plan(&styled(json!({"pad": "padded"})), &asked);
        let rounded = plan(&styled(json!({"pad": "rounded"})), &asked);
        assert_eq!(padded.layout_settings["band_on_black"]["placement"]["picture"]["x"], json!(54));
        assert_eq!(padded.layout_settings["band_on_black"]["placement"]["picture"]["width"], json!(972));
        assert!(!padded.layout_settings["band_on_black"].contains_key("corners"));
        assert_eq!(rounded.layout_settings["band_on_black"]["corners"], json!({"picture": 48}));
        // A padded person fills the card too, with the picture in the card's shape.
        asked.layout = Some("speaker_focus");
        let solo = plan(&styled(json!({"pad": "rounded"})), &asked);
        assert_eq!(solo.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 54, "y": 54, "width": 972, "height": 1402}));
    }

    /// Faces of `people` (boxes' left edges) on the 1920 x 1080 picture, all with their lips moving a little, talking in turn.
    fn together(left: &'static [f32]) -> Scan {
        scan(Vec::new(), move |t| left.iter().enumerate().map(|(person, x)| face(*x, 320.0, if (t as usize / 2) % left.len() == person { 0.9 } else { 0.1 })).collect())
    }

    #[test]
    fn two_people_at_once_are_shown_by_split_and_picture_in_picture_and_one_person_is_shown_the_usual_way() {
        let settings = settings();
        let asked_with = |style: serde_json::Value, scan: &Scan| {
            let mut asked = inputs(scan, &settings, "podcast");
            asked.layout = Some("band_on_black");
            plan(&styled(style), &asked)
        };
        let two = together(&[300.0, 1300.0]);
        let split = asked_with(json!({"frame": "split"}), &two);
        assert_eq!(split.parts.iter().map(|part| part.layout.as_str()).collect::<Vec<_>>(), ["two_up"]);
        assert_eq!(split.parts[0].speaker.as_deref(), Some("left, right"));
        // The person on the left is on top, as they are in the picture.
        assert!(split.parts[0].crop["top"].x < split.parts[0].crop["bottom"].x);
        let pip = asked_with(json!({"frame": "pip"}), &two);
        assert!(pip.parts.iter().all(|part| part.layout == "picture_in_picture"), "{:?}", pip.parts.iter().map(|part| &part.layout).collect::<Vec<_>>());
        let entry = &pip.layout_settings["picture_in_picture"];
        assert_eq!(entry["corners"]["window"], json!(170));
        assert_eq!(entry["rings"]["window"], json!(8));
        // The window shows the one who is not the talker: the crop of the window and of the picture are over different people.
        let part = &pip.parts[0];
        assert_ne!(part.crop["window"].x / 960, part.crop["focus"].x / 960);
        // With one person on screen there is nobody for a window: the usual frame is used, and nobody is made up.
        let one = together(&[1000.0]);
        for frame in ["split", "pip", "trio"] {
            let plan = asked_with(json!({"frame": frame}), &one);
            assert_eq!(plan.parts.iter().map(|part| part.layout.as_str()).collect::<Vec<_>>(), ["band_on_black"], "{frame}");
        }
        // Three go to the trio, which two do not make.
        let three = together(&[200.0, 900.0, 1500.0]);
        assert_eq!(asked_with(json!({"frame": "trio"}), &three).parts[0].layout, "three_up");
        assert_eq!(asked_with(json!({"frame": "trio"}), &two).parts[0].layout, "band_on_black");
    }

    #[test]
    fn every_jump_cut_zooms_in_and_back_out_and_a_camera_cut_lets_the_zoom_go() {
        let settings = settings();
        // Cuts at 10.88 and 14.88 of the clip are jump cuts; a camera cut at 11.5 is in the middle of a kept part.
        let scan = scan(vec![11.5], |_| vec![face(1100.0, 200.0, 0.5)]);
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        let zooms: Vec<(f64, f64)> = plan
            .zooms
            .iter()
            .map(|zoom| (zoom.at, (zoom.zoom * 100.0).round() / 100.0))
            .collect();
        // In at the first jump cut, let go at the camera cut at 11.5, in again at the last jump cut.
        assert_eq!(zooms, [(10.88, 1.12), (11.5, 1.0), (14.88, 1.12)]);
        assert_eq!(
            plan.parts.len(),
            1,
            "both shots have the face where it was, so the crop is the same"
        );
    }

    #[test]
    fn a_piece_of_a_whole_recording_zooms_as_the_whole_does_after_a_camera_cut() {
        let settings = settings();
        // The camera cut at 11.5 is before the last piece starts, which that piece does not see.
        let scan = scan(vec![11.5], |_| vec![face(1100.0, 200.0, 0.5)]);
        let mut whole = clip();
        whole.recipe = Some(serde_json::from_value(json!({"name": "edit"})).unwrap());
        // How close the picture is as each kept part of `clip` starts.
        let closer = |clip: &ClipFile| {
            let zooms = plan(clip, &inputs(&scan, &settings, "podcast")).zooms;
            clip.kept.iter().map(|span| zooms.iter().rfind(|zoom| zoom.at <= span.start + 1e-6).is_some_and(|zoom| zoom.zoom > 1.0)).collect::<Vec<_>>()
        };
        assert_eq!(closer(&whole), [false, true, false]);
        for first in 1..3 {
            let mut piece = whole.clone();
            piece.kept.drain(..first);
            piece.cuts.drain(..first);
            piece.zoomed_in = first % 2 == 1;
            assert_eq!(closer(&piece), closer(&whole)[first..], "from part {first}");
        }
    }

    #[test]
    fn a_clean_video_keeps_its_own_punch_ins_and_comes_only_a_little_closer_to_a_face_that_is_close_already() {
        let settings = settings();
        let mut clean = clip();
        clean.recipe = Some(serde_json::from_value(json!({"name": "edit"})).unwrap());
        clean.motion_style = Some(serde_json::from_value(json!({"look": "clean", "accent": "#ffe23d", "fonts": "bold"})).unwrap());
        clean.zooms = vec![Zoom { at: 11.0, zoom: 1.12 }, Zoom { at: 15.5, zoom: 1.0 }];
        // Jump cuts bring no zoom of their own, and the camera cut at 11.5 does not let the punch go: the face is still in its place.
        let far = scan(vec![11.5], |_| vec![face(1100.0, 200.0, 0.5)]);
        assert_eq!(plan(&clean, &inputs(&far, &settings, "podcast")).zooms, clean.zooms);
        // A face that fills much of the picture gets a small push in place of the punch.
        let close = scan(Vec::new(), |_| vec![Face { width: 520.0, height: 660.0, ..face(700.0, 200.0, 0.5) }]);
        let pushed = plan(&clean, &inputs(&close, &settings, "podcast")).zooms;
        assert_eq!(pushed.iter().map(|step| (step.at, step.zoom)).collect::<Vec<_>>(), [(11.0, SOFT), (15.5, 1.0)]);
        // A shot with nobody to come closer to has none.
        let empty = scan(Vec::new(), |_| Vec::new());
        assert!(plan(&clean, &inputs(&empty, &settings, "podcast")).zooms.is_empty());
    }

    #[test]
    fn a_clean_video_shows_the_whole_picture_while_a_title_card_of_the_source_is_on_and_a_push_is_capped_on_a_small_video() {
        let settings = settings();
        let mut clean = clip();
        clean.recipe = Some(serde_json::from_value(json!({"name": "edit", "captions": {"place": "chest"}})).unwrap());
        clean.motion_style = Some(serde_json::from_value(json!({"look": "clean", "accent": "#ffe23d", "fonts": "bold"})).unwrap());
        clean.zooms = vec![Zoom { at: 11.0, zoom: 1.15 }];
        let mut read = scan(Vec::new(), |_| vec![face(900.0, 200.0, 0.5)]);
        let (w, h) = (read.width as f32, read.height as f32);
        let line = |x: f32, y: f32, wide: f32, tall: f32| TextBox { x: x * w, y: y * h, width: wide * w, height: tall * h, words: 2 };
        // A sign on the wall in every look, and a big title across the picture for three seconds.
        for (at, sample) in read.samples.iter_mut().enumerate().filter(|(at, _)| at % 5 == 0) {
            let mut lines = vec![line(0.7, 0.1, 0.28, 0.1)];
            if (25..40).contains(&at) {
                lines.push(line(0.05, 0.5, 0.9, 0.2));
            }
            sample.texts = Some(lines);
        }
        let plan = plan(&clean, &inputs(&read, &settings, "podcast"));
        let layouts: Vec<&str> = plan.parts.iter().map(|part| part.layout.as_str()).collect();
        assert_eq!(layouts, ["speaker_focus", "full_frame_on_blur", "speaker_focus"]);
        assert!((plan.parts[1].start - 12.25).abs() < 1e-6 && (plan.parts[2].start - 15.55).abs() < 1.0, "{:?}", plan.parts.iter().map(|part| part.start).collect::<Vec<_>>());
        // No punch on the card. This video is 1920 x 1080 and fills the frame at 1.78 times: it comes all the way.
        assert!(plan.zooms.iter().any(|step| step.zoom == 1.15), "{:?}", plan.zooms);
        // One with half as many pixels comes only as far as it can without being much softer.
        let mut small = clean.clone();
        (small.video.width, small.video.height) = (1280, 720);
        let pushed = super::plan(&small, &inputs(&read, &settings, "podcast")).zooms;
        assert!(pushed.iter().any(|step| (step.zoom - 1.09).abs() < 1e-9) && pushed.iter().all(|step| step.zoom <= 1.09), "{pushed:?}");
    }

    #[test]
    fn a_camera_cut_makes_a_new_part_exactly_where_the_cut_is() {
        let settings = settings();
        let scan = scan(vec![11.5], |t| {
            vec![face(if t < 11.5 { 400.0 } else { 1300.0 }, 200.0, 0.5)]
        });
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        assert_eq!(
            plan.parts.iter().map(|part| part.start).collect::<Vec<_>>(),
            [9.88, 11.5]
        );
        assert!(plan.parts[0].crop["picture"].x < plan.parts[1].crop["picture"].x);
    }

    #[test]
    fn a_shot_of_a_moment_with_nobody_in_it_keeps_the_framing_before_it() {
        let settings = settings();
        let shown = |until: f64| {
            let scan = scan(vec![11.4, until], |t| if t >= 11.4 && t < until { Vec::new() } else { vec![face(1100.0, 200.0, 0.5)] });
            let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
            plan.parts.iter().filter(|part| part.layout != "speaker_focus").count()
        };
        // A transition of the source's own, over in half a second; a shot of something else that is looked at for longer is shown whole, and so is a
        // run of quick shots of other things.
        assert_eq!(shown(11.9), 0);
        assert!(shown(12.6) > 0);
        let quick = scan(vec![11.2, 11.8, 12.4], |t| if t >= 11.2 && t < 12.4 { Vec::new() } else { vec![face(1100.0, 200.0, 0.5)] });
        let quick = plan(&clip(), &inputs(&quick, &settings, "podcast"));
        // Whole from the first of them: its half-second is not cropped as the shot before it was.
        let whole = quick.parts.iter().find(|part| part.layout != "speaker_focus").expect("shown whole");
        assert!((whole.start - 11.2).abs() < 1e-6, "{}", whole.start);
        // A shot as short with someone in it who cannot be shown close is shown whole too: only a shot of nobody keeps the framing.
        let far = scan(vec![11.4, 11.9], |t| if t >= 11.4 && t < 11.9 { vec![Face { width: 16.0, height: 20.0, ..face(1100.0, 200.0, 0.5) }] } else { vec![face(1100.0, 200.0, 0.5)] });
        let far = plan(&clip(), &inputs(&far, &settings, "podcast"));
        assert!(far.parts.iter().any(|part| part.layout != "speaker_focus"), "{:?}", far.report.fallbacks);
    }

    #[test]
    fn with_two_people_the_crop_follows_the_one_whose_mouth_moves() {
        let settings = settings();
        let scan = scan(Vec::new(), |t| {
            let right_talks = t >= 13.0;
            vec![
                face(400.0, 200.0, if right_talks { 0.1 } else { 0.9 }),
                face(1300.0, 200.0, if right_talks { 0.9 } else { 0.1 }),
            ]
        });
        let mut clip = clip();
        // Words all through the clip, one every 0.2 s, in the parts that are kept.
        let said: Vec<f64> = clip
            .kept
            .iter()
            .flat_map(|span| {
                (0..)
                    .map(move |index| span.start + 0.05 + index as f64 * 0.2)
                    .take_while(move |&at| at + 0.15 < span.end)
            })
            .collect();
        clip.words = said
            .iter()
            .map(|&start| crate::clips::ClipWord {
                text: "w".into(),
                start,
                end: start + 0.15,
                confidence: 0.9,
                fix: None,
            })
            .collect();
        let plan = plan(&clip, &inputs(&scan, &settings, "podcast"));
        assert_eq!(
            plan.parts
                .iter()
                .map(|part| (part.start, part.speaker.as_deref()))
                .collect::<Vec<_>>(),
            [(9.88, Some("left")), (14.88, Some("right"))]
        );
        assert!(plan.parts[0].crop["picture"].x < 400 && plan.parts[1].crop["picture"].x > 1000);
    }

    /// Three people across a 1920 x 1080 shot, the middle one's mouth moving (`talking`) and the others' still.
    fn three_across(talking: usize) -> impl Fn(f64) -> Vec<Face> {
        move |_| {
            [400.0, 960.0, 1500.0]
                .iter()
                .enumerate()
                .map(|(person, &x)| face(x, 200.0, if person == talking { 0.9 } else { 0.1 }))
                .collect()
        }
    }

    #[test]
    fn a_band_layout_crops_the_talker_in_a_group_in_the_shape_of_the_band_and_keeps_the_title_where_it_is() {
        let settings = settings();
        let scan = scan(Vec::new(), three_across(1));
        let mut asked = inputs(&scan, &settings, "podcast");
        asked.layout = Some("band_on_black");
        let plan = plan(&clip(), &asked);
        assert!(plan.parts.iter().all(|part| part.layout == "band_on_black"));
        let crop = plan.parts[0].crop["picture"];
        // Tighter than the whole picture, in the band's shape (16 : 9), round the middle person.
        assert!(crop.width < 1700 && (f64::from(crop.width) / f64::from(crop.height) - 16.0 / 9.0).abs() < 0.02);
        assert!(crop.x < 960 && crop.x + crop.width > 960);
        assert_eq!(plan.parts[0].speaker.as_deref(), Some("middle"));
        // The same band for every stretch of the clip: the title and the captions do not move.
        assert_eq!(plan.layout_settings.len(), 1);
        // With only two in the shot, a band layout shows the whole picture as before.
        let two = scan_of_two();
        let whole = plan_of(&two, &settings, "band_on_black");
        assert_eq!(whole.parts[0].crop["picture"].width, 1920);
    }

    fn scan_of_two() -> Scan {
        scan(Vec::new(), |_| vec![face(400.0, 200.0, 0.9), face(1300.0, 200.0, 0.1)])
    }

    fn plan_of(scan: &Scan, settings: &Settings, layout: &str) -> Plan {
        let mut asked = inputs(scan, settings, "podcast");
        asked.layout = Some(layout);
        plan(&clip(), &asked)
    }

    #[test]
    fn three_people_and_nobody_clearly_talking_are_shown_whole_on_a_band_not_as_a_wrong_face() {
        let settings = settings();
        let scan = scan(Vec::new(), |_| {
            vec![face(400.0, 200.0, 0.5), face(960.0, 200.0, 0.5), face(1500.0, 200.0, 0.5)]
        });
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        assert!(plan.parts.iter().all(|part| part.layout == "band_on_black"), "{:?}", plan.parts);
        assert_eq!(plan.parts[0].crop["picture"].width, 1920);
    }

    #[test]
    fn two_people_and_no_clear_speaker_are_shown_together_wide_on_a_band() {
        let settings = settings();
        let scan = scan(Vec::new(), |_| {
            vec![face(400.0, 200.0, 0.5), face(1300.0, 200.0, 0.52)]
        });
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        assert_eq!(
            plan.parts
                .iter()
                .map(|part| part.layout.as_str())
                .collect::<Vec<_>>(),
            ["band_on_black"]
        );
        assert_eq!(
            plan.parts[0].crop["picture"],
            Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            }
        );
        assert!(plan.report.fallbacks.is_empty(), "{:?}", plan.report.fallbacks);
        assert!(plan.zooms.is_empty());
    }

    #[test]
    fn a_picture_too_small_to_crop_falls_back_and_no_crop_is_blown_up_past_the_limit() {
        let settings = settings();
        let mut small = clip();
        small.video.width = 960;
        small.video.height = 540;
        let mut scan = scan(Vec::new(), |_| vec![face(500.0, 50.0, 0.5)]);
        (scan.width, scan.height) = (960, 540);
        let plan = plan(&small, &inputs(&scan, &settings, "podcast"));
        assert_eq!(plan.parts[0].layout, "full_frame_on_blur");
        assert!(
            plan.report.fallbacks[0]
                .reason
                .contains("more than the 2.50 allowed"),
            "{:?}",
            plan.report.fallbacks
        );
    }

    #[test]
    fn the_game_subtitles_are_found_in_the_lower_middle_and_a_hud_or_a_single_look_is_not_one() {
        let mut scanned = scan(Vec::new(), |_| Vec::new());
        let (w, h) = (f64::from(scanned.width) as f32, f64::from(scanned.height) as f32);
        let line = |x0: f32, x1: f32, y: f32, words: u32| TextBox { x: x0 * w, y: y * h, width: (x1 - x0) * w, height: 0.04 * h, words };
        let camera = Area::new(0.0, 0.42 * f64::from(h), 0.2 * f64::from(w), 0.22 * f64::from(h));
        for (at, sample) in scanned.samples.iter_mut().enumerate() {
            sample.texts = Some(match at % 4 {
                // A subtitle that is wider than most, and a HUD line at the right with numbers: only the first counts.
                0 => vec![line(0.16, 0.84, 0.88, 9), line(0.80, 0.96, 0.93, 3)],
                1 => vec![line(0.22, 0.78, 0.88, 7)],
                2 => vec![line(0.1, 0.2, 0.5, 1)],
                _ => Vec::new(),
            });
        }
        let (left, right) = subtitle_span(&scanned, camera).expect("subtitles are there");
        assert!(left >= f64::from(0.15 * w) && left <= f64::from(0.23 * w), "{left}");
        assert!(right >= f64::from(0.77 * w) && right <= f64::from(0.85 * w), "{right}");
        // One look with a line is not a subtitle; none at all neither.
        let mut once = scan(Vec::new(), |_| Vec::new());
        once.samples[0].texts = Some(vec![line(0.2, 0.8, 0.88, 6)]);
        assert!(subtitle_span(&once, camera).is_none());
        assert!(subtitle_span(&scan(Vec::new(), |_| Vec::new()), camera).is_none());
    }

    #[test]
    fn a_gaming_clip_with_a_camera_puts_the_streamer_above_the_game_and_without_one_asks() {
        let settings = settings();
        let scan = scan(Vec::new(), |_| {
            vec![Face {
                x: 168.0,
                y: 549.0,
                width: 65.0,
                height: 83.0,
                score: 0.9,
                mouth: None,
                look: None,
                blend: None,
            }]
        });
        let camera = CameraBox {
            cutout: false,
            rect: Rect {
                x: 0,
                y: 472,
                width: 388,
                height: 218,
            },
            confirmed: false,
        };
        let with = plan(
            &clip(),
            &Inputs {
                camera: Some(camera),
                ..inputs(&scan, &settings, "gaming")
            },
        );
        assert_eq!(
            with.parts
                .iter()
                .map(|part| part.layout.as_str())
                .collect::<Vec<_>>(),
            ["facecam_above_gameplay"]
        );
        assert_eq!(
            with.parts[0].crop["face"],
            Rect {
                x: 0,
                y: 472,
                width: 388,
                height: 218
            }
        );
        assert!(with.parts[0].crop["game"].x >= 388);
        assert!(with.report.asks.is_empty() && with.zooms.is_empty());
        assert_eq!(
            with.layout_settings["facecam_above_gameplay"]["confirmed"],
            json!(false)
        );
        assert_eq!(
            with.layout_settings["facecam_above_gameplay"]["facecam"]["width"],
            json!(388)
        );
        let without = plan(&clip(), &inputs(&scan, &settings, "gaming"));
        assert_eq!(without.parts[0].layout, "full_frame_on_dark", "no camera: the whole game on a dark canvas, nothing blurred");
        assert_eq!(without.report.asks.len(), 1);
        assert_eq!(without.report.asks[0].code, Code::NoFacecam);
        assert!(without.report.asks[0].message.contains(&clip().id));
    }

    #[test]
    fn three_faces_in_the_game_of_a_gaming_clip_with_no_camera_leave_the_whole_game_shown_and_a_podcast_clip_frames_them() {
        let settings = settings();
        // Three faces of which the one at the left talks first and the one at the right after, with words all through the clip.
        let scan = scan(Vec::new(), |t| {
            let right_talks = t >= 13.0;
            vec![face(100.0, 200.0, if right_talks { 0.1 } else { 0.9 }), face(700.0, 200.0, 0.1), face(1300.0, 200.0, if right_talks { 0.9 } else { 0.1 })]
        });
        let mut clip = clip();
        let said: Vec<f64> = clip.kept.iter().flat_map(|span| (0..).map(move |index| span.start + 0.05 + index as f64 * 0.2).take_while(move |&at| at + 0.15 < span.end)).collect();
        clip.words = said.iter().map(|&start| crate::clips::ClipWord { text: "w".into(), start, end: start + 0.15, confidence: 0.9, fix: None }).collect();
        let game = plan(&clip, &inputs(&scan, &settings, "gaming"));
        assert!(game.parts.iter().all(|part| part.layout == "full_frame_on_dark" && part.crop["picture"].width == 1920), "the whole game, not a band round a character's face: {:?}", game.parts);
        let podcast = plan(&clip, &Inputs { layout: Some("full_frame_on_dark"), ..inputs(&scan, &settings, "podcast") });
        assert!(podcast.parts.iter().any(|part| part.crop["picture"].width < 1920), "a podcast clip on this layout still frames the group: {:?}", podcast.parts);
    }

    #[test]
    fn a_gaming_picture_with_no_captions_is_in_the_middle_of_the_frame_with_the_title_above_it_and_a_podcast_one_keeps_its_room_for_them() {
        let (settings, scan) = (settings(), scan(Vec::new(), |_| Vec::new()));
        let mut quiet = clip();
        quiet.recipe = Some(serde_json::from_value(json!({"name": "gaming_nocam", "captions": {"off": true}})).unwrap());
        let on_blur = |content_type| {
            let made = plan(&quiet, &Inputs { layout: Some("full_frame_on_blur"), ..inputs(&scan, &settings, content_type) });
            let entry = &made.layout_settings["full_frame_on_blur"];
            (entry["placement"]["picture"].clone(), entry["safe_zones"]["title"].clone())
        };
        let (picture, title) = on_blur("gaming");
        // 1080 x 608 in a frame 1920 tall: 656 above it and 656 below, and the title box (220 tall, a gap of 24 above the picture) ends before it starts.
        assert_eq!((picture["y"].clone(), picture["height"].clone()), (json!(656), json!(608)));
        assert!(title["y"].as_u64().unwrap() + title["height"].as_u64().unwrap() <= 656, "{title}");
        // The same clip as a podcast: the picture is above the middle, with room under it for two lines of captions.
        assert_eq!(on_blur("podcast").0["y"], json!(576));
    }

    #[test]
    fn a_layout_a_person_picked_is_kept_and_one_that_is_not_known_falls_back() {
        let settings = settings();
        let scan = scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]);
        let mut picked = clip();
        picked.parts[0].layout = "band_on_black".into();
        picked.parts[0].picked = true;
        let plan_one = plan(&picked, &inputs(&scan, &settings, "podcast"));
        assert_eq!(
            (plan_one.parts[0].layout.as_str(), plan_one.parts[0].picked),
            ("band_on_black", true)
        );
        let forced = plan(
            &clip(),
            &Inputs {
                layout: Some("no_such_layout"),
                ..inputs(&scan, &settings, "podcast")
            },
        );
        assert_eq!(forced.parts[0].layout, "full_frame_on_blur");
        assert!(forced.report.fallbacks[0]
            .reason
            .contains("no layout called"));
    }

    #[test]
    fn a_close_up_with_no_room_for_the_title_stays_a_close_up_and_the_title_may_cover_the_chin() {
        let settings = settings();
        // A face low in the picture: the title cannot go under it, even without the zoom.
        let scan = scan(Vec::new(), |_| {
            vec![Face {
                x: 1100.0,
                y: 650.0,
                width: 260.0,
                height: 330.0,
                score: 0.9,
                mouth: Some(0.5),
                look: None,
                blend: None,
            }]
        });
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        assert_eq!(
            plan.parts
                .iter()
                .map(|part| part.layout.as_str())
                .collect::<Vec<_>>(),
            ["speaker_focus"]
        );
        assert!(
            plan.report.fallbacks.is_empty(),
            "{:?}",
            plan.report.fallbacks
        );
        assert!(
            plan.zooms.is_empty(),
            "the zoom is let go to leave as much room as there is"
        );
        let zones = &plan.layout_settings["speaker_focus"]["safe_zones"];
        let face_bottom = (650.0 + 330.0) * 1080.0 / 800.0;
        assert!(
            (zones["title"]["y"].as_f64().unwrap()) < face_bottom
                && (zones["captions"]["y"].as_f64().unwrap()) > face_bottom,
            "{zones}"
        );
    }

    #[test]
    fn the_title_and_captions_have_zones_clear_of_the_face() {
        let settings = settings();
        let scan = scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]);
        let plan = plan(&clip(), &inputs(&scan, &settings, "podcast"));
        let zones = &plan.layout_settings["speaker_focus"]["safe_zones"];
        assert!(zones["title"]["y"].as_u64().unwrap() > 200, "{zones}");
        // The picture stops above the strip of empty canvas the captions go on.
        assert_eq!(
            plan.layout_settings["speaker_focus"]["placement"]["picture"]["height"],
            json!(1456)
        );
        assert!(zones["captions"]["y"].as_u64().unwrap() >= 1456, "{zones}");
    }

    #[test]
    fn the_part_keeps_where_each_face_lands_on_the_frame_for_the_captions_to_stay_off() {
        let settings = settings();
        // Two people side by side in a wide picture, shown whole in the band: the band is 1080 wide, so 1920 pixels shrink by 0.5625.
        let mut scan = scan(Vec::new(), |_| {
            vec![face(300.0, 200.0, 0.5), face(1300.0, 260.0, 0.1)]
        });
        for sample in &mut scan.samples {
            sample.tone = "c8e63c".repeat(144);
        }
        let mut wanted = inputs(&scan, &settings, "podcast");
        wanted.layout = Some("band_on_black");
        let made = plan(&clip(), &wanted);
        let part = &made.parts[0];
        assert_eq!(part.layout, "band_on_black");
        assert_eq!(part.faces.len(), 2, "{:?}", part.faces);
        let band = &made.layout_settings["band_on_black"]["placement"]["picture"];
        let top = band["y"].as_f64().unwrap();
        let (left, right) = (&part.faces[0], &part.faces[1]);
        assert!(left.x < right.x);
        // The face that starts 200 px down the picture is 200 x 0.5625 px below the band's top.
        assert!(
            (f64::from(left.y) - (top + 200.0 * 0.5625)).abs() <= 2.0,
            "{left:?} {top}"
        );
        assert!((f64::from(left.height) - 340.0 * 0.5625).abs() <= 3.0);
        // The colour behind the captions comes along: the band at the middle of the frame is the yellow-green the scan saw.
        let backdrop = part.backdrop.as_ref().expect("a backdrop");
        assert!(backdrop.slices.len() >= 2 && backdrop.slices[0].len() == 16 * 6);
        assert_eq!(&backdrop.slices[0][8 * 6..9 * 6], "c8e63c");
        // Every layout that shows the picture has them, whatever the blow-up.
        wanted.layout = Some("full_frame_on_dark");
        assert!(!plan(&clip(), &wanted).parts[0].faces.is_empty());
    }

    #[test]
    fn a_lean_plan_is_the_plan_without_the_backdrop_and_the_burned_in_text_and_nothing_else() {
        let settings = settings();
        let mut scan = scan(Vec::new(), |_| vec![face(300.0, 200.0, 0.5)]);
        for sample in &mut scan.samples {
            sample.tone = "c8e63c".repeat(144);
        }
        let mut wanted = inputs(&scan, &settings, "podcast");
        wanted.layout = Some("band_on_black");
        let whole = plan(&clip(), &wanted);
        let shared = Shared::of(&clip(), &scan, &settings, &[]);
        let lean = plan_with(&clip(), &wanted, &shared, true);
        assert!(whole.parts[0].backdrop.is_some() && lean.parts[0].backdrop.is_none());
        let stripped: Vec<Part> = whole.parts.iter().map(|part| Part { backdrop: None, burned: Vec::new(), ..part.clone() }).collect();
        assert_eq!(lean.parts, stripped);
        assert_eq!((&lean.zooms, &lean.layout_settings), (&whole.zooms, &whole.layout_settings));
        // The inputs worked out once give the same whole plan.
        assert_eq!(plan_with(&clip(), &wanted, &shared, false).parts, whole.parts);
    }

    #[test]
    fn a_picture_that_fills_the_frame_needs_more_blow_up_and_a_low_resolution_clip_keeps_the_usual_solo_picture_with_its_room_below() {
        let settings = settings();
        // 1152 x 648: the usual crop (480 wide) is shown at 2.25 times; the crop for the whole frame (364 wide) at 2.97, over the 2.7 a picture that fills the frame may have.
        let mut small = scan(Vec::new(), |_| vec![Face { x: 660.0, y: 120.0, width: 156.0, height: 204.0, ..face(0.0, 0.0, 0.5) }]);
        (small.width, small.height) = (1152, 648);
        let mut wanted = inputs(&small, &settings, "podcast");
        wanted.layout = Some("speaker_focus");
        let mut off = clip();
        off.recipe = Some(serde_json::from_value(json!({"name": "x", "captions": {"off": true}})).unwrap());
        let made = plan(&off, &wanted);
        assert!(made.report.fallbacks.is_empty(), "{:?}", made.report.fallbacks);
        assert!(made.parts.iter().all(|part| part.layout == "speaker_focus"));
        let picture = &made.layout_settings["speaker_focus"]["placement"]["picture"];
        assert_eq!(picture["height"], json!(1456), "the room under the picture is kept");
        // The look still says what the style says, so that the clip is not planned again for it.
        assert!(made.planned_for.look.whole);
        // From a picture that takes it, the whole frame is used.
        let big = scan(Vec::new(), |_| vec![face(1100.0, 300.0, 0.5)]);
        let mut wanted = inputs(&big, &settings, "podcast");
        wanted.layout = Some("speaker_focus");
        assert_eq!(plan(&off, &wanted).layout_settings["speaker_focus"]["placement"]["picture"]["height"], json!(1920));
        // And from a 720p video, which the reels fill the frame from: 2.67 times.
        let mut hd = scan(Vec::new(), |_| vec![Face { x: 733.0, y: 200.0, width: 173.0, height: 227.0, ..face(0.0, 0.0, 0.5) }]);
        (hd.width, hd.height) = (1280, 720);
        let mut wanted = inputs(&hd, &settings, "podcast");
        wanted.layout = Some("speaker_focus");
        let filled = plan(&off, &wanted);
        assert!(filled.report.fallbacks.is_empty(), "{:?}", filled.report.fallbacks);
        assert_eq!(filled.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 0, "y": 0, "width": 1080, "height": 1920}));
        let crop = filled.parts[0].crop["picture"];
        // (The clip file's crops are in pixels of the video, which is 1920 wide.)
        assert!((crop.width, crop.height) == (607, 1080) && crop.x <= 1100 && crop.x + crop.width >= 1360, "the face is whole in {crop:?}");
        // With captions under the picture, the same video is enlarged no more than it ever was.
        assert!(plan(&clip(), &wanted).report.most_enlarged <= 2.5);
    }

    #[test]
    fn the_wide_window_shows_one_speaker_close_and_a_shot_with_two_people_whole() {
        let (settings, one) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        // One person: a 16:9 window in the middle of the frame, cropped in until the face is about half its height, the face whole in it.
        let close = plan(&styled(json!({"frame": "close", "captions": {"place": "beside"}})), &inputs(&one, &settings, "podcast"));
        assert!(close.report.fallbacks.is_empty() && close.parts.iter().all(|part| part.layout == "speaker_focus"));
        assert_eq!(close.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 0, "y": 656, "width": 1080, "height": 608}));
        let crop = close.parts[0].crop["picture"];
        assert!(crop.width < 1920 && (crop.width as f64 / crop.height as f64 - 1080.0 / 608.0).abs() < 0.01, "{crop:?}");
        assert!(crop.x <= 1100 && crop.x + crop.width >= 1360, "the face is whole in {crop:?}");
        let landed = close.parts[0].faces[0].height as f64;
        assert!(landed >= 0.4 * 608.0 && landed <= 0.75 * 608.0, "the face is {landed} tall in the window");
        assert_eq!(close.planned_for.look.frame, Some(Framing::Close));
        // Two people in the shot: the whole picture, both of them in it, and each one's face kept for the captions to go between.
        let two = scan(Vec::new(), |_| vec![face(300.0, 300.0, 0.5), face(1300.0, 300.0, 0.5)]);
        let whole = plan(&styled(json!({"frame": "close", "captions": {"place": "beside"}})), &inputs(&two, &settings, "podcast"));
        let crop = whole.parts[0].crop["picture"];
        assert!(crop.width >= 1900 && crop.height == 1080, "{crop:?}");
        assert_eq!(whole.parts[0].faces.len(), 2, "{:?}", whole.parts[0].faces);
    }

    #[test]
    fn a_window_frame_shows_the_speaker_in_a_window_in_the_middle_of_the_frame_with_the_headline_above_it() {
        let mut hd = scan(Vec::new(), |_| vec![Face { x: 733.0, y: 200.0, width: 173.0, height: 227.0, ..face(0.0, 0.0, 0.5) }]);
        (hd.width, hd.height) = (1280, 720);
        let (settings, scan) = (settings(), scan(Vec::new(), |_| vec![face(1100.0, 200.0, 0.5)]));
        let wanted = inputs(&scan, &settings, "podcast");
        // Tall: 4:5, as wide as the frame, in the middle of its height.
        let tall = plan(&styled(json!({"frame": "tall", "captions": {"place": "over"}})), &wanted);
        assert!(tall.report.fallbacks.is_empty() && tall.parts.iter().all(|part| part.layout == "speaker_focus"));
        let entry = &tall.layout_settings["speaker_focus"];
        assert_eq!(entry["placement"]["picture"], json!({"x": 0, "y": 285, "width": 1080, "height": 1350}));
        // A window is a close-up: the face (340 tall in the picture) is a third of the window's height, so the crop is closer than the tallest one the picture has.
        let crop = tall.parts[0].crop["picture"];
        assert_eq!((crop.width, crop.height), (800, 1000));
        assert!(crop.x <= 1100 && crop.x + crop.width >= 1360, "the face is whole in {crop:?}");
        // The headline is on the black above the window, and captions over the picture have the low part of the window.
        let (title, captions) = (&entry["safe_zones"]["title"], &entry["safe_zones"]["captions"]);
        assert_eq!(title["y"].as_u64().unwrap() + title["height"].as_u64().unwrap(), 285 - 24);
        assert_eq!(captions["y"].as_u64().unwrap() + captions["height"].as_u64().unwrap(), 285 + 1350 - 24);
        assert!(!entry.contains_key("corners"));
        assert_eq!(tall.planned_for.look.frame, Some(Framing::Tall));
        // Captions below are on the black under the window.
        let below = plan(&styled(json!({"frame": "tall"})), &wanted);
        assert_eq!(below.layout_settings["speaker_focus"]["placement"]["picture"], entry["placement"]["picture"]);
        assert_eq!(below.layout_settings["speaker_focus"]["safe_zones"]["captions"]["y"], json!(285 + 1350 + 24));
        // Square, and the same with rounded corners alone, and with padding.
        let square = plan(&styled(json!({"frame": "square", "pad": "corners"})), &wanted);
        assert_eq!(square.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 0, "y": 420, "width": 1080, "height": 1080}));
        assert_eq!(square.layout_settings["speaker_focus"]["corners"], json!({"picture": 48}));
        assert_eq!(square.parts[0].crop["picture"].width, 998);
        let padded = plan(&styled(json!({"frame": "tall", "pad": "rounded"})), &wanted);
        assert_eq!(padded.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 54, "y": 353, "width": 972, "height": 1215}));
        // From a 720p video the window needs 1.875 times, and a little more for the close-up: never more than the closest a small face is shown.
        let small = plan(&styled(json!({"frame": "tall", "captions": {"off": true}})), &inputs(&hd, &settings, "podcast"));
        assert!(small.report.fallbacks.is_empty() && small.report.most_enlarged <= 2.2, "{:?}", small.report);
        // The full-screen frame is no window: its picture fills the whole frame, wherever the captions are (they are on the picture, under the face).
        let solo = plan(&styled(json!({"frame": "solo"})), &wanted);
        assert_eq!(solo.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 0, "y": 0, "width": 1080, "height": 1920}));
        let captions = &solo.layout_settings["speaker_focus"]["safe_zones"]["captions"];
        assert!(captions["y"].as_u64().unwrap() > 1000 && captions["y"].as_u64().unwrap() + captions["height"].as_u64().unwrap() <= 1920 - 140);
        assert!(solo.planned_for.look.whole);
    }

    /// A face of a wide shot: `height` pixels tall, its left edge at `x`.
    fn small(x: f32, height: f32, mouth: f32) -> Face {
        Face { x, y: 400.0, width: height * 0.76, height, score: 0.9, mouth: Some(mouth), look: None, blend: None }
    }

    #[test]
    fn each_shot_is_shown_the_way_the_style_says_for_how_many_people_are_in_it() {
        let settings = settings();
        // Two people until the camera cuts at 13, then one of them alone.
        let scan = scan(vec![13.0], |t| if t < 13.0 { vec![face(300.0, 320.0, 0.9), face(1300.0, 320.0, 0.1)] } else { vec![face(1000.0, 200.0, 0.5)] });
        let made = |frame: &str, two: &str| plan(&styled(json!({"frame": frame, "several": {"two": two, "three": "whole", "four": "whole"}})), &inputs(&scan, &settings, "podcast"));
        let layouts = |plan: &Plan| {
            let mut names: Vec<String> = plan.parts.iter().map(|part| part.layout.clone()).collect();
            names.dedup();
            names
        };
        // Stacked: the two fill the frame one above the other, left on top; the shot with one person is the full-screen frame, with nothing said.
        let stacked = made("solo", "stacked");
        assert_eq!(layouts(&stacked), ["two_up", "speaker_focus"]);
        let placed = &stacked.layout_settings["two_up"]["placement"];
        assert_eq!((placed["top"]["y"].as_u64(), placed["bottom"]["y"].as_u64().unwrap() + placed["bottom"]["height"].as_u64().unwrap()), (Some(0), 1920));
        assert!(stacked.parts[0].crop["top"].x < stacked.parts[0].crop["bottom"].x);
        assert_eq!(stacked.layout_settings["speaker_focus"]["placement"]["picture"]["height"], json!(1920));
        assert_eq!(stacked.report.groups, BTreeMap::from([(2, Shots { shots: 1, uncut: 0 })]), "one camera shot, in two pieces");
        // The longest shot with two people is the second kept stretch (10.88 to 12.62): its middle is where a picture of such a shot is taken.
        assert!((stacked.report.group_moments[&2].0 - 11.75).abs() < 1e-9, "{:?}", stacked.report.group_moments);
        assert!(stacked.report.fallbacks.is_empty());
        // Side by side, picture in picture and the whole shot, each for the two-person shots only.
        assert_eq!(layouts(&made("solo", "side")), ["side_by_side", "speaker_focus"]);
        assert_eq!(layouts(&made("solo", "pip")), ["picture_in_picture", "speaker_focus"]);
        assert_eq!(layouts(&made("solo", "whole")), ["band_on_black", "speaker_focus"]);
        assert_eq!(layouts(&made("centered", "side")), ["side_by_side", "band_on_black"]);
        // Speaker only: the one-person frame all through, on one of the two people at a time.
        let speaker = made("solo", "speaker");
        assert_eq!(layouts(&speaker), ["speaker_focus"]);
        assert!(speaker.parts.iter().any(|part| matches!(part.speaker.as_deref(), Some("left" | "right"))), "{:?}", speaker.parts.iter().map(|part| &part.speaker).collect::<Vec<_>>());
        // In a window the speaker is in the window, and the whole shot is a band.
        assert_eq!(layouts(&made("tall", "speaker")), ["speaker_focus"]);
        assert_eq!(layouts(&made("tall", "whole")), ["band_on_black", "speaker_focus"]);
        // A clip whose style says nothing for the shots with several people is planned as it always was.
        let before = plan(&styled(json!({"frame": "tall"})), &inputs(&scan, &settings, "podcast"));
        assert!(before.planned_for.look.several.is_empty() && before.report.groups[&2].shots == 1);
    }

    #[test]
    fn a_style_from_before_the_choice_by_shot_looks_the_same_in_a_panel_clip() {
        let settings = settings();
        // Three and four people at a table, one of them talking at a time: the old whole-shot frame cropped the band toward the talker.
        let three = together(&[200.0, 900.0, 1500.0]);
        let four = scan(Vec::new(), |t| [150.0, 600.0, 1050.0, 1500.0].iter().enumerate().map(|(person, x)| face(*x, 320.0, if (t as usize / 2) % 4 == person { 0.9 } else { 0.1 })).collect());
        for scan in [&three, &four] {
            let band = Inputs { layout: Some("band_on_black"), ..inputs(scan, &settings, "podcast") };
            let before = plan(&clip(), &band);
            // What the usual choice (and every ready-made style on the whole shot) says now: two people whole, a bigger group by its speaker.
            let now = plan(&styled(json!({"frame": "centered", "several": {"two": "whole", "three": "speaker", "four": "speaker"}})), &band);
            assert!(before.parts.iter().any(|part| part.speaker.is_some()), "the old frame followed the talker: {:?}", before.parts);
            assert_eq!((&now.parts, &now.zooms, &now.layout_settings), (&before.parts, &before.zooms, &before.layout_settings));
            // On a blurred copy the old frame showed such a shot whole, and still does.
            let blur = Inputs { layout: Some(FALLBACK), ..inputs(scan, &settings, "podcast") };
            let blurred = plan(&styled(json!({"frame": "centered", "bg": {"kind": "blur"}, "several": {"two": "whole", "three": "speaker", "four": "speaker"}})), &blur);
            assert_eq!(blurred.parts, plan(&clip(), &blur).parts);
            assert!(blurred.parts.iter().all(|part| part.layout == FALLBACK && part.speaker.is_none()));
            // Whole shot for the group is the whole table, which is another picture.
            let whole = plan(&styled(json!({"frame": "centered", "several": {"two": "whole", "three": "whole", "four": "whole"}})), &band);
            assert!(whole.parts.iter().all(|part| part.speaker.is_none()) && whole.parts != before.parts);
        }
    }

    #[test]
    fn someone_found_only_now_and_then_is_still_followed_when_they_talk_and_a_shot_is_shown_one_way_through_its_jump_cuts() {
        let settings = settings();
        let style = |two: &str| styled(json!({"frame": "solo", "several": {"two": two, "three": "speaker", "four": "speaker"}}));
        // An interview: the guest on the right is in profile and found at two looks in six; they talk for the second half.
        let profile = scan(Vec::new(), |t| {
            let mut faces = vec![face(300.0, 320.0, if t < 12.0 { 0.9 } else { 0.05 })];
            if ((t * 5.0).round() as i64) % 6 < 2 {
                faces.push(face(1300.0, 320.0, if t < 12.0 { 0.05 } else { 0.9 }));
            }
            faces
        });
        let old = plan(&clip(), &inputs(&profile, &settings, "podcast"));
        let now = plan(&style("stacked"), &inputs(&profile, &settings, "podcast"));
        // Not two people for a cut-out, and not narrowed to the listener either: the crop moves to the guest as it did before.
        assert!(now.report.groups.is_empty(), "{:?}", now.report.groups);
        let on_right = |plan: &Plan| plan.parts.iter().any(|part| part.crop.get("picture").is_some_and(|crop| crop.x > 900));
        assert!(on_right(&old), "the old plan follows the guest: {:?}", old.parts.iter().map(|part| part.crop.get("picture")).collect::<Vec<_>>());
        assert!(on_right(&now), "{:?}", now.parts.iter().map(|part| part.crop.get("picture")).collect::<Vec<_>>());
        // A face in a picture on the wall (small) is ruled out, and the one person is the only one the frame is made for.
        let poster = scan(Vec::new(), |_| vec![face(300.0, 320.0, 0.9), small(1500.0, 60.0, 0.0)]);
        let alone = plan(&style("stacked"), &inputs(&poster, &settings, "podcast"));
        assert!(alone.parts.iter().all(|part| part.layout == "speaker_focus" && part.speaker.is_none()), "{:?}", alone.parts);
        // One camera shot in three kept pieces, the second person out of sight in the last piece: all three pieces are stacked, and it is one shot.
        let leaves = scan(Vec::new(), |t| if t < 14.0 { vec![face(300.0, 320.0, 0.9), face(1300.0, 320.0, 0.1)] } else { vec![face(300.0, 320.0, 0.9)] });
        let stacked = plan(&style("stacked"), &inputs(&leaves, &settings, "podcast"));
        let layouts: Vec<&str> = stacked.parts.iter().map(|part| part.layout.as_str()).collect();
        assert!(!layouts.contains(&"speaker_focus"), "no flip to full screen at a jump cut: {layouts:?}");
        assert_eq!(stacked.report.groups[&2].shots, 1);
    }

    #[test]
    fn small_people_of_a_wide_shot_are_cut_out_enlarged_up_to_four_times_and_a_shot_that_cannot_be_cut_shows_whole_and_says_so() {
        let settings = settings();
        let style = |two: &str| styled(json!({"frame": "solo", "several": {"two": two, "three": "whole", "four": "grid"}}));
        // Faces 60 pixels tall in a 1080p wide shot: too small for the old frames, cut out now.
        let wide = scan(Vec::new(), |_| vec![small(600.0, 60.0, 0.9), small(1250.0, 60.0, 0.1)]);
        let old = plan(&styled(json!({"frame": "split"})), &Inputs { layout: Some("band_on_black"), ..inputs(&wide, &settings, "podcast") });
        assert_eq!(old.parts[0].layout, "band_on_black", "the old split frame kept such a shot whole");
        for (two, layout) in [("stacked", "two_up"), ("side", "side_by_side"), ("pip", "picture_in_picture"), ("speaker", "speaker_focus")] {
            let plan = plan(&style(two), &inputs(&wide, &settings, "podcast"));
            assert!(plan.parts.iter().all(|part| part.layout == layout), "{two}: {:?}", plan.parts.iter().map(|part| &part.layout).collect::<Vec<_>>());
            assert!(plan.report.fallbacks.is_empty() && plan.report.groups[&2].uncut == 0, "{two}: {:?}", plan.report.fallbacks);
            assert!(plan.report.most_enlarged > 2.7 && plan.report.most_enlarged <= 4.05, "{two}: {}", plan.report.most_enlarged);
            // Every face is whole inside its piece of the picture.
            for part in &plan.parts {
                for (piece, crop) in part.crop.iter().filter(|(piece, _)| piece.as_str() != "focus") {
                    let inside = [600.0, 1250.0].iter().any(|x| f64::from(crop.x) <= *x && f64::from(crop.x + crop.width) >= x + 46.0 && crop.y <= 400 && crop.y + crop.height >= 460);
                    assert!(inside, "{two} {piece}: {crop:?}");
                }
            }
        }
        // Faces 14 pixels tall would land tiny even four times as big: the shot is shown whole, and the plan says how many such shots there are.
        let far = scan(Vec::new(), |_| vec![small(600.0, 14.0, 0.9), small(1250.0, 14.0, 0.1)]);
        for two in ["stacked", "side", "pip", "speaker"] {
            let plan = plan(&style(two), &inputs(&far, &settings, "podcast"));
            assert!(plan.parts.iter().all(|part| part.layout == "band_on_black"), "{two}");
            assert_eq!(plan.report.groups[&2], Shots { shots: 1, uncut: 1 }, "{two}");
            assert!(plan.report.fallbacks.iter().all(|fallback| fallback.wanted == two) && !plan.report.fallbacks.is_empty());
        }
        // Four people: a grid, row by row from the left; and a face on the wall behind them is not a fifth person.
        let four = scan(Vec::new(), |_| vec![small(200.0, 140.0, 0.9), small(650.0, 140.0, 0.1), small(1100.0, 140.0, 0.1), small(1550.0, 140.0, 0.1), small(900.0, 40.0, 0.0)]);
        let grid = plan(&style("whole"), &inputs(&four, &settings, "podcast"));
        assert!(grid.parts.iter().all(|part| part.layout == "grid_of_four"), "{:?}", grid.parts.iter().map(|part| &part.layout).collect::<Vec<_>>());
        let crops = &grid.parts[0].crop;
        assert!(crops["one"].x < crops["two"].x && crops["two"].x < crops["three"].x && crops["three"].x < crops["four"].x);
        assert_eq!(grid.report.groups, BTreeMap::from([(4, Shots { shots: 1, uncut: 0 })]));
        assert_eq!(grid.parts[0].speaker.as_deref().map(|label| label.split(", ").count()), Some(4));
    }

    #[test]
    fn the_settings_of_a_plan_with_square_corners_made_round_are_those_of_the_plan_with_rounded_corners() {
        let (settings, scan) = (settings(), together(&[300.0, 1300.0]));
        let radius = settings.layouts.shapes.card.radius;
        // Each frame the studio plans, edge to edge and with padding: the plain plan made round is the round plan, in everything the window draws from.
        for style in [json!({}), json!({"frame": "solo"}), json!({"frame": "tall", "captions": {"place": "over"}}), json!({"frame": "pip"}), json!({"frame": "split"}), json!({"size": "1:1"})] {
            for layout in [None, Some("band_on_black"), Some("post_card")] {
                for (plain, round) in [("none", "corners"), ("padded", "rounded")] {
                    let of = |pad: &str| {
                        let mut wanted = style.clone();
                        wanted["pad"] = json!(pad);
                        let mut asked = inputs(&scan, &settings, "podcast");
                        asked.layout = layout;
                        plan(&styled(wanted), &asked)
                    };
                    let (mut made, wanted) = (of(plain), of(round));
                    round_corners(&mut made.layout_settings, radius);
                    assert_eq!(made.layout_settings, wanted.layout_settings, "{style} {layout:?} {plain}");
                    assert_eq!((made.parts, made.zooms), (wanted.parts, wanted.zooms), "{style} {layout:?} {plain}");
                }
            }
        }
    }

    #[test]
    fn a_window_stays_a_window_where_nobody_is_in_the_picture_and_keeps_a_face_that_moves_whole() {
        let settings = settings();
        // Nobody: the middle of the picture in the window, not the blurred frame.
        let empty = scan(Vec::new(), |_| Vec::new());
        let made = plan(&styled(json!({"frame": "tall", "captions": {"place": "low"}})), &inputs(&empty, &settings, "podcast"));
        assert!(made.parts.iter().all(|part| part.layout == "speaker_focus"), "{:?}", made.parts.iter().map(|part| &part.layout).collect::<Vec<_>>());
        let crop = made.parts[0].crop["picture"];
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (528, 0, 864, 1080));
        assert_eq!(made.layout_settings["speaker_focus"]["placement"]["picture"]["y"], json!(285));
        // A face that moves across the picture is whole in the window at every look.
        let moving = |t: f64| vec![face((990.0 - 230.0 * ((t - 11.0) / 1.0).clamp(0.0, 1.0)) as f32, 250.0, 0.5)];
        let scan = scan(Vec::new(), moving);
        let made = plan(&styled(json!({"frame": "tall", "captions": {"place": "low"}})), &inputs(&scan, &settings, "podcast"));
        let outside: Vec<f64> = scan
            .samples
            .iter()
            .filter(|sample| (10.88..12.62).contains(&sample.t))
            .filter(|sample| {
                let part = made.parts.iter().rev().find(|part| part.start <= sample.t + 1e-6).expect("a part");
                let (crop, face) = (part.crop["picture"], &sample.faces[0]);
                f64::from(face.x) < f64::from(crop.x) || f64::from(face.x + face.width) > f64::from(crop.x + crop.width)
            })
            .map(|sample| sample.t)
            .collect();
        assert!(outside.is_empty(), "the face is cut by the window at {outside:?}: {:?}", made.parts.iter().map(|part| (part.start, part.crop["picture"], part.crop.get("focus"))).collect::<Vec<_>>());
    }

    /// A face that moves across the picture is never left cut by the edge of a picture that fills the frame (the crop is aimed where the face is just after a
    /// stretch starts, and moves on as soon as the face is not whole inside it with a little room), where a crop made for the middle of the whole shot cut it.
    #[test]
    fn a_picture_over_the_whole_frame_keeps_a_face_that_moves_whole_inside_the_crop() {
        let settings = settings();
        // Looking left and leaning away while the clip's second stretch (10.88 to 12.62) is on: still at 990, then to 760 within a second, and still.
        let moving = |t: f64| {
            let x = 990.0 - 230.0 * ((t - 11.0) / 1.0).clamp(0.0, 1.0);
            vec![face(x as f32, 250.0, 0.5)]
        };
        let scan = scan(Vec::new(), moving);
        let mut wanted = inputs(&scan, &settings, "podcast");
        wanted.layout = Some("speaker_focus");
        let mut off = clip();
        off.recipe = Some(serde_json::from_value(json!({"name": "x", "captions": {"off": true}})).unwrap());
        let made = plan(&off, &wanted);
        let outside: Vec<f64> = scan
            .samples
            .iter()
            .filter(|sample| (10.88..12.62).contains(&sample.t))
            .filter(|sample| {
                let part = made.parts.iter().rev().find(|part| part.start <= sample.t + 1e-6).expect("a part");
                let crop = part.crop["picture"];
                let face = &sample.faces[0];
                f64::from(face.x) < f64::from(crop.x) || f64::from(face.x + face.width) > f64::from(crop.x + crop.width)
            })
            .map(|sample| sample.t)
            .collect();
        assert!(outside.is_empty(), "the face is cut by the crop at {outside:?}: {:?}", made.parts.iter().map(|part| (part.start, part.crop["picture"], part.crop["focus"])).collect::<Vec<_>>());
        
    }
}
