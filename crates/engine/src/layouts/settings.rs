//! The numbers behind the layouts that can be tuned without rebuilding the
//! engine. They ship with the engine as built-in defaults; a file called
//! `layout-settings.json` in the Clipkit home folder replaces them as a whole.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::clips::Shape;
use crate::paths;
use crate::problem::{Code, Problem};

const FILE: &str = "layout-settings.json";
const BUILT_IN: &str = include_str!("settings.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub scan: Scan,
    pub people: People,
    pub speaker: Speaker,
    pub facecam: Facecam,
    pub layouts: Layouts,
}

/// How the clip parts are scanned. A change here makes saved scans stale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scan {
    /// Which finds the faces: "vision" (Apple's, with the model for what it misses) or "yunet" (the model alone, slower).
    #[serde(default)]
    pub face_finder: FaceFinder,
    /// Faces are looked for this many times a second.
    pub face_fps: f64,
    /// The width the picture is scaled to for the face finder; the model itself sees half of it.
    pub face_width: u32,
    pub face_score: f32,
    /// Two faces that overlap by more than this share are one face.
    pub face_overlap: f32,
    /// A face shorter than this share of the picture's height is not kept.
    pub face_smallest: f32,
    /// The face expression networks read each face this many times a second (at most as often as faces are looked for); 0
    /// leaves them out and expressions come from the outline of the face alone.
    pub blend_fps: f64,
    /// A face shorter than this share of the picture's height is not read by the expression networks.
    pub blend_smallest: f32,
    /// Seconds scanned either side of a clip.
    pub margin: f64,
    /// A camera cut changes the picture by at least this much (of 255, averaged over the picture)...
    pub cut_change: f64,
    /// ...and this many times more than the pictures around it change.
    pub cut_spike: f64,
    /// A change that is mostly undone two frames later is a flash, not a cut: the picture after
    /// the cut must still differ from the one before it by at least this share of the change.
    pub cut_flash: f64,
    /// Cuts closer together than this many seconds are one cut.
    pub cut_gap: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FaceFinder {
    #[default]
    Vision,
    Yunet,
}

/// How faces become people.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct People {
    /// A face shorter than this share of the picture's height is not a person worth showing.
    pub smallest: f64,
    /// Faces whose centres are within this many face heights, plus the floor in pixels, of each
    /// other sideways are the same person.
    pub reach: f64,
    pub reach_floor: f64,
    /// Someone seen in less than this share of a shot's samples is ignored.
    pub share: f64,
    /// Seconds over which a person's position is smoothed.
    pub smooth: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    /// Whoever's mouth moves this many times more than the next person's is the one talking.
    pub ratio: f64,
    /// A mouth that moves less than this is not talking.
    pub least_motion: f64,
    /// A turn shorter than this many seconds joins the one before it.
    pub min_turn: f64,
    /// When fewer of the words than this share can be given to someone, nobody is picked.
    pub least_sure: f64,
    /// The picture moves to the next speaker this many seconds before their first word.
    pub lead: f64,
    /// Among several people, a shot of one of them is never shorter than this many seconds, so that the picture does not jump about.
    #[serde(default = "Speaker::default_min_shot")]
    pub min_shot: f64,
    /// A mouth whose lips and jaw move less than this, together, is not talking (see `Person::motion`).
    #[serde(default = "Speaker::default_least_active")]
    pub least_active: f64,
    /// Words nobody could be given to, for this many seconds, are crosstalk: everyone is shown.
    #[serde(default = "Speaker::default_crowd")]
    pub crowd: f64,
    /// Turns this short, three or more in a row between the same two people, are a quick back and forth: both are shown.
    #[serde(default = "Speaker::default_quick_turn")]
    pub quick_turn: f64,
    /// From this many faces in a shot it is a group: it takes longer to move on to the next speaker.
    #[serde(default = "Speaker::default_group")]
    pub group: usize,
}

impl Speaker {
    fn default_min_shot() -> f64 {
        2.0
    }
    fn default_least_active() -> f64 {
        0.12
    }
    fn default_crowd() -> f64 {
        1.5
    }
    fn default_quick_turn() -> f64 {
        4.0
    }
    fn default_group() -> usize {
        8
    }
}

/// How the streamer's camera is found in a gaming clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facecam {
    /// Pictures looked at each second of a clip.
    pub sample_fps: f64,
    /// The width they are scaled to.
    pub width: u32,
    /// How sharp a step in brightness (of 255, across two pixels) must be to count as an edge.
    pub edge: i32,
    /// A line is looked at as the side of a camera when this share of the pictures have an edge there.
    pub line: f64,
    /// A side of the camera counts when, on average along its length, this share of the pictures have an edge
    /// there. A side on the picture's own edge always counts.
    pub side_support: f64,
    /// The camera is between these widths per height.
    pub narrowest: f64,
    pub widest: f64,
    /// The camera is between these shares of the picture's area.
    pub smallest: f64,
    pub largest: f64,
    /// The same face must be seen in at least this share of the looks, or there is no camera.
    pub least_face_share: f64,
    /// A face shorter than this share of the picture's height does not count.
    pub face_smallest: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layouts {
    pub speaker_focus: SpeakerFocus,
    pub band_on_black: Enlargement,
    /// The people of a shot with several in it, cut out of the wide picture (speaker only, stacked, side by side, the grid, picture in picture): how far a
    /// cut-out may be enlarged, which is further than a single speaker's close crop, as the reels do it.
    #[serde(default)]
    pub several: Cutout,
    /// The plan is for people cut out of a shot with several in it: the limits are those of `several` (set by `Layouts::for_look`, never written).
    #[serde(skip)]
    pub cutout: bool,
    pub facecam_above_gameplay: FacecamAboveGameplay,
    /// Where the title and the captions may sit on the usual 1080 x 1920 frame.
    pub zones: Zones,
    /// What differs on the other shapes and in a card, a window and a stack of three: see [`Shapes`].
    #[serde(default)]
    pub shapes: Shapes,
}

impl Layouts {
    /// The settings for a clip of `shape` whose picture has `pad` round it: the same, with the zones of that shape (the usual ones for
    /// 9:16) and the room the card leaves. The layouts read only `zones`, so they plan for the shape without knowing it.
    pub fn for_look(
        &self,
        Tuning {
            shape,
            room,
            whole,
            window,
            cutout,
            inset,
            bare,
        }: Tuning,
    ) -> Layouts {
        let mut made = self.clone();
        made.zones = match shape {
            Shape::Tall => self.zones.clone(),
            Shape::Square => self.shapes.square.clone(),
            Shape::Portrait => self.shapes.portrait.clone(),
        };
        made.zones.canvas_height = shape.height();
        if room {
            made.zones.inset = self.shapes.card.inset;
        }
        // A frame with room of its own at the sides (the head window) has that, whatever the padding.
        if let Some(inset) = inset {
            made.zones.inset = inset;
        }
        made.zones.whole_frame = whole;
        made.zones.bare = bare;
        made.zones.window_height = window.map_or(0, |height| height.min(shape.height()));
        // A picture that fills the whole frame is there to show the speaker: in a wide shot the crop goes closer, as far as the usual close crop may, so that
        // the person is not a small figure in a tall strip.
        if whole && window.is_none() {
            made.speaker_focus.min_face = made.speaker_focus.min_face.max(self.several.min_face);
        }
        if cutout {
            // A person cut out of a wide shot is small in it: the close crop may go as far as the cut-outs do.
            let most = self
                .several
                .max_enlargement
                .max(self.speaker_focus.max_enlargement);
            let focus = &mut made.speaker_focus;
            (focus.max_enlargement, focus.max_close, focus.max_fill) =
                (most, most, most.max(focus.max_fill));
            focus.smallest_face = focus.smallest_face.min(self.several.smallest_face);
            focus.min_face = focus.min_face.max(self.several.min_face);
            made.cutout = true;
        }
        made
    }
}

/// What the zones of a plan are made for (`Layouts::for_look`): two plans with the same one have the same zones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    pub shape: Shape,
    /// The picture is kept from the edges of the frame (`Pad::has_room`).
    pub room: bool,
    /// The solo picture fills the frame: the captions are off or over the picture.
    pub whole: bool,
    /// The solo picture is a window this tall when it is as wide as the frame (`Framing::window`), in the middle of the frame; never taller than the frame.
    pub window: Option<u32>,
    /// For people cut out of a shot with several in it (`Layouts::several`).
    pub cutout: bool,
    /// The room the frame keeps at each side of the picture, when the frame has its own (`Framing::inset`).
    pub inset: Option<u32>,
    /// A gaming clip whose captions are off or over the picture: the whole picture is in the middle of the frame with nothing kept under it (`Zones::bare`).
    pub bare: bool,
}

impl Tuning {
    /// The usual zones of a shape: the picture edge to edge, room under it for the captions, no window.
    pub fn of(shape: Shape) -> Self {
        Self {
            shape,
            room: false,
            whole: false,
            window: None,
            cutout: false,
            inset: None,
            bare: false,
        }
    }
}

/// The numbers of the frames that are not 9:16, and of the pieces new layouts add. Every length is on the frame, which is 1080 wide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shapes {
    /// The zones of a 1:1 frame (1080 x 1080): less room for the title and the captions, which have to share it with the picture.
    pub square: Zones,
    /// And of a 4:5 frame (1080 x 1350).
    pub portrait: Zones,
    /// A picture with padding: how far it is from the edges, and how round its corners are (a share of nothing: pixels).
    pub card: Card,
    /// The round window of picture in picture.
    pub window: Window,
}

impl Default for Shapes {
    fn default() -> Self {
        serde_json::from_str::<Settings>(include_str!("settings.json"))
            .map(|settings| settings.layouts.shapes)
            .expect("the built-in layout settings read")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub inset: u32,
    pub radius: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    /// The window's width and height.
    pub diameter: u32,
    /// How far it is from the side of the frame, and above the room kept for the captions.
    pub side: u32,
    pub lift: u32,
    /// The white ring round it.
    pub ring: u32,
    /// How much of the window the face fills, top to chin.
    pub face_share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cutout {
    /// No cut-out is shown at more than this many times its size in the source: a face too small for its place at that is shown smaller in it, not refused.
    pub max_enlargement: f64,
    /// A face that would land shorter than this on the frame even so is not cut out: the shot is shown whole.
    pub smallest_face: f64,
    /// The speaker followed in a shot with several people is shown close enough for the face to be this tall on the frame, as far as the picture can be
    /// enlarged for it: the person fills the screen, and is not a small figure in a tall strip of the wide shot.
    #[serde(default = "Cutout::default_min_face")]
    pub min_face: f64,
}

impl Default for Cutout {
    fn default() -> Self {
        Self {
            max_enlargement: 4.0,
            smallest_face: 70.0,
            min_face: Self::default_min_face(),
        }
    }
}

impl Cutout {
    fn default_min_face() -> f64 {
        320.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enlargement {
    /// No crop is shown at more than this many times its size in the source.
    pub max_enlargement: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeakerFocus {
    pub max_enlargement: f64,
    /// The zoom that hides a jump cut: the picture is zoomed in this much, and back, on each one.
    pub jump_zoom: f64,
    /// This share of the face must be inside the crop.
    pub face_fit: f64,
    /// A face that would land shorter than this many pixels of the 1080 x 1920 frame is shown closer, as far as `max_close` allows.
    #[serde(default = "SpeakerFocus::default_min_face")]
    pub min_face: f64,
    /// The closest a crop is made for a small face: no crop is shown at more than this many times its size in the source.
    #[serde(default = "SpeakerFocus::default_max_close")]
    pub max_close: f64,
    /// A face that would still land shorter than this on the frame is not shown close at all.
    #[serde(default = "SpeakerFocus::default_smallest_face")]
    pub smallest_face: f64,
    /// The most a crop is enlarged when the picture fills the whole frame: a 720p video needs 2.67 times to fill a 9:16 frame, and the reels do that.
    #[serde(default = "SpeakerFocus::default_max_fill")]
    pub max_fill: f64,
}

impl SpeakerFocus {
    fn default_min_face() -> f64 {
        170.0
    }
    fn default_max_close() -> f64 {
        2.2
    }
    fn default_smallest_face() -> f64 {
        90.0
    }
    fn default_max_fill() -> f64 {
        2.7
    }

    /// The most a crop may be enlarged for the frame `zones` are for.
    pub fn most_enlarged(&self, zones: &Zones) -> f64 {
        if zones.whole_frame && !zones.windowed() {
            self.max_enlargement.max(self.max_fill)
        } else {
            self.max_enlargement
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacecamAboveGameplay {
    pub max_enlargement: f64,
    /// Where the facecam starts on the 1080 x 1920 picture, leaving room above it for the title.
    pub face_top: u32,
    /// The facecam is never shown taller than this.
    pub face_tallest: u32,
    /// Where the game ends.
    pub game_bottom: u32,
    /// The captions are a line or two, so their zone is shorter than on other layouts.
    pub captions_height: u32,
}

/// Where the title and the captions may sit, on the 1080 x 1920 picture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zones {
    pub side: u32,
    pub top: u32,
    pub title_height: u32,
    pub captions_height: u32,
    pub gap: u32,
    pub bottom: u32,
    /// How tall the frame is (the width is 1080): the shape's own (`Shape::height`), which `Layouts::for_look` sets.
    #[serde(default = "tall")]
    pub canvas_height: u32,
    /// How far the picture is kept from the edges of the frame: 0, edge to edge, unless the clip has padding.
    #[serde(default)]
    pub inset: u32,
    /// The solo picture fills the frame, with no strip kept under it for captions (set by `Layouts::for_look` when the clip's captions are off or over the picture).
    #[serde(default)]
    pub whole_frame: bool,
    /// The whole picture of a gaming clip with no captions under it is in the middle of the frame, with the title above it and nothing kept under it
    /// (set by `Layouts::for_look` for a gaming clip whose captions are off or over the picture).
    #[serde(default)]
    pub bare: bool,
    /// The solo picture is a window this tall when it is as wide as the frame (1350 for 4:5, 1080 for a square), in the middle of the frame, with the headline
    /// above it; 0 for the usual picture from the top of the frame (set by `Layouts::for_look` for the window frames).
    #[serde(default)]
    pub window_height: u32,
}

impl Zones {
    /// Whether the solo picture is a window in the middle of the frame.
    pub fn windowed(&self) -> bool {
        self.window_height > 0
    }

    /// Whether the window is wider than it is tall (the 16:9 one): it shows the whole shot where several people are in it, and one person closer than a tall window does.
    pub fn wide_window(&self) -> bool {
        self.windowed() && self.window_height < 1080
    }

    /// Whether the captions are over the solo picture, which then has to hold the whole face wherever it goes: the picture fills the frame, or is a window.
    pub fn holds_whole_face(&self) -> bool {
        self.whole_frame || self.windowed()
    }
}

fn tall() -> u32 {
    Shape::Tall.height()
}

impl Settings {
    pub fn load(home: &Path) -> Result<Self> {
        let settings: Self = paths::setting(home, FILE, BUILT_IN)?;
        settings.check()?;
        Ok(settings)
    }

    fn check(&self) -> Result<()> {
        let bad = |what: &str| -> anyhow::Error {
            Problem::new(Code::BadInput, format!("The file {FILE} has {what}."))
                .fix("Fix it, or delete it to use the built-in settings.")
                .into()
        };
        let (scan, facecam, layouts) = (&self.scan, &self.facecam, &self.layouts);
        if scan.face_fps <= 0.0 || scan.face_width < 320 || scan.margin < 0.0 || scan.cut_gap < 0.0
        {
            return Err(bad("a scan setting that cannot be used"));
        }
        if facecam.sample_fps <= 0.0 || facecam.width < 160 || facecam.smallest >= facecam.largest {
            return Err(bad("a facecam setting that cannot be used"));
        }
        let caps = [
            layouts.speaker_focus.max_enlargement,
            layouts.band_on_black.max_enlargement,
            layouts.facecam_above_gameplay.max_enlargement,
            layouts.several.max_enlargement,
        ];
        if caps.iter().any(|&cap| cap < 1.0) {
            return Err(bad(
                "a limit on enlarging that is below 1, which would refuse every picture",
            ));
        }
        if layouts.speaker_focus.jump_zoom < 1.0 {
            return Err(bad("a jump zoom below 1"));
        }
        Ok(())
    }

    /// A number that changes whenever a setting that affects a scan does.
    pub fn scan_fingerprint(&self) -> u64 {
        fingerprint(&self.scan)
    }
}

/// A number that changes whenever `value` does.
pub fn fingerprint<T: Serialize>(value: &T) -> u64 {
    crate::intake::fnv1a(serde_json::to_string(value).unwrap_or_default().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_built_in_settings_are_valid() {
        let settings = Settings::load(&scratch("layout-settings-none")).unwrap();
        assert_eq!(settings.scan.face_fps, 5.0);
    }

    #[test]
    fn the_zones_of_every_shape_are_as_tall_as_the_shape() {
        let settings = Settings::load(&scratch("layout-settings-heights")).unwrap();
        for shape in Shape::ALL {
            assert_eq!(
                settings
                    .layouts
                    .for_look(Tuning::of(shape))
                    .zones
                    .canvas_height,
                shape.height(),
                "{shape:?}"
            );
        }
        assert_eq!(settings.layouts.zones.canvas_height, Shape::Tall.height());
    }

    #[test]
    fn a_file_in_the_home_folder_replaces_them_and_a_bad_one_is_refused() {
        let home = scratch("layout-settings-file");
        let mut value: serde_json::Value = serde_json::from_str(BUILT_IN).unwrap();
        value["layouts"]["speaker_focus"]["max_enlargement"] = 0.5.into();
        std::fs::write(home.join(FILE), value.to_string()).unwrap();
        let problem = Problem::of(&Settings::load(&home).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.message.contains("below 1"), "{}", problem.message);
        value["layouts"]["speaker_focus"]["max_enlargement"] = 2.0.into();
        std::fs::write(home.join(FILE), value.to_string()).unwrap();
        assert_eq!(
            Settings::load(&home)
                .unwrap()
                .layouts
                .speaker_focus
                .max_enlargement,
            2.0
        );
    }

    #[test]
    fn a_scan_setting_changes_the_fingerprint_and_a_layout_setting_does_not() {
        let mut settings = Settings::load(&scratch("layout-settings-print")).unwrap();
        let before = settings.scan_fingerprint();
        settings.layouts.speaker_focus.jump_zoom = 1.2;
        assert_eq!(settings.scan_fingerprint(), before);
        settings.scan.face_score = 0.7;
        assert_ne!(settings.scan_fingerprint(), before);
    }
}
