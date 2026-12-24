//! Style presets ("recipes"): one choice that sets a clip's layout, caption mode and place, title bar, colour look, opening, end card and
//! effects, so that a clip comes out looking like the reels the study found work (`research/`): Podcast Punch, Title-Bar Podcast and
//! Dark One-Word Selfie.
//!
//! A preset is a data file (`presets/*.json`, built in; a person's own in `style-presets/` of the Clipkit home folder, which add presets or
//! replace those of the same name), so that the numbers can be changed without touching code. Applying one to a clip is one edit of the
//! clip file with a step, so it can be undone with the rest of the edits (`clipkit effects <video> <clip> undo`): the layout it plans, the
//! caption style, the recipe the render and the captions read (`clips::Recipe`) and the effects it puts on, which are the rules' own (`auto`).
//! A clip with no recipe is exactly as it was.
//!
//! Music: a preset's `music` slot names a level against the voice (and a family or one track, `PresetMusic`). Applying the preset puts a song of
//! the person's music folder under a clip that has no music of its own (a person's choice is left as it is), no louder than the level; with
//! no music folder the clip gets none. The slot is also kept on the recipe.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::captions;
use crate::clips::{
    self, Background, CaptionAnim, CaptionMode, CaptionPlace, CaptionPlan, ClipFile, Cuts, Effect,
    EffectKind, EffectSource, Emph, EndCard, Ending, FollowBadge, Framing, Opening, Pad, Position,
    Recipe, Rise, Several, Shape, Side, Template, Title, Watermark,
};
use crate::intake::Manifest;
use crate::layouts::{self, plan::Plan, slot};
use crate::picks::LengthKind;
use crate::problem::{Code, Problem};

/// Which style preset the clips of a new run get: one for all of them, or `Mix`, which gives each the style that goes with its length.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EditStyle {
    /// Short clips are Podcast Punch, long ones Title-Bar Podcast.
    #[default]
    Mix,
    Punch,
    TitleBar,
    DarkOneWord,
    /// A gaming clip: the camera on top, the game below, the title on the seam (the default for a gaming video).
    Gaming,
    /// A gaming clip with the game on top and the camera under it.
    GamingGameTop,
    /// A gaming clip with the game full frame and the camera as a small window.
    GamingInset,
}

impl EditStyle {
    pub const NAMES: [&'static str; 7] = [
        "mix",
        "punch",
        "title_bar",
        "dark_one_word",
        "gaming",
        "gaming_game_top",
        "gaming_inset",
    ];

    /// A style as a person writes it: one of [`Self::NAMES`].
    pub fn parse(text: &str) -> Result<Self> {
        match text.trim().to_lowercase().replace('-', "_").as_str() {
            "mix" => Ok(Self::Mix),
            "punch" => Ok(Self::Punch),
            "title_bar" => Ok(Self::TitleBar),
            "dark_one_word" => Ok(Self::DarkOneWord),
            "gaming" => Ok(Self::Gaming),
            "gaming_game_top" => Ok(Self::GamingGameTop),
            "gaming_inset" => Ok(Self::GamingInset),
            _ => Err(Problem::new(
                Code::BadInput,
                format!("There is no edit style called \"{}\".", text.trim()),
            )
            .fix(format!("Use one of: {}.", Self::NAMES.join(", ")))
            .into()),
        }
    }

    /// The preset for a clip picked as `kind`; none when a clip of no kind is left as it is.
    pub fn preset_for(self, kind: Option<LengthKind>) -> Option<&'static str> {
        match (self, kind) {
            (Self::Punch, _) | (Self::Mix, Some(LengthKind::Short)) => Some("podcast_punch"),
            (Self::TitleBar, _) | (Self::Mix, Some(LengthKind::Long)) => Some("title_bar_podcast"),
            (Self::DarkOneWord, _) => Some("dark_one_word"),
            (Self::Gaming, _) => Some("gaming_seam"),
            (Self::GamingGameTop, _) => Some("gaming_game_top"),
            (Self::GamingInset, _) => Some("gaming_inset"),
            (Self::Mix, None) => None,
        }
    }
}

/// The folder of the Clipkit home folder with a person's own presets, one JSON file each (and `openings.json` for their own openings).
pub const PRESETS_FOLDER: &str = "style-presets";
const BUILT_IN: [&str; 7] = [
    include_str!("presets/podcast_punch.json"),
    include_str!("presets/title_bar_podcast.json"),
    include_str!("presets/dark_one_word.json"),
    include_str!("presets/gaming_seam.json"),
    include_str!("presets/gaming_game_top.json"),
    include_str!("presets/gaming_inset.json"),
    include_str!("presets/gaming_nocam.json"),
];
const OPENINGS: &str = include_str!("openings.json");
/// A person's own openings, in the presets folder.
const OPENINGS_FILE: &str = "openings.json";

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// How the preset says the captions go: the caption style and the clip's own plan for them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Captions {
    /// A caption style (`packages/captions/styles`, or the person's own); the clip's own when not given.
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub mode: Option<CaptionMode>,
    #[serde(default)]
    pub words: Option<u32>,
    #[serde(default)]
    pub anim: Option<CaptionAnim>,
    #[serde(default)]
    pub place: Option<CaptionPlace>,
    #[serde(default)]
    pub position: Option<Position>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub offset: f64,
    /// No captions at all.
    #[serde(default)]
    pub off: bool,
}

/// An opening by the name of one in `openings.json` (`"novxy"`), or written out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OpeningChoice {
    Named(String),
    Written(Opening),
}

fn needs_content() -> bool {
    true
}

fn fade_in() -> f64 {
    0.333
}

/// The end card of a preset. A card with nothing on it (no handle or logo) is left off, unless `needs_content` is false: that is a hard cut
/// to black.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub seconds: f64,
    #[serde(default = "fade_in")]
    pub fade_in: f64,
    /// The content fades away again over this long at the end of the card; 0 when not given.
    #[serde(default)]
    pub fade_out: f64,
    /// A look of its own for the text (`clips::CardLook`).
    #[serde(default)]
    pub look: Option<clips::CardLook>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default = "needs_content")]
    pub needs_content: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetEnding {
    #[serde(default)]
    pub fade_out: Option<f64>,
    /// The sound alone fades out over this long at the end (`Ending::audio_fade`).
    #[serde(default)]
    pub audio_fade: Option<f64>,
    #[serde(default)]
    pub card: Option<Card>,
    /// A "Follow for more" badge over the last seconds of the picture.
    #[serde(default)]
    pub follow: Option<FollowBadge>,
    /// The person's own logo as a watermark for the whole clip: the logo itself is the person's (`Customise::watermark`).
    #[serde(default)]
    pub watermark: bool,
    /// The person's handle as a watermark, in place of a logo: the handle itself is the person's (`Customise::mark_text`).
    #[serde(default)]
    pub watermark_text: bool,
    /// Where the watermark is: the top right corner when not given.
    #[serde(default)]
    pub watermark_place: Option<clips::MarkPlace>,
}

/// An effect a preset puts on the clip. Times are seconds into the clip; with none the effect has its usual length (or, for a progress bar,
/// covers the clip).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectTemplate {
    pub kind: String,
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    #[serde(default)]
    pub strength: Option<f64>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    pub label: String,
    pub description: String,
    /// A layout (`clipkit layouts`) for every part of the clip; the clip's own when not given.
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub captions: Captions,
    /// What the title is: the caption style's own when not given.
    #[serde(default)]
    pub title: Option<Title>,
    /// How the people sit in the frame (`recipe.frame`): the layout above, or what is planned for the clips otherwise, where there are not
    /// enough people on screen for the frame.
    #[serde(default)]
    pub frame: Option<Framing>,
    /// How the shots with several people in them are shown (`recipe.several`).
    #[serde(default)]
    pub several: Several,
    /// How tall the video is (`recipe.size`), what is behind the picture (`recipe.bg`) and the padding round it (`recipe.pad`).
    #[serde(default)]
    pub size: Option<Shape>,
    #[serde(default)]
    pub bg: Option<Background>,
    #[serde(default)]
    pub pad: Option<Pad>,
    /// A colour look for the whole clip (`clips::LOOKS`).
    #[serde(default)]
    pub look: Option<String>,
    #[serde(default)]
    pub opening: Option<OpeningChoice>,
    #[serde(default)]
    pub ending: PresetEnding,
    #[serde(default)]
    pub effects: Vec<EffectTemplate>,
    /// The music bed that goes with the style; none when not given.
    #[serde(default)]
    pub music: Option<PresetMusic>,
    /// The clip keeps the video's own sound alone (a gaming clip): the sounds the rules put on it are taken off, and none are planned for it.
    #[serde(default)]
    pub quiet: bool,
    /// The bed stays under the voice for the whole clip: a bed the clip has that rises is made steady. (A style that says nothing leaves a clip's bed as it is.)
    #[serde(default)]
    pub steady_music: bool,
    /// What is done at the clip's big moments (a zoom punch or a shake); none when not given (what the clip has is left alone).
    #[serde(default)]
    pub emph: Option<Emph>,
    /// What the picture does at its cuts (a light leak); hard cuts when not given.
    #[serde(default)]
    pub cuts: Option<Cuts>,
    /// A card or sticker the title goes on, in place of the headline.
    #[serde(default)]
    pub template: Option<Template>,
    /// The speaker cut out of the picture with a line round them (`recipe.cutout`).
    #[serde(default)]
    pub cutout: Option<clips::Cutout>,
    /// The clip opens with its best moment, then starts from its beginning (`recipe.best_first`). A preset that does not say so has it off.
    #[serde(default)]
    pub best_first: bool,
}

/// The bed a preset suggests: a level against the voice, and either a track named or a family (`slowed-phonk`, `hip-hop`, `pop-dance`,
/// `piano-strings`, `cinematic`) the style goes with, kept on the recipe. The song is chosen from the person's music folder by the clip's
/// mood, started where its drop meets the clip's peak, and the bed is never louder than the style or the mood allows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetMusic {
    #[serde(default)]
    pub track: Option<String>,
    #[serde(default)]
    pub family: Option<String>,
    /// dB against the voice while it speaks.
    pub level: f64,
    /// The bed rises over the last seconds of the clip, so that the clip ends on the music (see `clips::Rise`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rise: Option<Rise>,
}

impl PresetMusic {
    /// The bed for `clip`: the named track; else a song of the music folder for the clip's mood (the usual mood when picking found none), other
    /// than those in `used` (what the run has put on other clips) while another fits. `None` when there is no song to choose from.
    pub fn bed(
        &self,
        home: &Path,
        library: &crate::music::Library,
        clip: &ClipFile,
        used: &[String],
    ) -> Option<clips::Music> {
        if let Some(track) = &self.track {
            let mut music = clips::Music::new(track.clone());
            music.level = self.level;
            music.rise = self.rise;
            return Some(music);
        }
        let mood = crate::music::select::mood_of(clip);
        crate::music::select::bed_for(home, library, clip, mood, used).map(|mut music| {
            music.level = music.level.min(self.level);
            music.rise = self.rise;
            music
        })
    }
}

/// What a person gives for the one clip: their own handle or logo, a title of their own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Customise {
    /// The text of the end card.
    pub handle: Option<String>,
    /// The full path of a picture for the end card.
    pub logo: Option<PathBuf>,
    /// The text of the title bar, when the clip's hook is not it.
    pub title: Option<String>,
    /// The emoji (a sticker's name) at the end of the title bar.
    pub emoji: Option<String>,
    /// The clip has no title that can be drawn (a gaming clip's is in letters the title box has no font for): a title bar is left off.
    pub untitled: bool,
    /// The full path of the person's logo, for a style with a logo watermark.
    pub watermark: Option<PathBuf>,
    /// The person's handle, for a style with a handle watermark.
    pub mark_text: Option<String>,
    /// The clip lands softly: its last half second of picture and sound fades out ([`SOFT_LANDING`]). Only for a gaming style, whose usual end is the
    /// sound fading for a fifth of a second and the picture stopping dead.
    pub soft_landing: bool,
}

/// How long the last of a clip fades out, picture and sound, when it lands softly (`clipkit style ... apply --soft-landing`), in seconds.
pub const SOFT_LANDING: f64 = 0.5;

fn unreadable(file: &Path, reason: String) -> anyhow::Error {
    Problem::new(
        Code::BadInput,
        format!("The style preset {} could not be read.", file.display()),
    )
    .fix("Fix the file, or delete it to use the built-in presets.")
    .detail(reason)
    .into()
}

/// The openings that come with the engine.
pub fn built_in_openings() -> BTreeMap<String, Opening> {
    serde_json::from_str(OPENINGS).expect("the built-in openings read")
}

/// The names of the openings and what they are: the built-in ones, and a person's own in `openings.json` of the presets folder.
pub fn openings(home: &Path) -> Result<BTreeMap<String, Opening>> {
    let mut all = built_in_openings();
    let file = home.join(PRESETS_FOLDER).join(OPENINGS_FILE);
    if file.is_file() {
        let text =
            std::fs::read_to_string(&file).map_err(|error| unreadable(&file, error.to_string()))?;
        let own: BTreeMap<String, Opening> =
            serde_json::from_str(&text).map_err(|error| unreadable(&file, error.to_string()))?;
        all.extend(own);
    }
    Ok(all)
}

/// The presets there are: the built-in ones in their order, then a person's own (one that has a built-in one's name replaces it).
pub fn presets(home: &Path) -> Result<Vec<Preset>> {
    let mut all: Vec<Preset> = BUILT_IN
        .iter()
        .map(|text| serde_json::from_str(text).expect("the built-in presets read"))
        .collect();
    let folder = home.join(PRESETS_FOLDER);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
                && path.file_name().is_some_and(|name| name != OPENINGS_FILE)
        })
        .collect();
    files.sort();
    for file in files {
        let text =
            std::fs::read_to_string(&file).map_err(|error| unreadable(&file, error.to_string()))?;
        let own: Preset =
            serde_json::from_str(&text).map_err(|error| unreadable(&file, error.to_string()))?;
        match all.iter_mut().find(|known| known.name == own.name) {
            Some(known) => *known = own,
            None => all.push(own),
        }
    }
    Ok(all)
}

/// The preset called `name`.
pub fn preset(home: &Path, name: &str) -> Result<Preset> {
    let all = presets(home)?;
    let names: Vec<&str> = all.iter().map(|preset| preset.name.as_str()).collect();
    all.iter()
        .find(|preset| preset.name == name)
        .cloned()
        .ok_or_else(|| {
            Problem::new(Code::BadInput, format!("\"{name}\" is not a style preset."))
                .fix(format!("Use one of: {}.", names.join(", ")))
                .into()
        })
}

impl Preset {
    /// What is wrong with the preset: a layout, look, opening or effect that does not exist, a setting that cannot be drawn.
    pub fn check(&self, openings: &BTreeMap<String, Opening>) -> Result<()> {
        let wrong = |what: String| {
            bad(format!(
                "The style preset {} is not right: {what}.",
                self.name
            ))
        };
        if let Some(layout) = self
            .layout
            .as_deref()
            .filter(|name| slot::find(name).is_none())
        {
            return Err(wrong(format!("\"{layout}\" is not a layout")));
        }
        if let Some(look) = self
            .look
            .as_deref()
            .filter(|name| !clips::LOOKS.contains(name))
        {
            return Err(wrong(format!(
                "\"{look}\" is not a look (the looks are {})",
                clips::LOOKS.join(", ")
            )));
        }
        if let Some(OpeningChoice::Named(name)) = &self.opening {
            if !openings.contains_key(name) {
                return Err(wrong(format!(
                    "\"{name}\" is not an opening (the openings are {})",
                    openings.keys().cloned().collect::<Vec<_>>().join(", ")
                )));
            }
        }
        for effect in &self.effects {
            EffectKind::parse(&effect.kind).map_err(|error| wrong(Problem::of(&error).message))?;
        }
        if let Some(fault) = self.template.as_ref().and_then(Template::fault) {
            return Err(wrong(fault));
        }
        if let Some(music) = &self.music {
            if music.track.is_none() == music.family.is_none() {
                return Err(wrong(
                    "the music names a track or a family, not both and not neither".into(),
                ));
            }
            if !(-40.0..=6.0).contains(&music.level) {
                return Err(wrong("the music level must be from -40 to 6 dB".into()));
            }
            if music.rise.is_some() && self.steady_music {
                return Err(wrong("the music rises or stays steady, not both".into()));
            }
            if let Some(reason) = music.rise.and_then(|rise| rise.fault(music.level)) {
                return Err(wrong(reason));
            }
        }
        Ok(())
    }
}

/// The recipe the preset makes for a clip, with what the person gave. The clip file checks it when it is written.
pub fn recipe_of(
    preset: &Preset,
    openings: &BTreeMap<String, Opening>,
    custom: &Customise,
) -> Result<Recipe> {
    preset.check(openings)?;
    let opening = match &preset.opening {
        None => None,
        Some(OpeningChoice::Named(name)) => openings.get(name).cloned(),
        Some(OpeningChoice::Written(opening)) => Some(opening.clone()),
    };
    let mut title = preset.title.clone();
    if custom.untitled && matches!(title, Some(Title::Bar { .. })) {
        title = Some(Title::Off);
    } else if custom.title.is_some() || custom.emoji.is_some() {
        match &mut title {
            Some(Title::Bar { text, emoji, .. }) => {
                if let Some(own) = &custom.title {
                    *text = Some(own.clone());
                }
                if let Some(own) = &custom.emoji {
                    *emoji = Some(own.clone());
                }
            }
            _ => {
                return Err(bad(format!(
                    "The style {} has no title bar, so there is no title or emoji to change.",
                    preset.name
                )))
            }
        }
    }
    let given = custom.handle.is_some() || custom.logo.is_some();
    let card = match &preset.ending.card {
        None if given => {
            return Err(bad(format!(
                "The style {} has no end card, so there is nowhere to put a handle or a logo.",
                preset.name
            )))
        }
        None => None,
        Some(card) => {
            let made = EndCard {
                seconds: card.seconds,
                text: custom.handle.clone().or_else(|| card.text.clone()),
                image: custom
                    .logo
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .or_else(|| card.image.clone()),
                colour: card.colour.clone(),
                fade_in: card.fade_in,
                fade_out: card.fade_out,
                look: card.look,
            };
            // A card with nothing on it is a long black tail: only a preset that wants a hard cut to black has one.
            (made.has_content() || !card.needs_content).then_some(made)
        }
    };
    if custom.soft_landing && !preset.name.starts_with("gaming") {
        return Err(bad(format!(
            "The style {} is not a gaming style, so it has no soft landing to turn on.",
            preset.name
        )));
    }
    let soft = custom.soft_landing.then_some(SOFT_LANDING);
    let place = preset
        .ending
        .watermark_place
        .filter(|place| *place != clips::MarkPlace::default());
    let logo =
        match (preset.ending.watermark, &custom.watermark) {
            (true, Some(path)) => Some(Watermark {
                image: Some(path.display().to_string()),
                text: None,
                place,
            }),
            (true, None) => {
                return Err(bad(format!(
                    "The style {} has a logo watermark, so it needs your logo.",
                    preset.name
                )))
            }
            (false, Some(_)) => {
                return Err(bad(format!(
                    "The style {} has no logo watermark, so there is nowhere to put a logo.",
                    preset.name
                )))
            }
            (false, None) => match (preset.ending.watermark_text, &custom.mark_text) {
                (true, Some(text)) => Some(Watermark {
                    image: None,
                    text: Some(text.clone()),
                    place,
                }),
                (true, None) => {
                    return Err(bad(format!(
                        "The style {} has a handle watermark, so it needs your handle.",
                        preset.name
                    )))
                }
                (false, Some(_)) => return Err(bad(format!(
                    "The style {} has no handle watermark, so there is nowhere to put a handle.",
                    preset.name
                ))),
                (false, None) => None,
            },
        };
    Ok(Recipe {
        name: preset.name.clone(),
        captions: CaptionPlan {
            mode: preset.captions.mode,
            words: preset.captions.words,
            anim: preset.captions.anim,
            place: preset.captions.place,
            position: preset.captions.position,
            side: preset.captions.side,
            offset: preset.captions.offset,
            off: preset.captions.off,
        },
        title,
        opening,
        ending: Ending {
            fade_out: soft.or(preset.ending.fade_out),
            card,
            audio_fade: soft.or(preset.ending.audio_fade),
            follow: preset.ending.follow.clone(),
            logo,
        },
        frame: preset.frame,
        several: preset.several,
        size: preset.size,
        bg: preset.bg.clone(),
        pad: preset.pad,
        music: preset
            .music
            .as_ref()
            .map(serde_json::to_value)
            .transpose()?,
        emph: preset.emph,
        cuts: preset.cuts,
        cutout: preset.cutout.clone(),
        template: preset.template.clone(),
        best_first: preset.best_first,
    })
}

/// The effects the preset puts on the clip, as the rules' own (`auto`): its look over the whole clip and its templates.
fn effects_of(clip: &ClipFile, preset: &Preset) -> Result<Vec<Effect>> {
    let mut made = Vec::new();
    if let Some(look) = &preset.look {
        let (start, end) = (clip.kept[0].start, clip.kept[clip.kept.len() - 1].end);
        made.push(Effect::new(EffectKind::Look, start, end).with("name", json!(look)));
    }
    for template in &preset.effects {
        let kind = EffectKind::parse(&template.kind)?;
        let from = template.from.unwrap_or(0.0);
        let to = template
            .to
            .or_else(|| kind.usual_seconds().map(|seconds| from + seconds))
            .unwrap_or_else(|| clip.seconds());
        let (start, end) = crate::effects::to_source(clip, from, to.min(clip.seconds()));
        let mut effect = Effect::new(kind, start, end);
        if let Some(strength) = template.strength {
            effect.strength = strength;
        }
        effect.params.extend(template.params.clone());
        made.push(effect);
    }
    made.extend(emphasis_effects(clip, preset.emph));
    for effect in &mut made {
        effect.source = EffectSource::Auto;
    }
    Ok(made)
}

/// The most big moments a clip gets an emphasis on, and the least time between two of them (seconds): a clip that jerks all the time looks cheap.
const EMPH_MOST: usize = 3;
const EMPH_APART: f64 = 3.0;

/// Where a clip's big moments are, as seconds of the source video: its punchlines (where the laugh or the payoff lands), and when picking found
/// none its strongest line (where the music's drop goes too). Only moments that are kept, at least [`EMPH_APART`] apart, the first [`EMPH_MOST`].
fn big_moments(clip: &ClipFile) -> Vec<f64> {
    let kept = |at: f64| {
        clip.kept
            .iter()
            .any(|span| span.start <= at && at < span.end)
    };
    let mut found: Vec<f64> = clip
        .scorecard
        .iter()
        .flat_map(|card| card.punchlines.iter().map(|punchline| punchline.start))
        .filter(|at| kept(*at))
        .collect();
    if found.is_empty() {
        let at = crate::clips::Timeline::new(clip)
            .source_time(crate::music::select::peak_of(clip) * clip.seconds());
        found.push(at);
    }
    found.sort_by(f64::total_cmp);
    let mut apart: Vec<f64> = Vec::new();
    for at in found {
        if apart.last().is_none_or(|last| at - last >= EMPH_APART) && apart.len() < EMPH_MOST {
            apart.push(at);
        }
    }
    apart
}

/// The colours a big moment's line is written in, by turns: a warm yellow and a red.
const LINE_COLOURS: [&str; 2] = ["#ffd21f", "#ff2a2a"];
/// How wide an emoji that pops up at a big moment is, as a share of the frame's width.
const EMOJI_POP: f64 = 0.2;
/// How wide the skull after the last line is, as a share of the frame's width: small, as the reel has it.
const LINE_SKULL: f64 = 0.15;
/// How long the line of a big moment that picking marked no words for is (seconds).
const LINE_SECONDS: f64 = 1.5;

/// The lines of the clip's big moments: an emphasis effect over the words of each (the punchline that starts there, as far as it is kept), which says `line` and
/// its colour; with `skull`, a skull that pops up when the last of them has been said.
fn line_effects(clip: &ClipFile, skull: bool) -> Vec<Effect> {
    let timeline = crate::clips::Timeline::new(clip);
    let mut made = Vec::new();
    let mut last = None;
    for (index, at) in big_moments(clip).into_iter().enumerate() {
        let Some(from) = timeline.clip_time(at) else {
            continue;
        };
        let said = clip
            .scorecard
            .iter()
            .flat_map(|card| card.punchlines.iter())
            .find(|punchline| punchline.start == at)
            .and_then(|punchline| timeline.clip_time(punchline.end - 1e-3));
        let to = said
            .filter(|to| *to > from)
            .unwrap_or(from + LINE_SECONDS)
            .min(clip.seconds());
        let (start, end) = crate::effects::to_source(clip, from, to);
        if end > start {
            made.push(
                Effect::new(EffectKind::Emphasis, start, end)
                    .with("colour", json!(LINE_COLOURS[index % LINE_COLOURS.len()]))
                    .with("scale", json!(1.0))
                    .with("line", json!(true)),
            );
            last = Some(to);
        }
    }
    if let (true, Some(from)) = (skull, last) {
        let to = (from + EffectKind::Sticker.usual_seconds().unwrap_or(1.4)).min(clip.seconds());
        let (start, end) = crate::effects::to_source(clip, from, to);
        if end > start {
            made.push(
                Effect::new(EffectKind::Sticker, start, end)
                    .with("emoji", json!("skull"))
                    .with("on", json!("chest"))
                    .with("size", json!(LINE_SKULL))
                    .with("glow", json!("#ffffff")),
            );
        }
    }
    made
}

/// The effects for what a style does at the clip's big moments: a zoom, a shake or an emoji that pops up at each, or the moment's words as a glowing line; none for `None` or no choice.
fn emphasis_effects(clip: &ClipFile, emph: Option<Emph>) -> Vec<Effect> {
    let (kind, emoji) = match emph {
        Some(Emph::Line) => return line_effects(clip, false),
        Some(Emph::LineSkull) => return line_effects(clip, true),
        Some(Emph::Zoom) => (EffectKind::Zoom, None),
        Some(Emph::Shake) => (EffectKind::Shake, None),
        Some(Emph::Laugh) => (EffectKind::Sticker, Some(("laughing", "#ffc83d"))),
        Some(Emph::Skull) => (EffectKind::Sticker, Some(("skull", "#ffffff"))),
        Some(Emph::None) | None => return Vec::new(),
    };
    let timeline = crate::clips::Timeline::new(clip);
    big_moments(clip)
        .into_iter()
        .filter_map(|at| {
            let from = timeline.clip_time(at)?;
            let to = (from + kind.usual_seconds().unwrap_or(1.0)).min(clip.seconds());
            let (start, end) = crate::effects::to_source(clip, from, to);
            (end > start).then(|| match emoji {
                // On the chest of whoever is in the picture, a fifth of the frame wide, with a soft glow of its own colour.
                Some((name, glow)) => Effect::new(kind, start, end)
                    .with("emoji", json!(name))
                    .with("on", json!("chest"))
                    .with("size", json!(EMOJI_POP))
                    .with("glow", json!(glow)),
                None => Effect::new(kind, start, end),
            })
        })
        .collect()
}

/// The effects of the clip once the preset is on it: what the rules put there before is replaced, a person's own stay (a look of a person's
/// is replaced when the preset has one, since a clip has one look).
///
/// `kept`: the kinds of effect the rules put there that stay as they are (a style that leaves the clip's own opening or big moments alone).
fn effects_with(clip: &ClipFile, made: Vec<Effect>, kept: &[EffectKind]) -> Vec<Effect> {
    let has_look = made.iter().any(|effect| effect.kind == EffectKind::Look);
    let mut all: Vec<Effect> = clip
        .effects
        .iter()
        .filter(|effect| {
            (effect.source != EffectSource::Auto || kept.contains(&effect.kind))
                && !(has_look && effect.kind == EffectKind::Look)
        })
        .cloned()
        .collect();
    all.extend(made);
    all
}

/// Puts the preset on the clip as one edit: its recipe, caption style, the layout `plan` made (when it has one) and the effects. Says
/// whether the clip changed (a preset that is on the clip already as it is leaves it alone, with no step).
pub fn apply(
    clip: &mut ClipFile,
    preset: &Preset,
    recipe: Recipe,
    plan: Option<Plan>,
    used: &[String],
) -> Result<bool> {
    apply_recorded(clip, preset, recipe, plan, used, None, &[])
}

/// As [`apply`], recording `choice` (the Style Studio choice the preset was built from) on the clip in the same edit. `kept`: the kinds of effect the
/// rules put on the clip before that stay (see `effects_with`).
pub fn apply_recorded(
    clip: &mut ClipFile,
    preset: &Preset,
    recipe: Recipe,
    plan: Option<Plan>,
    used: &[String],
    choice: Option<Value>,
    kept: &[EffectKind],
) -> Result<bool> {
    let mut places: Vec<(String, Option<Value>)> =
        vec![("/recipe".into(), Some(serde_json::to_value(&recipe)?))];
    if choice.is_some() {
        places.push((clips::STUDIO_CHOICE.to_string(), choice));
    }
    if let Some(style) = &preset.captions.style {
        places.push(("/captions/style".into(), Some(json!(style))));
    }
    if let Some(plan) = plan {
        // What the plan says about a layout replaces what the clip had for it; layouts it did not plan keep their settings.
        let mut settings = clip.layout_settings.clone();
        settings.extend(plan.layout_settings);
        places.push(("/parts".into(), Some(serde_json::to_value(&plan.parts)?)));
        places.push(("/zooms".into(), Some(serde_json::to_value(&plan.zooms)?)));
        places.push((
            "/layout_settings".into(),
            Some(serde_json::to_value(&settings)?),
        ));
        places.push((
            "/planned_for".into(),
            Some(serde_json::to_value(plan.planned_for)?),
        ));
    }
    // A style that keeps the video's own sound alone takes off the sounds the rules put on the clip (a person's own stay), and none are planned again.
    if preset.quiet
        && (clip.sounds.auto
            || clip
                .sounds
                .cues
                .iter()
                .any(|cue| cue.by != clips::CueSource::Manual))
    {
        let own: Vec<&clips::SoundCue> = clip
            .sounds
            .cues
            .iter()
            .filter(|cue| cue.by == clips::CueSource::Manual)
            .collect();
        places.push(("/sounds/cues".into(), Some(serde_json::to_value(&own)?)));
        places.push(("/sounds/auto".into(), Some(json!(false))));
    }
    places.push(clip.effects_place(effects_with(clip, effects_of(clip, preset)?, kept))?);
    // A style that opens with the best moment needs one: a clip made before the moment was chosen gets it here by the rules, in the same edit, so that
    // undoing the style takes it back too. A moment the clip has is kept, whoever chose it.
    if recipe.best_first {
        let mut moment = None;
        if clip.best_moment.is_none() {
            moment = clips::choose_best_moment(clip, None, None);
            if let Some(moment) = moment {
                places.push(("/best_moment".into(), Some(serde_json::to_value(moment)?)));
            }
        }
        // The hook counts in the video's length: a clip that would run past a minute with it has its beginning trimmed to make room, in the same edit.
        places.extend(clip.hook_room_places(moment));
    }
    // The bed that goes with the style, unless the clip has music of its own.
    if let (Some(choice), None) = (&preset.music, &clip.music) {
        let home = crate::paths::home();
        let library = crate::music::Library::open(&home)?;
        if let Some(music) = choice.bed(&home, &library, clip, used) {
            places.push(("/music".into(), Some(json!(music))));
        }
    } else if let (Some(choice), Some(music)) = (&preset.music, &clip.music) {
        // A bed the clip has is its own, but whether it rises is the style's to say when the style says (a style that does not leaves it).
        if choice.rise.is_some() || preset.steady_music {
            let mut shaped = music.clone();
            shaped.rise = choice.rise;
            if let Some(rise) = &shaped.rise {
                shaped.level = shaped.level.min(rise.peak - 1.0);
            }
            places.push(("/music".into(), Some(json!(shaped))));
        }
    }
    let now = serde_json::to_value(&*clip)?;
    let same = places
        .iter()
        .all(|(path, value)| now.pointer(path) == value.as_ref());
    if same {
        return Ok(false);
    }
    clip.edit(places)?;
    Ok(true)
}

/// What the layout of every part of the clip is, when `layout` is already the clip's and planned.
fn laid_out(clip: &ClipFile, layout: &str) -> bool {
    clip.parts
        .iter()
        .all(|part| part.layout == layout && part.picked)
        && clip.layout_settings.get(layout).is_some_and(|settings| {
            settings.contains_key("placement") && settings.contains_key("safe_zones")
        })
}

/// What to do to the clips.
#[derive(Debug)]
pub enum Action<'a> {
    /// Say which preset each clip has.
    List,
    Apply {
        preset: &'a str,
        custom: &'a Customise,
    },
}

#[derive(Debug, Default)]
pub struct Options<'a> {
    /// Only the clip whose name starts with this.
    pub clip: Option<&'a str>,
    /// Leave the usual caption pictures stale (see `effects::Options::lazy_captions`).
    pub lazy_captions: bool,
}

/// One clip, after the action.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub id: String,
    /// The preset on the clip now.
    pub preset: Option<String>,
    pub changed: bool,
    /// The captions were drawn again, since they depend on the style.
    pub redrawn: bool,
}

/// Does what `action` says to the clips of the video in `folder`. `on_done` hears of each clip as it is finished.
pub fn run(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    options: &Options,
    action: &Action,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    let files = layouts::run::select_clips(layouts::run::clip_files(folder)?, options.clip)?;
    let wanted = match action {
        Action::List => None,
        Action::Apply {
            preset: name,
            custom,
        } => {
            let chosen = preset(home, name)?;
            let known = openings(home)?;
            if let Some(style) = &chosen.captions.style {
                check_style(home, style)?;
            }
            Some((recipe_of(&chosen, &known, custom)?, chosen))
        }
    };
    let fps = captions::fps_of(&manifest.info);
    let mut done: Vec<(Done, PathBuf, ClipFile)> = Vec::new();
    let mut stale = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for file in &files {
        let mut clip = clips::load(file)?;
        let mut changed = false;
        if let Some((recipe, chosen)) = &wanted {
            changed = put_on(
                home,
                folder,
                manifest,
                file,
                &mut clip,
                chosen,
                recipe.clone(),
                &used,
            )?;
        }
        used.extend(clip.music.iter().flat_map(|music| music.used()));
        // The captions depend on the style, so they are drawn again when what they were drawn from is not this clip: whatever made the difference.
        let drawn = folder
            .join(captions::CAPTIONS_FOLDER)
            .join(&clip.id)
            .join("list.json")
            .is_file();
        if drawn
            && !options.lazy_captions
            && wanted.is_some()
            && !captions::current(folder, &clip, None, Some(fps))
        {
            stale.push(file.clone());
        }
        done.push((
            Done {
                id: clip.id.clone(),
                preset: clip.recipe.as_ref().map(|recipe| recipe.name.clone()),
                changed,
                redrawn: false,
            },
            file.clone(),
            clip,
        ));
    }
    let redrawn = crate::effects::redraw(home, folder, manifest, &stale)?;
    let mut finished = Vec::new();
    for (mut report, file, _) in done {
        report.redrawn = redrawn && stale.contains(&file);
        on_done(&report);
        finished.push(report);
    }
    Ok(finished)
}

/// Puts the preset on the clip, planning its layout first when the clip is not laid out that way, and saves the clip when it changed.
fn put_on(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    file: &Path,
    clip: &mut ClipFile,
    chosen: &Preset,
    recipe: Recipe,
    used: &[String],
) -> Result<bool> {
    // The plan is made again when the layout is not the clip's yet, or what the style says about the frame (its shape, padding, a frame with
    // several people) is not what the clip was planned for.
    let wants_look = !layouts::plan::planned_for_style(clip, Some(&recipe));
    let layout = match chosen.layout.as_deref() {
        Some(layout) if wants_look || !laid_out(clip, layout) => Some(layout),
        None if wants_look => Some(layouts::plan::usual_layout(clip)),
        _ => None,
    };
    let plan = layout
        .map(|layout| layouts::run::replan(home, folder, manifest, clip, &recipe, layout))
        .transpose()?;
    let changed = apply(clip, chosen, recipe, plan, used)?;
    if changed {
        clips::save(file, clip)?;
        tracing::info!(clip = clip.id, preset = chosen.name, "style applied");
    }
    Ok(changed)
}

/// Gives each clip that has no style and has never been edited the preset `style` chooses for it, by the kind it was picked as. A clip a
/// person has styled or edited, and one of no kind under `Mix`, is left as it is. Returns how many clips were styled.
pub fn assign(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    clips: &mut [(PathBuf, ClipFile)],
    style: EditStyle,
) -> Result<usize> {
    let known = openings(home)?;
    let mut styled = 0;
    // The tracks the run's clips have, so that the music chosen for the next one is another.
    let mut used: Vec<String> = clips
        .iter()
        .flat_map(|(_, clip)| clip.music.iter().flat_map(|music| music.used()))
        .collect();
    for (file, clip) in clips {
        let kind = clip.scorecard.as_ref().and_then(|card| card.length_kind);
        let Some(name) = style
            .preset_for(kind)
            .filter(|_| clip.recipe.is_none() && !clip.edited())
        else {
            continue;
        };
        // A gaming clip's title is the pick's, with its emoji as a picture; a stream with no camera has no camera layout to put on.
        let (name, custom) = if name.starts_with("gaming") {
            crate::gaming::style::for_clip(name, clip)
        } else {
            (name, Customise::default())
        };
        let chosen = preset(home, name)?;
        let recipe = recipe_of(&chosen, &known, &custom)?;
        styled += usize::from(put_on(
            home, folder, manifest, file, clip, &chosen, recipe, &used,
        )?);
        used.extend(clip.music.iter().flat_map(|music| music.used()));
    }
    Ok(styled)
}

/// A caption style that is not there is refused, when the styles can be listed.
fn check_style(home: &Path, style: &str) -> Result<()> {
    let known = crate::adjust::style_choices(home);
    if !known.is_empty() && !known.iter().any(|choice| choice.id == style) {
        let names: Vec<&str> = known.iter().map(|choice| choice.id.as_str()).collect();
        return Err(Problem::new(
            Code::BadInput,
            format!("The caption style \"{style}\" of this preset is not one there is."),
        )
        .fix(format!("Use one of: {}.", names.join(", ")))
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{Part, Zoom};
    use crate::layouts::plan::Report;
    use crate::process::scratch;

    fn plan(layout: &str) -> Plan {
        let part = Part {
            start: 9.88,
            layout: layout.into(),
            crop: BTreeMap::from([(
                "picture".to_string(),
                clips::Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            )]),
            speaker: None,
            picked: true,
            faces: Vec::new(),
            backdrop: None,
            burned: Vec::new(),
        };
        let settings = BTreeMap::from([(
            layout.to_string(),
            BTreeMap::from([
                (
                    "placement".to_string(),
                    json!({"picture": {"x": 0, "y": 656, "width": 1080, "height": 608}}),
                ),
                (
                    "safe_zones".to_string(),
                    json!({"title": {"x": 60, "y": 412, "width": 960, "height": 220}, "captions": {"x": 60, "y": 1287, "width": 960, "height": 300}}),
                ),
            ]),
        )]);
        Plan {
            parts: vec![part],
            zooms: Vec::<Zoom>::new(),
            layout_settings: settings,
            planned_for: Default::default(),
            report: Report::default(),
        }
    }

    fn built_in(name: &str) -> Preset {
        preset(Path::new("/no/such/home"), name).unwrap()
    }

    fn recipe(name: &str, custom: &Customise) -> Result<Recipe> {
        recipe_of(
            &built_in(name),
            &openings(Path::new("/no/such/home"))?,
            custom,
        )
    }

    #[test]
    fn the_presets_are_built_in_and_every_layout_look_opening_and_effect_in_them_exists() {
        let home = Path::new("/no/such/home");
        let all = presets(home).unwrap();
        assert_eq!(
            all.iter()
                .map(|preset| preset.name.as_str())
                .collect::<Vec<_>>(),
            [
                "podcast_punch",
                "title_bar_podcast",
                "dark_one_word",
                "gaming_seam",
                "gaming_game_top",
                "gaming_inset",
                "gaming_nocam"
            ]
        );
        let known = openings(home).unwrap();
        for preset in &all {
            preset.check(&known).unwrap();
            assert!(!preset.label.is_empty() && !preset.description.is_empty());
            if preset.name.starts_with("gaming") {
                // A gaming clip has the stream's own sound only: no captions, no music bed, a title bar for the whole clip.
                assert!(
                    preset.music.is_none()
                        && preset.captions.off
                        && matches!(preset.title, Some(Title::Bar { .. }))
                );
                continue;
            }
            // Every other preset says what music goes with it: a family at a level.
            let music = preset.music.as_ref().unwrap();
            assert!(music.family.is_some() && (-40.0..=6.0).contains(&music.level));
        }
        // The openings of the study's pages: novxy opens in 1.766 s from a 3% band, ventormen in 0.866 s from 46%, glazemind widens too.
        assert_eq!(
            (known["novxy"].seconds, known["novxy"].start_height),
            (1.766, 0.033)
        );
        assert_eq!(
            (known["ventormen"].seconds, known["ventormen"].start_height),
            (0.866, 0.46)
        );
        assert_eq!(
            (known["glazemind"].start_width, known["glazemind"].seconds),
            (0.45, 1.849)
        );
        assert!(known.contains_key("scale_up") && known.contains_key("fade_up"));
    }

    #[test]
    fn a_persons_own_presets_add_to_the_built_in_ones_or_replace_one_of_the_same_name() {
        let home = scratch("recipes-home");
        let folder = home.join(PRESETS_FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let mut own = built_in("podcast_punch");
        own.captions.words = Some(1);
        std::fs::write(
            folder.join("punch.json"),
            serde_json::to_string(&own).unwrap(),
        )
        .unwrap();
        own.name = "mine".into();
        own.opening = Some(OpeningChoice::Named("quick".into()));
        std::fs::write(
            folder.join("mine.json"),
            serde_json::to_string(&own).unwrap(),
        )
        .unwrap();
        std::fs::write(
            folder.join("openings.json"),
            json!({"quick": {"kind": "vertical_open", "seconds": 0.5}}).to_string(),
        )
        .unwrap();
        let all = presets(&home).unwrap();
        assert_eq!(all.len(), 8);
        assert_eq!(
            preset(&home, "podcast_punch").unwrap().captions.words,
            Some(1)
        );
        let known = openings(&home).unwrap();
        assert_eq!(known["quick"].seconds, 0.5);
        assert_eq!(
            recipe_of(
                &preset(&home, "mine").unwrap(),
                &known,
                &Customise::default()
            )
            .unwrap()
            .opening
            .unwrap()
            .seconds,
            0.5
        );
        // A file that does not read is named; a preset that points at nothing is refused.
        std::fs::write(folder.join("broken.json"), "{").unwrap();
        assert!(Problem::of(&presets(&home).unwrap_err())
            .message
            .contains("broken.json"));
        std::fs::remove_file(folder.join("broken.json")).unwrap();
        own.look = Some("sepia".into());
        assert!(own
            .check(&known)
            .unwrap_err()
            .to_string()
            .contains("not a look"));
        own.look = None;
        own.layout = Some("nope".into());
        assert!(own
            .check(&known)
            .unwrap_err()
            .to_string()
            .contains("not a layout"));
    }

    #[test]
    fn a_preset_that_does_not_exist_is_a_plain_problem_that_lists_the_ones_there_are() {
        let problem = Problem::of(&preset(Path::new("/no/such/home"), "podcast").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.fix.unwrap().contains("title_bar_podcast"));
    }

    #[test]
    fn the_recipe_of_a_preset_takes_the_handle_and_logo_and_leaves_off_a_card_with_nothing_on_it() {
        let none = recipe("podcast_punch", &Customise::default()).unwrap();
        assert_eq!(
            none.ending.card, None,
            "no handle, no card: not a black tail"
        );
        assert_eq!(none.captions.anim, Some(CaptionAnim::Twoatatime));
        assert_eq!(none.opening.as_ref().unwrap().seconds, 1.766);
        let with = recipe(
            "podcast_punch",
            &Customise {
                handle: Some("@me".into()),
                ..Customise::default()
            },
        )
        .unwrap();
        let card = with.ending.card.clone().unwrap();
        assert_eq!(
            (card.text.as_deref(), card.seconds, card.fade_in),
            (Some("@me"), 1.85, 0.333)
        );
        let logo = recipe(
            "podcast_punch",
            &Customise {
                logo: Some("/a/logo.png".into()),
                ..Customise::default()
            },
        )
        .unwrap();
        assert_eq!(
            logo.ending.card.unwrap().image.as_deref(),
            Some("/a/logo.png")
        );
        // A hard cut to black is a card with nothing on it, on purpose.
        let cut = recipe("dark_one_word", &Customise::default()).unwrap();
        assert!(cut
            .ending
            .card
            .is_some_and(|card| !card.has_content() && card.fade_in == 0.0));
        // A title of one's own needs a title bar to go in (dark_one_word has none), and a handle a card.
        let bar = recipe(
            "title_bar_podcast",
            &Customise {
                title: Some("Hello".into()),
                emoji: Some("fire".into()),
                ..Customise::default()
            },
        )
        .unwrap();
        assert_eq!(
            bar.title,
            Some(Title::Bar {
                text: Some("Hello".into()),
                emoji: Some("fire".into()),
                highlight: None,
                look: None,
                place: None
            })
        );
        assert!(recipe(
            "dark_one_word",
            &Customise {
                title: Some("Hello".into()),
                ..Customise::default()
            }
        )
        .is_err());
        // Podcast Punch carries the hook as a title bar now, so a title of one's own goes in it.
        assert!(recipe(
            "podcast_punch",
            &Customise {
                title: Some("Hello".into()),
                ..Customise::default()
            }
        )
        .is_ok());
        assert!(recipe(
            "dark_one_word",
            &Customise {
                handle: Some("@me".into()),
                ..Customise::default()
            }
        )
        .is_ok());
        let mut no_card = built_in("podcast_punch");
        no_card.ending.card = None;
        let known = openings(Path::new("/no/such/home")).unwrap();
        assert!(recipe_of(
            &no_card,
            &known,
            &Customise {
                handle: Some("@me".into()),
                ..Customise::default()
            }
        )
        .is_err());
        // What comes out is what a clip file accepts.
        assert_eq!(with.captions.anim, Some(CaptionAnim::Twoatatime));
        let mut clip = made();
        clip.recipe = Some(with);
        assert!(clips::check(&clip).is_ok());
    }

    fn podcast_punch(clip: &mut ClipFile) -> bool {
        let chosen = built_in("podcast_punch");
        let made = recipe(
            "podcast_punch",
            &Customise {
                handle: Some("@me".into()),
                ..Customise::default()
            },
        )
        .unwrap();
        apply(clip, &chosen, made, Some(plan("band_on_black")), &[]).unwrap()
    }

    #[test]
    fn a_gaming_clip_can_land_softly_with_its_last_half_second_of_picture_and_sound_fading_out_and_nothing_else_has_it(
    ) {
        let soft = Customise {
            soft_landing: true,
            emoji: Some("laughing".into()),
            ..Customise::default()
        };
        for name in [
            "gaming_seam",
            "gaming_game_top",
            "gaming_inset",
            "gaming_nocam",
        ] {
            let landed = recipe(name, &soft).unwrap();
            assert_eq!(
                (landed.ending.fade_out, landed.ending.audio_fade),
                (Some(SOFT_LANDING), Some(SOFT_LANDING)),
                "{name}"
            );
            assert_eq!(SOFT_LANDING, 0.5);
            // Without it the end is as it was: the sound's fifth of a second, and the picture stopping dead.
            let usual = recipe(
                name,
                &Customise {
                    emoji: Some("laughing".into()),
                    ..Customise::default()
                },
            )
            .unwrap();
            assert_eq!(
                (usual.ending.fade_out, usual.ending.audio_fade),
                (None, Some(0.2)),
                "{name}"
            );
        }
        // The same clip with and without it differs in its ending alone.
        let (chosen, mut with, mut without) = (built_in("gaming_seam"), made(), made());
        let known = openings(Path::new("/no/such/home")).unwrap();
        assert!(apply(
            &mut with,
            &chosen,
            recipe_of(&chosen, &known, &soft).unwrap(),
            None,
            &[]
        )
        .unwrap());
        apply(
            &mut without,
            &chosen,
            recipe_of(
                &chosen,
                &known,
                &Customise {
                    soft_landing: false,
                    ..soft.clone()
                },
            )
            .unwrap(),
            None,
            &[],
        )
        .unwrap();
        let (mut a, mut b) = (
            with.recipe.clone().unwrap(),
            without.recipe.clone().unwrap(),
        );
        assert_ne!(a.ending, b.ending);
        (a.ending, b.ending) = (Ending::default(), Ending::default());
        assert_eq!(a, b);
        // A podcast style has no soft landing, and says so rather than ignoring it.
        let error = recipe(
            "podcast_punch",
            &Customise {
                soft_landing: true,
                handle: Some("@me".into()),
                ..Customise::default()
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("not a gaming style"), "{error}");
    }

    #[test]
    fn a_gaming_preset_leaves_the_clip_raw_with_no_sounds_and_no_effects_and_only_a_short_fade_of_the_sound_at_the_end(
    ) {
        crate::process::with_home("preset-gaming-raw", || {
            for name in [
                "gaming_seam",
                "gaming_game_top",
                "gaming_inset",
                "gaming_nocam",
            ] {
                let chosen = built_in(name);
                assert!(
                    chosen.quiet && chosen.effects.is_empty() && chosen.music.is_none(),
                    "{name}"
                );
                let recipe = recipe_of(
                    &chosen,
                    &openings(Path::new("/no/such/home")).unwrap(),
                    &Customise {
                        emoji: Some("laughing".into()),
                        ..Customise::default()
                    },
                )
                .unwrap();
                // A clip the rules have dressed: sounds of the rules' and one of the person's own, a zoom of the rules'.
                let mut clip = made();
                clip.sounds.auto = true;
                clip.sounds.cues = vec![
                    clips::SoundCue::new(11.0, "impact", clips::CueSource::Auto),
                    clips::SoundCue::new(12.0, "ding", clips::CueSource::Tagged),
                    clips::SoundCue::new(13.0, "pop", clips::CueSource::Manual),
                ];
                let mut zoom = clips::Effect::new(EffectKind::Zoom, 11.0, 11.5);
                zoom.source = EffectSource::Auto;
                clip.effects = vec![zoom];
                assert!(apply(&mut clip, &chosen, recipe.clone(), None, &[]).unwrap());
                assert_eq!(clip.steps.len(), 1, "one edit, so one undo");
                let names: Vec<&str> = clip
                    .sounds
                    .cues
                    .iter()
                    .map(|cue| cue.name.as_str())
                    .collect();
                assert_eq!(names, ["pop"], "{name}: only the person's own sound stays");
                assert!(
                    !clip.sounds.auto
                        && !clip.sounds.on
                        && clip.effects.is_empty()
                        && clip.music.is_none(),
                    "{name}"
                );
                let has = clip.recipe.as_ref().unwrap();
                assert_eq!(has.ending.audio_fade, Some(0.2), "{name}");
                // Planning the sounds again puts none on it, even for the punchlines the picking marked.
                let library = crate::sounds::Library::starter().unwrap();
                assert_eq!(
                    crate::sounds::plan(&clip, &library, &crate::sounds::Rules::built_in()),
                    clip.sounds.cues,
                    "{name}"
                );
                assert!(
                    !apply(&mut clip, &chosen, recipe, None, &[]).unwrap(),
                    "{name}: applying it again changes nothing"
                );
            }
            // A podcast style leaves a clip's sounds as the rules made them.
            let mut clip = made();
            clip.sounds.cues = vec![clips::SoundCue::new(11.0, "impact", clips::CueSource::Auto)];
            let chosen = built_in("podcast_punch");
            let punch = recipe_of(
                &chosen,
                &openings(Path::new("/no/such/home")).unwrap(),
                &Customise {
                    handle: Some("@me".into()),
                    ..Customise::default()
                },
            )
            .unwrap();
            apply(&mut clip, &chosen, punch, None, &[]).unwrap();
            assert!(clip.sounds.auto && clip.sounds.cues.len() == 1);
        });
    }

    #[test]
    fn applying_a_preset_is_one_edit_with_the_recipe_the_style_the_layout_and_the_look_and_undo_gives_back_the_same_clip(
    ) {
        let mut clip = made();
        let before = clip.clone();
        assert!(podcast_punch(&mut clip));
        assert_eq!(clip.steps.len(), 1, "one edit, so one undo");
        assert_eq!(clip.recipe.as_ref().unwrap().name, "podcast_punch");
        assert_eq!(clip.captions.style, "bold");
        assert_eq!(
            (clip.parts[0].layout.as_str(), clip.parts[0].picked),
            ("band_on_black", true)
        );
        assert!(
            clip.layout_settings.contains_key("band_on_black")
                && clip.layout_settings.contains_key("speaker_focus")
                    == before.layout_settings.contains_key("speaker_focus")
        );
        let look = clip
            .effects
            .iter()
            .find(|effect| effect.kind == EffectKind::Look)
            .unwrap();
        assert_eq!(
            (look.source, look.text("name")),
            (EffectSource::Auto, Some("dark"))
        );
        assert_eq!((look.start, look.end), (9.88, 16.12));
        // The same preset again changes nothing and adds no step.
        let applied = clip.clone();
        assert!(!podcast_punch(&mut clip));
        assert_eq!(clip, applied);
        // Undo gives back exactly the clip as it was, in the file too.
        clip.undo().unwrap();
        assert_eq!(clip, before);
        let (folder, file) = (scratch("recipes-undo"), "clip.json");
        clips::save(&folder.join(file), &before).unwrap();
        let text = std::fs::read_to_string(folder.join(file)).unwrap();
        let mut again = clips::load(&folder.join(file)).unwrap();
        podcast_punch(&mut again);
        clips::save(&folder.join(file), &again).unwrap();
        let mut back = clips::load(&folder.join(file)).unwrap();
        assert!(back.recipe.is_some());
        back.undo().unwrap();
        clips::save(&folder.join(file), &back).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join(file)).unwrap(), text);
    }

    #[cfg(feature = "private-music")]
    #[test]
    fn a_preset_puts_a_song_of_the_music_folder_under_a_clip_with_none_in_the_same_edit_and_leaves_a_persons_own(
    ) {
        crate::process::with_home("preset-music", || {
            // No music folder: the style still applies, and the clip has no music.
            let mut bare = made();
            assert!(podcast_punch(&mut bare));
            assert!(bare.music.is_none() && bare.recipe.is_some());
            let songs = [
                ("calm", "Calm", Some("Ann"), "chill"),
                ("sad", "Sad", Some("Bo"), "emotional"),
                ("fast", "Fast", Some("Cy"), "hype"),
                ("hope", "Hope", Some("Di"), "inspiring"),
            ];
            crate::music::testing::own_songs(&crate::paths::home(), "preset-music-songs", &songs);
            // A clip picking gave no mood: the usual one (inspiring), a song of it at -7 dB (the mood's, under the style's -6); the slot is kept on the
            // recipe as given.
            let mut clip = made();
            clip.scorecard.as_mut().unwrap().mood = None;
            assert!(podcast_punch(&mut clip));
            let music = clip.music.clone().unwrap();
            assert_eq!(
                (music.mood, music.level, music.track.as_str()),
                (Some(crate::music::Mood::Inspiring), -7.0, "hope")
            );
            assert!(crate::music::card::for_clip(&crate::paths::home(), &clip).is_some());
            assert_eq!(
                clip.recipe.as_ref().unwrap().music,
                Some(json!({"track": null, "family": "slowed-phonk", "level": -6.0}))
            );
            // A clip with a mood gets a song of the mood, and the bed is never louder than the mood allows (emotional: -10 under -6).
            let mut moody = made();
            moody.scorecard.as_mut().unwrap().mood = Some(crate::music::Mood::Emotional);
            assert!(podcast_punch(&mut moody));
            let music = moody.music.clone().unwrap();
            assert_eq!(
                (music.mood, music.level, music.track.as_str()),
                (Some(crate::music::Mood::Emotional), -10.0, "sad")
            );
            let title_bar = built_in("title_bar_podcast");
            assert_eq!(title_bar.music.unwrap().level, -9.0);
            // A clip that has music already keeps it.
            let mut own = made();
            own.set_music(clips::Music::new("/some/song.m4a")).unwrap();
            podcast_punch(&mut own);
            assert_eq!(own.music.unwrap().track, "/some/song.m4a");
            // A track named by the preset is used as it is; a preset that names both a track and a family, or neither, is refused.
            let named = PresetMusic {
                track: Some("a".into()),
                family: None,
                level: -8.0,
                rise: None,
            };
            let (home, nothing) = (Path::new("/no/such/home"), crate::music::Library::default());
            assert_eq!(named.bed(home, &nothing, &clip, &[]).unwrap().track, "a");
            let mut both = built_in("podcast_punch");
            both.music = Some(PresetMusic {
                track: Some("a".into()),
                family: Some("b".into()),
                level: -6.0,
                rise: None,
            });
            assert!(both
                .check(&openings(Path::new("/no/such/home")).unwrap())
                .is_err());
        });
    }

    #[test]
    fn a_preset_replaces_what_the_rules_put_on_the_clip_and_keeps_what_a_person_did() {
        let mut clip = made();
        clip.add_effect(Effect::new(EffectKind::Zoom, 10.0, 10.5))
            .unwrap();
        let mut auto = Effect::new(EffectKind::Flash, 11.0, 11.3);
        auto.source = EffectSource::Auto;
        clip.add_effect(auto).unwrap();
        clip.add_effect(Effect::new(EffectKind::Look, 9.88, 16.12).with("name", json!("warm")))
            .unwrap();
        podcast_punch(&mut clip);
        let kinds: Vec<EffectKind> = clip.effects.iter().map(|effect| effect.kind).collect();
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == EffectKind::Zoom)
                .count(),
            1,
            "the person's zoom stays"
        );
        assert!(
            !kinds.contains(&EffectKind::Flash),
            "the rules' flash is replaced"
        );
        let looks: Vec<&str> = clip
            .effects
            .iter()
            .filter(|effect| effect.kind == EffectKind::Look)
            .filter_map(|effect| effect.text("name"))
            .collect();
        assert_eq!(looks, ["dark"], "a clip has one look");
    }

    #[test]
    fn effects_a_preset_lists_are_the_rules_own_and_come_from_clip_seconds() {
        let mut chosen = built_in("podcast_punch");
        chosen.look = None;
        chosen.effects = vec![
            EffectTemplate {
                kind: "flash".into(),
                from: Some(1.0),
                to: None,
                strength: Some(0.8),
                params: BTreeMap::from([("mode".to_string(), json!("cut"))]),
            },
            EffectTemplate {
                kind: "progress_bar".into(),
                from: None,
                to: None,
                strength: None,
                params: BTreeMap::new(),
            },
        ];
        let mut clip = made();
        let made_recipe = recipe_of(
            &chosen,
            &openings(Path::new("/x")).unwrap(),
            &Customise::default(),
        )
        .unwrap();
        apply(&mut clip, &chosen, made_recipe, None, &[]).unwrap();
        let flash = clip
            .effects
            .iter()
            .find(|effect| effect.kind == EffectKind::Flash)
            .unwrap();
        // One second into the clip: 0.54 s of the first kept part, then 0.46 s into the second, which starts at 10.88.
        assert!((flash.start - 11.34).abs() < 1e-6, "{flash:?}");
        assert_eq!(
            (flash.strength, flash.source, flash.text("mode")),
            (0.8, EffectSource::Auto, Some("cut"))
        );
        let bar = clip
            .effects
            .iter()
            .find(|effect| effect.kind == EffectKind::ProgressBar)
            .unwrap();
        assert_eq!((bar.start, bar.end), (9.88, 16.12));
        assert_eq!(
            clip.parts.len(),
            made().parts.len(),
            "no plan, so the layout is left as it was"
        );
    }

    #[test]
    fn the_rules_of_a_recipe_are_checked_when_the_clip_is_written() {
        let mut clip = made();
        let mut bad = recipe("podcast_punch", &Customise::default()).unwrap();
        bad.captions.words = Some(99);
        let error = clip
            .edit(vec![(
                "/recipe".into(),
                Some(serde_json::to_value(&bad).unwrap()),
            )])
            .unwrap_err();
        assert!(
            Problem::of(&error).message.contains("caption words"),
            "{error}"
        );
        assert_eq!(clip, made());
    }

    #[test]
    fn mix_gives_a_short_clip_the_punch_style_and_a_long_one_the_title_bar_and_any_other_style_is_for_all(
    ) {
        use crate::picks::LengthKind::{Long, Short};
        assert_eq!(
            EditStyle::Mix.preset_for(Some(Short)),
            Some("podcast_punch")
        );
        assert_eq!(
            EditStyle::Mix.preset_for(Some(Long)),
            Some("title_bar_podcast")
        );
        assert_eq!(EditStyle::Mix.preset_for(None), None);
        for (style, name) in [
            (EditStyle::Punch, "podcast_punch"),
            (EditStyle::TitleBar, "title_bar_podcast"),
            (EditStyle::DarkOneWord, "dark_one_word"),
        ] {
            assert_eq!(
                [Some(Short), Some(Long), None].map(|kind| style.preset_for(kind)),
                [Some(name); 3]
            );
        }
        for name in EditStyle::NAMES {
            assert!(EditStyle::parse(name).is_ok());
        }
        assert_eq!(EditStyle::parse("Title-Bar").unwrap(), EditStyle::TitleBar);
        for name in ["podcast_punch", "title_bar_podcast", "dark_one_word"] {
            assert!(preset(Path::new("/no/such/home"), name).is_ok());
        }
    }

    #[test]
    fn emphasis_goes_on_the_big_moments_a_few_apart_and_only_where_the_clip_is_kept() {
        use crate::picks::{Punchline, TagKind};
        let punch = |start: f64| Punchline {
            kind: TagKind::Punchline,
            words: "x".into(),
            start,
            end: start + 0.5,
        };
        let mut clip = made();
        // Kept: 9.88-10.42, 10.88-12.62, 14.88-16.12 (source seconds). No punchline: the strongest line (30% in) is the one moment.
        assert_eq!(big_moments(&clip).len(), 1);
        // One in a cut part and one at once after another do not count; one near the start and one at the end do.
        clip.scorecard.as_mut().unwrap().punchlines = vec![
            punch(15.9),
            punch(10.0),
            punch(10.3),
            punch(13.0),
            punch(14.9),
        ];
        assert_eq!(
            big_moments(&clip),
            vec![10.0, 14.9],
            "{:?}",
            big_moments(&clip)
        );
        clip.scorecard.as_mut().unwrap().punchlines =
            (0..6).map(|n| punch(9.9 + n as f64 * 0.3)).collect();
        assert_eq!(
            big_moments(&clip).len(),
            1,
            "moments within three seconds of each other are one"
        );
        // Each moment is a zoom or a shake of the kind's usual length, on the clip's clock inside the clip; none for none.
        clip.scorecard.as_mut().unwrap().punchlines = vec![punch(10.0), punch(14.9)];
        let zooms = emphasis_effects(&clip, Some(Emph::Zoom));
        assert_eq!(zooms.len(), 2);
        assert!(zooms.iter().all(|effect| effect.kind == EffectKind::Zoom
            && effect.end > effect.start
            && effect.end <= 16.12 + 1e-6));
        let shakes = emphasis_effects(&clip, Some(Emph::Shake));
        assert!(shakes
            .iter()
            .all(|effect| effect.kind == EffectKind::Shake && (effect.end - effect.start) < 0.5));
        assert!(
            emphasis_effects(&clip, Some(Emph::None)).is_empty()
                && emphasis_effects(&clip, None).is_empty()
        );
        // A line is an emphasis over the words of each moment, yellow and then red; with the skull, one sticker after the last.
        let lines = emphasis_effects(&clip, Some(Emph::Line));
        assert_eq!(
            lines
                .iter()
                .map(|effect| (
                    effect.kind,
                    effect.text("colour"),
                    effect.params.get("line").and_then(Value::as_bool)
                ))
                .collect::<Vec<_>>(),
            vec![
                (EffectKind::Emphasis, Some("#ffd21f"), Some(true)),
                (EffectKind::Emphasis, Some("#ff2a2a"), Some(true))
            ]
        );
        assert!(lines.iter().all(|effect| effect.end > effect.start));
        let with_skull = emphasis_effects(&clip, Some(Emph::LineSkull));
        assert_eq!(with_skull.len(), 3);
        assert!(
            with_skull[2].kind == EffectKind::Sticker
                && with_skull[2].text("emoji") == Some("skull")
                && with_skull[2].start >= lines[1].end - 1e-6
        );
        // An emoji pops up at each moment for the sticker's usual time, and is one the captions have a picture of.
        for (emph, name) in [(Emph::Laugh, "laughing"), (Emph::Skull, "skull")] {
            let pops = emphasis_effects(&clip, Some(emph));
            assert_eq!(pops.len(), 2);
            assert!(
                pops.iter().all(|effect| effect.kind == EffectKind::Sticker
                    && effect.text("emoji") == Some(name)
                    && effect.end > effect.start),
                "{pops:?}"
            );
        }
    }

    #[test]
    fn a_style_with_a_logo_watermark_needs_the_logo_and_the_badge_goes_on_the_recipe() {
        let known = built_in_openings();
        let mut preset = preset(Path::new("/no/such/home"), "dark_one_word").unwrap();
        assert!(recipe_of(&preset, &known, &Customise::default())
            .unwrap()
            .ending
            .logo
            .is_none());
        preset.ending.follow = Some(FollowBadge {
            text: Some("Follow".into()),
            seconds: Some(3.0),
        });
        preset.ending.watermark = true;
        preset.emph = Some(Emph::Shake);
        assert!(recipe_of(&preset, &known, &Customise::default())
            .unwrap_err()
            .to_string()
            .contains("needs your logo"));
        let custom = Customise {
            watermark: Some("/Users/me/logo.png".into()),
            ..Customise::default()
        };
        let made = recipe_of(&preset, &known, &custom).unwrap();
        assert_eq!(
            made.ending.logo,
            Some(Watermark::logo("/Users/me/logo.png"))
        );
        assert_eq!(
            (made.ending.follow.as_ref().unwrap().seconds, made.emph),
            (Some(3.0), Some(Emph::Shake))
        );
        // A logo for a style that has nowhere for it is refused.
        preset.ending.watermark = false;
        assert!(recipe_of(&preset, &known, &custom)
            .unwrap_err()
            .to_string()
            .contains("nowhere to put a logo"));
        // A bed that rises must end louder than it sits, and cannot also be steady.
        let mut rising = Preset {
            music: Some(PresetMusic {
                track: None,
                family: Some("hip-hop".into()),
                level: -10.0,
                rise: Some(Rise {
                    peak: -12.0,
                    seconds: 5.0,
                }),
            }),
            ..preset.clone()
        };
        assert!(rising
            .check(&known)
            .unwrap_err()
            .to_string()
            .contains("louder"));
        rising.music.as_mut().unwrap().rise = Some(Rise {
            peak: -2.0,
            seconds: 5.0,
        });
        rising.check(&known).unwrap();
        rising.steady_music = true;
        assert!(rising
            .check(&known)
            .unwrap_err()
            .to_string()
            .contains("not both"));
    }
}
