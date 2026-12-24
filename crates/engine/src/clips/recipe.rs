//! A recipe on a clip: what a style preset put on it. The preset (`recipes`) is the data file a person can change; this is what
//! the clip file keeps of it, so that the clip is drawn the same later and the same on another Mac.
//!
//! * `captions`: how many words are on screen and whether they move on with each spoken word, (they always sit on the empty canvas under the picture,
//!   in the zone the clip's layout planned; `position`, `side` and `offset` of older clips are read and ignored);
//! * `title`: the caption style's own title, none, or a bar for the whole clip with one word in colour and perhaps an emoji;
//! * `opening`: how the picture comes in (the vertical open, a scale-up, a fade up from black);
//! * `ending`: a fade to black, an end card (a handle or a logo on black, up to 6 s, which may fade in and away again), a "Follow for more" badge over the last seconds of the
//!   picture and the person's own logo as a small watermark for the whole clip (the badge and the watermark are drawn with the captions);
//! * `emph`: what happens at the clip's big moments (a zoom punch or a shake);
//! * `cuts`: what the picture does at a cut (a light leak, a quick dissolve, a quick slide, a dip to black).
//! * `music`: what the preset suggested for the music bed (kept as given); the clip's own `music` is the bed.
//!
//! A clip with no recipe is drawn exactly as it always was.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{is_colour, ClipFile};

fn plain<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionMode {
    /// A group of words appears and holds until it has been said.
    Phrase,
    /// What is on screen moves on with each spoken word.
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    /// Where the layout planned them: under the picture. The only place captions go now.
    Bottom,
    /// Read from older clips and presets; drawn as `Bottom` (captions are never over the picture).
    Middle,
    Top,
    Beside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// How the words of the captions come (`packages/captions/src/animations.ts` has what each does).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionAnim {
    /// One word at a time.
    Onebyone,
    /// Two words at a time, moving on with each spoken word, each pop-in as it is said (Podcast Punch's own).
    Twoatatime,
    /// A group of about three words, each word popping in as it is said.
    Popin,
    /// The whole group popping in together, when its first word is said.
    Popline,
    /// A longer line (up to about six words) that builds up word by word.
    Buildup,
    /// The group is there whole and the word being said is lit.
    Highlight,
    /// A line of up to about six words, shown whole.
    Fullline,
    /// One word at a time, each fading in softly, a little big at first.
    Softin,
    /// A group that builds word by word, each word dim at first and then lit.
    Lightup,
}

/// Where the captions sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPlace {
    /// Where the layout planned them (under the picture, or where it left room).
    Below,
    /// Over the lower part of the picture.
    Over,
    /// In the middle of the picture.
    Middle,
    /// Near the top of the picture (below the headline, when there is one).
    Top,
    /// At the bottom edge of the picture.
    Low,
    /// Just under the face (the chest of a close-up), a little below the middle.
    Chest,
    /// Beside the face, at the side with more room, level with it; under the face where neither side has room for words.
    Beside,
    /// A tall room for very big words, near the top of the picture and clear of the face (under it where there is no room above).
    Banner,
    /// Behind the speaker: very big words across the picture at the height of the head, with the person in front of them. It needs the clip's matte
    /// (`crate::matte`); where that is poor the words are placed as `Banner` places them.
    Behind,
}

/// The speaker cut out of the picture with a line round them (`crate::matte` says which pixels are the person; where its matte is poor nothing is drawn).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cutout {
    /// The colour of the line round the speaker, such as `#ffffff`.
    pub outline: String,
    /// How much darker what is behind the speaker is made, from 0 (as filmed) to 0.9.
    #[serde(default, skip_serializing_if = "plain")]
    pub dim: f64,
}

/// How the people sit in the frame (the list's own ids, `studio/catalog.json`). `solo`, `centered` and `wide` show the picture in one
/// piece; `split`, `pip` and `trio` show two or three people at once, and only in shots where that many are really on screen together:
/// in any other shot the clip's usual frame is used, and nobody is invented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Framing {
    /// A close crop on whoever talks, filling the width.
    Solo,
    /// The picture in a band in the middle, the headline above it and the captions below (the usual podcast look).
    Centered,
    /// The whole wide picture, the headline above it and the captions below.
    Wide,
    /// Two people, one above the other.
    Split,
    /// The talker fills the frame, the other person sits in a round window in a corner.
    Pip,
    /// Three people, stacked.
    Trio,
    /// A close crop on whoever talks in a tall window (4:5) as wide as the frame, in the middle of it, with the headline above the window.
    Tall,
    /// The same in a square window.
    Square,
    /// The same in a wide window (16:9): a close-up of whoever is in the shot, head and shoulders, and the whole wide shot where two or more people are in it.
    Close,
    /// The wide window made narrower, with room at both sides: the picture of the "head window" look, which sits in the dark box of a drawn background
    /// (`studio::art`) with one small word under it.
    Head,
}

impl Framing {
    pub const ALL: [Framing; 10] = [
        Framing::Solo,
        Framing::Centered,
        Framing::Wide,
        Framing::Split,
        Framing::Pip,
        Framing::Trio,
        Framing::Tall,
        Framing::Square,
        Framing::Close,
        Framing::Head,
    ];

    /// The list's own id of the frame (how it is written in a clip file and in `catalog.json`).
    pub fn name(self) -> &'static str {
        match self {
            Framing::Solo => "solo",
            Framing::Centered => "centered",
            Framing::Wide => "wide",
            Framing::Split => "split",
            Framing::Pip => "pip",
            Framing::Trio => "trio",
            Framing::Tall => "tall",
            Framing::Square => "square",
            Framing::Close => "close",
            Framing::Head => "head",
        }
    }

    /// The frame with that id.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|frame| frame.name() == name)
    }

    /// Whether the frame shows two or three people at once (rather than the picture in one piece).
    pub fn shows_several(self) -> bool {
        matches!(self, Framing::Split | Framing::Pip | Framing::Trio)
    }

    /// For a frame that shows the speaker in a window in the middle of the frame: how tall the window is when it is as wide as the frame (1080).
    pub fn window(self) -> Option<u32> {
        match self {
            Framing::Tall => Some(1350),
            Framing::Square => Some(1080),
            Framing::Close | Framing::Head => Some(608),
            _ => None,
        }
    }

    /// How far the window of the frame is kept from the sides of the 1080-wide frame, when that is the frame's own (not the padding of the style).
    pub fn inset(self) -> Option<u32> {
        (self == Framing::Head).then_some(114)
    }
}

/// How a shot with several people in it is shown (the list's own ids): one choice for the shots with two people, one for three and one for four. A shot with
/// one person is always shown in the clip's one-person frame (`Framing`), and so is whoever `Speaker` follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Only whoever is talking, in the one-person frame; the picture moves when the other talks.
    Speaker,
    /// Each person in a band of their own, one above the other (two or three people).
    Stacked,
    /// Two tall crops side by side in a band across the middle, with room above for the title and under for the captions.
    Side,
    /// The talker fills the frame, the other person sits in a round window in a corner (two people).
    Pip,
    /// Four people, two by two.
    Grid,
    /// The whole wide picture as a band, as the camera has it.
    Whole,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Speaker => "speaker",
            Group::Stacked => "stacked",
            Group::Side => "side",
            Group::Pip => "pip",
            Group::Grid => "grid",
            Group::Whole => "whole",
        }
    }

    /// Whether the people are cut out of the shot (and so can be too small for it): everything but the whole shot.
    pub fn cuts_out(self) -> bool {
        self != Group::Whole
    }
}

/// The choice for each number of people in a shot. Nothing chosen (a clip from before the choice existed, a gaming clip): the shot is shown as it always was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Several {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub two: Option<Group>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub three: Option<Group>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub four: Option<Group>,
}

impl Several {
    /// The choice for a shot with `people` in it (five or more are shown as four are, but for the grid, which is for four).
    pub fn of(self, people: usize) -> Option<Group> {
        match people {
            0 | 1 => None,
            2 => self.two,
            3 => self.three,
            4 => self.four,
            _ => self.four.map(|group| {
                if group == Group::Grid {
                    Group::Whole
                } else {
                    group
                }
            }),
        }
    }

    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    /// The same for serde, which hands a reference.
    pub fn is_empty_ref(&self) -> bool {
        self.is_empty()
    }
}

/// The shape of the finished video: its width is always the size's (720, 1080, 2160); this is how tall it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    /// 9:16, for Reels, Shorts and TikTok.
    #[default]
    #[serde(rename = "9:16")]
    Tall,
    /// 1:1.
    #[serde(rename = "1:1")]
    Square,
    /// 4:5.
    #[serde(rename = "4:5")]
    Portrait,
}

impl Shape {
    /// How tall the frame is when it is 1080 wide, which is what every layout is planned on. The one table of the frame heights: the export's
    /// size, the layouts' canvas and their zones all derive from it.
    pub const fn height(self) -> u32 {
        match self {
            Shape::Tall => 1920,
            Shape::Square => 1080,
            Shape::Portrait => 1350,
        }
    }

    pub const ALL: [Shape; 3] = [Shape::Tall, Shape::Square, Shape::Portrait];

    /// How it is written for people.
    pub fn label(self) -> &'static str {
        match self {
            Shape::Tall => "9:16",
            Shape::Square => "1:1",
            Shape::Portrait => "4:5",
        }
    }

    /// The shape written like that (`9:16`, `1:1`, `4:5`).
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shape| shape.label() == label)
    }

    /// The shape whose frame is that tall when it is 1080 wide.
    pub fn of_height(height: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|shape| shape.height() == height)
    }
}

/// What shows behind the picture, where the picture does not cover the frame (a band, a card with padding, the room round a window).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Background {
    Black,
    /// A blurred copy of the video.
    Blur,
    /// One colour, such as `#1f3a5f`.
    Colour {
        colour: String,
    },
    /// Two colours, from the top left to the bottom right.
    Gradient {
        from: String,
        to: String,
    },
    /// A picture of the person's own (the full path of a PNG, JPEG or WebP file), scaled to cover the frame.
    Image {
        file: String,
    },
}

/// The card the picture sits on when it does not run to the edges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pad {
    /// Edge to edge, as it always was.
    #[default]
    None,
    /// Room all round the picture.
    Padded,
    /// Room all round, and the corners of the picture rounded.
    Rounded,
    /// Edge to edge, with the corners of the picture rounded.
    Corners,
}

impl Pad {
    /// How the padding is written in a clip file and in the keys the window reads.
    pub fn name(self) -> &'static str {
        match self {
            Pad::None => "none",
            Pad::Padded => "padded",
            Pad::Rounded => "rounded",
            Pad::Corners => "corners",
        }
    }

    pub const ALL: [Pad; 4] = [Pad::None, Pad::Padded, Pad::Rounded, Pad::Corners];

    /// Whether the picture is kept from the edges of the frame.
    pub fn has_room(self) -> bool {
        matches!(self, Pad::Padded | Pad::Rounded)
    }

    /// Whether the corners of the picture are rounded.
    pub fn is_round(self) -> bool {
        matches!(self, Pad::Rounded | Pad::Corners)
    }
}

/// How the captions of the clip differ from what the caption style says. What is not given is the style's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<CaptionMode>,
    /// The most words on screen at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<u32>,
    /// How the words come; it sets `mode` and `words` itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<CaptionAnim>,
    /// Where the captions sit (`below`, the layout's own room, when not given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<CaptionPlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    /// Ignored: read from older clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// Ignored: read from older clips.
    #[serde(default, skip_serializing_if = "plain")]
    pub offset: f64,
    /// No captions at all (the title stays, if there is one).
    #[serde(default, skip_serializing_if = "plain")]
    pub off: bool,
}

/// A card or sticker the clip's title goes on, in place of the normal headline (`packages/captions/src/template.ts` draws them). A card
/// shows the whole picture in a window (its layouts are `post_card` and `news_card`); a sticker goes over the full-frame picture.
/// The words on them are the person's own (the clip's title is the clip's hook). Nothing on them is a number or a mark that is not the person's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Template {
    /// A social post: a round avatar with the initials of `name`, the name and the handle, the title as the post, the picture in a rounded
    /// window and a quiet row of icons under it. Light, or dark.
    Post {
        dark: bool,
        name: String,
        handle: String,
    },
    /// Breaking news: a red banner, the title as a headline block, the picture, a moving ticker with the title along the bottom.
    News,
    /// A big white rounded box with the title on top of the full-frame picture.
    Hook,
    /// A poll sticker: a question and two answers (no numbers).
    Poll {
        question: String,
        a: String,
        b: String,
    },
    /// A "reply to a comment" bubble with the person's comment.
    Comment { text: String },
}

impl Template {
    /// Whether it shows the whole picture in a window, with its own background (the others go over the full-frame picture).
    pub fn is_card(&self) -> bool {
        matches!(self, Template::Post { .. } | Template::News)
    }

    /// The layout a card needs: the picture whole in its window. A sticker has none of its own.
    pub fn layout(&self) -> Option<&'static str> {
        match self {
            Template::Post { .. } => Some("post_card"),
            Template::News => Some("news_card"),
            _ => None,
        }
    }

    /// What is wrong with the words on it, as the end of "the style settings are not right: ...".
    pub fn fault(&self) -> Option<String> {
        let words =
            |text: &str, most: usize| !text.trim().is_empty() && one_line_within(text, most);
        let (ok, what) = match self {
            Template::Post { name, handle, .. } => (
                words(name, NAME_LONGEST) && words(handle, HANDLE_LONGEST),
                "the name or the handle of the post card",
            ),
            Template::News | Template::Hook => (true, ""),
            Template::Poll { question, a, b } => (
                words(question, QUESTION_LONGEST)
                    && words(a, ANSWER_LONGEST)
                    && words(b, ANSWER_LONGEST),
                "the question or an answer of the poll",
            ),
            Template::Comment { text } => (words(text, COMMENT_LONGEST), "the comment"),
        };
        (!ok).then(|| format!("{what} is empty or too long"))
    }
}

/// The most the words of a template may be (letters).
pub const NAME_LONGEST: usize = 30;
pub const HANDLE_LONGEST: usize = 30;
pub const QUESTION_LONGEST: usize = 60;
pub const ANSWER_LONGEST: usize = 24;
pub const COMMENT_LONGEST: usize = 120;
/// The most the second line under a headline may be (letters).
pub const SUB_LINE_LONGEST: usize = 60;

/// Whether a text is one line of at most `most` letters: no control characters, so no line break. The rule for every line of text a person types
/// for a clip; each caller says for itself whether it may be empty.
pub fn one_line_within(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// A look a title bar has whatever the caption style is (`packages/captions/src/animations.ts`, `TITLE_LOOKS`, has what each is). A new one is a name here and
/// a row there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleLook {
    /// A small white line with the coloured word in red.
    Plain,
    /// The same in capitals, a little smaller.
    PlainCaps,
    /// Two lines of narrow serif letters over the lower middle of the picture, the first white and the second blue with a mark after it.
    SerifTwo,
    /// Dark heavy letters in a rounded yellow box round all the lines.
    YellowBox,
    /// Plain white lines with nothing round them.
    WhitePlain,
    /// Big white capitals with a dark outline.
    OutlineCaps,
    /// Narrow dark capitals in a white box, the title's emoji in a row above it.
    CapsBox,
}

/// A place of its own for the title (`packages/captions/src/animations.ts`, `TITLE_PLACES`, has what each is): at the top of the frame, or over the picture
/// round its middle or over its lower part. Over the picture it keeps off the faces and off captions that are planned there. A title with no place is where
/// its look and the layout put it, as it always was (on a full-screen picture that is under the face, above the captions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitlePlace {
    Top,
    Middle,
    Bottom,
}

/// What the clip's title is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Title {
    /// No title.
    Off,
    /// The caption style's own title, with a smaller second line (`text`) under it.
    Sub {
        text: String,
        /// A place of its own; where the layout planned its room when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<TitlePlace>,
    },
    /// A bar for the whole clip: the clip's hook (or `text`), one word in the highlight colour, and perhaps an emoji (a sticker's name).
    Bar {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emoji: Option<String>,
        /// Which words are in colour, counted from 0: the hook's own when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        highlight: Option<Vec<usize>>,
        /// A look of its own for the bar, in place of the caption style's title look (its box and its font); the style's when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        look: Option<TitleLook>,
        /// A place of its own; where its look puts it (the room the layout planned, or over the picture for a look that is drawn there) when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<TitlePlace>,
    },
}

impl Title {
    /// The same title with a place of its own, or with none.
    pub fn at(mut self, wanted: Option<TitlePlace>) -> Self {
        match &mut self {
            Title::Bar { place, .. } | Title::Sub { place, .. } => *place = wanted,
            Title::Off => {}
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    /// A band in the middle of the picture grows up and down to its full height; the picture stays as it is and is uncovered.
    VerticalOpen,
    /// The whole picture grows from a small box in the middle.
    ScaleUp,
    /// The whole video comes up from black.
    FadeUp,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    #[default]
    Linear,
    /// Fast at first, slowing as it arrives.
    Out,
}

fn whole() -> f64 {
    1.0
}

fn first_frame() -> f64 {
    0.033
}

fn is_whole(value: &f64) -> bool {
    *value == 1.0
}

/// How the picture comes in at the start of the clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub kind: OpeningKind,
    /// How long it takes, in seconds.
    pub seconds: f64,
    /// How tall it is when it starts, as a share of its full height (a band of 0.03, or a box of 0.3).
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub start_height: f64,
    /// And how wide.
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub start_width: f64,
    /// Seconds of black before it starts (a frame of it, usually).
    #[serde(default = "first_frame")]
    pub lead: f64,
    #[serde(default, skip_serializing_if = "plain")]
    pub ease: Ease,
}

fn fade_in() -> f64 {
    0.333
}

/// A card on black after the last line of the clip: a handle (text) or a logo (a picture file), or nothing (a hard cut to black).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndCard {
    /// How long it is held, in seconds.
    pub seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The full path of a picture (PNG, JPEG or WebP) for the middle of the card. Wins over `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The colour of the text, white when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// The card cuts in at once and its content fades in over this long; 0 for a static card.
    #[serde(default = "fade_in")]
    pub fade_in: f64,
    /// Its content fades away again over this long at the end of the card (with `fade_in`, one slow breath in and out); 0, as when not given, for content
    /// that stays to the last frame.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: f64,
    /// How the text is written: the caption style's title letters with a strong glow when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<CardLook>,
}

/// A look of its own for the text of an end card (`packages/captions/src/endcard.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardLook {
    /// A page's mark, as the reels end on: heavy upright letters across six tenths of the frame, with only a breath of glow.
    Mark,
}

/// Whether a number of seconds is none at all: such a fade is left out of the file.
pub(crate) fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

/// What is done at the clip's big moments (its punchlines, else its strongest line): `none` is nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emph {
    None,
    /// A quick zoom toward the face (the `zoom` effect).
    Zoom,
    /// A short camera shake (the `shake` effect).
    Shake,
    /// A laughing emoji pops up over the captions (the `sticker` effect).
    Laugh,
    /// A skull emoji pops up over the captions.
    Skull,
    /// The words of the moment are written as one glowing line low on the picture, in yellow and in red by turns, in place of their captions (an `emphasis`
    /// effect that says `line`).
    Line,
    /// The same, and a skull emoji pops up after the last of them.
    LineSkull,
}

/// What the picture does at its cuts. A clip with no choice has hard cuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cuts {
    /// A warm orange flare over the cut (drawn with the captions, `packages/captions/src/leak.ts`), where the picture jumps: a stretch cut out, another speaker,
    /// a push in on the face; one at the start when the clip has no cut.
    Leak,
    /// The picture before the cut blends into the one after it over four frames (`export/cuts.rs`). The captions stay as they are.
    Dissolve,
    /// The picture after the cut slides up from below over the one before it, fast and slowing (`export/cuts.rs`).
    Slide,
    /// One black frame at the cut (`export/cuts.rs`).
    Dip,
}

impl Cuts {
    /// Whether it is drawn with the captions (the others are drawn on the picture by the export, and by the studio's window).
    pub fn with_captions(self) -> bool {
        self == Cuts::Leak
    }
}

/// A "Follow for more" badge that slides up near the bottom of the picture, over the picture and above the captions, for the last seconds of the clip.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowBadge {
    /// What it says: "Follow for more" when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// How long it is on screen at the end of the clip, in seconds: 2 when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

/// The person's own mark on the picture for the whole clip: their logo (a small picture) or their handle (a small line of text), in a corner or at the
/// bottom in the middle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watermark {
    /// The full path of a picture (PNG with a see-through background is best; JPEG and WebP work).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// A line of text in place of the picture: the person's handle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Where it is: the top right corner when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<MarkPlace>,
}

impl Watermark {
    /// The person's logo where it always was.
    pub fn logo(image: impl Into<String>) -> Self {
        Self {
            image: Some(image.into()),
            text: None,
            place: None,
        }
    }
}

/// Where a watermark is (`packages/captions/src/moves.ts`, `MARK_PLACES`, has the same names). It moves along its edge of the frame toward the middle of
/// the height when the title, the captions or a face is where it would be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkPlace {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    BottomCentre,
}

impl MarkPlace {
    /// Whether it is at the top of the frame, where a headline and a news banner are.
    pub fn is_top(self) -> bool {
        matches!(self, MarkPlace::TopLeft | MarkPlace::TopRight)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ending {
    /// The clip fades to black over this long at its end, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<EndCard>,
    /// The sound (and only the sound) fades out over this long at the end, in seconds: a finish for a cut that would otherwise be a bare chop.
    /// The usual is a hundredth of a second, which only keeps the cut from clicking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_fade: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowBadge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<Watermark>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The preset it came from.
    pub name: String,
    #[serde(default)]
    pub captions: CaptionPlan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<Opening>,
    #[serde(default, skip_serializing_if = "plain_ending")]
    pub ending: Ending,
    /// How the people sit in the frame; the layout the clip was planned with when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Framing>,
    /// How the shots with two, three and four people in them are shown; as they always were when not given.
    #[serde(default, skip_serializing_if = "plain")]
    pub several: Several,
    /// How tall the video is (`9:16` when not given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Shape>,
    /// What shows behind the picture (the layout's own, black or blurred, when not given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<Background>,
    /// Padding round the picture, and rounded corners (edge to edge when not given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<Pad>,
    /// The music bed the preset suggested (a track or family and a level), kept as it was given; the bed itself is the clip's `music`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<Value>,
    /// What is done at the clip's big moments; the effects that make it are the clip's own `effects` (put there by the style).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emph: Option<Emph>,
    /// What the picture does at its cuts (a light leak), drawn with the captions; hard cuts when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuts: Option<Cuts>,
    /// A card or sticker the title goes on, in place of the headline (`title` is then not drawn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Template>,
    /// The speaker cut out of the picture with a line round them; as filmed when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout: Option<Cutout>,
    /// The clip opens with its best moment (the clip file's `best_moment`), then starts from its beginning. Whether it really does is `ClipFile::lead`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub best_first: bool,
}

fn plain_ending(ending: &Ending) -> bool {
    ending.fade_out.is_none()
        && ending.card.is_none()
        && ending.audio_fade.is_none()
        && ending.follow.is_none()
        && ending.logo.is_none()
}

/// The picture files an end card or a logo may be.
const PICTURE_TYPES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Whether `path` is the full path of a picture file of a kind the render reads.
pub fn is_picture_path(path: &str) -> bool {
    let known = std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| PICTURE_TYPES.contains(&extension.to_lowercase().as_str()));
    std::path::Path::new(path).is_absolute() && known
}

/// The longest a follow badge's text is, in characters, and how long it may be on screen, in seconds.
pub const FOLLOW_LONGEST: usize = 40;
pub const FOLLOW_SECONDS: std::ops::RangeInclusive<f64> = 0.8..=6.0;

impl ClipFile {
    /// How long the end card the clip's style gives it runs, in seconds; 0 for a clip with no card.
    pub fn end_card_seconds(&self) -> f64 {
        self.recipe
            .as_ref()
            .and_then(|recipe| recipe.ending.card.as_ref())
            .map_or(0.0, |card| card.seconds)
    }
}

impl EndCard {
    /// Whether the card has anything on it.
    pub fn has_content(&self) -> bool {
        self.text.is_some() || self.image.is_some()
    }
}

impl Recipe {
    /// What is wrong with the recipe, as the end of "the style settings are not right: ...".
    pub(super) fn fault(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("a recipe has no name".into());
        }
        if self
            .captions
            .words
            .is_some_and(|words| !(1..=8).contains(&words))
        {
            return Some("the number of caption words is not from 1 to 8".into());
        }
        if let Some(cutout) = &self.cutout {
            if !is_colour(&cutout.outline) || !(0.0..=0.9).contains(&cutout.dim) {
                return Some("the outline round the speaker has a colour that is not one, or a darkening that is not from 0 to 0.9".into());
            }
        }
        if !(-0.5..=0.5).contains(&self.captions.offset) {
            return Some("the caption offset is not from -0.5 to 0.5".into());
        }
        if let Some(Title::Sub { text, .. }) = &self.title {
            if text.trim().is_empty() || !one_line_within(text, SUB_LINE_LONGEST) {
                return Some(format!("the second line of the title is empty or longer than {SUB_LINE_LONGEST} characters"));
            }
        }
        if let Some(Title::Bar { text, emoji, .. }) = &self.title {
            if text.as_ref().is_some_and(|text| text.trim().is_empty()) {
                return Some("the title bar has an empty text".into());
            }
            let letters = |name: &str| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            };
            if emoji.as_ref().is_some_and(|name| !letters(name)) {
                return Some("the emoji of the title bar is not the name of a sticker".into());
            }
        }
        if let Some(fault) = self.template.as_ref().and_then(Template::fault) {
            return Some(fault);
        }
        if let Some(opening) = &self.opening {
            let share = |value: f64| value > 0.0 && value <= 1.0;
            if !(0.1..=5.0).contains(&opening.seconds)
                || !share(opening.start_height)
                || !share(opening.start_width)
                || !(0.0..=1.0).contains(&opening.lead)
            {
                return Some(
                    "the opening has a length or a start size that cannot be drawn".into(),
                );
            }
        }
        if self
            .ending
            .fade_out
            .is_some_and(|seconds| !(0.05..=3.0).contains(&seconds))
        {
            return Some("the fade out is not from 0.05 to 3 seconds".into());
        }
        if self
            .ending
            .audio_fade
            .is_some_and(|seconds| !(0.05..=0.6).contains(&seconds))
        {
            return Some("the sound's fade out is not from 0.05 to 0.6 seconds".into());
        }
        if let Some(card) = &self.ending.card {
            if !(0.1..=6.0).contains(&card.seconds) || !(0.0..=1.5).contains(&card.fade_in) {
                return Some(
                    "the end card is not from 0.1 to 6 seconds long, or fades in for too long"
                        .into(),
                );
            }
            if !(0.0..=1.5).contains(&card.fade_out) || card.fade_in + card.fade_out > card.seconds
            {
                return Some("the end card fades away for too long".into());
            }
            if card
                .text
                .as_ref()
                .is_some_and(|text| text.trim().is_empty() || text.chars().count() > 80)
            {
                return Some(
                    "the text of the end card is empty or longer than 80 characters".into(),
                );
            }
            if card
                .colour
                .as_ref()
                .is_some_and(|colour| !is_colour(colour))
            {
                return Some("the colour of the end card is not a colour such as #ffffff".into());
            }
            if card
                .image
                .as_ref()
                .is_some_and(|image| !is_picture_path(image))
            {
                return Some(
                    "the logo of the end card is not the full path of a PNG, JPEG or WebP file"
                        .into(),
                );
            }
        }
        if let Some(badge) = &self.ending.follow {
            if badge.text.as_ref().is_some_and(|text| {
                text.trim().is_empty() || !one_line_within(text, FOLLOW_LONGEST)
            }) {
                return Some(format!("the text of the follow badge is empty or longer than {FOLLOW_LONGEST} characters"));
            }
            if badge
                .seconds
                .is_some_and(|seconds| !FOLLOW_SECONDS.contains(&seconds))
            {
                return Some(format!(
                    "the follow badge is not on screen for {} to {} seconds",
                    FOLLOW_SECONDS.start(),
                    FOLLOW_SECONDS.end()
                ));
            }
        }
        if let Some(mark) = &self.ending.logo {
            if mark
                .image
                .as_ref()
                .is_some_and(|image| !is_picture_path(image))
            {
                return Some(
                    "the logo watermark is not the full path of a PNG, JPEG or WebP file".into(),
                );
            }
            if mark.text.as_ref().is_some_and(|text| {
                text.trim().is_empty() || !one_line_within(text, HANDLE_LONGEST)
            }) {
                return Some(format!(
                    "the text of the watermark is empty or longer than {HANDLE_LONGEST} characters"
                ));
            }
            if mark.image.is_some() == mark.text.is_some() {
                return Some("the watermark is not either a picture or a line of text".into());
            }
        }
        match &self.bg {
            Some(Background::Colour { colour }) if !is_colour(colour) => {
                return Some("the background colour is not a colour such as #1f3a5f".into());
            }
            Some(Background::Gradient { from, to }) if !is_colour(from) || !is_colour(to) => {
                return Some(
                    "a colour of the background gradient is not a colour such as #1f3a5f".into(),
                );
            }
            Some(Background::Image { file }) if !is_picture_path(file) => {
                return Some(
                    "the background picture is not the full path of a PNG, JPEG or WebP file"
                        .into(),
                );
            }
            _ => {}
        }
        None
    }

    /// How tall the video is.
    pub fn shape(&self) -> Shape {
        self.size.unwrap_or_default()
    }

    /// The padding round the picture.
    pub fn padding(&self) -> Pad {
        self.pad.unwrap_or_default()
    }

    /// Whether the captions are not on the empty canvas under the picture: there are none, or they are drawn over the picture (any place but `Below`).
    /// The solo picture then fills the whole frame, as there is nothing to keep room for.
    pub fn captions_on_picture(&self) -> bool {
        self.captions.off
            || self
                .captions
                .place
                .is_some_and(|place| place != CaptionPlace::Below)
    }

    /// Whether the look is drawn with the clip's matte (`crate::matte`: which pixels are the speaker): the speaker has a line round them, or the captions
    /// are on and go behind the speaker. The one place that says so: a look that needs the matte is added here (and to `drawsWithMatte` in
    /// `apps/desktop/src/lib/studio.ts`, which the guard file holds to this).
    pub fn draws_with_matte(&self) -> bool {
        self.cutout.is_some()
            || (!self.captions.off && self.captions.place == Some(CaptionPlace::Behind))
    }

    /// Whether the one-person picture fills the whole frame: the full-screen frame always does (its captions are on the picture, under the face), and a
    /// window's captions are over it when they are not under the picture.
    pub fn fills_frame(&self) -> bool {
        self.frame == Some(Framing::Solo) || self.captions_on_picture()
    }
}

impl ClipFile {
    /// How tall the video is: 9:16 unless the clip's style says another shape.
    pub fn shape(&self) -> Shape {
        self.recipe
            .as_ref()
            .map_or_else(Shape::default, Recipe::shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recipe(value: Value) -> Recipe {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_names_of_a_frame_and_a_padding_are_the_ones_a_clip_file_writes() {
        for frame in Framing::ALL {
            assert_eq!(serde_json::to_value(frame).unwrap(), json!(frame.name()));
            assert_eq!(Framing::from_name(frame.name()), Some(frame));
        }
        assert_eq!(Framing::from_name("sideways"), None);
        for pad in Pad::ALL {
            assert_eq!(serde_json::to_value(pad).unwrap(), json!(pad.name()));
        }
    }

    #[test]
    fn a_recipe_is_written_short_and_read_back() {
        let one = recipe(json!({
            "name": "podcast_punch",
            "captions": {"mode": "word", "words": 2, "position": "middle"},
            "title": {"mode": "bar", "emoji": "skull"},
            "opening": {"kind": "vertical_open", "seconds": 1.766, "start_height": 0.033},
            "ending": {"card": {"seconds": 1.85, "text": "@clipkit"}}
        }));
        assert_eq!(one.captions.mode, Some(CaptionMode::Word));
        assert_eq!(one.opening.as_ref().unwrap().lead, 0.033);
        assert_eq!(one.ending.card.as_ref().unwrap().fade_in, 0.333);
        assert_eq!(
            serde_json::from_str::<Recipe>(&serde_json::to_string(&one).unwrap()).unwrap(),
            one
        );
        assert_eq!(one.fault(), None);
        // The options of the studio: how the words come, where they sit, a title with a second line.
        let studio = recipe(json!({
            "name": "studio",
            "captions": {"anim": "popline", "place": "middle"},
            "title": {"mode": "sub", "text": "From the full episode"}
        }));
        assert_eq!(studio.captions.anim, Some(CaptionAnim::Popline));
        assert_eq!(studio.captions.place, Some(CaptionPlace::Middle));
        assert_eq!(
            studio.title,
            Some(Title::Sub {
                text: "From the full episode".into(),
                place: None
            })
        );
        assert_eq!(studio.fault(), None);
        assert_eq!(
            serde_json::from_str::<Recipe>(&serde_json::to_string(&studio).unwrap()).unwrap(),
            studio
        );
        assert!(serde_json::from_value::<Recipe>(
            json!({"name": "x", "captions": {"anim": "wobble"}})
        )
        .is_err());
        // The frame, shape, background and padding of the studio, and a clip's own shape.
        let framed = recipe(json!({
            "name": "studio",
            "frame": "pip",
            "size": "4:5",
            "bg": {"kind": "gradient", "from": "#2b1055", "to": "#7597de"},
            "pad": "rounded"
        }));
        assert_eq!(
            (framed.frame, framed.size, framed.pad),
            (
                Some(Framing::Pip),
                Some(Shape::Portrait),
                Some(Pad::Rounded)
            )
        );
        assert_eq!(framed.fault(), None);
        assert_eq!(
            (framed.shape().height(), framed.padding()),
            (1350, Pad::Rounded)
        );
        assert_eq!(
            serde_json::from_str::<Recipe>(&serde_json::to_string(&framed).unwrap()).unwrap(),
            framed
        );
        assert_eq!(
            (
                recipe(json!({"name": "x"})).shape(),
                recipe(json!({"name": "x"})).padding()
            ),
            (Shape::Tall, Pad::None)
        );
        assert_eq!(
            recipe(json!({"name": "x", "size": "1:1"})).shape().label(),
            "1:1"
        );
        assert!(serde_json::from_value::<Recipe>(json!({"name": "x", "size": "16:9"})).is_err());
        assert!(serde_json::from_value::<Recipe>(json!({"name": "x", "frame": "wobble"})).is_err());
        assert!(
            serde_json::from_value::<Recipe>(json!({"name": "x", "bg": {"kind": "video"}}))
                .is_err()
        );
        // What is not given is not written.
        assert_eq!(
            serde_json::to_value(recipe(json!({"name": "x"}))).unwrap(),
            json!({"name": "x", "captions": {}})
        );
        // A setting it does not know is refused.
        assert!(serde_json::from_value::<Recipe>(json!({"name": "x", "colour": 1})).is_err());
    }

    #[test]
    fn the_moves_of_the_studio_are_written_short_read_back_and_checked() {
        let moves = recipe(json!({
            "name": "studio",
            "emph": "zoom",
            "ending": {"follow": {"text": "Follow for more", "seconds": 2.0}, "logo": {"image": "/Users/me/logo.png"}}
        }));
        assert_eq!(moves.emph, Some(Emph::Zoom));
        assert_eq!(moves.ending.follow.as_ref().unwrap().seconds, Some(2.0));
        assert_eq!(
            moves.ending.logo.as_ref().unwrap().image.as_deref(),
            Some("/Users/me/logo.png")
        );
        assert_eq!(moves.fault(), None);
        assert_eq!(
            serde_json::from_str::<Recipe>(&serde_json::to_string(&moves).unwrap()).unwrap(),
            moves
        );
        // The badge may be left as it is (text and length are the usual), and a recipe that has none of it writes none of it.
        let usual = recipe(json!({"name": "x", "ending": {"follow": {}}}));
        assert_eq!(
            serde_json::to_value(&usual).unwrap(),
            json!({"name": "x", "captions": {}, "ending": {"follow": {}}})
        );
        assert_eq!(
            serde_json::to_value(recipe(json!({"name": "x", "emph": "none"}))).unwrap()["emph"],
            "none"
        );
        assert!(serde_json::from_value::<Recipe>(json!({"name": "x", "emph": "wobble"})).is_err());
        // A watermark is a picture or a line of text, one of them: with neither, or both, the recipe is refused when it is checked.
        assert!(recipe(json!({"name": "x", "ending": {"logo": {}}}))
            .fault()
            .is_some_and(|fault| fault.contains("watermark")));
        assert!(recipe(
            json!({"name": "x", "ending": {"logo": {"image": "/Users/me/logo.png", "text": "@me"}}})
        )
        .fault()
        .is_some());
        assert_eq!(
            recipe(
                json!({"name": "x", "ending": {"logo": {"text": "@me", "place": "bottom_centre"}}})
            )
            .fault(),
            None
        );
        assert!(serde_json::from_value::<Recipe>(
            json!({"name": "x", "ending": {"logo": {"text": "@me", "place": "middle"}}})
        )
        .is_err());
        assert!(serde_json::from_value::<Recipe>(
            json!({"name": "x", "title": {"mode": "bar", "place": "left"}})
        )
        .is_err());
        assert_eq!(
            serde_json::to_value(recipe(
                json!({"name": "x", "title": {"mode": "bar", "place": "middle"}})
            ))
            .unwrap()["title"],
            json!({"mode": "bar", "place": "middle"})
        );
        let empty = recipe(json!({"name": "x", "ending": {}}));
        assert_eq!(
            serde_json::to_value(&empty).unwrap(),
            json!({"name": "x", "captions": {}})
        );
    }

    #[test]
    fn a_recipe_that_cannot_be_drawn_is_named() {
        let fault = |value: Value| {
            recipe(
                json!({"name": "x"})
                    .as_object()
                    .unwrap()
                    .iter()
                    .chain(value.as_object().unwrap())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<serde_json::Map<_, _>>()
                    .into(),
            )
            .fault()
        };
        assert!(fault(json!({"captions": {"words": 20}}))
            .unwrap()
            .contains("caption words"));
        assert!(fault(json!({"title": {"mode": "sub", "text": " "}}))
            .unwrap()
            .contains("second line"));
        assert!(
            fault(json!({"opening": {"kind": "scale_up", "seconds": 0.0}}))
                .unwrap()
                .contains("opening")
        );
        assert!(fault(json!({"ending": {"fade_out": 9.0}}))
            .unwrap()
            .contains("fade out"));
        assert!(fault(json!({"ending": {"card": {"seconds": 99.0}}}))
            .unwrap()
            .contains("end card"));
        assert!(
            fault(json!({"ending": {"card": {"seconds": 1.0, "image": "relative.png"}}}))
                .unwrap()
                .contains("logo")
        );
        assert!(
            fault(json!({"ending": {"card": {"seconds": 1.0, "image": "/a/b.exe"}}}))
                .unwrap()
                .contains("logo")
        );
        assert!(
            fault(json!({"ending": {"card": {"seconds": 1.0, "colour": "red"}}}))
                .unwrap()
                .contains("colour")
        );
        assert!(fault(json!({"title": {"mode": "bar", "emoji": "../x"}}))
            .unwrap()
            .contains("sticker"));
        assert_eq!(
            fault(json!({"ending": {"card": {"seconds": 1.0, "image": "/a/b.PNG"}}})),
            None
        );
        assert!(fault(json!({"ending": {"follow": {"text": " "}}}))
            .unwrap()
            .contains("follow badge"));
        assert!(
            fault(json!({"ending": {"follow": {"text": "x".repeat(41)}}}))
                .unwrap()
                .contains("follow badge")
        );
        assert!(fault(json!({"ending": {"follow": {"seconds": 0.1}}}))
            .unwrap()
            .contains("on screen"));
        assert!(fault(json!({"ending": {"follow": {"seconds": 9.0}}}))
            .unwrap()
            .contains("on screen"));
        assert!(fault(json!({"ending": {"logo": {"image": "logo.png"}}}))
            .unwrap()
            .contains("watermark"));
        assert!(fault(json!({"ending": {"logo": {"image": "/a/b.gif"}}}))
            .unwrap()
            .contains("watermark"));
        assert_eq!(
            fault(
                json!({"ending": {"follow": {"text": "Folge uns", "seconds": 3.0}, "logo": {"image": "/a/b.png"}}})
            ),
            None
        );
        assert!(fault(json!({"bg": {"kind": "colour", "colour": "navy"}}))
            .unwrap()
            .contains("background colour"));
        assert!(
            fault(json!({"bg": {"kind": "gradient", "from": "#fff", "to": "blue"}}))
                .unwrap()
                .contains("gradient")
        );
        assert!(fault(json!({"bg": {"kind": "image", "file": "pic.jpg"}}))
            .unwrap()
            .contains("background picture"));
        assert!(fault(json!({"bg": {"kind": "image", "file": "/a/b.gif"}}))
            .unwrap()
            .contains("background picture"));
        assert_eq!(
            fault(json!({"bg": {"kind": "image", "file": "/a/b.webp"}})),
            None
        );
        assert_eq!(
            fault(
                json!({"bg": {"kind": "colour", "colour": "#1f3a5f"}, "size": "1:1", "pad": "padded", "frame": "trio"})
            ),
            None
        );
    }
}
