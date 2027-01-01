//! Motion moments: a few seconds of drawing over the picture (a keyword beside the speaker, a counting number, a meter,
//! a typed quote, a big emoji), `motion` of the edit document, lowered. The captions program draws them
//! (`packages/captions/src/motion.ts`); the engine only carries them to it, held to the limits of `packages/editdoc`.

use serde::{Deserialize, Serialize};

use super::ClipFile;

/// The most motion moments of a clip file, and the longest each is (`validate.ts`, `MOST_MOTION` and `MOTION_SECONDS`).
pub const MOST_MOTION: usize = 12;
pub const MOTION_SECONDS: f64 = 10.0;
/// What may be written before and after a counted number (`validate.ts`).
pub const MOTION_PREFIXES: [&str; 3] = ["$", "€", "£"];
pub const MOTION_SUFFIXES: [&str; 6] = ["%", "x", "+", "K", "M", "B"];
/// The stickers a `pop` may be (`packages/captions/stickers/index.json`).
pub const STICKERS: [&str; 18] = [
    "clap", "crying", "exclamation", "eyes", "fire", "heart", "hundred", "laughing", "mindblown", "money", "question", "raised-hands", "rocket",
    "shocked", "skull", "surprised", "thinking", "zap",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionKind {
    SideText,
    Count,
    Gauge,
    Quote,
    Pop,
}

impl MotionKind {
    /// The most characters of its words.
    pub fn most_text(self) -> usize {
        match self {
            Self::SideText => 40,
            Self::Count | Self::Gauge => 30,
            Self::Quote => 140,
            Self::Pop => 0,
        }
    }
}

/// How a video's graphics are designed: one look, one accent colour and one pair of fonts for all of it (`motionStyle` of the edit
/// document). The accent also colours the captions' key words, and the pair's first font is theirs too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionStyle {
    pub look: Look,
    pub accent: Accent,
    pub fonts: FontPair,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Captions only: no graphics.
    Clean,
    /// A small label for each point of the talk.
    Chapters,
    /// Labels, numbers and meters in the room beside the speaker.
    Stage,
}

impl Look {
    /// The kinds of moment the planner may pick for a video of this look.
    pub fn kinds(self) -> &'static [MotionKind] {
        match self {
            Self::Clean => &[],
            Self::Chapters => &[MotionKind::SideText],
            Self::Stage => &[MotionKind::SideText, MotionKind::Count, MotionKind::Gauge],
        }
    }
}

/// A pair of the fonts that come with the captions (`FONT_PAIRS` in `packages/captions/src/pairs.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontPair {
    Bold,
    Editorial,
    Rounded,
}

impl FontPair {
    /// The font of the big words, which the captions and the title are written in too.
    pub fn display(self) -> &'static str {
        match self {
            Self::Bold => "League Gothic",
            Self::Editorial => "Gelasio Bold",
            Self::Rounded => "Nunito Sans ExtraBold",
        }
    }
}

/// A colour written "#rrggbb", or "#rgb" as the edit document also takes it (written back in six digits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Accent(u32);

impl TryFrom<String> for Accent {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.strip_prefix('#')
            .filter(|hex| matches!(hex.len(), 3 | 6) && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(|hex| if hex.len() == 3 { hex.chars().flat_map(|digit| [digit, digit]).collect() } else { hex.to_string() })
            .and_then(|hex| u32::from_str_radix(&hex, 16).ok())
            .map(Self)
            .ok_or("a colour is written #rgb or #rrggbb")
    }
}

impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        format!("#{:06x}", accent.0)
    }
}

impl Accent {
    /// The yellow of the captions' key words.
    pub const YELLOW: Self = Self(0xff_e2_3d);
}

impl super::ClipFile {
    /// Whether this is a whole recording made tight ("Edit my video"), not a clip picked out of it. Its title is only its
    /// file's name.
    pub fn whole(&self) -> bool {
        self.recipe.as_ref().is_some_and(|recipe| recipe.name == "edit")
    }

    /// Whether this is "Edit my video" in the clean look: its zooms are punch-ins of its own, not the ones that hide jump cuts.
    pub fn clean(&self) -> bool {
        self.whole() && self.motion_style.is_some_and(|style| style.look == Look::Clean)
    }
}

/// The most characters of the small line under a side text.
pub const MOTION_SUB: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub kind: MotionKind,
    /// The stretch of the source video it is drawn over, as an effect's.
    pub start: f64,
    pub end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

/// Whether `text` is one line of 1 to `most` characters.
fn line(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= most && !text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// Whether it holds what its kind draws, and nothing it does not.
fn good(motion: &Motion) -> bool {
    use MotionKind::*;
    let Motion { kind, start, end, text, sub, value, prefix, suffix, emoji } = motion;
    let times = start.is_finite() && end.is_finite() && *start >= 0.0 && end > start && end - start <= MOTION_SECONDS + 1e-6;
    let words = text.as_deref().is_none_or(|text| line(text, kind.most_text())) && sub.as_deref().is_none_or(|sub| *kind == SideText && line(sub, MOTION_SUB));
    let number = match kind {
        Count => value.is_some_and(|value| (0.0..=1e12).contains(&value)),
        Gauge => value.is_some_and(|value| (0.0..=100.0).contains(&value)),
        _ => value.is_none(),
    };
    let around = (prefix.is_none() && suffix.is_none())
        || (*kind == Count && prefix.as_deref().is_none_or(|one| MOTION_PREFIXES.contains(&one)) && suffix.as_deref().is_none_or(|one| MOTION_SUFFIXES.contains(&one)));
    let sticker = match kind {
        Pop => emoji.as_deref().is_some_and(|emoji| STICKERS.contains(&emoji)),
        _ => emoji.is_none(),
    };
    let needed = !matches!(kind, SideText | Quote) || text.is_some();
    times && words && number && around && sticker && needed
}

/// What is wrong with the clip's motion moments.
pub(super) fn fault(clip: &ClipFile) -> Option<String> {
    let motion = &clip.motion;
    if motion.len() > MOST_MOTION {
        return Some(format!("a clip has at most {MOST_MOTION} motion moments"));
    }
    if !motion.iter().all(good) {
        return Some("a motion moment is not one it can show".into());
    }
    motion
        .iter()
        .enumerate()
        .any(|(n, one)| motion[..n].iter().any(|other| one.start < other.end - 1e-6 && other.start < one.end - 1e-6))
        .then(|| "two motion moments are on at once".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(kind: MotionKind, start: f64) -> Motion {
        use MotionKind::*;
        Motion {
            kind,
            start,
            end: start + 2.0,
            text: matches!(kind, SideText | Quote).then(|| "Win or die".into()),
            sub: None,
            value: matches!(kind, Count | Gauge).then_some(75.0),
            prefix: None,
            suffix: None,
            emoji: (kind == Pop).then(|| "fire".into()),
        }
    }

    #[test]
    fn moments_are_held_to_the_limits_of_the_edit_document_and_one_at_a_time() {
        use MotionKind::*;
        let mut clip = crate::clips::tests::made();
        let mut fault_of = |motion: Vec<Motion>| {
            clip.motion = motion;
            fault(&clip)
        };
        assert_eq!(fault_of([SideText, Count, Gauge, Quote, Pop].iter().enumerate().map(|(n, &kind)| moment(kind, n as f64 * 2.0)).collect()), None);
        assert!(fault_of(vec![moment(Pop, 1.0), moment(Gauge, 2.0)]).unwrap().contains("at once"));
        assert!(fault_of((0..13).map(|n| moment(Pop, n as f64 * 3.0)).collect()).is_some());
        for bad in [
            Motion { text: None, ..moment(Quote, 1.0) },
            Motion { text: Some("x".repeat(41)), ..moment(SideText, 1.0) },
            Motion { text: Some("one\ntwo".into()), ..moment(Quote, 1.0) },
            Motion { sub: Some("no".into()), ..moment(Quote, 1.0) },
            Motion { value: Some(101.0), ..moment(Gauge, 1.0) },
            Motion { value: None, ..moment(Count, 1.0) },
            Motion { value: Some(f64::NAN), ..moment(Count, 1.0) },
            Motion { prefix: Some("http://".into()), ..moment(Count, 1.0) },
            Motion { emoji: Some("../../etc".into()), ..moment(Pop, 1.0) },
            Motion { end: 12.5, ..moment(Pop, 1.0) },
            Motion { end: 1.0, ..moment(Pop, 1.0) },
        ] {
            assert!(fault_of(vec![bad.clone()]).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn a_style_is_read_from_its_words_and_its_fonts_are_the_captions_ones() {
        let style: MotionStyle = serde_json::from_value(serde_json::json!({"look": "stage", "accent": "#FFE23D", "fonts": "editorial"})).unwrap();
        assert_eq!(serde_json::to_value(style).unwrap(), serde_json::json!({"look": "stage", "accent": "#ffe23d", "fonts": "editorial"}));
        assert_eq!(String::from(Accent::try_from("#0Fa".to_string()).unwrap()), "#00ffaa");
        for bad in ["ffe23d", "#ffff", "#ffe23g", "#+fe23d", "#+ff", "red"] {
            assert!(Accent::try_from(bad.to_string()).is_err(), "{bad}");
        }
        let pairs = include_str!("../../../../packages/captions/src/pairs.ts");
        for (name, pair) in [("bold", FontPair::Bold), ("editorial", FontPair::Editorial), ("rounded", FontPair::Rounded)] {
            assert!(pairs.contains(&format!("{name}: ['{}'", pair.display())), "{name}");
        }
    }

    #[test]
    fn the_stickers_are_the_captions_ones() {
        let index: serde_json::Value = serde_json::from_str(include_str!("../../../../packages/captions/stickers/index.json")).unwrap();
        let mut names: Vec<&str> = index.as_object().unwrap().keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, STICKERS);
    }
}
