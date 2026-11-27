//! A style choice: the one value that says how a clip looks, one field for each group of the list and the music's numbers. It is checked in one
//! place ([`StyleChoice::check`]) and turned into engine settings in one place ([`StyleChoice::build`]), from what the list says for each option.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::catalog::{catalog, Background, Mapping, Status};
use crate::clips::{is_colour, Background as Behind, Template, Title, ANSWER_LONGEST, COMMENT_LONGEST, NAME_LONGEST, QUESTION_LONGEST};
use crate::problem::{Code, Problem};
use crate::recipes::{Captions, Card, OpeningChoice, Preset, PresetEnding};

/// The longest handle an end card takes (and a post card).
const HANDLE_LONGEST: usize = crate::clips::HANDLE_LONGEST;
/// What a poll sticker asks and answers when the person has not typed their own.
const POLL_QUESTION: &str = "Do you agree with this?";
const POLL_A: &str = "Yes";
const POLL_B: &str = "No way";
/// The longest second line a headline takes.
const SUB_LINE_LONGEST: usize = 60;

fn bad(message: impl Into<String>, fix: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).fix(fix).into()
}

/// How a clip looks. A field left out is the podcast default, so that a choice written before a group existed still reads.
/// The names are the list's own group ids (`capLook`), which is how the window and the saved file name them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct StyleChoice {
    pub frame: String,
    pub size: String,
    pub cap_look: String,
    pub cap_anim: String,
    pub cap_pos: String,
    pub headline: String,
    pub template: String,
    pub bg: String,
    pub pad: String,
    pub look: String,
    pub music: String,
    pub opening: String,
    pub emph: String,
    pub ending: String,
    /// How loud the music is under the voice at most (dB; the clip's mood and language can make it quieter), how loud it is against the voice
    /// where a rise ends (dB) and how long the rise takes (seconds): for the options that use them (`used_by` in the list).
    pub music_volume: f64,
    pub music_peak: f64,
    pub music_rise: f64,
    /// The person's handle for a "handle" ending. Not needed by the others.
    pub handle: Option<String>,
    /// The full path of the person's logo (a PNG with a see-through background is best), for a "logo" ending. Not needed by the others.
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

impl Default for StyleChoice {
    /// The podcast defaults of the list.
    fn default() -> Self {
        Self::defaults("podcast")
    }
}

/// What a person typed, without the spaces round it; empty when they typed nothing.
fn typed(value: &Option<String>) -> &str {
    value.as_deref().map(str::trim).unwrap_or_default()
}

/// An option the window switches off, and why (see [`StyleChoice::blocked`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Blocked {
    pub group: String,
    pub option: String,
    pub reason: String,
}

/// The ids of the frames that cards and stickers go with (`catalog.json`).
const CENTRED: &str = "centered";
const SOLO: &str = "solo";
/// The frames that show several pictures, and the captions' place that goes with them.
const SEVERAL: [&str; 3] = ["split", "pip", "trio"];
const BELOW: &str = "below";


/// What a choice becomes in the engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// The layout to plan every clip with.
    pub layout: Option<String>,
    /// Everything else, as a style preset with no layout of its own (the layout is planned by the pipeline, which can say so as it goes).
    pub preset: Preset,
    /// The text of the end card, for a "handle" ending.
    pub handle: Option<String>,
    /// The person's logo, for a "logo" ending: it goes on every clip as a watermark.
    pub watermark: Option<std::path::PathBuf>,
    /// The music is taken off the clips instead of kept.
    pub clear_music: bool,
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

    fn blank() -> Self {
        let empty = String::new;
        Self {
            frame: empty(),
            size: empty(),
            cap_look: empty(),
            cap_anim: empty(),
            cap_pos: empty(),
            headline: empty(),
            template: empty(),
            bg: empty(),
            pad: empty(),
            look: empty(),
            music: empty(),
            opening: empty(),
            emph: empty(),
            ending: empty(),
            music_volume: 0.0,
            music_peak: 0.0,
            music_rise: 0.0,
            handle: None,
            logo: None,
            sub_line: None,
            bg_colour: None,
            bg_from: None,
            bg_to: None,
            bg_image: None,
            name: None,
            poll_question: None,
            poll_a: None,
            poll_b: None,
            comment_text: None,
        }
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

    /// The option chosen for a group, by the group's id.
    pub fn get(&self, group: &str) -> Option<&str> {
        Some(match group {
            "frame" => &self.frame,
            "size" => &self.size,
            "capLook" => &self.cap_look,
            "capAnim" => &self.cap_anim,
            "capPos" => &self.cap_pos,
            "headline" => &self.headline,
            "template" => &self.template,
            "bg" => &self.bg,
            "pad" => &self.pad,
            "look" => &self.look,
            "music" => &self.music,
            "opening" => &self.opening,
            "emph" => &self.emph,
            "ending" => &self.ending,
            _ => return None,
        })
    }

    /// Chooses an option for a group, by the group's id. Says whether there is such a group.
    pub fn set(&mut self, group: &str, value: &str) -> bool {
        let field = match group {
            "frame" => &mut self.frame,
            "size" => &mut self.size,
            "capLook" => &mut self.cap_look,
            "capAnim" => &mut self.cap_anim,
            "capPos" => &mut self.cap_pos,
            "headline" => &mut self.headline,
            "template" => &mut self.template,
            "bg" => &mut self.bg,
            "pad" => &mut self.pad,
            "look" => &mut self.look,
            "music" => &mut self.music,
            "opening" => &mut self.opening,
            "emph" => &mut self.emph,
            "ending" => &mut self.ending,
            _ => return false,
        };
        *field = value.to_string();
        true
    }

    fn number(&self, id: &str) -> Option<f64> {
        match id {
            "volume" => Some(self.music_volume),
            "peak" => Some(self.music_peak),
            "rise" => Some(self.music_rise),
            _ => None,
        }
    }

    fn set_number(&mut self, id: &str, value: f64) {
        match id {
            "volume" => self.music_volume = value,
            "peak" => self.music_peak = value,
            "rise" => self.music_rise = value,
            _ => {}
        }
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
        let mut waiting: Vec<String> = Vec::new();
        for group in catalog.groups() {
            let value = self.get(&group.id).unwrap_or_default();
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
        if self
            .mappings(kind)
            .iter()
            .any(|mapping| mapping.end_card.is_some())
        {
            let handle = self.handle.as_deref().map(str::trim).unwrap_or_default();
            if handle.is_empty() {
                return Err(bad(
                    "The handle card needs your handle.",
                    "Type your handle, for example @yourname.",
                ));
            }
            if handle.chars().count() > HANDLE_LONGEST || handle.chars().any(char::is_control) {
                return Err(bad(
                    "That handle is too long for the card.",
                    format!("Use at most {HANDLE_LONGEST} letters on one line."),
                ));
            }
        }
        if self.mappings(kind).iter().any(|mapping| mapping.watermark) {
            let logo = self.logo.as_deref().map(str::trim).unwrap_or_default();
            if logo.is_empty() {
                return Err(bad(
                    "The logo watermark needs your logo.",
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
        if self.mappings(kind).iter().any(|mapping| mapping.music.as_ref().is_some_and(|music| music.rise.is_some())) && self.music_peak <= self.music_volume {
            return Err(bad(
                "The music has to rise to louder than it sits under the voice.",
                "Pick a higher peak, or a lower volume.",
            ));
        }
        if self
            .mappings(kind)
            .iter()
            .any(|mapping| matches!(mapping.title, Some(Title::Sub { .. })))
        {
            let line = self.sub_line.as_deref().map(str::trim).unwrap_or_default();
            if line.is_empty() {
                return Err(bad(
                    "The headline with a second line needs the second line.",
                    "Type the line that goes under the headline.",
                ));
            }
            if line.chars().count() > SUB_LINE_LONGEST || line.chars().any(char::is_control) {
                return Err(bad(
                    "That second line is too long for under the headline.",
                    format!("Use at most {SUB_LINE_LONGEST} letters on one line."),
                ));
            }
        }
        if let Some((_, message, fix)) = self.conflict(kind) {
            return Err(bad(message, fix));
        }
        self.check_template_words(kind)?;
        self.behind(kind).map(drop)
    }

    /// The first two choices that cannot go together, as the words for the person (what is wrong, what to do) and the group each is a choice of. Not a
    /// missing word or file: these are choices that make a clip that would not look right, or that one of them would quietly overrule.
    fn conflict(&self, kind: &str) -> Option<(&'static str, String, String)> {
        let templates: Vec<&Template> = self.mappings(kind).into_iter().filter_map(|mapping| mapping.template.as_ref()).collect();
        let card = templates.iter().any(|template| template.is_card());
        let sticker = templates.iter().any(|template| !template.is_card());
        let conflict = |group, message: &str, fix: &str| Some((group, message.to_string(), fix.to_string()));
        // The cards are planned on the tall frame (their layouts); the other sizes keep to the frames of the list until a card is made for them.
        if card && self.size != "9:16" {
            return conflict("size", "The post card and the news card are made for the tall 9:16 frame.", "Pick 9:16 for the size, or no card.");
        }
        // A card shows the whole picture in its window and a sticker goes over the full-frame picture: each decides the frame, and another frame would be quietly dropped.
        if card && self.frame != CENTRED {
            return conflict("frame", "A post card or news card shows the whole picture in its window, so it goes with the Centred frame.", "Pick Centred for the frame, or no card.");
        }
        if sticker && self.frame != SOLO {
            return conflict("frame", "A hook box, poll or comment goes over the full-frame picture, so it goes with the Solo frame.", "Pick Solo for the frame, or no sticker.");
        }
        // The captions of a card are on its page under the picture, and a frame with several pictures has them under the pictures: "over" and "middle" would be dropped.
        if self.cap_pos != BELOW && card {
            return conflict("capPos", "The captions of a post card or news card are on the card, under the picture.", "Pick Below for the captions, or no card.");
        }
        if self.cap_pos != BELOW && SEVERAL.contains(&self.frame.as_str()) {
            return conflict("capPos", "Split, Picture in picture and Trio put the captions under the pictures.", "Pick Below for the captions, or another frame.");
        }
        // The logo is small in the top right corner. The news card has its banner there, and on the square and portrait frames and the frames with several pictures the headline sits there.
        if self.mappings(kind).iter().any(|mapping| mapping.watermark) {
            if templates.iter().any(|template| matches!(template, Template::News)) {
                return conflict("ending", "The news card has its own banner in the corner where the logo goes.", "Pick another ending, or another card.");
            }
            if (self.size != "9:16" || SEVERAL.contains(&self.frame.as_str())) && self.headline != "off" {
                return conflict("ending", "On the square and portrait frames, and with Split, Picture in picture and Trio, the headline sits where the logo goes.", "Turn the headline off, or pick 9:16 and another frame, or another ending.");
            }
        }
        None
    }

    /// The choice with `option` picked for `group`, and what that option needs of the rest set with it, so that it can be picked from the usual
    /// choice: a card goes with the Centred frame, the tall size and captions below, a sticker with the Solo frame, and a frame with several
    /// pictures with captions below.
    pub fn with_pick(&self, group: &str, option: &str) -> Self {
        let mut next = self.clone();
        next.set(group, option);
        let template = (group == "template").then(|| catalog().group(group)).flatten().and_then(|found| found.option(option)).and_then(|found| found.maps_to.as_ref()).and_then(|mapping| mapping.template.as_ref());
        match template {
            Some(template) if template.is_card() => (next.frame, next.size, next.cap_pos) = (CENTRED.into(), "9:16".into(), BELOW.into()),
            Some(_) => next.frame = SOLO.into(),
            None if group == "frame" && SEVERAL.contains(&option) => next.cap_pos = BELOW.into(),
            None => {}
        }
        next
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
                    .filter(|option| option.is_ready() && option.applies.iter().any(|applies| applies == kind) && self.get(&group.id) != Some(option.id.as_str()))
                    .filter_map(|option| {
                        let (_, message, fix) = self.with_pick(&group.id, &option.id).conflict(kind)?;
                        Some(Blocked { group: group.id.clone(), option: option.id.clone(), reason: format!("{message} {fix}") })
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The words of the template chosen (the card or sticker): the person's own, in range, and there where they are needed.
    pub(super) fn check_template_words(&self, kind: &str) -> Result<()> {
        let long = |value: &str, most: usize| value.chars().count() > most || value.chars().any(char::is_control);
        for template in self.mappings(kind).iter().filter_map(|mapping| mapping.template.as_ref()) {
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
                            return Err(bad(format!("The poll's {what} is too long."), format!("Use at most {most} letters on one line.")));
                        }
                    }
                }
                Template::Comment { .. } => {
                    let comment = typed(&self.comment_text);
                    if comment.is_empty() {
                        return Err(bad("The comment sticker needs the comment.", "Type the comment the clip answers."));
                    }
                    if long(comment, COMMENT_LONGEST) {
                        return Err(bad("That comment is too long for the sticker.", format!("Use at most {COMMENT_LONGEST} letters.")));
                    }
                }
                Template::News | Template::Hook => {}
            }
        }
        Ok(())
    }

    /// What is behind the picture when the choice says a colour, a gradient or a picture of the person's own: `None` for black or blur (which the
    /// layout says), a colour that is not one, a file that is not there or not a picture are refused.
    fn behind(&self, kind: &str) -> Result<Option<Behind>> {
        let wrong = |what: &str| {
            bad(
                format!("The background needs {what}."),
                "Pick it in the background section.",
            )
        };
        let colour = |value: &Option<String>, what: &str| -> Result<String> {
            let value = value.as_deref().map(str::trim).unwrap_or_default();
            if !is_colour(value) {
                return Err(wrong(&format!("{what} as a colour such as #1f3a5f")));
            }
            Ok(value.to_string())
        };
        let Some(background) = self.mappings(kind).iter().find_map(|mapping| mapping.background) else {
            return Ok(None);
        };
        Ok(match background {
            Background::Black | Background::Blur => None,
            Background::Colour => Some(Behind::Colour {
                colour: colour(&self.bg_colour, "its colour")?,
            }),
            Background::Gradient => Some(Behind::Gradient {
                from: colour(&self.bg_from, "the first colour of the gradient")?,
                to: colour(&self.bg_to, "the second colour of the gradient")?,
            }),
            Background::Image => {
                let file = self.bg_image.as_deref().map(str::trim).unwrap_or_default();
                if !crate::clips::is_picture_path(file) || !std::path::Path::new(file).is_file() {
                    return Err(bad(
                        "The background picture is not a picture file Clipkit can find.",
                        "Pick a PNG, JPEG or WebP file.",
                    ));
                }
                Some(Behind::Image { file: file.to_string() })
            }
        })
    }

    /// The template the choice makes, with the person's own words in it.
    fn template(&self, template: &Template) -> Template {
        let own = |value: &Option<String>, usual: &str| Some(typed(value)).filter(|text| !text.is_empty()).unwrap_or(usual).to_string();
        match template {
            Template::Post { dark, .. } => Template::Post { dark: *dark, name: typed(&self.name).into(), handle: typed(&self.handle).into() },
            Template::Poll { .. } => Template::Poll {
                question: own(&self.poll_question, POLL_QUESTION),
                a: own(&self.poll_a, POLL_A),
                b: own(&self.poll_b, POLL_B),
            },
            Template::Comment { .. } => Template::Comment { text: typed(&self.comment_text).into() },
            other => other.clone(),
        }
    }

    /// The mapping of each option chosen, in the order of the list. A choice that was not checked may name an option that is not there.
    fn mappings(&self, kind: &str) -> Vec<&'static Mapping> {
        catalog()
            .groups()
            .filter_map(|group| group.option(self.get(&group.id)?))
            .filter_map(|option| option.maps_to.as_ref())
            .map(|mapping| match (kind, &mapping.podcast) {
                ("podcast", Some(own)) => &**own,
                _ => mapping,
            })
            .collect()
    }

    /// What the choice is in the engine's own terms, after checking it for `kind`.
    pub fn build(&self, kind: &str) -> Result<Built> {
        self.check(kind)?;
        let mappings = self.mappings(kind);
        if let Some(logo) = self.logo.as_deref().map(str::trim).filter(|_| mappings.iter().any(|mapping| mapping.watermark)) {
            if !std::path::Path::new(logo).is_file() {
                return Err(bad("Your logo is not where it was.", "Pick the picture of your logo again."));
            }
        }
        let first = |pick: fn(&Mapping) -> Option<&String>| {
            mappings.iter().find_map(|mapping| pick(mapping)).cloned()
        };
        let blur = mappings
            .iter()
            .any(|mapping| mapping.background == Some(Background::Blur));
        // A template decides the frame it needs (the whole picture in a card's window, the full-frame picture for a sticker), over the frame's own.
        let template = mappings.iter().find(|mapping| mapping.template.is_some());
        let from_frame = || {
            mappings.iter().find_map(|mapping| {
                let layout = if blur { mapping.layout_with_blur.as_ref().or(mapping.layout.as_ref()) } else { mapping.layout.as_ref() };
                layout.cloned()
            })
        };
        let layout = template
            .and_then(|mapping| mapping.template.as_ref().and_then(Template::layout).map(String::from).or_else(|| mapping.layout.clone()))
            .or_else(from_frame);
        let end_card = mappings
            .iter()
            .find_map(|mapping| mapping.end_card.as_ref());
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
                        text: self
                            .sub_line
                            .as_deref()
                            .unwrap_or_default()
                            .trim()
                            .to_string(),
                    },
                    other => other,
                }),
            frame: mappings.iter().find_map(|mapping| mapping.frame),
            size: mappings.iter().find_map(|mapping| mapping.size),
            bg: self.behind(kind)?,
            pad: mappings.iter().find_map(|mapping| mapping.pad),
            look: first(|mapping| mapping.look.as_ref()),
            opening: first(|mapping| mapping.opening.as_ref()).map(OpeningChoice::Named),
            ending: PresetEnding {
                fade_out: None,
                card: end_card.map(|card| Card {
                    seconds: card.seconds,
                    fade_in: card.fade_in,
                    text: None,
                    image: None,
                    colour: None,
                    needs_content: true,
                }),
                follow: mappings.iter().find_map(|mapping| mapping.follow.clone()),
                watermark: mappings.iter().any(|mapping| mapping.watermark),
            },
            effects: mappings
                .iter()
                .filter_map(|mapping| mapping.effect.clone())
                .collect(),
            music: mappings.iter().find_map(|mapping| mapping.music.clone()).map(|mut music| {
                // The volume is the most the bed may sit under the voice (the mood and language can put it lower); a rise ends where the choice says.
                music.level = music.level.min(self.music_volume);
                if let Some(rise) = &mut music.rise {
                    (rise.peak, rise.seconds) = (self.music_peak, self.music_rise);
                }
                music
            }),
            steady_music: mappings.iter().any(|mapping| mapping.steady_music),
            template: template.and_then(|mapping| mapping.template.as_ref()).map(|template| self.template(template)),
            emph: mappings.iter().find_map(|mapping| mapping.emph),
        };
        Ok(Built {
            layout,
            preset,
            handle: end_card.and(
                self.handle
                    .as_deref()
                    .map(|handle| handle.trim().to_string()),
            ),
            watermark: mappings
                .iter()
                .any(|mapping| mapping.watermark)
                .then(|| self.logo.as_deref().map(|logo| std::path::PathBuf::from(logo.trim())))
                .flatten(),
            clear_music: mappings.iter().any(|mapping| mapping.clear_music),
        })
    }
}
