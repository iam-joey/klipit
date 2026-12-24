//! The layout slot: what every layout is, so that each one is an add-on.
//!
//! A layout decides how a part of the source picture fills the vertical frame
//! of 1080 x 1920. It is given the picture's size and who or what is in it,
//! and either says which pieces of the source to show, where on the frame each
//! goes, and where the title and the captions may sit, or refuses and says why.
//! A new layout is one new file in `kinds` that implements [`Layout`], and one
//! line in [`all`].

use std::collections::BTreeMap;

use super::settings;
use crate::clips::{Rect, Shape};

/// The frame every layout fills: 1080 wide, and 1920 tall for the usual 9:16 (1080 for 1:1 and 1350 for 4:5, see [`canvas_height`]).
pub const CANVAS_WIDTH: f64 = 1080.0;
pub const CANVAS_HEIGHT: f64 = Shape::Tall.height() as f64;

/// How tall the frame is that `zones` are for.
pub fn canvas_height(zones: &settings::Zones) -> f64 {
    f64::from(zones.canvas_height)
}

/// The width the picture may have: the frame's, less the padding of a card on each side.
pub fn picture_width(zones: &settings::Zones) -> f64 {
    CANVAS_WIDTH - 2.0 * f64::from(zones.inset)
}

/// A rectangle with fractions of a pixel, for working things out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// The smallest area that holds both.
    pub fn union(self, other: Area) -> Area {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Area::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    /// Whether the two areas share any room (areas that only meet at an edge do not).
    pub fn overlaps(&self, other: &Area) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// The share of `other` that lies inside this area, 0 to 1.
    pub fn holds(&self, other: &Area) -> f64 {
        let wide = (self.right().min(other.right()) - self.x.max(other.x)).max(0.0);
        let high = (self.bottom().min(other.bottom()) - self.y.max(other.y)).max(0.0);
        if other.width * other.height <= 0.0 {
            return 0.0;
        }
        wide * high / (other.width * other.height)
    }

    /// Where a piece of the source that sits in `from`, shown `from` -> `to`, lands.
    pub fn mapped(&self, from: &Area, to: &Area) -> Area {
        let (sx, sy) = (to.width / from.width, to.height / from.height);
        Area::new(
            to.x + (self.x - from.x) * sx,
            to.y + (self.y - from.y) * sy,
            self.width * sx,
            self.height * sy,
        )
    }

    /// The nearest whole pixels that still lie inside a picture of `width` x `height`.
    pub fn to_rect(&self, width: f64, height: f64) -> Rect {
        let (x, y) = (
            self.x.floor().clamp(0.0, width - 1.0),
            self.y.floor().clamp(0.0, height - 1.0),
        );
        Rect {
            x: x as u32,
            y: y as u32,
            width: (self.right().ceil().min(width) - x).max(1.0) as u32,
            height: (self.bottom().ceil().min(height) - y).max(1.0) as u32,
        }
    }

    /// The area scaled about the origin, to go from pixels of one picture to pixels of another.
    pub fn scaled(&self, by: f64) -> Area {
        Area::new(self.x * by, self.y * by, self.width * by, self.height * by)
    }
}

impl From<Rect> for Area {
    fn from(rect: Rect) -> Self {
        Area::new(
            f64::from(rect.x),
            f64::from(rect.y),
            f64::from(rect.width),
            f64::from(rect.height),
        )
    }
}

/// A streamer's camera in the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub border: Area,
    /// Where the face usually is inside it, when known.
    pub face: Option<Area>,
    /// The span (left, right, in pixels of the picture) the game's own subtitles take across it, when it shows any in the clip: a layout
    /// that crops the game keeps the whole of the line in view (see [`super::kinds::facecam_above_gameplay`]).
    pub subtitles: Option<(f64, f64)>,
    /// The streamer is cut out and laid over the game (there is no camera box): the "border" is the cut-out's own, and the game is behind it. A
    /// layout then shows the game from where its action is (the middle of the picture), taking in a little of the cut-out when it must, instead
    /// of from beside it, which cuts the game's character out of the panel.
    pub cutout: bool,
}

/// What a layout is given for one stretch of the picture.
#[derive(Clone, Copy)]
pub struct View<'a> {
    /// The size of the picture, in pixels.
    pub width: f64,
    pub height: f64,
    /// The face to show: whoever is talking, or the only one there. A layout that does not follow a person is given the part of the picture
    /// to show (a group in a wide shot) instead of the whole picture, if there is one.
    pub focus: Option<Area>,
    /// The face of the other person, for a layout that shows two.
    pub partner: Option<Area>,
    /// The face of a third person, for a layout that shows three.
    pub third: Option<Area>,
    /// The face of a fourth, for a layout that shows four.
    pub fourth: Option<Area>,
    pub camera: Option<Camera>,
    /// Whether the layout may leave room to zoom in on jump cuts.
    pub allow_zoom: bool,
    pub settings: &'a settings::Layouts,
}

/// Why a layout cannot show a stretch of the picture. Said in plain words.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    NoFace,
    NoCamera,
    /// The face does not fit in the crop.
    FaceCut,
    /// Showing it would blow a crop up past the limit.
    TooBig {
        needed: f64,
        most: f64,
    },
    /// There is no room on the frame for the title and the captions without covering a face.
    NoRoom,
    /// The picture is too small to lay out.
    TooSmall,
    /// The face is so small in the picture that even a close crop leaves it this many pixels tall on the frame.
    FaceSmall {
        landing: f64,
    },
    /// The layout is made for the 9:16 frame only.
    OtherShape,
}

/// The limits a crop of a face is held to, one by one: the face fits in the crop; the crop is not enlarged past the most allowed; the face does not
/// land smaller than the smallest allowed (its height on the frame, in pixels).
pub fn face_fits(rules: &settings::SpeakerFocus, crop: &Area, face: &Area) -> Result<(), Reason> {
    if crop.holds(face) < rules.face_fit {
        return Err(Reason::FaceCut);
    }
    Ok(())
}

pub fn not_too_big(most: f64, scale: f64) -> Result<(), Reason> {
    if scale > most {
        return Err(Reason::TooBig {
            needed: scale,
            most,
        });
    }
    Ok(())
}

pub fn not_too_small(rules: &settings::SpeakerFocus, landing: f64) -> Result<(), Reason> {
    if landing < rules.smallest_face {
        return Err(Reason::FaceSmall { landing });
    }
    Ok(())
}

/// All three, in that order, for a face shown in `crop` at `scale` times its size in the picture.
pub fn face_crop_is_fine(
    rules: &settings::SpeakerFocus,
    crop: &Area,
    face: &Area,
    scale: f64,
) -> Result<(), Reason> {
    face_fits(rules, crop, face)?;
    not_too_big(rules.max_enlargement, scale)?;
    not_too_small(rules, face.height * scale)
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reason::NoFace => write!(f, "no face to show"),
            Reason::NoCamera => write!(f, "no streamer camera"),
            Reason::FaceCut => write!(f, "the face does not fit in the crop"),
            Reason::TooBig { needed, most } => write!(
                f,
                "the crop would be enlarged {needed:.2} times, more than the {most:.2} allowed"
            ),
            Reason::NoRoom => write!(
                f,
                "no room for the title and captions without covering a face"
            ),
            Reason::TooSmall => write!(f, "the picture is too small"),
            Reason::OtherShape => write!(f, "the layout is only for the 9:16 frame"),
            Reason::FaceSmall { landing } => write!(
                f,
                "the face would be only {landing:.0} pixels tall even in a close crop"
            ),
        }
    }
}

/// How a layout shows one stretch of the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    /// The pieces of the source that are shown, by name, in pixels of the picture.
    pub crops: BTreeMap<&'static str, Area>,
    /// Where each piece goes on the 1080 x 1920 frame, by the same names.
    pub placement: BTreeMap<&'static str, Area>,
    /// The most any piece is blown up by: its size on the frame over its size in the source.
    pub enlargement: f64,
    /// Faces as they land on the frame: the title and the captions stay off these.
    pub clear: Vec<Area>,
    /// How far a jump cut may zoom in: 1 for not at all.
    pub zoom: f64,
}

/// Where the title and the captions may sit on the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zones {
    pub title: Area,
    pub captions: Area,
}

pub trait Layout: Sync {
    /// The name written in clip files.
    fn name(&self) -> &'static str;

    /// Whether the picture follows one person: the layout is given the speaker's face, and the
    /// picture is moved when the speaker changes.
    fn follows_person(&self) -> bool {
        false
    }

    /// Whether a layout that shows the whole picture should show who is talking instead (a close crop, two people, a part of the picture
    /// with the active ones) when the shot holds a group of people.
    fn frames_groups(&self) -> bool {
        false
    }

    /// The shapes of frame it is made for. A layout whose places are numbers on the 9:16 frame says that here; the plan, the studio's list of plans and
    /// the choice's checks all read it.
    fn shapes(&self) -> &'static [Shape] {
        &Shape::ALL
    }

    /// How round the corners of the window are, for a layout that is a card: the page it draws leaves the picture showing through a window of this radius,
    /// and the clip file says so (`corners`, as for any piece) for whatever else draws the picture.
    fn window_radius(&self) -> Option<u32> {
        None
    }

    /// The measures of a layout whose card the captions program draws, by name: the clip file carries them (`measures`) so that the program draws the card where
    /// the layout put it, with no copy of the numbers of its own for a clip planned now.
    fn measures(&self) -> Option<BTreeMap<&'static str, f64>> {
        None
    }

    /// Whether a person may pick it as a layout: a card layout (`kinds::cards`) comes with its template instead.
    fn listed(&self) -> bool {
        true
    }

    /// How the layout shows `view`, or why it cannot.
    fn fit(&self, view: &View) -> Result<Fit, Reason>;

    /// Where the title and the captions may sit given every stretch the layout is used for, or
    /// `None` when there is no room without covering a face.
    fn zones(&self, fits: &[&Fit], settings: &settings::Layouts) -> Option<Zones>;

    /// Whether `fit` leaves the title clear of every face. A layout that lets the title sit over a face when
    /// there is no room says no here, so that the plan can first try a fit that leaves room.
    fn title_clear(&self, fit: &Fit, settings: &settings::Layouts) -> bool {
        self.zones(&[fit], settings).is_some()
    }
}

/// Refuses a frame that `layout` is not made for (`Layout::shapes`): the frame is the one `zones` are for.
pub fn made_for(layout: &dyn Layout, zones: &settings::Zones) -> Result<(), Reason> {
    match Shape::of_height(zones.canvas_height) {
        Some(shape) if layout.shapes().contains(&shape) => Ok(()),
        _ => Err(Reason::OtherShape),
    }
}

/// The layouts that are frames of a gaming video in Style Studio and nothing else: the chat is not told their names (its list of tools is what it
/// is for a podcast, and is held to a size), and they are not in the plain menu of layouts.
pub const GAMING_FRAMES: [&str; 6] = [
    "gameplay_above_facecam",
    "game_with_inset",
    "game_with_window",
    "game_only",
    "game_box_with_camera",
    "camera_band",
];

/// Every layout the engine has.
pub fn all() -> [&'static dyn Layout; 18] {
    use super::kinds::{
        band_on_black::BandOnBlack,
        boxes::{CameraBand, GameBoxWithCamera},
        cards::{NewsCard, PostCard},
        facecam_above_gameplay::FacecamAboveGameplay,
        full_frame_on_blur::FullFrameOnBlur,
        full_frame_on_dark::FullFrameOnDark,
        game_only::GameOnly,
        game_with_inset::{GameWithInset, GameWithWindow},
        gameplay_above_facecam::GameplayAboveFacecam,
        grid_of_four::GridOfFour,
        picture_in_picture::PictureInPicture,
        side_by_side::SideBySide,
        speaker_focus::SpeakerFocus,
        three_up::ThreeUp,
        two_up::TwoUp,
    };
    [
        &SpeakerFocus,
        &BandOnBlack,
        &FacecamAboveGameplay,
        &FullFrameOnBlur,
        &FullFrameOnDark,
        &TwoUp,
        &PictureInPicture,
        &ThreeUp,
        &SideBySide,
        &GridOfFour,
        &PostCard,
        &NewsCard,
        &GameplayAboveFacecam,
        &GameWithInset,
        &GameWithWindow,
        &GameOnly,
        &GameBoxWithCamera,
        &CameraBand,
    ]
}

pub fn find(name: &str) -> Option<&'static dyn Layout> {
    all().into_iter().find(|layout| layout.name() == name)
}

/// The safe fallback, which can show anything.
pub const FALLBACK: &str = "full_frame_on_blur";

/// What the title above the picture and the captions below it need of the frame's height, besides the picture itself.
pub fn stack_extras(zones: &settings::Zones) -> f64 {
    f64::from(zones.title_height) + f64::from(zones.captions_height) + 2.0 * f64::from(zones.gap)
}

/// The picture, whole (or the part of it in `view.focus`), as large as fits the frame's width and leaves room for the title above it and
/// two lines of captions below it (captions are never over the picture), the three as one stack in the middle of the frame between its
/// margins.
pub fn whole_picture(view: &View) -> (Area, Area, f64) {
    let zones = &view.settings.zones;
    let room = canvas_height(zones) - f64::from(zones.top) - f64::from(zones.bottom);
    let picture = view
        .focus
        .unwrap_or_else(|| Area::new(0.0, 0.0, view.width, view.height));
    let scale =
        (picture_width(zones) / picture.width).min((room - stack_extras(zones)) / picture.height);
    let (width, height) = (picture.width * scale, picture.height * scale);
    let stack = height + stack_extras(zones);
    let mut top = f64::from(zones.top)
        + (room - stack) / 2.0
        + f64::from(zones.title_height)
        + f64::from(zones.gap);
    if zones.bare {
        // Nothing is kept under the picture: it is in the middle of the frame, and the title sits above it where the blur is.
        top = ((canvas_height(zones) - height) / 2.0)
            .max(f64::from(zones.top) + f64::from(zones.title_height) + f64::from(zones.gap));
    }
    (
        picture,
        Area::new((CANVAS_WIDTH - width) / 2.0, top, width, height),
        scale,
    )
}

/// How the whole picture is shown, in the middle of the frame: what the band and the blur layouts both do.
pub fn whole_picture_fit(view: &View) -> Fit {
    let (picture, shown, scale) = whole_picture(view);
    Fit {
        crops: BTreeMap::from([("picture", picture)]),
        placement: BTreeMap::from([("picture", shown)]),
        enlargement: scale,
        clear: Vec::new(),
        zoom: 1.0,
    }
}

/// The zones of a layout that shows the whole picture: the title above it and the captions below.
pub fn whole_picture_zones(fits: &[&Fit], settings: &settings::Layouts) -> Option<Zones> {
    Some(above_and_below(
        &fits.first()?.placement["picture"],
        &settings.zones,
    ))
}

/// The title above a picture shown at `shown` and the captions below it.
pub fn above_and_below(shown: &Area, zones: &settings::Zones) -> Zones {
    let (side, wide) = (
        f64::from(zones.side),
        CANVAS_WIDTH - 2.0 * f64::from(zones.side),
    );
    let (title_height, captions_height, gap) = (
        f64::from(zones.title_height),
        f64::from(zones.captions_height),
        f64::from(zones.gap),
    );
    let title_y = (shown.y - gap - title_height).max(f64::from(zones.top));
    let captions_y = (shown.bottom() + gap)
        .min(canvas_height(zones) - f64::from(zones.bottom) - captions_height);
    Zones {
        title: Area::new(side, title_y, wide, title_height),
        captions: Area::new(side, captions_y, wide, captions_height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_know_how_much_of_one_lies_in_another_and_where_it_lands() {
        let crop = Area::new(100.0, 0.0, 600.0, 1000.0);
        assert_eq!(crop.holds(&Area::new(200.0, 100.0, 100.0, 100.0)), 1.0);
        assert_eq!(crop.holds(&Area::new(650.0, 100.0, 100.0, 100.0)), 0.5);
        assert_eq!(crop.holds(&Area::new(900.0, 100.0, 100.0, 100.0)), 0.0);
        // Shown at 1080 wide, the crop's 600 pixels grow by 1.8.
        let frame = Area::new(0.0, 0.0, 1080.0, 1800.0);
        assert_eq!(
            Area::new(200.0, 100.0, 100.0, 100.0).mapped(&crop, &frame),
            Area::new(180.0, 180.0, 180.0, 180.0)
        );
    }

    #[test]
    fn an_area_becomes_whole_pixels_inside_the_picture() {
        let rect = Area::new(1900.4, 10.6, 50.0, 20.2).to_rect(1920.0, 1080.0);
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (1900, 10, 20, 21)
        );
    }

    #[test]
    fn layouts_are_found_by_the_name_written_in_clip_files() {
        let names: Vec<&str> = all().iter().map(|layout| layout.name()).collect();
        assert_eq!(
            names,
            [
                "speaker_focus",
                "band_on_black",
                "facecam_above_gameplay",
                "full_frame_on_blur",
                "full_frame_on_dark",
                "two_up",
                "picture_in_picture",
                "three_up",
                "side_by_side",
                "grid_of_four",
                "post_card",
                "news_card",
                "gameplay_above_facecam",
                "game_with_inset",
                "game_with_window",
                "game_only",
                "game_box_with_camera",
                "camera_band"
            ]
        );
        assert!(find(FALLBACK).is_some() && find("nothing").is_none());
    }
}
