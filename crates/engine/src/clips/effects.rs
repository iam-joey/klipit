//! Effects: the things that make a clip look edited (a punch-in, a shake, a flash, a pop-up emoji, a colour look), kept
//! on the clip file as a list, each one `{kind, start, end, strength, params, source}`.
//!
//! * Times are seconds of the source video, like everything else in the clip file, so that cutting something out of the
//!   clip moves them along with the words and the sounds; the renderer reads them off the clip's own clock.
//! * `strength` is how much, from 0 to 1 (0.5 is the usual); each kind says what that means. `params` are the few extra
//!   settings a kind has, by name; a name the kind does not know is refused, so that a typo does not pass silently.
//! * `source` says who put it there: a person, or the rules that find the moments (`auto`). Planning again replaces only
//!   what it made itself.
//!
//! A cut is not an effect in this list: it changes which parts are kept, and the clip file already has that
//! ([`ClipFile::cut_range`]); the reason it records says whether a person or the rules cut it.
//!
//! Every change is an edit with a step on the file, so it can be undone, and a clip with no effects is written exactly
//! as before.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{ClipFile, CueSource, Cut, CutReason, Hide, SoundCue, Span};
use crate::problem::{Code, Problem};

/// The colour looks, by name.
pub const LOOKS: [&str; 8] = ["warm", "cool", "punchy", "bw", "film", "dark", "red", "teal"];

/// A stretch shorter than this is not worth keeping after a cut, in seconds.
const SHORTEST_PIECE: f64 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    /// A quick eased zoom toward the face, held, and eased out.
    Zoom,
    /// A slow creep toward the face over the stretch.
    PushIn,
    /// A short, subtle camera shake for a big moment.
    Shake,
    /// A white flash: a fading one, or (`mode` is `cut`) a hard one for a frame or two, as between shots of a montage.
    Flash,
    /// A fast sideways whip with motion blur: a transition between two parts.
    Whip,
    /// The words said in the stretch pop in the captions.
    Emphasis,
    /// An emoji that pops up and goes.
    Sticker,
    /// A thin bar along the edge that fills from the start of the stretch to its end.
    ProgressBar,
    /// A colour look over the stretch; `name` says which of [`LOOKS`].
    Look,
    /// The picture holds still on its first frame for the stretch while the sound goes on: a freeze frame on the payoff.
    Freeze,
    /// A few words in capitals that pop onto the picture and go, in the style's caption font: "HITS WALL", "WHO DID THAT?!".
    Pop,
}

impl EffectKind {
    pub const ALL: [EffectKind; 11] = [
        EffectKind::Zoom,
        EffectKind::PushIn,
        EffectKind::Shake,
        EffectKind::Flash,
        EffectKind::Whip,
        EffectKind::Emphasis,
        EffectKind::Sticker,
        EffectKind::ProgressBar,
        EffectKind::Look,
        EffectKind::Freeze,
        EffectKind::Pop,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EffectKind::Zoom => "zoom",
            EffectKind::PushIn => "push_in",
            EffectKind::Shake => "shake",
            EffectKind::Flash => "flash",
            EffectKind::Whip => "whip",
            EffectKind::Emphasis => "emphasis",
            EffectKind::Sticker => "sticker",
            EffectKind::ProgressBar => "progress_bar",
            EffectKind::Look => "look",
            EffectKind::Freeze => "freeze",
            EffectKind::Pop => "pop",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.name() == text)
            .ok_or_else(|| {
                bad(format!(
                    "\"{text}\" is not an effect. The effects are {}.",
                    Self::ALL.map(Self::name).join(", ")
                ))
            })
    }

    /// How long the effect lasts when only its start is given, in seconds. `None` for those that cover the whole clip.
    pub fn usual_seconds(self) -> Option<f64> {
        match self {
            EffectKind::Zoom => Some(1.0),
            EffectKind::PushIn => Some(4.0),
            EffectKind::Shake => Some(0.4),
            EffectKind::Flash => Some(0.3),
            EffectKind::Whip => Some(0.35),
            EffectKind::Emphasis => Some(0.5),
            EffectKind::Sticker => Some(1.4),
            EffectKind::Freeze => Some(0.45),
            EffectKind::Pop => Some(0.9),
            EffectKind::ProgressBar | EffectKind::Look => None,
        }
    }

    /// The settings the kind has, besides `strength` and the sound hook every kind has.
    fn params(self) -> &'static [&'static str] {
        match self {
            // Where it zooms toward, as [x, y] of the frame from 0 to 1; the face when not given.
            EffectKind::Zoom | EffectKind::PushIn => &["focus"],
            EffectKind::Shake => &[],
            // "left" or "right": which way the picture is whipped away.
            EffectKind::Whip => &["direction"],
            // "fade" (the usual) or "cut"; for a cut, how many frames of white (1 to 4, one when not given).
            EffectKind::Flash => &["mode", "frames"],
            // A colour such as "#ffe23d" (the style's keyword colour when not given), and how big the word gets (1.25). With `line` true the words said in
            // it are written as one glowing line low on the picture in that colour, in place of their captions.
            EffectKind::Emphasis => &["colour", "scale", "line"],
            // The name of the emoji (see the stickers folder of the captions), where its middle goes as [x, y] of the
            // frame (above the captions when not given) and how wide it is as a share of the frame's width.
            // `on` "chest" puts it under the biggest face in the picture, clear of every face and of the captions, when `at` does not say where; `glow` is the
            // colour of a soft glow round it.
            EffectKind::Sticker => &["emoji", "at", "size", "on", "glow"],
            EffectKind::ProgressBar => &["colour", "position"],
            EffectKind::Look => &["name"],
            EffectKind::Freeze => &[],
            // The words (one to three, in capitals), where their middle goes as [x, y] of the frame, how wide the biggest line may be as a
            // share of the frame's width, a colour, and a turn in degrees.
            EffectKind::Pop => &["text", "at", "size", "colour", "turn"],
        }
    }
}

/// Who put an effect on the clip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectSource {
    /// A person (or the command line): planning again keeps it.
    #[default]
    User,
    /// The rules that look at the moments of the clip.
    Auto,
}

impl EffectSource {
    fn is_user(&self) -> bool {
        *self == EffectSource::User
    }
}

fn usual_strength() -> f64 {
    0.5
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub kind: EffectKind,
    /// Seconds of the source video.
    pub start: f64,
    pub end: f64,
    /// From 0 to 1: how much. What it means is the kind's own.
    #[serde(default = "usual_strength")]
    pub strength: f64,
    /// The kind's settings, by name. Besides those the kind lists, every kind may have a sound hook: `sfx`, the name of
    /// a sound in the sound library that plays with the effect, and `sfx_volume`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "EffectSource::is_user")]
    pub source: EffectSource,
}

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

impl Effect {
    pub fn new(kind: EffectKind, start: f64, end: f64) -> Self {
        Self {
            kind,
            start,
            end,
            strength: usual_strength(),
            params: BTreeMap::new(),
            source: EffectSource::User,
        }
    }

    pub fn with(mut self, name: &str, value: Value) -> Self {
        self.params.insert(name.to_string(), value);
        self
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.params.get(name).and_then(Value::as_f64)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.params.get(name).and_then(Value::as_str)
    }

    /// A pair of numbers such as `[0.5, 0.3]`.
    pub fn point(&self, name: &str) -> Option<(f64, f64)> {
        let pair = self.params.get(name)?.as_array()?;
        Some((pair.first()?.as_f64()?, pair.get(1)?.as_f64()?))
    }

    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }

    /// The sound that plays with the effect, if it has one: its moment is the start, or the middle of a whip, which
    /// changes the picture halfway.
    pub fn cue(&self) -> Option<SoundCue> {
        let at = match self.kind {
            EffectKind::Whip => (self.start + self.end) / 2.0,
            _ => self.start,
        };
        let mut cue = SoundCue::new(at, self.text("sfx")?, CueSource::Auto);
        cue.volume = self.number("sfx_volume").unwrap_or(1.0);
        Some(cue)
    }

    /// What is wrong with the effect, as the end of "that effect is not right: ...".
    pub(crate) fn fault(&self, duration: f64) -> Option<String> {
        let kind = self.kind.name();
        if !(self.start.is_finite() && self.end.is_finite())
            || self.start < 0.0
            || self.end > duration
        {
            return Some(format!("a {kind} is outside the video"));
        }
        if self.end <= self.start {
            return Some(format!("a {kind} ends before it starts"));
        }
        if !(0.05..=1.0).contains(&self.strength) {
            return Some(format!("a {kind} has a strength outside 0.05 to 1"));
        }
        let known = self.kind.params();
        if let Some(name) = self.params.keys().find(|name| {
            !known.contains(&name.as_str()) && !["sfx", "sfx_volume"].contains(&name.as_str())
        }) {
            return Some(format!(
                "a {kind} has a setting \"{name}\" that it does not know (it has {})",
                if known.is_empty() {
                    "only sfx and sfx_volume".to_string()
                } else {
                    known.join(", ")
                }
            ));
        }
        let point = |name: &str| self.params.get(name).map(|_| self.point(name));
        let unit =
            |value: (f64, f64)| (0.0..=1.0).contains(&value.0) && (0.0..=1.0).contains(&value.1);
        for name in ["focus", "at"] {
            if point(name).is_some_and(|found| !found.is_some_and(unit)) {
                return Some(format!(
                    "the {name} of a {kind} is not a pair of numbers from 0 to 1"
                ));
            }
        }
        if self
            .params
            .get("sfx")
            .is_some_and(|name| !name.as_str().is_some_and(|name| !name.trim().is_empty()))
        {
            return Some(format!("the sound of a {kind} has no name"));
        }
        if self.params.get("sfx_volume").is_some_and(|volume| {
            !volume
                .as_f64()
                .is_some_and(|volume| (0.0..=2.0).contains(&volume))
        }) {
            return Some(format!("the sound volume of a {kind} is not from 0 to 2"));
        }
        for name in ["scale", "size"] {
            if self.params.get(name).is_some_and(|value| {
                !value
                    .as_f64()
                    .is_some_and(|value| (0.05..=3.0).contains(&value))
            }) {
                return Some(format!(
                    "the {name} of a {kind} is not a number from 0.05 to 3"
                ));
            }
        }
        if self
            .params
            .get("colour")
            .is_some_and(|colour| !colour.as_str().is_some_and(is_colour))
        {
            return Some(format!(
                "the colour of a {kind} is not a colour such as #ffe23d"
            ));
        }
        match self.kind {
            EffectKind::Flash => {
                if self
                    .params
                    .get("mode")
                    .is_some_and(|mode| !matches!(mode.as_str(), Some("fade" | "cut")))
                {
                    return Some("the mode of a flash is fade or cut".into());
                }
                if self.params.get("frames").is_some_and(|frames| {
                    !frames
                        .as_u64()
                        .is_some_and(|frames| (1..=4).contains(&frames))
                }) {
                    return Some("the frames of a flash are a whole number from 1 to 4".into());
                }
            }
            EffectKind::Whip => {
                if self
                    .params
                    .get("direction")
                    .is_some_and(|way| !matches!(way.as_str(), Some("left" | "right")))
                {
                    return Some("the direction of a whip is left or right".into());
                }
            }
            EffectKind::Sticker => {
                if !self.text("emoji").is_some_and(|name| {
                    !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                }) {
                    return Some("a sticker needs the name of an emoji".into());
                }
            }
            EffectKind::Pop => {
                if !self.text("text").is_some_and(|text| {
                    let words = text.split_whitespace().count();
                    (1..=4).contains(&words) && text.chars().count() <= 40
                }) {
                    return Some("a pop needs one to four words of text".into());
                }
                if self.params.get("turn").is_some_and(|turn| !turn.as_f64().is_some_and(|turn| turn.abs() <= 30.0)) {
                    return Some("the turn of a pop is a number of degrees from -30 to 30".into());
                }
            }
            EffectKind::ProgressBar => {
                if self
                    .params
                    .get("position")
                    .is_some_and(|place| !matches!(place.as_str(), Some("top" | "bottom")))
                {
                    return Some("the position of a progress bar is top or bottom".into());
                }
            }
            EffectKind::Look if !self.text("name").is_some_and(|name| LOOKS.contains(&name)) => {
                return Some(format!("a look needs a name: {}", LOOKS.join(", ")));
            }
            _ => {}
        }
        None
    }
}

/// `#rgb` or `#rrggbb`.
pub fn is_colour(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

/// What is wrong with the list as a whole: effects that cannot share the picture.
pub(super) fn list_fault(effects: &[Effect]) -> Option<String> {
    let overlap = |a: &Effect, b: &Effect| a.start < b.end && b.start < a.end;
    let camera = |effect: &&Effect| matches!(effect.kind, EffectKind::Zoom | EffectKind::PushIn);
    for (index, a) in effects.iter().enumerate() {
        for b in &effects[index + 1..] {
            let (one, two) = (camera(&a), camera(&b));
            if one && two && overlap(a, b) {
                return Some("two zooms overlap".into());
            }
            if a.kind == EffectKind::Look && b.kind == EffectKind::Look && overlap(a, b) {
                return Some("two colour looks overlap".into());
            }
            if a.kind == EffectKind::Freeze && b.kind == EffectKind::Freeze && overlap(a, b) {
                return Some("two freeze frames overlap".into());
            }
        }
    }
    (effects
        .iter()
        .filter(|effect| effect.kind == EffectKind::ProgressBar)
        .count()
        > 1)
    .then(|| "a clip has one progress bar at most".into())
}

fn sorted(mut effects: Vec<Effect>) -> Vec<Effect> {
    effects.sort_by(|a, b| a.start.total_cmp(&b.start));
    effects
}

impl ClipFile {
    /// The place `/effects` and what it is to say for these effects, in the order the clip keeps them: for an edit that changes it with other places.
    pub fn effects_place(&self, effects: Vec<Effect>) -> Result<(String, Option<Value>)> {
        let value = if effects.is_empty() {
            None
        } else {
            Some(serde_json::to_value(sorted(effects))?)
        };
        Ok(("/effects".into(), value))
    }

    fn set_effects(&mut self, effects: Vec<Effect>) -> Result<()> {
        let place = self.effects_place(effects)?;
        self.edit(vec![place])
    }

    /// Puts an effect on the clip, as one edit that can be undone.
    pub fn add_effect(&mut self, effect: Effect) -> Result<()> {
        let mut effects = self.effects.clone();
        effects.push(effect);
        self.set_effects(effects)
    }

    /// Takes away the effect with this number (counted from 0, in the order the clip lists them).
    pub fn remove_effect(&mut self, index: usize) -> Result<Effect> {
        let mut effects = self.effects.clone();
        if index >= effects.len() {
            return Err(bad(format!(
                "This clip has {} effects, so there is no number {index}.",
                effects.len()
            )));
        }
        let gone = effects.remove(index);
        self.set_effects(effects)?;
        Ok(gone)
    }

    /// Replaces every effect of the clip with `effects`, as one edit.
    pub fn replace_effects(&mut self, effects: Vec<Effect>) -> Result<()> {
        self.set_effects(effects)
    }

    /// Replaces the effects `source` put on the clip (those of the other source stay), as one edit: planning again.
    pub fn replace_effects_from(&mut self, source: EffectSource, made: Vec<Effect>) -> Result<()> {
        let mut effects: Vec<Effect> = self
            .effects
            .iter()
            .filter(|effect| effect.source != source)
            .cloned()
            .collect();
        effects.extend(made);
        self.set_effects(effects)
    }

    /// Gives the clip this colour look over the whole clip, replacing any look it had (`None` takes the look away).
    pub fn set_look(&mut self, name: Option<&str>) -> Result<()> {
        let mut effects: Vec<Effect> = self
            .effects
            .iter()
            .filter(|effect| effect.kind != EffectKind::Look)
            .cloned()
            .collect();
        if let Some(name) = name {
            let (start, end) = (self.kept[0].start, self.kept[self.kept.len() - 1].end);
            effects.push(Effect::new(EffectKind::Look, start, end).with("name", json!(name)));
        }
        self.set_effects(effects)
    }

    /// Takes the stretch `start` to `end` (seconds of the source video) out of the clip: the dead air, or what is wrong
    /// with a sentence. It is one edit that can be undone, and it changes only what is kept and the cuts between the
    /// kept parts: the words, the parts, the zooms, the sounds and these effects keep their places in the source
    /// video, so everything after the cut stays in step with the picture and the sound. `reason` says who cut it.
    pub fn cut_range(&mut self, start: f64, end: f64, reason: CutReason) -> Result<()> {
        if !(start.is_finite() && end.is_finite()) || end <= start {
            return Err(bad("A cut must end after it starts."));
        }
        if !self
            .kept
            .iter()
            .any(|span| span.start < end && start < span.end)
        {
            return Err(bad(format!(
                "There is nothing to cut between {start:.2} and {end:.2}: that stretch is not in the clip."
            )));
        }
        // Each kept part, with what is left of it; the cuts between the parts that were not touched stay as they were.
        let mut kept: Vec<Span> = Vec::new();
        let mut cuts: Vec<Cut> = Vec::new();
        for (index, span) in self.kept.iter().enumerate() {
            let pieces = [
                Span {
                    start: span.start,
                    end: span.end.min(start),
                },
                Span {
                    start: span.start.max(end),
                    end: span.end,
                },
            ];
            for piece in pieces
                .into_iter()
                .filter(|piece| piece.seconds() >= SHORTEST_PIECE)
            {
                if let Some(last) = kept.last() {
                    let untouched = index > 0
                        && piece.start == span.start
                        && last.end == self.kept[index - 1].end;
                    cuts.push(if untouched {
                        self.cuts[index - 1].clone()
                    } else {
                        self.new_cut(last.end, piece.start, reason)
                    });
                }
                kept.push(piece);
            }
        }
        if kept.is_empty() {
            return Err(bad("That would cut the whole clip."));
        }
        self.edit(vec![
            ("/kept".into(), Some(serde_json::to_value(&kept)?)),
            ("/cuts".into(), Some(serde_json::to_value(&cuts)?)),
        ])
    }

    /// A cut between `from` and `to`, with the room it may move in: from the end of the word before to the start of the word after.
    fn new_cut(&self, from: f64, to: f64, reason: CutReason) -> Cut {
        let earliest = self
            .words
            .iter()
            .filter(|word| word.end <= from + 1e-6)
            .map(|word| word.end)
            .fold(f64::MIN, f64::max);
        let latest = self
            .words
            .iter()
            .filter(|word| word.start >= to - 1e-6)
            .map(|word| word.start)
            .fold(f64::MAX, f64::min);
        Cut {
            reason,
            earliest: earliest.clamp(self.kept[0].start, from),
            latest: latest.clamp(to, self.video.duration),
            hide: Hide::Zoom,
        }
    }

    /// The effects that are drawn by the captions program (emphasis and stickers) rather than by the render.
    pub fn caption_effects(&self) -> Vec<&Effect> {
        self.effects
            .iter()
            .filter(|effect| matches!(effect.kind, EffectKind::Emphasis | EffectKind::Sticker | EffectKind::Pop))
            .collect()
    }

    /// The sounds the effects bring with them (those that have a `sfx` setting), on the source video's clock.
    pub fn effect_cues(&self) -> Vec<SoundCue> {
        self.effects.iter().filter_map(Effect::cue).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::super::{load, save, Timeline};
    use super::*;
    use crate::process::scratch;

    fn zoom(start: f64, end: f64) -> Effect {
        Effect::new(EffectKind::Zoom, start, end)
    }

    #[test]
    fn a_pop_needs_one_to_four_words_a_freeze_and_a_red_look_are_known_and_two_freezes_may_not_overlap() {
        let pop = |text: &str| Effect::new(EffectKind::Pop, 11.0, 12.0).with("text", json!(text));
        assert_eq!(pop("HITS WALL").fault(100.0), None);
        assert!(pop("").fault(100.0).unwrap().contains("a pop needs"));
        assert!(pop("ONE TWO THREE FOUR FIVE").fault(100.0).unwrap().contains("a pop needs"));
        assert!(pop("HITS WALL").with("turn", json!(80)).fault(100.0).unwrap().contains("turn"));
        assert!(pop("X").with("at", json!([0.5, 0.5])).with("size", json!(0.8)).fault(100.0).is_none());
        assert_eq!(Effect::new(EffectKind::Look, 1.0, 2.0).with("name", json!("red")).fault(100.0), None);
        assert_eq!(EffectKind::parse("freeze").unwrap(), EffectKind::Freeze);
        assert!(list_fault(&[Effect::new(EffectKind::Freeze, 1.0, 1.5), Effect::new(EffectKind::Freeze, 1.4, 1.9)]).unwrap().contains("freeze"));
        assert!(list_fault(&[Effect::new(EffectKind::Freeze, 1.0, 1.5), Effect::new(EffectKind::Freeze, 1.5, 1.9)]).is_none());
        // A pop is drawn by the captions library, a freeze by the render.
        let mut clip = made();
        clip.effects = vec![pop("HITS"), Effect::new(EffectKind::Freeze, 12.0, 12.4)];
        assert_eq!(clip.caption_effects().len(), 1);
    }

    #[test]
    fn an_effect_is_one_edit_and_undo_gives_back_exactly_the_same_file() {
        let folder = scratch("effects-undo");
        let (path, clip) = (folder.join("clip.json"), made());
        save(&path, &clip).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        // A clip with no effects is written without the place for them: old files stay as they were.
        assert!(!before.contains("effects"));

        let mut session = super::super::Session::new(load(&path).unwrap());
        session
            .edit(vec![(
                "/effects".into(),
                Some(serde_json::to_value(vec![zoom(11.0, 12.0)]).unwrap()),
            )])
            .unwrap();
        session
            .clip
            .add_effect(Effect::new(EffectKind::Flash, 10.0, 10.3))
            .unwrap();
        session.clip.set_look(Some("warm")).unwrap();
        session.clip.cut_range(11.2, 11.6, CutReason::Hand).unwrap();
        assert_eq!(session.clip.effects.len(), 3);
        assert_eq!(session.clip.steps.len(), 4);
        for _ in 0..4 {
            assert!(session.undo().unwrap());
        }
        save(&path, &session.clip).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

        // And forward again.
        assert!(session.redo().unwrap());
        assert_eq!(session.clip.effects.len(), 1);
    }

    #[test]
    fn effects_are_kept_in_order_and_taken_away_by_number() {
        let mut clip = made();
        clip.add_effect(zoom(12.0, 12.5)).unwrap();
        clip.add_effect(Effect::new(EffectKind::Shake, 10.0, 10.4))
            .unwrap();
        assert_eq!(
            clip.effects.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [EffectKind::Shake, EffectKind::Zoom]
        );
        assert_eq!(clip.remove_effect(0).unwrap().kind, EffectKind::Shake);
        assert_eq!(clip.effects.len(), 1);
        assert_eq!(
            Problem::of(&clip.remove_effect(5).unwrap_err()).code,
            Code::BadInput
        );
        clip.remove_effect(0).unwrap();
        assert!(clip.effects.is_empty());
    }

    #[test]
    fn a_flash_is_a_fade_or_a_cut_of_one_to_four_frames() {
        let mut clip = made();
        let flash = |mode: Option<Value>, frames: Option<Value>| {
            let mut effect = Effect::new(EffectKind::Flash, 11.0, 11.3);
            if let Some(mode) = mode {
                effect = effect.with("mode", mode);
            }
            if let Some(frames) = frames {
                effect = effect.with("frames", frames);
            }
            effect
        };
        for good in [flash(None, None), flash(Some(json!("fade")), None), flash(Some(json!("cut")), Some(json!(2)))] {
            clip.add_effect(good).unwrap();
            clip.undo().unwrap();
        }
        for bad in [flash(Some(json!("dissolve")), None), flash(Some(json!("cut")), Some(json!(0))), flash(Some(json!("cut")), Some(json!(9))), flash(Some(json!("cut")), Some(json!(1.5)))] {
            assert!(clip.add_effect(bad).is_err());
        }
        assert!(clip.effects.is_empty());
    }

    #[test]
    fn an_effect_that_cannot_be_drawn_is_refused_whole() {
        let mut clip = made();
        let original = clip.clone();
        let sticker = Effect::new(EffectKind::Sticker, 11.0, 12.0);
        let refused = [
            (zoom(12.0, 11.0), "ends before it starts"),
            (zoom(-1.0, 2.0), "outside the video"),
            (
                zoom(11.0, 12.0).with("colour", json!("red")),
                "does not know",
            ),
            (zoom(11.0, 12.0).with("focus", json!([2.0, 0.5])), "0 to 1"),
            (
                Effect {
                    strength: 3.0,
                    ..zoom(11.0, 12.0)
                },
                "strength",
            ),
            (sticker.clone(), "needs the name of an emoji"),
            (
                sticker.with("emoji", json!("../fire")),
                "needs the name of an emoji",
            ),
            (
                Effect::new(EffectKind::Look, 10.0, 12.0).with("name", json!("sepia")),
                "needs a name",
            ),
            (
                Effect::new(EffectKind::Whip, 10.0, 10.4).with("direction", json!("up")),
                "left or right",
            ),
            (
                Effect::new(EffectKind::Emphasis, 11.0, 11.4).with("colour", json!("#12")),
                "not a colour",
            ),
            (zoom(11.0, 12.0).with("sfx", json!(" ")), "no name"),
        ];
        for (effect, reason) in refused {
            let message = Problem::of(&clip.add_effect(effect.clone()).unwrap_err()).message;
            assert!(message.contains(reason), "{effect:?}: {message}");
            assert_eq!(clip, original);
        }
        // Zooms cannot overlap; a shake can lie over a zoom.
        clip.add_effect(zoom(11.0, 12.0)).unwrap();
        let message = Problem::of(
            &clip
                .add_effect(Effect::new(EffectKind::PushIn, 11.5, 13.0))
                .unwrap_err(),
        )
        .message;
        assert!(message.contains("two zooms overlap"), "{message}");
        clip.add_effect(Effect::new(EffectKind::Shake, 11.5, 11.9))
            .unwrap();
    }

    #[test]
    fn a_clip_file_with_effects_is_read_back_and_an_unknown_kind_is_refused() {
        let folder = scratch("effects-file");
        let (path, mut clip) = (folder.join("clip.json"), made());
        clip.add_effect(zoom(11.0, 12.0).with("focus", json!([0.5, 0.3])))
            .unwrap();
        save(&path, &clip).unwrap();
        assert_eq!(load(&path).unwrap().effects, clip.effects);
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\"zoom\"", "\"sparkle\"");
        std::fs::write(&path, text).unwrap();
        assert!(load(&path).is_err());
        assert_eq!(EffectKind::parse("push_in").unwrap(), EffectKind::PushIn);
        assert!(EffectKind::parse("sparkle").is_err());
    }

    #[test]
    fn a_cut_takes_the_range_out_of_the_kept_parts_and_makes_a_cut_between_the_pieces() {
        let mut clip = made();
        // Kept: 9.88-10.42, 10.88-12.62, 14.88-16.12.
        let before = clip.seconds();
        clip.cut_range(11.5, 12.0, CutReason::Pause).unwrap();
        assert_eq!(clip.kept.len(), 4);
        assert_eq!((clip.kept[1].end, clip.kept[2].start), (11.5, 12.0));
        assert!((clip.seconds() - (before - 0.5)).abs() < 1e-9);
        assert_eq!(clip.cuts.len(), 3);
        // The old cuts are where they were; the new one is a pause, between the words around it.
        assert_eq!(clip.cuts[0], made().cuts[0]);
        assert_eq!(clip.cuts[2], made().cuts[1]);
        assert_eq!(clip.cuts[1].reason, CutReason::Pause);
        let cut = &clip.cuts[1];
        assert!(cut.earliest <= 11.5 && cut.latest >= 12.0);
        assert_eq!(clip.steps.len(), 1);
        clip.undo().unwrap();
        assert_eq!(clip, made());
    }

    #[test]
    fn a_cut_over_an_old_cut_replaces_it_and_a_cut_of_everything_is_refused() {
        let mut clip = made();
        // Over the gap between the first two parts and a bit of each.
        clip.cut_range(10.2, 11.2, CutReason::Hand).unwrap();
        assert_eq!(clip.kept.len(), 3);
        assert_eq!((clip.kept[0].end, clip.kept[1].start), (10.2, 11.2));
        assert_eq!(clip.cuts[0].reason, CutReason::Hand);
        // Only the end part is left of the clip's start: a sliver too small to keep goes with the cut.
        let mut clip = made();
        clip.cut_range(9.0, 10.35, CutReason::Hand).unwrap();
        assert_eq!(clip.kept[0].start, 10.88);
        assert_eq!(clip.kept.len(), 2);

        let mut clip = made();
        let original = clip.clone();
        for (start, end) in [(0.0, 5.0), (12.0, 11.0), (9.0, 17.0)] {
            assert!(
                clip.cut_range(start, end, CutReason::Hand).is_err(),
                "{start}-{end}"
            );
            assert_eq!(clip, original);
        }
    }

    #[test]
    fn after_a_cut_what_is_in_the_source_stays_with_its_picture() {
        let mut clip = made();
        clip.add_effect(zoom(15.0, 15.8)).unwrap();
        let (words, effect) = (clip.words.clone(), clip.effects.clone());
        let at = |clip: &ClipFile, source| Timeline::new(clip).clip_time(source).unwrap();
        let (word_before, zoom_before) = (at(&clip, 15.0), at(&clip, 15.8));
        clip.cut_range(11.2, 12.0, CutReason::Pause).unwrap();
        // Everything after the cut moves 0.8 seconds earlier on the clip's clock, all together.
        assert_eq!((clip.words.clone(), clip.effects.clone()), (words, effect));
        assert!((at(&clip, 15.0) - (word_before - 0.8)).abs() < 1e-9);
        assert!((at(&clip, 15.8) - (zoom_before - 0.8)).abs() < 1e-9);
        // What came before it did not move, and what was cut has no moment.
        assert!((at(&clip, 10.0) - 0.12).abs() < 1e-9);
        assert_eq!(Timeline::new(&clip).clip_time(11.6), None);
    }

    #[test]
    fn a_look_is_one_for_the_whole_clip_and_the_sound_hook_makes_a_cue() {
        let mut clip = made();
        clip.set_look(Some("film")).unwrap();
        clip.set_look(Some("warm")).unwrap();
        assert_eq!(clip.effects.len(), 1);
        assert_eq!(clip.effects[0].text("name"), Some("warm"));
        assert_eq!((clip.effects[0].start, clip.effects[0].end), (9.88, 16.12));
        clip.set_look(None).unwrap();
        assert!(clip.effects.is_empty());

        clip.add_effect(Effect::new(EffectKind::Whip, 12.0, 12.4).with("sfx", json!("whoosh")))
            .unwrap();
        clip.add_effect(zoom(11.0, 11.5)).unwrap();
        let cues = clip.effect_cues();
        assert_eq!(cues.len(), 1);
        assert_eq!(
            (cues[0].name.as_str(), cues[0].by),
            ("whoosh", CueSource::Auto)
        );
        assert!((cues[0].at - 12.2).abs() < 1e-9, "the middle of the whip");
    }

    #[test]
    fn planning_again_replaces_only_what_the_rules_made() {
        let mut clip = made();
        let mut auto = zoom(11.0, 11.5);
        auto.source = EffectSource::Auto;
        clip.add_effect(auto).unwrap();
        clip.add_effect(Effect::new(EffectKind::Shake, 10.0, 10.3))
            .unwrap();
        clip.replace_effects_from(
            EffectSource::Auto,
            vec![Effect {
                source: EffectSource::Auto,
                ..zoom(15.0, 15.5)
            }],
        )
        .unwrap();
        assert_eq!(
            clip.effects
                .iter()
                .map(|e| (e.kind, e.source))
                .collect::<Vec<_>>(),
            [
                (EffectKind::Shake, EffectSource::User),
                (EffectKind::Zoom, EffectSource::Auto)
            ]
        );
        assert_eq!(clip.effects[1].start, 15.0);
    }
}
