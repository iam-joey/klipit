//! A style choice: the one value that says how a clip looks, one field for each group of the list and the music's numbers. It is checked in one
//! place ([`StyleChoice::check`]) and turned into engine settings in one place ([`StyleChoice::build`]), from what the list says for each option.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::catalog::{catalog, Background, CardShows, Mapping, Status};
use crate::clips::{
    is_colour, one_line_within, Background as Behind, Emph, Framing, Pad, Several, Shape, Template,
    Title, TitlePlace, ANSWER_LONGEST, COMMENT_LONGEST, HANDLE_LONGEST, NAME_LONGEST,
    QUESTION_LONGEST, SUB_LINE_LONGEST,
};
use crate::layouts::slot;
use crate::problem::{Code, Problem};
use crate::recipes::{Captions, Card, OpeningChoice, Preset, PresetEnding};

/// What a poll sticker asks and answers when the person has not typed their own.
pub(super) const POLL_QUESTION: &str = "Do you agree with this?";
pub(super) const POLL_A: &str = "Yes";
pub(super) const POLL_B: &str = "No way";

fn bad(message: impl Into<String>, fix: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).fix(fix).into()
}

/// How a clip looks. A field left out is the podcast default, so that a choice written before a group existed still reads.
/// The names are the list's own group ids (`capLook`), which is how the window and the saved file name them.
///
/// `ending` is what the clip ends on, `cardIn` how its card comes in, `watermark` the person's mark on the picture and `markPos` where it is. A choice saved
/// before those existed is read as the one that looks the same (see `StyleChoice::from_before_marks`). `titlePos` is where the title sits: left out, it is
/// where it always was.
///
/// `frame` is how a shot with one person is shown; `frame2`, `frame3` and `frame4` how the shots with two, three and four people are. A choice saved before
/// those existed has one frame for everything: it is read as the choices that look the same (see `StyleChoice::from_before_groups`).
///
/// `bestFirst` is how the clip starts: with its best moment, or from its beginning. A choice saved before it existed reads as the kind's default (off for a podcast, on for gaming); the choice recorded on a clip says what the clip itself has (see `StyleChoice::as_on`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    remote = "Self",
    default,
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub struct StyleChoice {
    pub frame: String,
    pub frame2: String,
    pub frame3: String,
    pub frame4: String,
    pub size: String,
    pub cap_look: String,
    pub cap_anim: String,
    pub cap_pos: String,
    pub headline: String,
    pub title_pos: String,
    pub template: String,
    pub bg: String,
    /// Whether the speaker is cut out of the picture with a line round them.
    pub cutout: String,
    pub pad: String,
    pub look: String,
    pub music: String,
    pub opening: String,
    pub emph: String,
    pub cuts: String,
    pub best_first: String,
    pub ending: String,
    pub card_in: String,
    pub watermark: String,
    pub mark_pos: String,
    /// How loud the music is under the voice at most (dB; the clip's mood and language can make it quieter), how loud it is against the voice
    /// where a rise ends (dB) and how long the rise takes (seconds): for the options that use them (`used_by` in the list).
    pub music_volume: f64,
    pub music_peak: f64,
    pub music_rise: f64,
    /// The person's handle, for an ending card or a watermark with the handle on it (and the post card). Not needed by the others.
    pub handle: Option<String>,
    /// The full path of the person's logo (a PNG with a see-through background is best), for an ending card or a watermark with the logo on it. Not
    /// needed by the others.
    pub logo: Option<String>,
    /// The second line under the headline, for a "headline + sub-line" headline (the same on every clip it is put on). Not needed by the others.
    pub sub_line: Option<String>,
    /// The colour of a solid background (`#1f3a5f`), the two of a gradient, and the full path of the picture of "your own image". Each is
    /// needed only by its own option.
    pub bg_colour: Option<String>,
    pub bg_from: Option<String>,
    pub bg_to: Option<String>,
    pub bg_image: Option<String>,
    /// The display name on a post card (its handle is `handle`). Needed by the post cards only.
    pub name: Option<String>,
    /// The question and the two answers of a poll sticker: the usual ones when not given.
    pub poll_question: Option<String>,
    pub poll_a: Option<String>,
    pub poll_b: Option<String>,
    /// The comment a "reply to a comment" sticker answers. Needed by that sticker only.
    pub comment_text: Option<String>,
}

impl Serialize for StyleChoice {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for StyleChoice {
    /// As written, except that a choice from before the frame was chosen by how many people are in the shot is read as the one that looks the same now.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let before = value.is_object() && value.get("frame2").is_none();
        // (Told by the endings that are no more, not by a key that is missing: a choice written now may leave any key out.)
        let before_marks = value
            .get("ending")
            .and_then(|ending| ending.as_str())
            .is_some_and(|ending| ["logo", "glow", "fadecard"].contains(&ending));
        let choice = Self::deserialize(value).map_err(serde::de::Error::custom)?;
        let choice = if before {
            choice.from_before_groups()
        } else {
            choice
        };
        Ok(if before_marks {
            choice.from_before_marks()
        } else {
            choice
        })
    }
}

impl Default for StyleChoice {
    /// The podcast defaults of the list.
    fn default() -> Self {
        Self::defaults("podcast")
    }
}

/// What a person typed, without the spaces round it; empty when they typed nothing (a box left empty is the same as one never filled in).
fn typed(value: &Option<String>) -> &str {
    value.as_deref().map(str::trim).unwrap_or_default()
}

/// The fields of a [`StyleChoice`] that are looked up by name, listed once: the group ids (`capLook`) and the field that holds the option, and the
/// music's numbers (`volume`) and the field that holds each, and the typed things that start as nothing.
macro_rules! named_fields {
    (groups { $($group:literal => $field:ident),* $(,)? } numbers { $($number:literal => $value:ident),* $(,)? } typed { $($text:ident),* $(,)? }) => {
        impl StyleChoice {
            /// A choice with nothing chosen: the groups empty, the numbers 0, nothing typed.
            fn blank() -> Self {
                Self { $($field: String::new(),)* $($value: 0.0,)* $($text: None,)* }
            }

            /// The option chosen for a group, by the group's id.
            pub fn get(&self, group: &str) -> Option<&str> {
                Some(match group {
                    $($group => &self.$field,)*
                    _ => return None,
                })
            }

            /// Chooses an option for a group, by the group's id. Says whether there is such a group.
            pub fn set(&mut self, group: &str, value: &str) -> bool {
                let field = match group {
                    $($group => &mut self.$field,)*
                    _ => return false,
                };
                *field = value.to_string();
                true
            }

            fn number(&self, id: &str) -> Option<f64> {
                match id {
                    $($number => Some(self.$value),)*
                    _ => None,
                }
            }

            fn set_number(&mut self, id: &str, value: f64) {
                match id {
                    $($number => self.$value = value,)*
                    _ => {}
                }
            }
        }
    };
}

named_fields! {
    groups {
        "frame" => frame, "frame2" => frame2, "frame3" => frame3, "frame4" => frame4, "size" => size, "capLook" => cap_look, "capAnim" => cap_anim, "capPos" => cap_pos, "headline" => headline, "titlePos" => title_pos, "template" => template,
        "bg" => bg, "cutout" => cutout, "pad" => pad, "look" => look, "music" => music, "opening" => opening, "emph" => emph, "cuts" => cuts, "bestFirst" => best_first, "ending" => ending,
        "cardIn" => card_in, "watermark" => watermark, "markPos" => mark_pos,
    }
    numbers { "volume" => music_volume, "peak" => music_peak, "rise" => music_rise }
    typed { handle, logo, sub_line, bg_colour, bg_from, bg_to, bg_image, name, poll_question, poll_a, poll_b, comment_text }
}

/// What picking an option sets besides the option itself (see [`StyleChoice::with_pick`]): the other groups it needs a particular option of. Listed
/// only for the options that need something.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub group: String,
    pub option: String,
    /// Group id to option id.
    pub set: BTreeMap<String, String>,
}

/// An option the window switches off, and why (see [`StyleChoice::blocked`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Blocked {
    pub group: String,
    pub option: String,
    /// What is wrong, in a short sentence, and what to do.
    pub reason: String,
    pub fix: String,
}

/// The ids of the frames that cards and stickers go with (`catalog.json`): the whole shot, and full screen.
const CENTRED: &str = "centered";
const SOLO: &str = "solo";
const BELOW: &str = "below";
/// The head window (a frame) and the line-drawn head (a background) have the same id in their groups.
const HEAD: &str = "head";
/// The groups for the shots with two, three and four people, and their options that the old single frames are read as.
const GROUPS: [&str; 3] = ["frame2", "frame3", "frame4"];
const SPEAKER: &str = "speaker";
const WHOLE: &str = "whole";
const STACKED: &str = "stacked";
const SIDE: &str = "side";
/// The size the frames that show the speaker in a window (`Framing::window`) are made for, and the cards.
const TALL_SIZE: &str = "9:16";
/// Options of the ending's groups that old choices are read as.
const HANDLE: &str = "handle";
/// What a choice says for a group of the moves to leave that part of each clip as the clip has it (its opening, what happens at its big moments, what its
/// cuts do). The screen no longer offers those groups: it sends this when a clip's own is to stay, and where a clip has something no option of the list is.
pub const KEEP: &str = "keep";
/// The groups that can be kept.
const KEPT_GROUPS: [&str; 3] = ["opening", "emph", "cuts"];

/// The options of how a clip starts: with its best moment, or from its beginning.
const BEST_FIRST: &str = "on";
const FROM_START: &str = "off";

/// The kind of video whose frames are layouts of their own (see [`StyleChoice::conflict_in`]).
const GAMING: &str = "gaming";
/// How long the sound of a gaming clip fades out at its end, in seconds (the gaming presets' own).
pub(super) const GAMING_FADE: f64 = 0.2;

/// What an option is on a video of `kind`: its mapping, or the part of it that says what it is for podcasts.
pub(super) fn resolve<'a>(mapping: &'a Mapping, kind: &str) -> &'a Mapping {
    match (kind, &mapping.podcast) {
        ("podcast", Some(own)) => own,
        _ => mapping,
    }
}

/// The mapping of the frame in `mappings` (the options chosen, in the order of the list: the frame is the first to name a layout).
fn frame_mapping<'a>(mappings: &[&'a Mapping]) -> Option<&'a Mapping> {
    mappings
        .iter()
        .copied()
        .find(|mapping| mapping.layout.is_some())
}

/// The layout the frame of the choice means: the one for a blurred background when the choice blurs it and the frame has one.
fn frame_layout(mappings: &[&Mapping]) -> Option<String> {
    let blur = mappings
        .iter()
        .any(|mapping| mapping.background == Some(Background::Blur));
    mappings
        .iter()
        .find_map(|mapping| {
            if blur {
                mapping
                    .layout_with_blur
                    .as_ref()
                    .or(mapping.layout.as_ref())
            } else {
                mapping.layout.as_ref()
            }
        })
        .cloned()
}

/// Whether the frame with that id shows the speaker in a window in the middle of the tall frame.
fn is_window(frame: &str) -> bool {
    Framing::from_name(frame).is_some_and(|frame| frame.window().is_some())
}

/// What a choice becomes in the engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// The layout to plan every clip with.
    pub layout: Option<String>,
    /// Everything else, as a style preset with no layout of its own (the layout is planned by the pipeline, which can say so as it goes).
    pub preset: Preset,
    /// The text of the end card, for an ending with the handle on its card.
    pub handle: Option<String>,
    /// The picture of the end card, for an ending with the logo on its card.
    pub card_logo: Option<std::path::PathBuf>,
    /// The person's logo, for a logo watermark: it goes on every clip.
    pub watermark: Option<std::path::PathBuf>,
    /// The person's handle, for a handle watermark.
    pub mark_text: Option<String>,
    /// The music is taken off the clips instead of kept.
    pub clear_music: bool,
    /// The choice is for a gaming video: its title box has the words and emoji the gaming title is made of (`gaming::title`), not the clip's hook as it is.
    pub gaming: bool,
    /// The parts of each clip that are left as the clip has them.
    pub keep: Keep,
}

/// The parts of a clip a choice leaves alone (`KEEP`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keep {
    pub opening: bool,
    pub emph: bool,
    pub cuts: bool,
}

impl Keep {
    /// The effects the rules put on a clip for the parts that are kept: a flash is an opening's; a zoom, a push-in, a shake, the words that pop and an
    /// emoji are the big moments'.
    pub fn effects(self) -> Vec<crate::clips::EffectKind> {
        use crate::clips::EffectKind::{Emphasis, Flash, PushIn, Shake, Sticker, Zoom};
        let mut kinds = Vec::new();
        if self.opening {
            kinds.push(Flash);
        }
        if self.emph {
            kinds.extend([Zoom, PushIn, Shake, Emphasis, Sticker]);
        }
        kinds
    }

    /// The recipe made for a clip with the kept parts as the clip had them.
    pub fn on(
        self,
        mut recipe: crate::clips::Recipe,
        had: Option<&crate::clips::Recipe>,
    ) -> crate::clips::Recipe {
        if self.opening {
            recipe.opening = had.and_then(|had| had.opening.clone());
        }
        if self.emph {
            recipe.emph = had.and_then(|had| had.emph);
        }
        if self.cuts {
            recipe.cuts = had.and_then(|had| had.cuts);
        }
        recipe
    }
}

impl StyleChoice {
    /// The defaults of a kind of video, as the list gives them.
    pub fn defaults(kind: &str) -> Self {
        let catalog = catalog();
        let mut choice = Self::blank();
        if let Some(values) = catalog.defaults.get(kind) {
            for (group, value) in values {
                choice.set(group, value);
            }
        }
        for number in catalog.numbers() {
            choice.set_number(&number.id, number.default);
        }
        choice
    }

    /// A choice from before the frame was chosen by how many people are in the shot, as the choices that look the same: Split, Picture in picture and Trio
    /// were the whole shot with two (or three) people cut out where they were on screen together; Solo and the tall and square windows followed whoever
    /// talked; Centred and Wide clip showed two people whole and followed the talker in a bigger group; the wide close-up showed every such shot whole.
    fn from_before_groups(mut self) -> Self {
        // In a shot of three or more a frame that showed the whole picture cropped it toward whoever talked, which is what Speaker only does there.
        let (frame, two, three, four) = match self.frame.as_str() {
            "split" => (CENTRED, STACKED, SPEAKER, SPEAKER),
            "pip" => (CENTRED, "pip", SPEAKER, SPEAKER),
            "trio" => (CENTRED, WHOLE, STACKED, SPEAKER),
            "wide" | CENTRED => (CENTRED, WHOLE, SPEAKER, SPEAKER),
            SOLO | "tall" | "square" => (self.frame.as_str(), SPEAKER, SPEAKER, SPEAKER),
            other => (other, WHOLE, WHOLE, WHOLE),
        };
        (self.frame, self.frame2, self.frame3, self.frame4) =
            (frame.to_string(), two.into(), three.into(), four.into());
        self
    }

    /// A choice from before the ending and the watermark were chosen apart, as the choice that looks the same: the logo watermark was one of the endings
    /// (top right, and the clip just stopped); the glow card and the fade to the card were endings of their own, each the handle's card coming in its own way.
    fn from_before_marks(mut self) -> Self {
        match self.ending.as_str() {
            "logo" => {
                (self.ending, self.watermark, self.mark_pos) =
                    ("stop".into(), "logo".into(), "tr".into())
            }
            "glow" => (self.ending, self.card_in) = (HANDLE.into(), "glow".into()),
            "fadecard" => (self.ending, self.card_in) = (HANDLE.into(), "fade".into()),
            _ => {}
        }
        self
    }

    /// The choice as it is on `clip`, which was styled with it: how the clip starts is read from the clip's own recipe, not from the record. A record made
    /// before that could be chosen does not say, and could read as the default for a clip that plays the other way.
    pub fn as_on(mut self, clip: &crate::clips::ClipFile) -> Self {
        let on = clip.recipe.as_ref().is_some_and(|recipe| recipe.best_first);
        self.best_first = if on { BEST_FIRST } else { FROM_START }.into();
        self
    }

    /// A ready-made style: the kind's defaults with the style's choices over them.
    pub fn of_style(id: &str) -> Result<Self> {
        let catalog = catalog();
        let style = catalog.style(id).ok_or_else(|| {
            bad(
                format!("\"{id}\" is not a ready-made style."),
                "Pick one from the list.",
            )
        })?;
        let mut choice = Self::defaults(&style.kind);
        for (group, value) in &style.set {
            choice.set(group, value);
        }
        Ok(choice)
    }

    /// Refuses a choice that cannot be made into a clip, in words for the person: a group or option that is not there, one that is not for
    /// this kind of video, one that is not built yet, a number out of range, a handle that is missing.
    pub fn check(&self, kind: &str) -> Result<()> {
        let catalog = catalog();
        let Some(known) = catalog.kind(kind) else {
            return Err(bad(
                format!("Style Studio does not know \"{kind}\" videos."),
                "It is for podcasts.",
            ));
        };
        if !known.enabled {
            return Err(bad(
                format!(
                    "Style Studio is not open for {} videos yet.",
                    known.label.to_lowercase()
                ),
                "Their clips keep the look they were made with.",
            ));
        }
        let mappings = self.mappings(kind);
        let mut waiting: Vec<String> = Vec::new();
        for group in catalog.groups() {
            let value = self.get(&group.id).unwrap_or_default();
            if value == KEEP && KEPT_GROUPS.contains(&group.id.as_str()) {
                continue;
            }
            let option = group.option(value).ok_or_else(|| {
                bad(
                    format!(
                        "\"{value}\" is not one of the choices for {}.",
                        group.label.to_lowercase()
                    ),
                    "Pick one from the list.",
                )
            })?;
            if !option.applies.iter().any(|applies| applies == kind) {
                return Err(bad(
                    format!(
                        "{} is not for {} videos.",
                        option.label,
                        known.label.to_lowercase()
                    ),
                    format!("Pick another for {}.", group.label.to_lowercase()),
                ));
            }
            if option.status == Status::ToBuild {
                waiting.push(format!("{} \u{201c}{}\u{201d}", group.label, option.label));
            }
        }
        if !waiting.is_empty() {
            return Err(bad(
                format!(
                    "Not ready yet: {}. They are in the list so that you can see what is coming.",
                    waiting.join(", ")
                ),
                "Pick others for now.",
            ));
        }
        for number in catalog.numbers() {
            let value = self.number(&number.id).unwrap_or(number.default);
            if !value.is_finite() || value < number.min || value > number.max {
                return Err(bad(
                    format!(
                        "{} must be from {} to {}.",
                        number.label, number.min, number.max
                    ),
                    format!("Pick a number in that range ({}).", number.unit),
                ));
            }
        }
        let card = mappings.iter().find_map(|mapping| mapping.card);
        let mark = mappings.iter().find_map(|mapping| mapping.watermark);
        for (what, wanted) in [("card", card), ("watermark", mark)] {
            match wanted {
                Some(CardShows::Handle) => {
                    let handle = typed(&self.handle);
                    if handle.is_empty() {
                        return Err(bad(
                            format!("The handle {what} needs your handle."),
                            "Type your handle, for example @yourname.",
                        ));
                    }
                    if !one_line_within(handle, HANDLE_LONGEST) {
                        return Err(bad(
                            format!("That handle is too long for the {what}."),
                            format!("Use at most {HANDLE_LONGEST} letters on one line."),
                        ));
                    }
                }
                Some(CardShows::Logo) => {
                    let logo = typed(&self.logo);
                    if logo.is_empty() {
                        return Err(bad(
                            format!("The logo {what} needs your logo."),
                            "Pick the picture of your logo (a PNG with a see-through background looks best).",
                        ));
                    }
                    if !crate::clips::is_picture_path(logo) {
                        return Err(bad(
                            "That logo is not a picture Clipkit can put on the clip.",
                            "Pick a PNG, JPEG or WebP file.",
                        ));
                    }
                }
                None => {}
            }
        }
        if mappings.iter().any(|mapping| {
            mapping
                .music
                .as_ref()
                .is_some_and(|music| music.rise.is_some())
        }) && self.music_peak <= self.music_volume
        {
            return Err(bad(
                "The music has to rise to louder than it sits under the voice.",
                "Pick a higher peak, or a lower volume.",
            ));
        }
        if mappings
            .iter()
            .any(|mapping| matches!(mapping.title, Some(Title::Sub { .. })))
        {
            let line = typed(&self.sub_line);
            if line.is_empty() {
                return Err(bad(
                    "The headline with a second line needs the second line.",
                    "Type the line that goes under the headline.",
                ));
            }
            if !one_line_within(line, SUB_LINE_LONGEST) {
                return Err(bad(
                    "That second line is too long for under the headline.",
                    format!("Use at most {SUB_LINE_LONGEST} letters on one line."),
                ));
            }
        }
        if let Some((_, message, fix)) = self.conflict_in(kind, &mappings) {
            return Err(bad(message, fix));
        }
        self.check_template_words(&mappings)?;
        self.behind(&mappings, kind).map(drop)
    }

    /// The first two choices that cannot go together, as the words for the person (what is wrong, what to do) and the group each is a choice of. Not a
    /// missing word or file: these are choices that make a clip that would not look right, or that one of them would quietly overrule.
    fn conflict(&self, kind: &str) -> Option<(&'static str, String, String)> {
        self.conflict_in(kind, &self.mappings(kind))
    }

    fn conflict_in(
        &self,
        kind: &str,
        mappings: &[&Mapping],
    ) -> Option<(&'static str, String, String)> {
        let templates: Vec<&Template> = mappings
            .iter()
            .filter_map(|mapping| mapping.template.as_ref())
            .collect();
        let card = templates.iter().any(|template| template.is_card());
        let sticker = templates.iter().any(|template| !template.is_card());
        let conflict =
            |group, message: &str, fix: &str| Some((group, message.to_string(), fix.to_string()));
        // The cards are planned on the tall frame (their layouts); the other sizes keep to the frames of the list until a card is made for them.
        let made_for_the_size = Shape::from_label(&self.size).is_none_or(|shape| {
            templates
                .iter()
                .filter_map(|template| template.layout())
                .filter_map(slot::find)
                .all(|layout| layout.shapes().contains(&shape))
        });
        if !made_for_the_size {
            return conflict(
                "size",
                "The post card and the news card are made for the tall 9:16 frame.",
                "Pick 9:16 for the size, or no card.",
            );
        }
        // A window sits in the middle of the tall frame with black above and under it: the square and portrait frames have no room for that.
        if is_window(&self.frame) && self.size != TALL_SIZE {
            return conflict(
                "size",
                "The window frames are made for the tall 9:16 frame.",
                "Pick 9:16 for the size, or another frame.",
            );
        }
        // A card shows the whole picture in its window and a sticker goes over the full-frame picture: each decides the frame, and another frame would be quietly dropped.
        if card && self.frame != CENTRED {
            return conflict(
                "frame",
                "A post card or news card needs the Whole shot frame.",
                "Pick Whole shot for the frame, or no card.",
            );
        }
        if sticker && self.frame != SOLO {
            return conflict(
                "frame",
                "A hook box, poll or comment needs the Full screen frame.",
                "Pick Full screen for the frame, or no sticker.",
            );
        }
        // A card shows the whole picture in its window and a sticker goes over the full-frame picture, in every shot: people cut out into pieces would be dropped.
        if card || sticker {
            let wanted = if card { WHOLE } else { SPEAKER };
            if let Some(group) = GROUPS
                .into_iter()
                .find(|group| self.get(group).is_some_and(|value| value != wanted))
            {
                return if card {
                    conflict(
                        group,
                        "A post card or news card shows the whole shot in its window.",
                        "Pick Whole shot for the shots with several people, or no card.",
                    )
                } else {
                    conflict(
                        group,
                        "A hook box, poll or comment goes over one full-screen picture.",
                        "Pick Speaker only for the shots with several people, or no sticker.",
                    )
                };
            }
        }
        // The captions of a card are on its page under the picture, and a frame with several pictures has them under the pictures: "over" and "middle" would be dropped.
        if self.cap_pos != BELOW && card {
            return conflict(
                "capPos",
                "A post card or news card keeps its captions under the picture.",
                "Pick Below for the captions, or no card.",
            );
        }
        // A card is on a page of its own that covers the frame but for the picture's window: padding round the picture and a background behind it would not show.
        if card
            && mappings
                .iter()
                .any(|mapping| mapping.pad.is_some_and(|pad| pad != Pad::None))
        {
            return conflict("pad", "A post card or news card has a page of its own, so padding round the picture would not show.", "Pick Edge to edge for the video card, or no card.");
        }
        if card
            && mappings.iter().any(|mapping| {
                mapping
                    .background
                    .is_some_and(|background| background != Background::Black)
            })
        {
            return conflict("bg", "A post card or news card has a page of its own, so a background behind the picture would not show.", "Pick Black for the background, or no card.");
        }
        // A frame that is a layout of its own is made for some frames of video only: the gaming ones are numbers on the tall one.
        let frame = frame_mapping(mappings);
        let layout = frame
            .and_then(|mapping| mapping.layout.as_deref())
            .and_then(slot::find);
        if Shape::from_label(&self.size)
            .is_some_and(|shape| layout.is_some_and(|layout| !layout.shapes().contains(&shape)))
        {
            return conflict(
                "size",
                "This frame is made for the tall 9:16 size only.",
                "Pick 9:16 for the size, or another frame.",
            );
        }
        // A blurred copy of the video behind the picture is a frame of its own (the Centred and Wide ones): another gaming frame has none, and the choice would be quietly dropped.
        if kind == GAMING
            && mappings
                .iter()
                .any(|mapping| mapping.background == Some(Background::Blur))
            && frame.is_some_and(|mapping| mapping.layout_with_blur.is_none())
        {
            return conflict(
                "bg",
                "A blurred background goes with the Centred and Wide clip frames only.",
                "Pick Black for the background, or Centred or Wide clip for the frame.",
            );
        }
        // The drawn head has a dark box where the head window's picture and its small word go: behind any other frame the box would be in the wrong place.
        if self.bg == HEAD && self.frame != HEAD {
            return conflict(
                "bg",
                "The line-drawn head is made for the Head window frame.",
                "Pick Head window for the frame, or another background.",
            );
        }
        // A card's picture sits in its window on a page: a line round the speaker would be cut by the window's edge.
        let lined = mappings.iter().any(|mapping| mapping.cutout.is_some());
        if card && lined {
            return conflict(
                "cutout",
                "A post card or news card shows the picture as filmed.",
                "Pick None for the speaker, or no card.",
            );
        }
        // The speaker is put back over the words (and over their line) as a square piece of the picture: a round window and rounded corners would show
        // it past their edge.
        let cut_by = |wanted: crate::clips::Group| {
            mappings
                .iter()
                .any(|mapping| [mapping.two, mapping.three, mapping.four].contains(&Some(wanted)))
        };
        if lined && cut_by(crate::clips::Group::Pip) {
            return conflict(
                "cutout",
                "A line round the speaker does not go with the round window of picture in picture.",
                "Pick another frame for two people, or None for the speaker.",
            );
        }
        if lined
            && mappings
                .iter()
                .any(|mapping| mapping.pad.is_some_and(Pad::is_round))
        {
            return conflict(
                "cutout",
                "A line round the speaker needs a picture with square corners.",
                "Pick None or Padding for the edges, or None for the speaker.",
            );
        }
        // Words behind the speaker are very big words across one picture: a frame of several pictures (and a card's page) would cut them into pieces.
        let behind = mappings
            .iter()
            .any(|mapping| mapping.caption_place == Some(crate::clips::CaptionPlace::Behind))
            && !mappings.iter().any(|mapping| mapping.captions_off);
        if behind
            && (card
                || cut_by(crate::clips::Group::Stacked)
                || cut_by(crate::clips::Group::Grid)
                || cut_by(crate::clips::Group::Pip))
        {
            return conflict("capPos", "Words behind the speaker need one picture.", "Pick Whole shot or Speaker only for the shots with several people, or another place for the captions.");
        }
        // The glowing line is the captions of the clip's big moments, written over the picture: with no captions, or with a card (whose captions are on its page), there would be none.
        if mappings
            .iter()
            .any(|mapping| matches!(mapping.emph, Some(Emph::Line | Emph::LineSkull)))
        {
            if mappings.iter().any(|mapping| mapping.captions_off) {
                return conflict(
                    "emph",
                    "The glowing line is made of the captions, and the captions are off.",
                    "Pick a look for the captions, or another emphasis.",
                );
            }
            if card {
                return conflict("emph", "A post card or news card keeps its captions on its page, so the glowing line would not show.", "Pick another emphasis, or no card.");
            }
        }
        // A watermark at the top is where the news card has its banner, and where the headline sits on the square and portrait frames and the frames with
        // several pictures. (Anywhere else it moves along its edge to keep clear of what is there.)
        let place = mappings
            .iter()
            .find_map(|mapping| mapping.watermark_place)
            .unwrap_or_default();
        if mappings.iter().any(|mapping| mapping.watermark.is_some()) && place.is_top() {
            if templates
                .iter()
                .any(|template| matches!(template, Template::News))
            {
                return conflict(
                    "markPos",
                    "The news card has its banner where the watermark would go.",
                    "Pick a place at the bottom for the watermark, or another card.",
                );
            }
            // (A sticker takes the title's place at the top, wherever the title was put.)
            if (self.size != TALL_SIZE || self.cuts_out_above())
                && self.has_title(mappings)
                && (!templates.is_empty()
                    || matches!(self.title_place(mappings), None | Some(TitlePlace::Top)))
            {
                return conflict(
                    "markPos",
                    "The title sits where the watermark would go on this frame.",
                    "Pick a place at the bottom for the watermark, or turn the title off.",
                );
            }
        }
        // Side by side is a band with the captions under it: any other place for them would be quietly dropped in those shots.
        if self.frame2 == SIDE
            && self.cap_pos != BELOW
            && !mappings.iter().any(|mapping| mapping.captions_off)
        {
            return conflict(
                "capPos",
                "Side by side keeps the captions under the two pictures.",
                "Pick Below for the captions, or another frame for two people.",
            );
        }
        None
    }

    /// Whether the choice has a title (a card or sticker takes its place, which the caller looks at).
    fn has_title(&self, mappings: &[&Mapping]) -> bool {
        mappings
            .iter()
            .find_map(|mapping| mapping.title.as_ref())
            .is_some_and(|title| *title != Title::Off)
    }

    /// The place of its own the title of the choice has; none when it is left where it always was.
    fn title_place(&self, mappings: &[&Mapping]) -> Option<TitlePlace> {
        mappings.iter().find_map(|mapping| mapping.title_place)
    }

    /// Whether some shots have people cut out between a headline above them and the captions below (stacked, side by side, the grid), or a round window
    /// (picture in picture): the headline is then at the top of the frame, where a logo would go.
    fn cuts_out_above(&self) -> bool {
        GROUPS
            .into_iter()
            .filter_map(|group| self.get(group))
            .any(|option| [STACKED, SIDE, "pip", "grid"].contains(&option))
    }

    /// The choice with `option` picked for `group`, and what that option needs of the rest set with it, so that it can be picked from the usual
    /// choice: a card goes with the Whole shot frame in every shot, the tall size and captions below, a sticker with the Full screen frame following the speaker,
    /// a window with the tall size, and side by side with captions below.
    pub fn with_pick(&self, kind: &str, group: &str, option: &str) -> Self {
        let mut next = self.clone();
        next.set(group, option);
        let template = (group == "template")
            .then(|| catalog().group(group))
            .flatten()
            .and_then(|found| found.option(option))
            .and_then(|found| found.maps_to.as_ref())
            .and_then(|mapping| mapping.template.as_ref());
        let all = |next: &mut Self, value: &str| {
            for group in GROUPS {
                next.set(group, value);
            }
        };
        match template {
            Some(template) if template.is_card() => {
                (next.frame, next.size, next.cap_pos) =
                    (CENTRED.into(), TALL_SIZE.into(), BELOW.into());
                all(&mut next, WHOLE);
            }
            Some(_) => {
                next.frame = SOLO.into();
                all(&mut next, SPEAKER);
            }
            // The head window and the drawn head go together: its box is made for that window.
            None if group == "frame" && option == HEAD => {
                (next.size, next.bg) = (TALL_SIZE.into(), HEAD.into())
            }
            None if group == "bg" && option == HEAD => {
                (next.size, next.frame) = (TALL_SIZE.into(), HEAD.into())
            }
            None if group == "frame" && is_window(option) => next.size = TALL_SIZE.into(),
            None if group == "frame2" && option == SIDE => next.cap_pos = BELOW.into(),
            None => {}
        }
        // A frame that is made for the tall size only goes with it.
        if group == "frame" {
            let tall_only = catalog()
                .option(group, option)
                .and_then(|found| found.maps_to.as_ref())
                .and_then(|mapping| resolve(mapping, kind).layout.as_deref())
                .and_then(slot::find)
                .is_some_and(|layout| layout.shapes().len() < Shape::ALL.len());
            if tall_only {
                next.size = Shape::Tall.label().into();
            }
        }
        next
    }

    /// What picking each ready option of `kind` sets besides the option: the same for every choice, since a pick sets what the option needs and nothing else.
    /// The window is given it with the list, so that a pick needs no round trip and none is made before the answer is there.
    pub fn picks(kind: &str) -> Vec<Pick> {
        let catalog = catalog();
        let blank = Self::blank();
        catalog
            .groups()
            .flat_map(|group| {
                group
                    .options
                    .iter()
                    .filter(|option| {
                        option.is_ready() && option.applies.iter().any(|applies| applies == kind)
                    })
                    .map(move |option| (group, option))
            })
            .filter_map(|(group, option)| {
                let picked = blank.with_pick(kind, &group.id, &option.id);
                let set: BTreeMap<String, String> = catalog
                    .groups()
                    .filter(|other| other.id != group.id)
                    .filter_map(|other| {
                        Some((
                            other.id.clone(),
                            picked
                                .get(&other.id)
                                .filter(|value| !value.is_empty())?
                                .to_string(),
                        ))
                    })
                    .collect();
                (!set.is_empty()).then(|| Pick {
                    group: group.id.clone(),
                    option: option.id.clone(),
                    set,
                })
            })
            .collect()
    }

    /// The options that cannot be picked now, because they do not go with something already chosen even with what they set themselves
    /// ([`StyleChoice::with_pick`]): the group, the option and why, in words for the person. The window switches these off. The option that is
    /// chosen already is not listed, and nothing is when the choice itself has a conflict (it is shown when the person applies it).
    pub fn blocked(&self, kind: &str) -> Vec<Blocked> {
        if self.conflict(kind).is_some() {
            return Vec::new();
        }
        let catalog = catalog();
        catalog
            .groups()
            .flat_map(|group| {
                group
                    .options
                    .iter()
                    .filter(|option| {
                        option.is_ready()
                            && option.applies.iter().any(|applies| applies == kind)
                            && self.get(&group.id) != Some(option.id.as_str())
                    })
                    .filter_map(|option| {
                        let (_, message, fix) =
                            self.with_pick(kind, &group.id, &option.id).conflict(kind)?;
                        Some(Blocked {
                            group: group.id.clone(),
                            option: option.id.clone(),
                            reason: message,
                            fix,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The words of the template chosen (the card or sticker): the person's own, in range, and there where they are needed.
    fn check_template_words(&self, mappings: &[&Mapping]) -> Result<()> {
        let long = |value: &str, most: usize| !one_line_within(value, most);
        for template in mappings
            .iter()
            .filter_map(|mapping| mapping.template.as_ref())
        {
            match template {
                Template::Post { .. } => {
                    let (name, handle) = (typed(&self.name), typed(&self.handle));
                    if name.is_empty() || handle.is_empty() {
                        return Err(bad(
                            "The post card needs your name and your handle.",
                            "Type your name and your handle, for example Sam Rivera and @samrivera.",
                        ));
                    }
                    if long(name, NAME_LONGEST) || long(handle, HANDLE_LONGEST) {
                        return Err(bad(
                            "That name or handle is too long for the post card.",
                            format!("Use at most {NAME_LONGEST} letters for the name and {HANDLE_LONGEST} for the handle, on one line."),
                        ));
                    }
                }
                Template::Poll { .. } => {
                    for (value, most, what) in [
                        (&self.poll_question, QUESTION_LONGEST, "question"),
                        (&self.poll_a, ANSWER_LONGEST, "first answer"),
                        (&self.poll_b, ANSWER_LONGEST, "second answer"),
                    ] {
                        if long(typed(value), most) {
                            return Err(bad(
                                format!("The poll's {what} is too long."),
                                format!("Use at most {most} letters on one line."),
                            ));
                        }
                    }
                }
                Template::Comment { .. } => {
                    let comment = typed(&self.comment_text);
                    if comment.is_empty() {
                        return Err(bad(
                            "The comment sticker needs the comment.",
                            "Type the comment the clip answers.",
                        ));
                    }
                    if long(comment, COMMENT_LONGEST) {
                        return Err(bad(
                            "That comment is too long for the sticker.",
                            format!("Use at most {COMMENT_LONGEST} letters."),
                        ));
                    }
                }
                Template::News | Template::Hook => {}
            }
        }
        Ok(())
    }

    /// What is behind the picture when the choice says a colour, a gradient or a picture of the person's own: `None` for black or blur (which the
    /// layout says), a colour that is not one, a file that is not there or not a picture are refused.
    pub(super) fn behind(&self, mappings: &[&Mapping], kind: &str) -> Result<Option<Behind>> {
        let wrong = |what: &str| {
            bad(
                format!("The background needs {what}."),
                "Pick it in the background section.",
            )
        };
        let colour = |value: &Option<String>, what: &str| -> Result<String> {
            let value = typed(value);
            if !is_colour(value) {
                return Err(wrong(&format!("{what} as a colour such as #1f3a5f")));
            }
            Ok(value.to_string())
        };
        let Some(background) = mappings.iter().find_map(|mapping| mapping.background) else {
            return Ok(None);
        };
        Ok(match background {
            Background::Black => None,
            // A blurred copy of the video behind everything, whatever the frame.
            // (Gaming clips keep the blur their layout makes, as they always did.)
            Background::Blur => (kind == "podcast").then_some(Behind::Blur),
            Background::Colour => Some(Behind::Colour {
                colour: colour(&self.bg_colour, "its colour")?,
            }),
            Background::Gradient => Some(Behind::Gradient {
                from: colour(&self.bg_from, "the first colour of the gradient")?,
                to: colour(&self.bg_to, "the second colour of the gradient")?,
            }),
            Background::Image => {
                let file = typed(&self.bg_image);
                if !crate::clips::is_picture_path(file) || !std::path::Path::new(file).is_file() {
                    return Err(bad(
                        "The background picture is not a picture file Clipkit can find.",
                        "Pick a PNG, JPEG or WebP file.",
                    ));
                }
                Some(Behind::Image {
                    file: file.to_string(),
                })
            }
            // A picture of the app's own, put in the Clipkit home folder the first time it is needed.
            Background::Head => Some(Behind::Image {
                file: super::art::file(&crate::paths::home(), super::art::HEAD)?
                    .display()
                    .to_string(),
            }),
        })
    }

    /// The template the choice makes, with the person's own words in it.
    fn template(&self, template: &Template) -> Template {
        let own = |value: &Option<String>, usual: &str| {
            Some(typed(value))
                .filter(|text| !text.is_empty())
                .unwrap_or(usual)
                .to_string()
        };
        match template {
            Template::Post { dark, .. } => Template::Post {
                dark: *dark,
                name: typed(&self.name).into(),
                handle: typed(&self.handle).into(),
            },
            Template::Poll { .. } => Template::Poll {
                question: own(&self.poll_question, POLL_QUESTION),
                a: own(&self.poll_a, POLL_A),
                b: own(&self.poll_b, POLL_B),
            },
            Template::Comment { .. } => Template::Comment {
                text: typed(&self.comment_text).into(),
            },
            other => other.clone(),
        }
    }

    /// The mapping of each option chosen, in the order of the list. A choice that was not checked may name an option that is not there.
    pub(super) fn mappings(&self, kind: &str) -> Vec<&'static Mapping> {
        catalog()
            .groups()
            .filter_map(|group| group.option(self.get(&group.id)?))
            .filter_map(|option| option.maps_to.as_ref())
            .map(|mapping| resolve(mapping, kind))
            .collect()
    }

    /// The layout every clip is planned with for this choice, when it names one (and the choice can be made).
    pub fn layout(&self, kind: &str) -> Option<String> {
        self.build(kind).ok()?.layout
    }

    /// What the choice is in the engine's own terms, after checking it for `kind`.
    pub fn build(&self, kind: &str) -> Result<Built> {
        self.check(kind)?;
        let mappings = self.mappings(kind);
        let shows = mappings.iter().find_map(|mapping| mapping.card);
        let mark = mappings.iter().find_map(|mapping| mapping.watermark);
        if let Some(logo) = Some(typed(&self.logo))
            .filter(|_| shows == Some(CardShows::Logo) || mark == Some(CardShows::Logo))
        {
            if !std::path::Path::new(logo).is_file() {
                return Err(bad(
                    "Your logo is not where it was.",
                    "Pick the picture of your logo again.",
                ));
            }
        }
        let first = |pick: fn(&Mapping) -> Option<&String>| {
            mappings.iter().find_map(|mapping| pick(mapping)).cloned()
        };
        // A template decides the frame it needs (the whole picture in a card's window, the full-frame picture for a sticker), over the frame's own.
        let template = mappings.iter().find(|mapping| mapping.template.is_some());
        let layout = template
            .and_then(|mapping| {
                mapping
                    .template
                    .as_ref()
                    .and_then(Template::layout)
                    .map(String::from)
                    .or_else(|| mapping.layout.clone())
            })
            .or_else(|| frame_layout(&mappings));
        // How the card comes in is the choice of its own group, and counts only when the ending has a card.
        let end_card = mappings
            .iter()
            .find_map(|mapping| mapping.end_card.as_ref())
            .filter(|_| shows.is_some());
        let title_place = self.title_place(&mappings);
        let preset = Preset {
            name: "studio".into(),
            label: "Style Studio".into(),
            description: "A look chosen in Style Studio.".into(),
            layout: None,
            captions: Captions {
                style: first(|mapping| mapping.caption_style.as_ref()),
                mode: None,
                words: None,
                anim: mappings.iter().find_map(|mapping| mapping.caption_anim),
                place: mappings.iter().find_map(|mapping| mapping.caption_place),
                off: mappings.iter().any(|mapping| mapping.captions_off),
                position: None,
                side: None,
                offset: 0.0,
            },
            title: mappings
                .iter()
                .find_map(|mapping| mapping.title.clone())
                .map(|title| match title {
                    Title::Sub { .. } => Title::Sub {
                        text: typed(&self.sub_line).to_string(),
                        place: None,
                    },
                    other => other,
                })
                .map(|title| title.at(title_place)),
            frame: mappings.iter().find_map(|mapping| mapping.frame),
            several: Several {
                two: mappings.iter().find_map(|mapping| mapping.two),
                three: mappings.iter().find_map(|mapping| mapping.three),
                four: mappings.iter().find_map(|mapping| mapping.four),
            },
            size: mappings.iter().find_map(|mapping| mapping.size),
            bg: self.behind(&mappings, kind)?,
            pad: mappings.iter().find_map(|mapping| mapping.pad),
            look: first(|mapping| mapping.look.as_ref()),
            opening: first(|mapping| mapping.opening.as_ref()).map(OpeningChoice::Named),
            ending: PresetEnding {
                fade_out: end_card
                    .map(|card| card.picture_fade)
                    .filter(|seconds| *seconds > 0.0),
                // A gaming clip's own sound fades out over a fifth of a second at the end, as the clip was made.
                audio_fade: (kind == GAMING).then_some(GAMING_FADE),
                card: end_card.map(|card| Card {
                    seconds: card.seconds,
                    fade_in: card.fade_in,
                    fade_out: card.fade_out,
                    // The look is of the handle's letters: a logo has none.
                    look: card.text_look.filter(|_| shows == Some(CardShows::Handle)),
                    text: None,
                    image: None,
                    colour: None,
                    needs_content: true,
                }),
                follow: mappings.iter().find_map(|mapping| mapping.follow.clone()),
                watermark: mark == Some(CardShows::Logo),
                watermark_text: mark == Some(CardShows::Handle),
                watermark_place: mark
                    .and(mappings.iter().find_map(|mapping| mapping.watermark_place)),
            },
            effects: mappings
                .iter()
                .filter_map(|mapping| mapping.effect.clone())
                .collect(),
            music: mappings
                .iter()
                .find_map(|mapping| mapping.music.clone())
                .map(|mut music| {
                    // The volume is the most the bed may sit under the voice (the mood and language can put it lower); a rise ends where the choice says.
                    music.level = music.level.min(self.music_volume);
                    if let Some(rise) = &mut music.rise {
                        (rise.peak, rise.seconds) = (self.music_peak, self.music_rise);
                    }
                    music
                }),
            steady_music: mappings.iter().any(|mapping| mapping.steady_music),
            template: template
                .and_then(|mapping| mapping.template.as_ref())
                .map(|template| self.template(template)),
            emph: mappings.iter().find_map(|mapping| mapping.emph),
            cuts: mappings.iter().find_map(|mapping| mapping.cuts),
            quiet: kind == GAMING,
            cutout: mappings.iter().find_map(|mapping| mapping.cutout.clone()),
            // The hook is for gaming videos only: a choice saved for a podcast with it on (before it was taken off) builds without it.
            best_first: kind == GAMING
                && mappings
                    .iter()
                    .find_map(|mapping| mapping.best_first)
                    .unwrap_or(false),
        };
        Ok(Built {
            layout,
            preset,
            handle: self
                .handle
                .as_deref()
                .filter(|_| end_card.is_some() && shows == Some(CardShows::Handle))
                .map(|handle| handle.trim().to_string()),
            card_logo: self
                .logo
                .as_deref()
                .filter(|_| end_card.is_some() && shows == Some(CardShows::Logo))
                .map(|logo| std::path::PathBuf::from(logo.trim())),
            watermark: self
                .logo
                .as_deref()
                .filter(|_| mark == Some(CardShows::Logo))
                .map(|logo| std::path::PathBuf::from(logo.trim())),
            mark_text: self
                .handle
                .as_deref()
                .filter(|_| mark == Some(CardShows::Handle))
                .map(|handle| handle.trim().to_string()),
            clear_music: mappings.iter().any(|mapping| mapping.clear_music),
            gaming: kind == GAMING,
            keep: Keep {
                opening: self.opening == KEEP,
                emph: self.emph == KEEP,
                cuts: self.cuts == KEEP,
            },
        })
    }
}
