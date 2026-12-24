//! The Style Studio list as data: `catalog.json`, read once and checked. One file that the engine and the desktop app both read (the app
//! gets it through the bridge), so that there is no second copy to keep in sync.
//!
//! The file is sections, each with groups, each with options. An option is `ready` when its `maps_to` says how it becomes an engine setting,
//! and `to_build` (with no `maps_to`) when the list only shows it: it is switched off in the window and a choice that names it is refused. The
//! ready-made styles are in the same file, as a choice for each group.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::clips::{
    CaptionAnim, CaptionPlace, Cutout, Cuts, Emph, FollowBadge, Framing, Group as Several,
    MarkPlace, Pad, Shape, Template, Title, TitlePlace,
};
use crate::recipes::{EffectTemplate, PresetMusic};

const BUILT_IN: &str = include_str!("catalog.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The engine draws it today.
    Ready,
    /// Shown in the list, switched off: a choice that names it is refused.
    ToBuild,
}

/// A kind of video the studio can be for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    /// The engine's content type: "podcast" or "gaming".
    pub id: String,
    pub label: String,
    /// Whether the studio may be used for it.
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    Black,
    Blur,
    /// One colour, the person's (`StyleChoice::bg_colour`).
    Colour,
    /// Two colours, the person's (`StyleChoice::bg_from` and `bg_to`).
    Gradient,
    /// A picture of the person's own (`StyleChoice::bg_image`).
    Image,
    /// A picture that ships with the app, by its name (`super::art`): the line drawing of a head, with a dark window in it for the picture.
    Head,
}

/// What is on the card a clip ends on: the person's handle (`StyleChoice::handle`) or their logo (`StyleChoice::logo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardShows {
    Handle,
    Logo,
}

/// How the card a clip ends on comes in: how long it is held and how it and the picture before it fade. What is on it is the ending's (`Mapping::card`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndCard {
    pub seconds: f64,
    pub fade_in: f64,
    /// The handle fades away again over this long at the end of the card (`EndCard::fade_out` of the recipe); it stays when not given.
    #[serde(default, skip_serializing_if = "crate::clips::is_zero")]
    pub fade_out: f64,
    /// The picture fades to black over this long before the card (`recipe.ending.fade_out`); it cuts to the card when not given.
    #[serde(default, skip_serializing_if = "crate::clips::is_zero")]
    pub picture_fade: f64,
    /// A look of its own for the handle (`clips::CardLook`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_look: Option<crate::clips::CardLook>,
}

/// How a ready option becomes an engine setting: the fields of a style preset (`recipes::Preset`) and the layout, which the studio puts
/// together from the options chosen. What an option does not say it leaves as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    /// A layout (`clipkit layouts`) for every part of the clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// The layout to use instead when the background is blurred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_with_blur: Option<String>,
    /// What is behind the picture. Black and blur pick between `layout` and `layout_with_blur`; a colour, a gradient and a picture are
    /// `recipe.bg`, with the colours or the file of the choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// How the people sit in the frame (`recipe.frame`), for a frame that shows several of them at once; `layout` is then what is used
    /// where there are not enough people on screen for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Framing>,
    /// How the shots with two, three and four people in them are shown (`recipe.several`): each is the choice of its own group of the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub two: Option<Several>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub three: Option<Several>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub four: Option<Several>,
    /// How tall the video is (`recipe.size`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Shape>,
    /// The padding round the picture (`recipe.pad`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<Pad>,
    /// What the option is on a podcast video, when that differs from the above (a frame that is a layout for gaming and another for podcasts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub podcast: Option<Box<Mapping>>,
    /// A caption style (`packages/captions/styles`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_style: Option<String>,
    /// How the words come (`recipe.captions.anim`); it sets the number of words itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_anim: Option<CaptionAnim>,
    /// Where the captions sit (`recipe.captions.place`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_place: Option<CaptionPlace>,
    /// No captions at all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub captions_off: bool,
    /// A card or sticker the title goes on, in place of the headline. It has no words here: they are the choice's own (`name`, `handle`,
    /// `pollQuestion`, `pollA`, `pollB`, `commentText`). It decides the frame: a card is the whole picture in its window (`Template::layout`), a
    /// sticker goes over the full-frame picture (`layout` of the same mapping); both win over the frame option's layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Template>,
    /// The title. A `sub` title has no text here: it is the choice's own `subLine`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
    /// A place of its own for the title (`recipe.title.place`); an option with none leaves the title where it always was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_place: Option<TitlePlace>,
    /// A colour look (`clips::LOOKS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    /// The name of an opening (`recipes/openings.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<String>,
    /// An effect put on the clip: its start is seconds into the clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<EffectTemplate>,
    /// The clip ends on a card with this on it; how the card comes in is the choice of another group (`end_card`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardShows>,
    /// How the card of the ending comes in: used only when the ending has a card (`card`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_card: Option<EndCard>,
    /// The music bed that goes with the style (see `recipes::PresetMusic`). Where a rise ends and how long it takes are the choice's own numbers
    /// (`musicPeak`, `musicRise`), and the level is at most the choice's `musicVolume`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<PresetMusic>,
    /// The bed stays under the voice for the whole clip: a clip's bed that rises is made steady.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steady_music: bool,
    /// What is done at the clip's big moments (`recipe.emph`): a zoom punch or a shake there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emph: Option<Emph>,
    /// What the picture does at its cuts (`recipe.cuts`): a light leak, a quick dissolve, a quick slide, a dip to black.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuts: Option<Cuts>,
    /// A "Follow for more" badge over the last seconds of the picture (`recipe.ending.follow`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowBadge>,
    /// The person's own mark on the picture for the whole clip (`recipe.ending.logo`): their logo (the choice's own `logo`) or their handle (`handle`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watermark: Option<CardShows>,
    /// Where the watermark is: used only when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watermark_place: Option<MarkPlace>,
    /// Takes the clip's music away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear_music: bool,
    /// The speaker cut out of the picture with a line round them (`recipe.cutout`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<Cutout>,
    /// The clip opens with its best moment, then starts from its beginning (`recipe.best_first`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_first: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opt {
    /// Stable: a choice and the user's saved style name options by it.
    pub id: String,
    pub label: String,
    /// Another name for it on a gaming video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaming_label: Option<String>,
    /// A few words for a tooltip: what the option shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<String>,
    /// The same for a gaming video, when the option is another thing there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaming_tip: Option<String>,
    pub status: Status,
    /// The kinds of video it applies to.
    pub applies: Vec<String>,
    /// How it becomes an engine setting: there when the option is ready, and only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maps_to: Option<Mapping>,
}

impl Opt {
    pub fn is_ready(&self) -> bool {
        self.status == Status::Ready
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// The name of the field of a style choice.
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The choice is a move that the screen can play on the preview.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub play: bool,
    /// The group matters only while another group has one of these options chosen (group id to option ids): where the title sits when there is a title,
    /// how the card comes in when the clip ends on a card. The screen shows it only then; its choice is kept either way.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub when: BTreeMap<String, Vec<String>>,
    pub options: Vec<Opt>,
}

impl Group {
    pub fn option(&self, id: &str) -> Option<&Opt> {
        self.options.iter().find(|option| option.id == id)
    }
}

/// A number a section takes besides its choices (the music's volume, peak and rise).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberSpec {
    pub id: String,
    pub label: String,
    pub unit: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// The options that use it.
    pub used_by: Vec<String>,
    /// Whether the screen has a slider for it. One that is not shown keeps the value the clip has (or the usual).
    #[serde(default = "yes")]
    pub shown: bool,
    /// What the two ends of its slider say ("Quieter", "Louder"): the screen shows no numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub id: String,
    pub number: String,
    pub title: String,
    pub sub: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaming_sub: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<NumberSpec>,
    /// Whether the screen offers it as a step. A section that is not offered (the cards, which are picked as templates; the moves) is still part of every
    /// choice: the ready-made looks set its groups, and a clip's own choice for them is kept when the rest is changed.
    #[serde(default = "yes")]
    pub offered: bool,
    pub groups: Vec<Group>,
}

/// A ready-made style: a choice for some groups, the rest as the kind of video's defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub description: String,
    pub tags: Vec<String>,
    /// Group id to option id.
    pub set: BTreeMap<String, String>,
    /// Ready when every option it uses is. Worked out when the list is read, not written in the file.
    #[serde(skip_deserializing, default = "ready")]
    pub status: Status,
}

fn ready() -> Status {
    Status::Ready
}

/// What the engine takes of the words a person types, so that the window need not copy it: the longest of each text (letters) and what a poll says
/// when nothing is typed. Not in the file: it is the engine's own, put in the list when the list is read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Limits {
    pub sub_line: usize,
    pub handle: usize,
    pub name: usize,
    pub question: usize,
    pub answer: usize,
    pub comment: usize,
    pub poll: PollWords,
}

/// A poll sticker's usual words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PollWords {
    pub question: &'static str,
    pub a: &'static str,
    pub b: &'static str,
}

impl Limits {
    fn of_the_engine() -> Self {
        use crate::clips::{
            ANSWER_LONGEST, COMMENT_LONGEST, HANDLE_LONGEST, NAME_LONGEST, QUESTION_LONGEST,
            SUB_LINE_LONGEST,
        };
        Self {
            sub_line: SUB_LINE_LONGEST,
            handle: HANDLE_LONGEST,
            name: NAME_LONGEST,
            question: QUESTION_LONGEST,
            answer: ANSWER_LONGEST,
            comment: COMMENT_LONGEST,
            poll: PollWords {
                question: super::choice::POLL_QUESTION,
                a: super::choice::POLL_A,
                b: super::choice::POLL_B,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub version: u32,
    #[serde(default, skip_serializing)]
    comment: Option<String>,
    pub kinds: Vec<Kind>,
    /// For each kind: the option of every group a new video gets when nothing else is chosen.
    pub defaults: BTreeMap<String, BTreeMap<String, String>>,
    pub sections: Vec<Section>,
    pub styles: Vec<Style>,
    /// What the engine takes of typed words. Worked out when the list is read, not written in the file.
    #[serde(skip_deserializing, default = "Limits::of_the_engine")]
    pub limits: Limits,
}

/// The list that comes with the engine.
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut catalog: Catalog =
            serde_json::from_str(BUILT_IN).expect("the built-in Style Studio list reads");
        if let Err(reason) = catalog.check() {
            panic!("the built-in Style Studio list is not right: {reason}");
        }
        catalog.work_out_styles();
        catalog
    })
}

impl Catalog {
    pub fn groups(&self) -> impl Iterator<Item = &Group> {
        self.sections
            .iter()
            .flat_map(|section| section.groups.iter())
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups().find(|group| group.id == id)
    }

    pub fn numbers(&self) -> impl Iterator<Item = &NumberSpec> {
        self.sections
            .iter()
            .flat_map(|section| section.numbers.iter())
    }

    pub fn kind(&self, id: &str) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.id == id)
    }

    /// The option `value` of group `group`.
    pub fn option(&self, group: &str, value: &str) -> Option<&Opt> {
        self.group(group)?.option(value)
    }

    /// A ready-made style by its id.
    pub fn style(&self, id: &str) -> Option<&Style> {
        self.styles.iter().find(|style| style.id == id)
    }

    /// The choice of every group a style gives: the kind's defaults with the style's own over them.
    pub fn style_values(&self, style: &Style) -> BTreeMap<String, String> {
        let mut values = self.defaults.get(&style.kind).cloned().unwrap_or_default();
        values.extend(style.set.clone());
        values
    }

    fn work_out_styles(&mut self) {
        let status: Vec<Status> = self
            .styles
            .iter()
            .map(|style| {
                let all_ready = self
                    .style_values(style)
                    .iter()
                    .all(|(group, value)| self.option(group, value).is_some_and(Opt::is_ready));
                if all_ready {
                    Status::Ready
                } else {
                    Status::ToBuild
                }
            })
            .collect();
        for (style, status) in self.styles.iter_mut().zip(status) {
            style.status = status;
        }
    }

    /// What is wrong with the list as written, in words for whoever edits the file.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = Vec::new();
        for kind in &self.kinds {
            if seen.contains(&kind.id) {
                return Err(format!("the kind {} is there twice", kind.id));
            }
            seen.push(kind.id.clone());
        }
        let mut groups: Vec<&str> = Vec::new();
        for group in self.groups() {
            if groups.contains(&group.id.as_str()) {
                return Err(format!("the group {} is there twice", group.id));
            }
            groups.push(&group.id);
            let mut options: Vec<&str> = Vec::new();
            for option in &group.options {
                let name = format!("{}:{}", group.id, option.id);
                if options.contains(&option.id.as_str()) {
                    return Err(format!("{name} is there twice"));
                }
                options.push(&option.id);
                match (option.status, &option.maps_to) {
                    (Status::Ready, None) => {
                        return Err(format!(
                            "{name} is ready but says nothing of how it maps (maps_to)"
                        ))
                    }
                    (Status::ToBuild, Some(_)) => {
                        return Err(format!("{name} is not built yet, so it has no maps_to"))
                    }
                    _ => {}
                }
                if let Some(unknown) = option.applies.iter().find(|kind| self.kind(kind).is_none())
                {
                    return Err(format!("{name} applies to {unknown}, which is not a kind"));
                }
                if let Some(mapping) = &option.maps_to {
                    mapping
                        .check()
                        .map_err(|reason| format!("{name}: {reason}"))?;
                }
            }
        }
        for group in self.groups() {
            for (other, options) in &group.when {
                if let Some(missing) = options
                    .iter()
                    .find(|option| self.option(other, option).is_none())
                {
                    return Err(format!(
                        "the group {} is for {other}:{missing}, which is not an option",
                        group.id
                    ));
                }
            }
        }
        for (kind, defaults) in &self.defaults {
            if self.kind(kind).is_none() {
                return Err(format!("defaults for {kind}, which is not a kind"));
            }
            if let Some(missing) = groups.iter().find(|group| !defaults.contains_key(**group)) {
                return Err(format!("the {kind} defaults have no choice for {missing}"));
            }
            for (group, value) in defaults {
                let option = self.option(group, value).ok_or_else(|| {
                    format!("the {kind} default {group}:{value} is not an option")
                })?;
                if !option.applies.contains(kind) {
                    return Err(format!(
                        "the {kind} default {group}:{value} does not apply to {kind}"
                    ));
                }
            }
        }
        for kind in &self.kinds {
            if !self.defaults.contains_key(&kind.id) {
                return Err(format!("there are no defaults for {}", kind.id));
            }
        }
        for style in &self.styles {
            if self.kind(&style.kind).is_none() {
                return Err(format!(
                    "the style {} is for {}, which is not a kind",
                    style.id, style.kind
                ));
            }
            for (group, value) in &style.set {
                if self.option(group, value).is_none() {
                    return Err(format!(
                        "the style {} sets {group}:{value}, which is not an option",
                        style.id
                    ));
                }
            }
        }
        for number in self.numbers() {
            if !(number.min <= number.default && number.default <= number.max) {
                return Err(format!(
                    "the number {} has a default outside its range",
                    number.id
                ));
            }
        }
        Ok(())
    }
}

impl Mapping {
    /// Whether what it names exists in the engine: a layout, caption style, look, opening and effect.
    fn check(&self) -> Result<(), String> {
        for layout in [&self.layout, &self.layout_with_blur].into_iter().flatten() {
            if crate::layouts::slot::find(layout).is_none() {
                return Err(format!("\"{layout}\" is not a layout"));
            }
        }
        if let Some(look) = self
            .look
            .as_deref()
            .filter(|look| !crate::clips::LOOKS.contains(look))
        {
            return Err(format!("\"{look}\" is not a look"));
        }
        if let Some(name) = &self.opening {
            if !crate::recipes::built_in_openings().contains_key(name) {
                return Err(format!("\"{name}\" is not an opening"));
            }
        }
        if let Some(effect) = &self.effect {
            crate::clips::EffectKind::parse(&effect.kind)
                .map_err(|error| crate::problem::Problem::of(&error).message)?;
        }
        if let Some(layout) = self
            .template
            .as_ref()
            .and_then(Template::layout)
            .filter(|name| crate::layouts::slot::find(name).is_none())
        {
            return Err(format!("\"{layout}\" is not a layout"));
        }
        if self.watermark_place.is_some() && self.watermark.is_some() {
            return Err(
                "it says both what the watermark is and where: those are two groups".into(),
            );
        }
        if self.clear_music && self.music.is_some() {
            return Err("it both sets and takes away the music".into());
        }
        // What the option is on a podcast video names things that exist too.
        self.podcast.as_ref().map_or(Ok(()), |own| own.check())
    }
}
