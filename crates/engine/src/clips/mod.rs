//! Clip files: one small file per clip that says everything about it.
//!
//! A clip file points into the source video: which parts of it are kept, what
//! is said in them, the hook title, how it is laid out and captioned, and the
//! scorecard from picking. Making a clip never makes a video, and editing a
//! clip never touches one: later phases read this file to draw the picture,
//! and the editor changes it. Every change is a step recorded on the file, so
//! that it can be undone.
//!
//! Layouts, crops and sounds are built in later phases. Their places are here
//! already, with plain defaults ("auto", no cues), so that filling them in does
//! not change the format. The caption style starts as the one that suits the
//! kind of video ([`default_style`]). All times are seconds of the source video.

mod best_first;
mod check;
pub mod cleanup;
mod edit;
mod effects;
mod extend;
mod mature;
mod motion;
mod music;
mod overlay;
pub mod prototype;
mod recipe;
mod settings;
mod swears;
mod timeline;
mod upgrade;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::intake::VideoInfo;
use crate::music::Mood;
use crate::paths;
use crate::picks::{Category, HookType, LengthKind, Pick, Punchline, Scores};
use crate::problem::{Code, Problem, OWN_FILE};
use crate::speech::{in_order, plain, Transcript, Word};
pub use best_first::{choose as choose_best_moment, BestMoment, MomentBy, NoLead};
pub use check::{check, is_plain_name, POST_MOST};
pub use edit::{Change, Session, Step, STUDIO_CHOICE};
pub use extend::{around, around_sentences, Around, Extended, Near, LONGEST as EXTEND_LONGEST, MOST_PER_EDGE as EXTEND_MOST};
pub use effects::{is_colour, Effect, EffectKind, EffectSource, LOOKS};
pub use mature::{ranges as mature_ranges, Mature};
pub use motion::{Accent, FontPair, Look, Motion, MotionKind, MotionStyle, MOST_MOTION, MOTION_PREFIXES, MOTION_SECONDS, MOTION_SUB, MOTION_SUFFIXES, STICKERS as MOTION_STICKERS};
pub use music::{Music, Rise, LEVELS, RISE_LENGTHS, RISE_PEAKS};
pub use overlay::{is_asset_id, Fit, Overlay, OverlayKind, MOST_OVERLAYS};
pub(crate) use recipe::is_zero;
pub use recipe::{is_picture_path, BrandLook, Background, CaptionAnim, CardLook, CaptionMode, CaptionPlace, CaptionPlan, Cutout, Cuts, Ease, Emph, EndCard, Ending, FollowBadge, Framing, Group, Opening, OpeningKind, Pad, Position, Recipe, Several, Shape, Side, Template, Title, TitlePlace, TitleLook, MarkPlace, Watermark, one_line_within, ANSWER_LONGEST, COMMENT_LONGEST, HANDLE_LONGEST, NAME_LONGEST, QUESTION_LONGEST, SUB_LINE_LONGEST};
pub use settings::{Cleanup, Rules};
pub use swears::{Censor, Cover, SwearMode};
pub use timeline::{extent, first_run, in_source_order, Timeline};
pub use upgrade::{upgrade, Upgrade};

/// The version of the format that is written today. A file with a lower
/// number is upgraded when it is opened; one with a higher number was made by
/// a newer Clipkit and is refused.
pub const VERSION: u32 = 2;
/// The folder of a video's work folder that holds its clip files.
pub const CLIPS_FOLDER: &str = "clips";

/// A stretch of the source video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

impl Span {
    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }
}

/// Why a stretch was taken out of the clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutReason {
    /// A silence longer than the setting.
    Pause,
    /// "um", "uh" and the like.
    Filler,
    /// Cut by a person, not by the rules.
    Hand,
}

/// How the jump in the picture at a cut is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hide {
    /// With a small change of zoom across the cut. Every cut starts like this.
    Zoom,
    /// By putting the cut on a camera change. Set when a later phase has found one close by.
    Camera,
}

/// A place where the picture jumps: `cuts[i]` sits between `kept[i]` and `kept[i + 1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub reason: CutReason,
    /// The cut may be moved anywhere in the silence between these two times
    /// without clipping a word: the end of the word before it and the start
    /// of the word after it. `kept[i].end` may go no earlier than `earliest`
    /// and `kept[i + 1].start` no later than `latest`, which is the room a
    /// later phase has to put the cut on a camera change.
    pub earliest: f64,
    pub latest: f64,
    pub hide: Hide,
}

/// What was done to the caption of one word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fix {
    /// The caption says this instead of the word.
    Text { text: String },
    /// The word is left out of the captions. The sound is not changed.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipWord {
    /// The word as the transcript has it.
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub confidence: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

impl ClipWord {
    /// The speech model was unsure of this word.
    pub fn doubtful(&self) -> bool {
        self.confidence < crate::speech::DOUBTFUL_BELOW
    }
}

/// Words shown large on the first seconds of the video (an edit document's hook); the captions program draws them, and the title after them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookWords {
    pub text: String,
    pub seconds: f64,
}

/// The title shown over the start of the clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    /// The title as written on the screen, one entry for each line.
    pub lines: Vec<String>,
    /// Which words are highlighted: their numbers, counted from 0 over all the lines.
    pub highlight: Vec<usize>,
    /// A short title of two to five words for the small plain headline of a style (one line above the picture, as the reels have it). Not in clips made
    /// before it was written, nor after a person wrote a title of their own: the plain headline is then `lines`, on at most two lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
}

impl Hook {
    /// Every text of the title that may be drawn: its lines, and the short title when there is one. What is done to the words a clip shows (Roman letters,
    /// stars over swears) is done to each.
    pub fn texts_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.lines.iter_mut().chain(self.short.iter_mut())
    }
}

/// A rectangle of the source picture, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A graphic the source show lays over its own picture (a channel logo, a "Subscribe" pop-up), which the render patches over. `rect` is in
/// pixels of the source video; a pop-up is covered only from `from` to `to` (seconds of the source video), a logo for all of the clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub rect: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
}

/// How one part of the clip is shown. It holds from `start` until the next part starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub start: f64,
    /// "auto" until a later phase chooses.
    pub layout: String,
    /// The pieces of the source picture this layout shows, by name: "picture"
    /// (and "focus", the face it is centred on), or "face", "game" and "chip".
    /// Empty until a later phase decides.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crop: BTreeMap<String, Rect>,
    /// Who is talking, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Set when a person chose this layout: planning the layouts again keeps it and only fills in its crops.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub picked: bool,
    /// Where the faces of the people in this part land on the 1080 x 1920 frame (a box from the hair to the chin, over the
    /// whole part), as the layouts scan saw them. Captions no longer need them (they sit on empty canvas under the picture); kept for editing tools.
    /// Empty until the layouts are planned, and for a layout with no one picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<Rect>,
    /// How light and what colour the picture is behind the captions, over the part, for the captions to stay readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<Backdrop>,
    /// Where text that is part of the picture (the show's own captions, a countdown, a pop-up) lands on the frame while this part
    /// plays. Captions no longer need it (they sit on empty canvas under the picture); kept for editing tools.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub burned: Vec<Rect>,
}

/// The colour of the picture on the frame, in bands across it, as it changes through a part: for the captions to tell how
/// light the picture is behind them. Times are seconds of the source video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backdrop {
    /// The time the first slice starts at, and how long each lasts.
    pub from: f64,
    pub step: f64,
    /// For each slice, the mean colour (`rrggbb`) of each band of the frame, top to bottom, `BAND` pixels high, over the middle of
    /// its width; `------` for a band the picture does not cover.
    pub slices: Vec<String>,
}

/// How tall each band of a backdrop is on the 1080 x 1920 frame.
pub const BAND: u32 = 120;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Captions {
    /// The name of a caption style (`packages/captions/styles`); an old prototype name works too.
    pub style: String,
    /// Words the style makes stand out.
    pub keywords: Vec<String>,
    /// What is done about swear words in the captions and the sound. The words themselves stay as they were said.
    #[serde(default)]
    pub swears: SwearMode,
}

/// A change of zoom: from `at` the picture is zoomed by `zoom` (1.0 is none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    pub at: f64,
    pub zoom: f64,
}

/// Who put a sound cue in the clip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueSource {
    /// A person, or a clip file from before cues said where they came from. Planning the sounds again keeps these.
    #[default]
    Manual,
    /// The rules put it on a picture event: the opening, a jump cut or a highlighted word.
    Auto,
    /// The rules put it on a punchline the model marked.
    Tagged,
}

impl CueSource {
    pub fn name(self) -> &'static str {
        match self {
            CueSource::Manual => "manual",
            CueSource::Auto => "auto",
            CueSource::Tagged => "tagged",
        }
    }

    fn is_manual(&self) -> bool {
        *self == CueSource::Manual
    }
}

fn full_volume() -> f64 {
    1.0
}

fn is_full(volume: &f64) -> bool {
    *volume == 1.0
}

/// One sound on the clip: which, and when. A riser, which builds up to its moment, ends at `at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundCue {
    /// The moment it is for, in seconds of the source video.
    pub at: f64,
    /// A sound in the sound library.
    pub name: String,
    /// How loud this one is against the others: 1 is as the library labels it.
    #[serde(default = "full_volume", skip_serializing_if = "is_full")]
    pub volume: f64,
    #[serde(default, skip_serializing_if = "CueSource::is_manual")]
    pub by: CueSource,
}

impl SoundCue {
    pub fn new(at: f64, name: impl Into<String>, by: CueSource) -> Self {
        Self {
            at,
            name: name.into(),
            volume: 1.0,
            by,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sounds {
    /// Whether the sounds go into the exported video. Off until someone has listened to the levels.
    #[serde(default)]
    pub on: bool,
    /// One volume for all of them: 1 is as the library labels it.
    #[serde(default = "full_volume")]
    pub volume: f64,
    /// Whether planning the sounds may add cues of its own (the opening, jump cuts, highlighted words),
    /// besides those for the punchlines the model marked.
    pub auto: bool,
    pub cues: Vec<SoundCue>,
}

/// What is done to the sound of the voice before it is levelled ("Clean voice"): nothing when there is none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    /// How much of the background noise is taken out.
    #[serde(default)]
    pub clean: Clean,
    /// Whether loud and quiet parts are brought near each other.
    #[serde(default)]
    pub level: bool,
}

impl Voice {
    /// What "Edit my video" does to the voice unless the person says otherwise.
    pub const AI_EDIT: Voice = Voice { clean: Clean::Light, level: true };
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clean {
    #[default]
    Off,
    Light,
    Strong,
}

/// What picking said about the clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scorecard {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    /// The five scores, when they are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scores: Option<Scores>,
    /// Out of 10.
    pub total: f32,
    pub reason: String,
    /// The words where the laugh or the payoff lands (the first of `punchlines`).
    pub punchline: String,
    /// Every punchline the model marked, in the order they are said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub punchlines: Vec<Punchline>,
    /// Why a gaming clip is funny: the kind of joke, its line and when it is said, why it is funny and what is on the screen then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joke: Option<crate::picks::Joke>,
    /// A person should look before posting: a slur, or something a platform could take down.
    pub risky: bool,
    /// What was wrong with the opening and what was done about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening_note: Option<String>,
    /// What the first sentence is (a question, a quote...), when the picks say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_type: Option<HookType>,
    /// Whether the clip was picked as a short or a long one, when the picks say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_kind: Option<LengthKind>,
    /// Who would send the clip to whom, and why, when the picks say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_reason: Option<String>,
    /// What the clip feels like (hype, emotional...), which its music is chosen by, when the picks say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mood: Option<Mood>,
    /// Where the clip's liveliest stretch falls, from 0 (its start) to 1 (its end), when it has one: where the music's drop should land.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_at: Option<f32>,
    /// The second of the source video at which the most striking thing of a gaming clip is on the screen or heard (a crash, an explosion, a shout), when the model that looked
    /// at its frames named one: the clip opens with it (best moment first) in place of its payoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub striking_at: Option<f64>,
    /// What moved the total for what the study of hit reels leans on (the points and a plain reason each), when the picks say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<crate::picks::Adjustment>,
    /// Set when the clip is shorter than the minimum once cleaned up. The clip is kept, but a person should look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_note: Option<String>,
}

/// The video a clip comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Video {
    /// The name of its work folder.
    pub key: String,
    /// The link, or the file's full path.
    pub origin: String,
    pub title: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub language: String,
    /// The speech model that wrote the transcript the words come from.
    pub transcript: String,
}

impl Video {
    pub(crate) fn new(info: &VideoInfo, transcript: &Transcript) -> Self {
        Self {
            key: info.key.clone(),
            origin: info.origin.clone(),
            title: info.title.clone(),
            duration: info.duration,
            width: info.width,
            height: info.height,
            language: transcript.language.clone(),
            transcript: transcript.model.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipFile {
    pub version: u32,
    pub id: String,
    pub video: Video,
    /// The parts of the source that stay, in order. What lies between two of them is cut.
    pub kept: Vec<Span>,
    /// One for each place where two kept parts meet.
    pub cuts: Vec<Cut>,
    /// Every word said from the start of the clip's first sentence to the end
    /// of its last, also those in cut parts, so that a cut can be undone.
    pub words: Vec<ClipWord>,
    pub hook: Hook,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_words: Option<HookWords>,
    /// At least one. Each holds until the next starts.
    pub parts: Vec<Part>,
    /// The source show's own logos and pop-ups that the render patches over, found when the layouts were planned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<Patch>,
    /// What each layout needs besides its crops, by layout name. Empty until a later phase fills it.
    pub layout_settings: BTreeMap<String, BTreeMap<String, Value>>,
    /// What the layouts were planned for (the planning's version and the look of the frame): none for a clip that was planned before this was kept.
    /// In no render's fingerprint, since it changes nothing a render draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_for: Option<crate::layouts::plan::PlannedFor>,
    /// The Style Studio choice the person made that this clip was styled with (a `studio::StyleChoice`, as it was then), so that the studio shows it
    /// as it was chosen and need not guess it back from the clip. Cleared by any later edit of how the clip looks. Not in the recipe, which a render's
    /// fingerprint reads: recording the choice must not make a clip render again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_choice: Option<Value>,
    pub captions: Captions,
    pub zooms: Vec<Zoom>,
    /// For a piece of a video made in pieces (`export::split`): its first kept part is one the zoom that hides jump cuts
    /// is in on (`layouts::plan`). Not in any other clip file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub zoomed_in: bool,
    /// What makes the clip look edited (zooms, shakes, flashes, stickers, a colour look): none until someone asks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// Pictures and videos laid over the clip ([`Overlay`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<Overlay>,
    /// Motion moments ([`Motion`]), which the captions program draws.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<Motion>,
    /// The design of those moments, when one was chosen for the video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_style: Option<MotionStyle>,
    /// What a style preset put on the clip (`clipkit style`): none until one is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<Recipe>,
    pub sounds: Sounds,
    /// Noise taken out of the voice and its level evened: none until someone asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voice>,
    /// A track under the voice: none until someone sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<Music>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scorecard: Option<Scorecard>,
    /// The five to seven seconds of the clip that are shown before it when its style says so (`recipe.best_first`): none for a clip made before this was
    /// chosen, or one with no moment that stands out. In no place that says how the clip looks: choosing the moment is not a restyle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_moment: Option<BestMoment>,
    /// The lead as the picture plays it, on whole frames. Never in a file: only `export::source::aligned` sets it, on its copy of the clip that the sound is
    /// made for, so that [`ClipFile::lead`] there gives the lead the picture was cut with and does not decide again on the moved parts (a moment half a
    /// frame from a limit could be on one side of it before the move and on the other after).
    #[serde(skip)]
    pub lead_framed: Option<Span>,
    /// The Instagram post caption (see [`crate::post`]): none until the model has written one or a person has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<String>,
    /// The 18+ parts of a gaming clip (nudity or sexual content in the frames, as the model that looked at them said), as stretches of the source video. None for a
    /// clip made before they were recorded, and for a clip with none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mature: Vec<Mature>,
    /// Whether the 18+ parts are blurred in the render: `None` is the default, on (for a clip that has any). Kept on the clip, not in its recipe, so that a look from
    /// Style Studio does not change it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur_mature: Option<bool>,
    /// Every change made since the clip was made, oldest first.
    pub steps: Vec<Step>,
}

impl ClipFile {
    /// The first and the last second of the source video the clip uses, whatever order its kept parts play in.
    pub fn extent(&self) -> (f64, f64) {
        timeline::extent(&self.kept)
    }

    /// Whether the kept parts play in the order they come in the video.
    pub fn in_source_order(&self) -> bool {
        timeline::in_source_order(&self.kept)
    }

    /// How long the clip runs once everything cut is taken out.
    pub fn seconds(&self) -> f64 {
        self.kept.iter().map(Span::seconds).sum()
    }

    pub fn edited(&self) -> bool {
        !self.steps.is_empty()
    }

    /// Flagged when it was made: shorter than the minimum after cleanup.
    pub fn too_short(&self) -> bool {
        self.scorecard
            .as_ref()
            .is_some_and(|card| card.length_note.is_some())
    }
}

/// The clip file at `path`, upgraded to the current version and checked.
pub fn load(path: &Path) -> Result<ClipFile> {
    let broken =
        |reason: String| -> anyhow::Error { check::broken_problem(Some(path), &reason).into() };
    let text = std::fs::read_to_string(path).map_err(|error| {
        Problem::new(
            Code::BadFile,
            format!("The clip file {} could not be read.", path.display()),
        )
        .detail(error.to_string())
        .about(OWN_FILE)
    })?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| broken(format!("it is not valid JSON ({error})")))?;
    let mut clip: ClipFile = serde_json::from_value(upgrade(value)?)
        .map_err(|error| broken(format!("it does not say what a clip file must ({error})")))?;
    // A clip made from a transcript whose words were out of order has them out of order too; it is put right, as it was
    // for the transcript, so that such a clip does not stay unusable.
    in_order(
        clip.words
            .iter_mut()
            .map(|word| (&mut word.start, &mut word.end)),
    );
    match check::broken(&clip) {
        Some(reason) => Err(broken(reason)),
        None => Ok(clip),
    }
}

/// Checks `clip` and saves it as `path`, as it will be read back.
pub fn save(path: &Path, clip: &ClipFile) -> Result<()> {
    check(clip)?;
    paths::write_atomic(path, &(serde_json::to_string_pretty(clip)? + "\n"))
}

/// The text of a word's caption: what a person changed it to, else the word
/// itself. `None` when the word is left out.
pub fn caption(word: &ClipWord) -> Option<&str> {
    match &word.fix {
        Some(Fix::Text { text }) => Some(text),
        Some(Fix::Removed) => None,
        None => Some(&word.text),
    }
}

/// The words of a clip with their fixes. `changed` maps the position of a word
/// to what its caption should say instead ("" to leave it out). Swear words
/// are left as said: starring them is a choice made when the captions are drawn.
pub(crate) fn clip_words(words: &[Word], changed: &BTreeMap<usize, String>) -> Vec<ClipWord> {
    words
        .iter()
        .enumerate()
        .map(|(index, word)| {
            let fix = changed.get(&index).map(|text| {
                if text.is_empty() {
                    Fix::Removed
                } else {
                    Fix::Text { text: text.clone() }
                }
            });
            ClipWord {
                text: word.text.clone(),
                start: word.start,
                end: word.end,
                confidence: word.confidence,
                fix,
            }
        })
        .collect()
}

/// What `from_pick` made, and how long the clip was before the cuts in its middle.
pub struct Drafted {
    pub clip: ClipFile,
    /// From the start of the first sentence to the end of the last, with the margins.
    pub uncut_seconds: f64,
}

/// The clip file for `pick`, which has number `rank` in the list of picks.
pub fn from_pick(
    rank: usize,
    pick: &Pick,
    info: &VideoInfo,
    transcript: &Transcript,
    rules: &Rules,
    content_type: &str,
) -> Result<Drafted> {
    let sentences = &transcript.sentences;
    if pick.first == 0 || pick.first > pick.last || pick.last > sentences.len() {
        return Err(Problem::new(
            Code::BadInput,
            format!(
                "The pick \"{}\" names sentences that are not in the transcript.",
                pick.title
            ),
        )
        .fix("Pick the clips again.")
        .into());
    }
    let mut cleaned = cleanup::clean(transcript, pick.first, pick.last, info.duration, rules);
    // A gaming clip is cut at the times the signals set (its payoff and the tail after it), which are not always at a sentence's edge.
    if content_type == "gaming" {
        crate::gaming::shape::trim_kept(&mut cleaned, pick.start, pick.end);
    }
    let first_word = sentences[pick.first - 1].first_word;
    let last = &sentences[pick.last - 1];
    let said = &transcript.words[first_word..last.first_word + last.word_count];
    let words = clip_words(said, &BTreeMap::new());
    let seconds = cleaned.kept_seconds();
    let mut clip = ClipFile {
        version: VERSION,
        id: format!("{rank}-{}", slug(&pick.title)),
        video: Video::new(info, transcript),
        parts: vec![Part {
            start: cleaned.kept[0].start,
            layout: "auto".into(),
            crop: BTreeMap::new(),
            speaker: None,
            picked: false,
            faces: Vec::new(),
            backdrop: None,
            burned: Vec::new(),
        }],
        kept: cleaned.kept,
        cuts: cleaned.cuts,
        words,
        hook_words: None,
        zoomed_in: false,
        hook: Hook {
            lines: vec![pick.title.clone()],
            highlight: Vec::new(),
            short: Some(pick.short_title.clone()).filter(|short| !short.is_empty()),
        },
        patches: Vec::new(),
        layout_settings: BTreeMap::new(),
        planned_for: None,
        studio_choice: None,
        captions: Captions {
            style: default_style(content_type).into(),
            keywords: pick.keywords.clone(),
            swears: SwearMode::Show,
        },
        zooms: Vec::new(),
        effects: Vec::new(),
        overlays: Vec::new(),
        motion: Vec::new(),
        motion_style: None,
        recipe: None,
        sounds: Sounds {
            on: false,
            volume: 1.0,
            auto: true,
            cues: Vec::new(),
        },
        voice: None,
        music: None,
        scorecard: Some(Scorecard {
            category: Some(pick.category),
            scores: Some(pick.scores),
            total: pick.total,
            reason: pick.reason.clone(),
            punchline: pick
                .punchlines
                .first()
                .map(|punchline| punchline.words.clone())
                .unwrap_or_default(),
            // A word can be timed a little past the video's end, and a clip whose punchline is cannot be opened.
            punchlines: pick
                .punchlines
                .iter()
                .cloned()
                .map(|mut punchline| {
                    punchline.start = punchline.start.clamp(0.0, info.duration);
                    punchline.end = punchline.end.clamp(0.0, info.duration);
                    punchline
                })
                .collect(),
            joke: pick.joke.clone(),
            risky: pick.risky,
            opening_note: pick.opening_note.clone(),
            hook_type: pick.hook_type,
            length_kind: pick.length_kind,
            share_reason: Some(pick.share_reason.clone()).filter(|reason| !reason.is_empty()),
            mood: pick.mood,
            peak_at: pick.peak_at,
            striking_at: pick.striking_at.filter(|at| *at > pick.start && *at < pick.end),
            adjustments: pick.adjustments.clone(),
            length_note: (seconds < rules.settings.shortest_clip).then(|| {
                format!(
                    "Only {seconds:.1} s after cleanup, under the {} s minimum.",
                    rules.settings.shortest_clip
                )
            }),
        }),
        best_moment: None,
        lead_framed: None,
        post: None,
        mature: pick.mature.clone(),
        blur_mature: None,
        steps: Vec::new(),
    };
    // The best moment is chosen for every clip, whether or not its style shows it first. A podcast pick may carry the words the model named for it (a stretch
    // of the video, checked against the clip's words when it was picked), which are used when they still lie in the clip; a gaming pick says which sentence
    // its payoff lands in. A pick with neither (an older one) has the moment chosen by the rules.
    let named = pick.best_moment.as_ref().map(|found| Span { start: found.start, end: found.end });
    let payoff = pick.story.as_ref().filter(|story| story.payoff_to > story.payoff_from).map(|story| Span { start: story.payoff_from, end: story.payoff_to });
    clip.best_moment = best_first::choose(&clip, named, payoff);
    // A gaming clip is shown with its best moment first, and the video is a minute at most with it: the clip's beginning gives way for the lead, so that the ending stays whole.
    if content_type == "gaming" {
        clip.make_room_for_hook();
    }
    Ok(Drafted {
        clip,
        uncut_seconds: cleaned.before.seconds(),
    })
}

/// The caption style a clip starts with: speaker colours for a podcast, bold for gaming.
pub fn default_style(content_type: &str) -> &'static str {
    if content_type == "gaming" {
        "bold"
    } else {
        "speaker_colour"
    }
}

/// The first words of a title as a file name: "Kai waited 13 years!" -> "kai-waited-13-years"
fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split_whitespace()
        .map(plain)
        .filter(|word| !word.is_empty())
        .take(6)
        .collect();
    if words.is_empty() {
        "clip".to_string()
    } else {
        // The name is made into several file names (`<id>.preview.json`...), and a file name can be 255 bytes at most, which
        // six long words in another script (3 or 4 bytes a letter) pass.
        words.join("-").chars().take(40).collect()
    }
}

/// What making the clip files of a video came to, for each clip.
#[derive(Debug)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub file: PathBuf,
    /// The clip before its pauses and fillers were cut, and after, in seconds.
    pub before: f64,
    pub after: f64,
    pub pauses: usize,
    pub fillers: usize,
    /// Shorter than the minimum after cleanup: the clip is kept and flagged.
    pub too_short: bool,
    /// A clip file a person has already edited is left as it is.
    pub kept_edits: bool,
}

/// What `make` did, and what was missing for it to do more.
#[derive(Debug)]
pub struct Made {
    pub folder: PathBuf,
    pub clips: Vec<Summary>,
    pub rules: Rules,
}

impl Made {
    /// How many of the clip files were left as a person edited them.
    pub fn edited(&self) -> usize {
        self.clips.iter().filter(|clip| clip.kept_edits).count()
    }
}

/// Whether any of `pick` is in the video. A speech service can time words past the end, and a clip of only such words would
/// have no length. (A pick that names no sentence of the transcript is `from_pick`'s to refuse.)
pub fn in_video(pick: &Pick, transcript: &Transcript, duration: f64) -> bool {
    let first = pick.first.checked_sub(1).and_then(|at| transcript.sentences.get(at));
    first.and_then(|first| transcript.words.get(first.first_word)).is_none_or(|word| word.start < duration)
}

/// Makes a clip file for each of `picks`, best first, for the video in
/// `folder`, in its clips folder, cleaned up by the rules of `content_type`
/// ("podcast" or "gaming"). `home` holds any settings files that replace
/// the built-in ones. A clip file that a person has edited since it was made
/// is left alone, so making the clips again never throws an edit away.
pub fn make(
    home: &Path,
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    picks: &[Pick],
    content_type: &str,
) -> Result<Made> {
    make_ranked(
        home,
        folder,
        info,
        transcript,
        picks,
        1,
        content_type,
        Cleanup::Auto,
    )
}

/// Like [`make`], for picks that are not the first ones: the first of `picks` has number `first_rank` in the list of picks,
/// which is what its clip file is numbered by. `cleanup` is what the person chose to cut.
#[allow(clippy::too_many_arguments)]
pub fn make_ranked(
    home: &Path,
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    picks: &[Pick],
    first_rank: usize,
    content_type: &str,
    cleanup: Cleanup,
) -> Result<Made> {
    let rules = Rules::load(home, &transcript.language, content_type)?.cleaned(cleanup, home)?;
    let clips_folder = folder.join(CLIPS_FOLDER);
    let mut clips = Vec::new();
    for (index, pick) in picks.iter().enumerate() {
        if !in_video(pick, transcript, info.duration) {
            tracing::warn!(title = pick.title, "a pick left out: all of it is timed past the end of the video");
            continue;
        }
        let made = from_pick(
            first_rank + index,
            pick,
            info,
            transcript,
            &rules,
            content_type,
        )?;
        let file = clips_folder.join(format!("{}.json", made.clip.id));
        let kept_edits = load(&file).is_ok_and(|saved| saved.edited());
        if !kept_edits {
            save(&file, &made.clip)?;
        }
        let count = |reason| {
            made.clip
                .cuts
                .iter()
                .filter(|cut| cut.reason == reason)
                .count()
        };
        clips.push(Summary {
            id: made.clip.id.clone(),
            title: pick.title.clone(),
            file,
            before: made.uncut_seconds,
            after: made.clip.seconds(),
            pauses: count(CutReason::Pause),
            fillers: count(CutReason::Filler),
            too_short: made.clip.too_short(),
            kept_edits,
        });
    }
    Ok(Made {
        folder: clips_folder,
        clips,
        rules,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::intake::Kind;
    use crate::picks::TagKind;
    use crate::process::scratch;
    use crate::speech::Sentence;

    pub(crate) fn info() -> VideoInfo {
        VideoInfo {
            key: "youtube-test".into(),
            kind: Kind::Link,
            origin: "https://example.com/watch".into(),
            title: "Kai plays".into(),
            channel: None,
            duration: 100.0,
            width: 1920,
            height: 1080,
            fps: 30.0,
            chapters: Vec::new(),
            has_captions: false,
            description: None,
            language: Some("en".into()),
        }
    }

    /// Two sentences with a filler, a swear and a long pause in them.
    pub(crate) fn transcript() -> Transcript {
        let said = [
            ("Honestly,", 10.0, 10.3),
            ("um", 10.5, 10.8),
            ("that", 11.0, 11.3),
            ("was", 11.3, 11.5),
            ("fucking", 11.5, 12.0),
            ("wild.", 12.0, 12.5),
            ("Then", 15.0, 15.3),
            ("it", 15.3, 15.4),
            ("ended.", 15.4, 16.0),
        ];
        let words: Vec<Word> = said
            .iter()
            .map(|&(text, start, end)| Word {
                text: text.into(),
                start,
                end,
                confidence: 0.9,
            })
            .collect();
        let sentences = vec![
            Sentence {
                text: "Honestly, um that was fucking wild.".into(),
                start: 10.0,
                end: 12.5,
                first_word: 0,
                word_count: 6,
            },
            Sentence {
                text: "Then it ended.".into(),
                start: 15.0,
                end: 16.0,
                first_word: 6,
                word_count: 3,
            },
        ];
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words,
            sentences,
        }
    }

    pub(crate) fn pick() -> Pick {
        Pick {
            first: 1,
            last: 2,
            start: 10.0,
            end: 16.0,
            category: Category::Funny,
            scores: Scores {
                hook: 8,
                moment: 7,
                stands_alone: 7,
                energy: 9,
                share: 8,
            },
            total: 7.8,
            title: "That was wild, honestly!".into(),
            short_title: String::new(),
            reason: "It is funny.".into(),
            punchlines: vec![Punchline {
                kind: TagKind::Punchline,
                words: "wild".into(),
                start: 12.0,
                end: 12.5,
            }],
            best_moment: None,
            joke: None,
            story: None,
            keywords: vec!["wild".into()],
            risky: true,
            chapter: None,
            opening_note: None,
            hook_type: Some(HookType::Quote),
            length_kind: None,
            share_reason: "For anyone who says it is fine.".into(),
            mood: Some(Mood::Funny),
            nudge: 0.0,
            early_energy: None,
            peak_at: Some(0.4),
            striking_at: None,
            mature: Vec::new(),
            adjustments: Vec::new(),
        }
    }

    /// The built-in rules: there is no settings file where this looks.
    pub(crate) fn rules() -> Rules {
        Rules::load(
            &std::env::temp_dir().join("clipkit-test-no-settings-here"),
            "en",
            "podcast",
        )
        .unwrap()
    }

    pub(crate) fn made() -> ClipFile {
        from_pick(3, &pick(), &info(), &transcript(), &rules(), "podcast")
            .unwrap()
            .clip
    }

    #[test]
    fn a_pick_timed_all_past_the_end_of_the_video_is_dropped_and_the_others_are_made() {
        let (home, folder) = (scratch("clips-past-home"), scratch("clips-past-folder"));
        // The video ends at 14 s: the second sentence, from 15 s, is in none of its frames.
        let info = VideoInfo { duration: 14.0, ..info() };
        let late = Pick { first: 2, last: 2, start: 15.0, end: 16.0, title: "Too late".into(), ..pick() };
        let made = make(&home, &folder, &info, &transcript(), &[late.clone(), pick()], "podcast").unwrap();
        // The other keeps the number of its place among the picks, and can be opened.
        assert_eq!(made.clips.iter().map(|clip| clip.id.as_str()).collect::<Vec<_>>(), ["2-that-was-wild-honestly"]);
        assert!(load(&made.clips[0].file).unwrap().seconds() > 0.0);
        assert!(make(&home, &folder, &info, &transcript(), &[late], "podcast").unwrap().clips.is_empty());
    }

    #[test]
    fn a_punchline_timed_past_the_end_of_the_video_ends_with_it() {
        let mut pick = pick();
        (pick.punchlines[0].start, pick.punchlines[0].end) = (99.5, 100.4);
        let clip = from_pick(3, &pick, &info(), &transcript(), &rules(), "podcast").unwrap().clip;
        let punchline = &clip.scorecard.as_ref().unwrap().punchlines[0];
        assert_eq!((punchline.start, punchline.end), (99.5, 100.0));
        check(&clip).unwrap();
    }

    #[test]
    fn the_18_plus_parts_of_a_pick_go_to_its_clip_which_blurs_them_until_the_blur_is_turned_off_in_an_edit_that_undo_takes_back() {
        let mut pick = pick();
        let range = Mature { start: 11.0, end: 12.0, kind: "nudity".into(), reason: "bare".into() };
        pick.mature = vec![range.clone()];
        let mut clip = from_pick(3, &pick, &info(), &transcript(), &rules(), "gaming").unwrap().clip;
        assert_eq!(clip.mature, vec![range]);
        // The blur is on by default for a clip that has parts, and the file does not say so.
        assert!(clip.blurs_mature() && clip.blur_mature.is_none());
        assert_eq!(clip.blurred_spans(), vec![Span { start: 11.0, end: 12.0 }]);
        assert!(clip.is_blurred_at(11.5) && !clip.is_blurred_at(12.5));
        assert!(!serde_json::to_string(&clip).unwrap().contains("blur_mature"));
        // Off and on are edits, the same again changes nothing, and undo gives the old state back.
        assert!(clip.set_blur_mature(false).unwrap());
        assert!(!clip.blurs_mature() && clip.blurred_spans().is_empty() && !clip.is_blurred_at(11.5));
        assert!(!clip.set_blur_mature(false).unwrap());
        assert!(clip.set_blur_mature(true).unwrap());
        assert_eq!((clip.blurs_mature(), clip.steps.len()), (true, 2));
        clip.undo().unwrap();
        assert!(!clip.blurs_mature());
        // A clip file that has the parts reads back as it was written, and a clip made before they were recorded has none and is not touched by the switch.
        let back: ClipFile = serde_json::from_str(&serde_json::to_string(&clip).unwrap()).unwrap();
        assert_eq!(back, clip);
        let mut plain = made();
        assert!(plain.mature.is_empty() && !plain.blurs_mature());
        assert!(!plain.set_blur_mature(true).unwrap() && !plain.set_blur_mature(false).unwrap() && plain.steps.is_empty());
        // A range outside the video or with no length breaks the clip.
        let mut broken = clip.clone();
        broken.mature[0].end = broken.mature[0].start;
        assert!(check(&broken).is_err());
        broken.mature[0] = Mature { start: 5.0, end: broken.video.duration + 1.0, kind: "nudity".into(), reason: String::new() };
        assert!(check(&broken).is_err());
    }

    #[test]
    fn a_pick_becomes_a_clip_file_with_everything_phase_five_decides() {
        let clip = made();
        assert_eq!(
            (clip.version, clip.id.as_str()),
            (2, "3-that-was-wild-honestly")
        );
        // The filler and the long pause are cut, with margins left either side.
        let spans: Vec<(f64, f64)> = clip
            .kept
            .iter()
            .map(|span| {
                (
                    (span.start * 100.0).round() / 100.0,
                    (span.end * 100.0).round() / 100.0,
                )
            })
            .collect();
        assert_eq!(spans, [(9.88, 10.42), (10.88, 12.62), (14.88, 16.12)]);
        assert_eq!(
            clip.cuts.iter().map(|cut| cut.reason).collect::<Vec<_>>(),
            [CutReason::Filler, CutReason::Pause]
        );
        assert!(clip.cuts.iter().all(|cut| cut.hide == Hide::Zoom));
        // Every word stays in the list, and the swear is as said: nothing is censored unless the person chooses it.
        assert_eq!(clip.words.len(), 9);
        assert_eq!(caption(&clip.words[4]), Some("fucking"));
        assert_eq!(clip.captions.swears, SwearMode::Show);
        assert_eq!(caption(&clip.words[0]), Some("Honestly,"));
        // The defaults later phases will fill in.
        assert_eq!(
            (
                clip.parts.len(),
                clip.parts[0].layout.as_str(),
                clip.captions.style.as_str()
            ),
            (1, "auto", "speaker_colour")
        );
        assert!(clip.sounds.cues.is_empty() && clip.zooms.is_empty() && clip.steps.is_empty());
        let card = clip.scorecard.as_ref().unwrap();
        assert_eq!(
            (card.total, card.punchline.as_str(), card.risky),
            (7.8, "wild", true)
        );
        // The punchline is found in the words, with its time, and the keywords go to the captions.
        assert_eq!(
            card.punchlines,
            [Punchline {
                kind: TagKind::Punchline,
                words: "wild".into(),
                start: 12.0,
                end: 12.5
            }]
        );
        assert_eq!(clip.captions.keywords, ["wild"]);
        assert!(check(&made()).is_ok());
    }

    #[test]
    fn a_clip_file_is_saved_and_read_back_exactly() {
        let folder = scratch("clips-roundtrip");
        let (path, clip) = (folder.join("clip.json"), made());
        save(&path, &clip).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with("}\n") && text.contains("\"version\": 2"));
        let again = load(&path).unwrap();
        assert_eq!(again, clip);
        save(&path, &again).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn making_the_clips_again_leaves_a_clip_a_person_has_edited() {
        let (home, folder) = (scratch("clips-make-home"), scratch("clips-make-folder"));
        let picks = [pick()];
        let first = make(&home, &folder, &info(), &transcript(), &picks, "podcast").unwrap();
        let summary = &first.clips[0];
        assert_eq!(
            (
                summary.id.as_str(),
                summary.pauses,
                summary.fillers,
                summary.kept_edits
            ),
            ("1-that-was-wild-honestly", 1, 1, false)
        );
        // 6.24 s of sentences and margins before; the filler's 0.46 s and the pause's 2.26 s are cut after.
        assert!(
            (summary.before - 6.24).abs() < 1e-9 && (summary.after - 3.52).abs() < 1e-9,
            "{summary:?}"
        );
        assert!(summary.file.starts_with(folder.join(CLIPS_FOLDER)));

        // Untouched, it is made again from the current settings.
        std::fs::write(home.join("clip-settings.json"), r#"{"margin": 0.12, "shortest_clip": 20, "types": {"podcast": {"longest_pause": 5.0}}}"#).unwrap();
        assert_eq!(
            make(&home, &folder, &info(), &transcript(), &picks, "podcast")
                .unwrap()
                .clips[0]
                .pauses,
            0
        );
        assert_eq!(load(&summary.file).unwrap().cuts.len(), 1);

        // Edited, it is left as the person made it.
        let mut session = Session::new(load(&summary.file).unwrap());
        session
            .edit(vec![("/captions/style".into(), Some(Value::from("bold")))])
            .unwrap();
        save(&summary.file, &session.clip).unwrap();
        std::fs::remove_file(home.join("clip-settings.json")).unwrap();
        let again = make(&home, &folder, &info(), &transcript(), &picks, "podcast").unwrap();
        assert!(again.clips[0].kept_edits);
        assert_eq!(load(&summary.file).unwrap().captions.style, "bold");
    }

    #[test]
    fn making_twenty_clips_again_with_two_edited_still_reports_twenty_files() {
        let (home, folder) = (scratch("clips-twenty-home"), scratch("clips-twenty-folder"));
        let picks: Vec<Pick> = (0..20)
            .map(|number| Pick {
                title: format!("Title number {number} is here"),
                ..pick()
            })
            .collect();
        let first = make(&home, &folder, &info(), &transcript(), &picks, "podcast").unwrap();
        for index in [3, 7] {
            let file = &first.clips[index].file;
            let mut session = Session::new(load(file).unwrap());
            session
                .edit(vec![("/captions/style".into(), Some(Value::from("bold")))])
                .unwrap();
            save(file, &session.clip).unwrap();
        }
        let again = make(&home, &folder, &info(), &transcript(), &picks, "podcast").unwrap();
        // Every pick has its file, the edited ones among them, and no other file is in the folder.
        assert_eq!(again.clips.len(), 20);
        assert_eq!(again.clips.iter().filter(|clip| clip.kept_edits).count(), 2);
        assert_eq!(again.edited(), 2);
        assert_eq!(std::fs::read_dir(&again.folder).unwrap().count(), 20);
    }

    #[test]
    fn a_clip_under_the_minimum_is_kept_and_flagged() {
        let (home, folder) = (scratch("clips-short-home"), scratch("clips-short-folder"));
        // 3.52 s after cleanup, so the 10 s minimum flags it; with a 3 s minimum it is not flagged.
        let made = make(&home, &folder, &info(), &transcript(), &[pick()], "podcast").unwrap();
        assert!(made.clips[0].too_short);
        let clip = load(&made.clips[0].file).unwrap();
        assert!(clip.too_short());
        assert_eq!(
            clip.scorecard.unwrap().length_note.as_deref(),
            Some("Only 3.5 s after cleanup, under the 10 s minimum.")
        );
        std::fs::write(
            home.join("clip-settings.json"),
            r#"{"margin": 0.12, "shortest_clip": 3, "types": {"podcast": {"longest_pause": 1.2}}}"#,
        )
        .unwrap();
        let made = make(&home, &folder, &info(), &transcript(), &[pick()], "podcast").unwrap();
        assert!(!made.clips[0].too_short && !load(&made.clips[0].file).unwrap().too_short());
    }

    #[test]
    fn gaming_clips_keep_their_pauses_and_the_filler_is_still_cut() {
        let rules = Rules::load(&scratch("clips-gaming-rules"), "en", "gaming").unwrap();
        let clip = from_pick(1, &pick(), &info(), &transcript(), &rules, "podcast")
            .unwrap()
            .clip;
        assert_eq!(
            clip.cuts.iter().map(|cut| cut.reason).collect::<Vec<_>>(),
            [CutReason::Filler]
        );
        assert_eq!(clip.kept.len(), 2);
    }

    #[test]
    fn the_words_the_model_named_as_the_best_moment_are_the_clip_s_and_a_pick_without_them_or_with_words_not_in_the_clip_has_the_rules_choose() {
        // A talk of 24 seconds in one kept part (the made clip's parts are all under five seconds, too short for a lead): "w0 w1 ..." from second 10, each 0.3 s.
        let words: Vec<Word> = (0..60).map(|index| Word { text: format!("w{index}"), start: 10.0 + 0.4 * f64::from(index), end: 10.3 + 0.4 * f64::from(index), confidence: 0.9 }).collect();
        let sentences = vec![Sentence { text: "w0 w1 w2".into(), start: 10.0, end: 33.9, first_word: 0, word_count: 60 }];
        let talk = Transcript { language: "en".into(), model: "test".into(), words, sentences };
        let long = Pick { first: 1, last: 1, start: 10.0, end: 33.9, punchlines: Vec::new(), keywords: Vec::new(), ..pick() };
        let said = |start: f64, end: f64| Some(crate::picks::BestWords { words: "w20 w21 w22 w23".into(), start, end });
        // The model's words, as picking found them in the clip: fitted to five seconds or more on word edges, and it says who chose.
        let named = from_pick(1, &Pick { best_moment: said(18.0, 19.5), ..long.clone() }, &info(), &talk, &rules(), "podcast").unwrap().clip;
        let moment = named.best_moment.unwrap();
        assert_eq!(moment.by, MomentBy::Model);
        assert!(moment.start <= 18.0 && moment.end >= 19.5 && moment.end - moment.start >= 5.0 - 1e-6 && moment.end - moment.start <= 7.0, "{moment:?}");
        // Words that are not inside the clip (a later cut took them out) are no moment of it: the rules go on from what picking said (where it peaks).
        let lost = from_pick(1, &Pick { best_moment: said(60.0, 61.5), ..long.clone() }, &info(), &talk, &rules(), "podcast").unwrap().clip;
        assert_eq!(lost.best_moment.map(|found| found.by), Some(MomentBy::Rules));
        // An older pick has none, and gets the rules' as before.
        let older = from_pick(1, &long, &info(), &talk, &rules(), "podcast").unwrap().clip;
        assert_eq!(older.best_moment.map(|found| found.by), Some(MomentBy::Rules));
        // On a clip whose kept parts are all under five seconds the model's words give a moment shorter than a lead may be: the rules' goes on in its place, and the
        // clip says there is no room.
        let short = from_pick(1, &Pick { best_moment: Some(crate::picks::BestWords { words: "that was fucking wild".into(), start: 11.0, end: 12.5 }), ..pick() }, &info(), &transcript(), &rules(), "podcast").unwrap().clip;
        assert_eq!(short.best_moment.map(|found| found.by), Some(MomentBy::Rules));
        // The clip file reads back as it was written, whoever chose the moment.
        assert_eq!(serde_json::from_value::<ClipFile>(serde_json::to_value(&named).unwrap()).unwrap(), named);
    }

    #[test]
    fn a_pick_with_a_short_title_gives_the_clip_one_and_a_clip_file_without_it_reads_and_is_written_as_before() {
        let plain = from_pick(1, &pick(), &info(), &transcript(), &rules(), "podcast").unwrap().clip;
        assert_eq!(plain.hook.short, None);
        let written = serde_json::to_value(&plain).unwrap();
        assert!(written["hook"].get("short").is_none(), "{}", written["hook"]);
        assert_eq!(serde_json::from_value::<ClipFile>(written).unwrap(), plain);
        let short = Pick { short_title: "Wild, honestly".into(), ..pick() };
        let titled = from_pick(1, &short, &info(), &transcript(), &rules(), "podcast").unwrap().clip;
        assert_eq!(titled.hook.short.as_deref(), Some("Wild, honestly"));
        // The full title, and so the clip's name, is as it was.
        assert_eq!((&titled.hook.lines, &titled.id), (&plain.hook.lines, &plain.id));
        assert_eq!(serde_json::from_value::<ClipFile>(serde_json::to_value(&titled).unwrap()).unwrap(), titled);
    }

    #[test]
    fn a_title_becomes_a_short_file_name() {
        assert_eq!(
            slug("Kai waited 13 years\nfor this moment — really"),
            "kai-waited-13-years-for-this"
        );
        assert_eq!(slug("!!!"), "clip");
        let long = slug(&"\u{1D400}".repeat(90));
        assert!(
            long.len() <= 160 && long.chars().count() == 40,
            "a title of long letters still gives a name that fits a file name"
        );
    }

    #[test]
    fn a_pick_that_names_missing_sentences_is_a_plain_problem() {
        let mut pick = pick();
        pick.last = 7;
        let rules = Rules::load(&scratch("clips-bad-pick"), "en", "podcast").unwrap();
        let error = from_pick(1, &pick, &info(), &transcript(), &rules, "podcast")
            .err()
            .unwrap();
        assert_eq!(Problem::of(&error).code, Code::BadInput);
    }

    #[test]
    fn a_broken_file_is_refused_with_its_name_and_a_reason() {
        let folder = scratch("clips-broken");
        let path = folder.join("broken.json");
        let mut value = serde_json::to_value(made()).unwrap();
        value["kept"][1]["end"] = Value::from(5.0);
        std::fs::write(&path, value.to_string()).unwrap();
        let problem = Problem::of(&load(&path).unwrap_err());
        assert_eq!(problem.code, Code::BadFile);
        assert!(
            problem.message.contains("broken.json")
                && problem
                    .message
                    .contains("kept part 2 ends before it starts"),
            "{}",
            problem.message
        );
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Problem::of(&load(&path).unwrap_err()).code, Code::BadFile);
        assert_eq!(
            Problem::of(&load(&folder.join("missing.json")).unwrap_err()).code,
            Code::BadFile
        );
    }

    /// "wild" is timed before the word it follows, as a speech service writes two people talking over each other.
    fn talked_over() -> Transcript {
        let mut transcript = transcript();
        transcript.words[4] = Word {
            text: "wild".into(),
            start: 11.1,
            end: 11.6,
            confidence: 0.9,
        };
        transcript.words[3].start = 11.3;
        transcript.words[3].end = 11.7;
        transcript
    }

    #[test]
    fn a_clip_is_made_from_words_a_speech_service_wrote_out_of_order() {
        let folder = scratch("clips-talked-over");
        let old = talked_over();
        assert!(old
            .words
            .windows(2)
            .any(|pair| pair[1].start < pair[0].start));
        // As the first version of Clipkit made it, the clip file is refused.
        let broken = from_pick(1, &pick(), &info(), &old, &rules(), "podcast")
            .unwrap()
            .clip;
        assert!(check(&broken)
            .unwrap_err()
            .to_string()
            .contains("comes before the word before it"));

        // Saved that way, the transcript is put right when it is opened, and the clip is made.
        std::fs::write(
            folder.join(crate::speech::TRANSCRIPT_FILE),
            serde_json::to_string(&old).unwrap(),
        )
        .unwrap();
        let opened = crate::speech::saved(&folder).unwrap();
        let clip = from_pick(1, &pick(), &info(), &opened, &rules(), "podcast")
            .unwrap()
            .clip;
        check(&clip).unwrap();
        assert_eq!(clip.words.len(), 9);
    }

    #[test]
    fn a_clip_file_saved_with_words_out_of_order_is_put_right_when_it_is_opened() {
        let path = scratch("clips-words-out-of-order").join("old.json");
        let mut clip = made();
        clip.words[4].start = clip.words[3].start - 0.2;
        clip.words[4].end = clip.words[4].start + 0.1;
        std::fs::write(&path, serde_json::to_string(&clip).unwrap()).unwrap();
        let opened = load(&path).unwrap();
        assert_eq!(opened.words[4].start, opened.words[3].start);
        assert!(opened.words[4].end >= opened.words[4].start);
        assert_eq!(opened.words[4].text, clip.words[4].text);
    }
}
