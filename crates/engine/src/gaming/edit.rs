//! The edit of a gaming clip: named recipes (`edits.json`: raw, sting, freeze-hit, punch-shake, reveal) chosen per clip from the kind of
//! moment it is, which put sounds, freezes, punch-ins, tints, word pops and an emoji where the clip's own beats are.
//!
//! The reels the founder points at (and the study's recipes R4 to R6) are edited: a hit on the punchline, a freeze and a hit on a fail, a
//! punch-in and a shake on rage, a record scratch before a reveal, a word or two popped onto the game. The beats come from the picker (the
//! joke's line and its times; the clip's payoff) and the rules are the data file's. What is fixed here, in code, is how a step becomes a cue
//! or an effect:
//!
//! * a sound is never started over the words of the joke's line (it moves to just after the last word) and never closer than 0.6 s to
//!   another; at most three sounds go on a clip, the earlier steps winning; a sound the library has no stand-in for is left out;
//! * a pop goes in the game panel (below the title box, above the game's own subtitles), a punch-in aims at the face (the render's own rule);
//! * nothing is put outside the kept part of the clip, nor in its last 0.4 s.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clips::{ClipFile, CueSource, Effect, EffectKind, EffectSource, SoundCue, Timeline};
use crate::picks::{Joke, JokeKind};
use crate::sounds::{Kind, Library};

/// The built-in recipes: the set a preset names with `"edits": "gaming"`.
const BUILT_IN: &str = include_str!("edits.json");
/// The name of the built-in set.
pub const GAMING: &str = "gaming";
/// The most sounds a clip gets, and the least between two of them, in seconds.
pub const MOST_SOUNDS: usize = 3;
pub const MIN_GAP: f64 = 0.6;
/// Nothing starts in the last this-many seconds of a clip, or in the first 0.15.
const END_ROOM: f64 = 0.4;
/// Just after the last word of a line: the sound waits this long, so that it is a beat and not on the word.
const AFTER_WORD: f64 = 0.05;

/// Where in the clip a step is, as seconds from one of its marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    ClipStart,
    JokeStart,
    JokeEnd,
    /// The beat the clip is built for: the end of the joke's line when the humour is in the words, else the reaction's peak.
    Payoff,
    ClipEnd,
}

/// One or several names: the first the library has is the sound; the choice among several is by the clip, so that a run of clips does not
/// all end on the same hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Names {
    One(String),
    Several(Vec<String>),
}

impl Names {
    fn list(&self) -> Vec<&str> {
        match self {
            Names::One(name) => vec![name.as_str()],
            Names::Several(names) => names.iter().map(String::as_str).collect(),
        }
    }
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundStep {
    pub name: Names,
    /// What stands in when the library has none of the names: the first sound of this kind (or its stand-in: see `Kind::fallback`).
    pub kind: Kind,
    #[serde(default = "one")]
    pub volume: f64,
    /// Allowed to start over the joke's own words (a riser building into them).
    #[serde(default)]
    pub over_words: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectStep {
    pub kind: String,
    /// Seconds; the kind's usual length when not given.
    #[serde(default)]
    pub length: Option<f64>,
    #[serde(default)]
    pub strength: Option<f64>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// For a pop: `$pop` (the model's words for the beat), `$line_words` (the joke's own line, in groups of three words timed to when
    /// they are said), or words of the recipe's own.
    #[serde(default)]
    pub text: Option<String>,
}

/// When a step applies; every condition given must hold.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    /// The model rates the joke at least this high (an air horn is for a joke that really landed).
    #[serde(default)]
    pub laugh_at_least: Option<u8>,
    /// `hi` (the clip is Hindi or Hinglish) or `not_hi`.
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub at: Anchor,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub sound: Option<SoundStep>,
    #[serde(default)]
    pub effect: Option<EffectStep>,
    #[serde(default)]
    pub when: When,
}

/// How a clip of the recipe is finished, so that its end is a finish and not a bare chop: the last frame held (with a sound, a tape stop or a
/// boom) when the clip ends in a quiet moment, else the sound fades out over `fade`. Either way the clip has already been ended on a finished
/// beat (see `gaming::shape`); this is the finish on top.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    /// Hold the last frame for this long, in seconds (0.3 to 0.5), when nobody speaks in the last 0.35 s.
    #[serde(default)]
    pub hold: Option<f64>,
    /// The sound the hold starts with.
    #[serde(default)]
    pub sound: Option<SoundStep>,
    /// Fade the sound out over this long at the end (0.1 to 0.25) when the clip is not held.
    #[serde(default)]
    pub fade: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub label: String,
    pub description: String,
    /// The kinds of joke (`picks::JokeKind` names) this recipe is for.
    #[serde(rename = "for", default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// How the clip is finished.
    #[serde(default)]
    pub ending: Option<Finish>,
}

/// A set of recipes by name, in the order of the names.
pub type Set = BTreeMap<String, Recipe>;

/// The built-in set.
pub fn built_in() -> Set {
    serde_json::from_str(BUILT_IN).expect("the built-in edit recipes read")
}

/// What a recipe puts on a clip.
#[derive(Debug, Default, PartialEq)]
pub struct Planned {
    /// The recipe's name.
    pub name: String,
    /// The effects, as the rules' own (`auto`).
    pub effects: Vec<Effect>,
    /// The sounds: cues from the recipe, on the source video's clock.
    pub cues: Vec<SoundCue>,
    /// How the clip is finished: "hold" (the last frame held, with a sound) or "fade" (the sound fades out); `None` for a recipe with no finish.
    pub ending: Option<&'static str>,
    /// The fade of the sound at the end, in seconds, when the ending is a fade.
    pub audio_fade: Option<f64>,
}

/// The name of the recipe for a clip: the one asked for (when the set has it), else the one whose `for` has the clip's kind of joke, else
/// by its category (a funny or hot-take clip is a sting, a fail is a freeze, a freakout is rage, a discovery is a reveal).
pub fn choose<'a>(set: &'a Set, clip: &ClipFile, asked: Option<&str>) -> Option<&'a str> {
    if let Some(name) = asked {
        return set.get_key_value(name).map(|(name, _)| name.as_str());
    }
    let card = clip.scorecard.as_ref()?;
    if let Some(joke) = &card.joke {
        if let Some((name, _)) = set.iter().find(|(_, recipe)| recipe.kinds.iter().any(|kind| kind == joke.kind.name())) {
            return Some(name.as_str());
        }
    }
    use crate::picks::Category;
    let by_category = match card.category? {
        Category::Funny | Category::HotTake => JokeKind::Joke,
        Category::Fail => JokeKind::Fail,
        Category::Freakout => JokeKind::Rage,
        Category::Discovery | Category::FirstReaction => JokeKind::Reaction,
    };
    set.iter()
        .find(|(_, recipe)| recipe.kinds.iter().any(|kind| kind == by_category.name()))
        .map(|(name, _)| name.as_str())
}

/// A small number from the clip's name and a step's place, so that the choice among several sounds is the clip's and the same every time.
fn pick_index(id: &str, step: usize, of: usize) -> usize {
    let mut hash: u64 = 1469598103934665603;
    for byte in id.bytes().chain([step as u8]) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(1099511628211);
    }
    (hash % of.max(1) as u64) as usize
}

/// Where the beats of the clip are, in seconds of the source video.
struct Marks {
    clip_start: f64,
    clip_end: f64,
    joke: Option<(f64, f64)>,
    payoff: f64,
    hindi: bool,
    laugh: u8,
}

fn marks_of(clip: &ClipFile) -> Marks {
    let (clip_start, clip_end) = (clip.kept[0].start, clip.kept[clip.kept.len() - 1].end);
    let joke = clip.scorecard.as_ref().and_then(|card| card.joke.as_ref());
    let line = joke.filter(|joke| joke.end > joke.start).map(|joke| (joke.start, joke.end));
    let verbal = joke.is_some_and(|joke| matches!(joke.kind, JokeKind::Joke | JokeKind::Roast | JokeKind::Wordplay | JokeKind::Sarcasm));
    let peak = clip
        .scorecard
        .as_ref()
        .and_then(|card| card.peak_at)
        .map(|share| clip_start + f64::from(share) * (clip_end - clip_start));
    // A joke that is in the words has its payoff where its line ends; the rest, where the reaction peaks (or the line's end, with no peak).
    let payoff = match (verbal, line, peak) {
        (true, Some((_, end)), _) => end,
        (_, _, Some(peak)) => peak,
        (_, Some((_, end)), None) => end,
        _ => clip_start + 0.6 * (clip_end - clip_start),
    };
    Marks {
        clip_start,
        clip_end,
        joke: line,
        payoff,
        hindi: clip.video.language == crate::speech::hindi::HINDI,
        laugh: joke.map_or(0, |joke| joke.laugh),
    }
}

fn anchor_time(marks: &Marks, anchor: Anchor) -> Option<f64> {
    match anchor {
        Anchor::ClipStart => Some(marks.clip_start),
        Anchor::ClipEnd => Some(marks.clip_end),
        Anchor::Payoff => Some(marks.payoff),
        Anchor::JokeStart => marks.joke.map(|(start, _)| start).or(Some(marks.payoff)),
        Anchor::JokeEnd => marks.joke.map(|(_, end)| end).or(Some(marks.payoff)),
    }
}

fn holds(when: &When, marks: &Marks) -> bool {
    when.laugh_at_least.is_none_or(|least| marks.laugh >= least)
        && match when.language.as_deref() {
            Some("hi") => marks.hindi,
            Some("not_hi") => !marks.hindi,
            _ => true,
        }
}

/// The middle of a pop or an emoji on the frame, as shares of its width and height: the game panel, below the title box and above the game's
/// own subtitles (which sit in the lower part of the panel). `right` puts it toward the right edge, for an emoji.
fn spot(clip: &ClipFile, at: f64, right: bool) -> (f64, f64) {
    let canvas = (1080.0, 1920.0);
    let part = clip.parts.iter().rev().find(|part| part.start <= at + 1e-6).or(clip.parts.first());
    let settings = part.and_then(|part| clip.layout_settings.get(&part.layout));
    let rect = |piece: &str| -> Option<(f64, f64, f64, f64)> {
        let area = settings?.get("placement")?.get(piece)?;
        Some((area.get("x")?.as_f64()?, area.get("y")?.as_f64()?, area.get("width")?.as_f64()?, area.get("height")?.as_f64()?))
    };
    let game = rect("game").or_else(|| rect("picture"));
    let title_bottom = settings
        .and_then(|settings| settings.get("safe_zones")?.get("title"))
        .and_then(|zone| Some(zone.get("y")?.as_f64()? + zone.get("height")?.as_f64()?));
    let (x, y) = match game {
        Some((_, top, _, height)) => {
            let wanted = top + 0.2 * height;
            (0.5, title_bottom.map_or(wanted, |bottom| wanted.max(bottom + 150.0)).min(top + 0.45 * height))
        }
        None => (0.5, 0.5 * canvas.1),
    };
    let x = if right { 0.82 } else { x };
    (x, y / canvas.1)
}

/// The words of `line` (the clip's words inside the joke) in groups of at most three, each with when it is first said and when it has been
/// said, in seconds of the source video.
fn line_groups(clip: &ClipFile, start: f64, end: f64) -> Vec<(String, f64, f64)> {
    let inside: Vec<_> = clip.words.iter().filter(|word| word.start >= start - 0.01 && word.end <= end + 0.01 && crate::clips::caption(word).is_some()).collect();
    inside
        .chunks(3)
        .map(|group| {
            let text: Vec<&str> = group.iter().filter_map(|word| crate::clips::caption(word)).collect();
            (text.join(" "), group[0].start, group[group.len() - 1].end)
        })
        .collect()
}

/// What the recipe `name` of `set` puts on `clip`, for `library`. `emoji` is the sticker the title ends with (its name), `None` for no sticker.
pub fn plan(clip: &ClipFile, library: &Library, set: &Set, asked: Option<&str>, emoji: Option<&str>) -> Planned {
    let Some(name) = choose(set, clip, asked) else {
        return Planned::default();
    };
    let recipe = &set[name];
    let marks = marks_of(clip);
    let timeline = Timeline::new(clip);
    let joke: Option<&Joke> = clip.scorecard.as_ref().and_then(|card| card.joke.as_ref());
    let room = |time: f64| time.clamp(marks.clip_start + 0.15, (marks.clip_end - END_ROOM).max(marks.clip_start + 0.15));
    let mut sounds: Vec<(usize, f64, SoundCue)> = Vec::new();
    let mut effects: Vec<Effect> = Vec::new();
    for (number, step) in recipe.steps.iter().enumerate() {
        if !holds(&step.when, &marks) {
            continue;
        }
        let Some(base) = anchor_time(&marks, step.at) else {
            continue;
        };
        let mut at = room(base + step.offset);
        if let Some(sound) = &step.sound {
            // A sound never starts over the words of the joke's line: it waits for the last word to end.
            if let (false, Some((from, to))) = (sound.over_words, marks.joke) {
                if at > from + 0.05 && at < to {
                    at = room(to + AFTER_WORD);
                }
            }
            let names = sound.name.list();
            let start = pick_index(&clip.id, number, names.len());
            // The chosen name first, then the rest in order, then the kind.
            let chosen = (0..names.len())
                .map(|offset| names[(start + offset) % names.len()])
                .find_map(|name| library.find(name))
                .or_else(|| library.pick("", sound.kind));
            if let Some(found) = chosen {
                if timeline.clip_time(at).is_some() {
                    let mut cue = SoundCue::new(at, found.name.clone(), CueSource::Recipe);
                    cue.volume = sound.volume;
                    sounds.push((number, at, cue));
                }
            }
        }
        if let Some(step_effect) = &step.effect {
            let Ok(kind) = EffectKind::parse(&step_effect.kind) else {
                continue;
            };
            let length = step_effect.length.or_else(|| kind.usual_seconds()).unwrap_or(0.5);
            let mut made: Vec<Effect> = Vec::new();
            match kind {
                EffectKind::Pop => {
                    let text = step_effect.text.as_deref().unwrap_or("$pop");
                    let place = spot(clip, at, false);
                    if text == "$line_words" {
                        // The joke's own line, big, group by group as it is said: the punchline is verbal and the captions are off.
                        if let Some((from, to)) = marks.joke {
                            let groups = line_groups(clip, from, to);
                            for (index, (words, first, last)) in groups.iter().enumerate() {
                                let until = groups.get(index + 1).map_or(last + 0.3, |next| (last + 0.3).min(next.1));
                                let mut effect = Effect::new(kind, *first, until.min(marks.clip_end));
                                effect.params.insert("text".into(), json!(words.to_uppercase()));
                                effect.params.insert("at".into(), json!([place.0, place.1]));
                                effect.params.insert("size".into(), json!(0.86));
                                made.push(effect);
                            }
                        }
                    } else {
                        let words = if text == "$pop" { joke.map(|joke| joke.pop.clone()).unwrap_or_default() } else { text.to_string() };
                        if !words.trim().is_empty() {
                            let mut effect = Effect::new(kind, at, at + length);
                            effect.params.insert("text".into(), json!(words));
                            effect.params.insert("at".into(), json!([place.0, place.1]));
                            // A slight turn, as slapped on; alternating by the clip.
                            effect.params.insert("turn".into(), json!(if pick_index(&clip.id, number, 2) == 0 { -4.0 } else { 4.0 }));
                            made.push(effect);
                        }
                    }
                }
                EffectKind::Sticker => {
                    if let Some(emoji) = emoji {
                        let place = spot(clip, at, true);
                        let mut effect = Effect::new(kind, at, at + length);
                        effect.params.insert("emoji".into(), json!(emoji));
                        effect.params.insert("at".into(), json!([place.0, place.1]));
                        effect.params.insert("size".into(), json!(0.2));
                        made.push(effect);
                    }
                }
                _ => {
                    let mut effect = Effect::new(kind, at, at + length);
                    if let Some(strength) = step_effect.strength {
                        effect.strength = strength;
                    }
                    effect.params.extend(step_effect.params.clone());
                    made.push(effect);
                }
            }
            for mut effect in made {
                effect.end = effect.end.min(marks.clip_end - 0.05);
                if effect.end - effect.start >= 0.1 && timeline.clip_span(effect.start, effect.end).is_some() && effect.start >= marks.clip_start {
                    effect.source = EffectSource::Auto;
                    effects.push(effect);
                }
            }
        }
    }
    // At most three sounds, the recipe's earlier steps first, none closer than MIN_GAP to one that is kept: when two collide the later gives way.
    sounds.sort_by(|a, b| a.0.cmp(&b.0));
    let mut kept: Vec<(f64, SoundCue)> = Vec::new();
    for (_, at, cue) in sounds {
        let start = crate::sounds::starts(&cue, library, &timeline).unwrap_or(at);
        if kept.len() < MOST_SOUNDS && kept.iter().all(|(other, _)| (other - start).abs() >= MIN_GAP) {
            kept.push((start, cue));
        }
    }
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    effects.sort_by(|a, b| a.start.total_cmp(&b.start));
    // One freeze and one look at a time, and no two zooms over each other (the clip file refuses them).
    let mut clean: Vec<Effect> = Vec::new();
    for effect in effects {
        let clash = clean.iter().any(|other| {
            let same = other.kind == effect.kind && matches!(effect.kind, EffectKind::Freeze | EffectKind::Look | EffectKind::Zoom | EffectKind::PushIn);
            same && other.start < effect.end && effect.start < other.end
        });
        if !clash {
            clean.push(effect);
        }
    }
    let mut cues: Vec<SoundCue> = kept.into_iter().map(|(_, cue)| cue).collect();
    // The finish: a clip that ends in a quiet moment (nobody speaks in its last third of a second) can have its last frame held with a sound;
    // any other gets its sound faded out over a fifth of a second. Either way the cut is not bare.
    let (mut ending, mut audio_fade) = (None, None);
    if let Some(finish) = &recipe.ending {
        // The hold fills the quiet after the last word (never over it): at most `hold` (0.3 to 0.5 s) and at least 0.3 s of quiet is needed.
        let last_word = clip.words.iter().filter(|word| word.start < marks.clip_end).map(|word| word.end).fold(f64::MIN, f64::max);
        let quiet = marks.clip_end - last_word;
        let hold = finish.hold.map(|hold| hold.clamp(0.3, 0.5).min(quiet)).filter(|hold| *hold >= 0.3 && cues.len() < MOST_SOUNDS);
        let start = hold.map(|hold| marks.clip_end - hold);
        let clash = start.is_some_and(|start| effects_clash(&clean, start, marks.clip_end));
        if let (Some(_), Some(start), false) = (hold, start, clash) {
            let mut freeze = Effect::new(EffectKind::Freeze, start, marks.clip_end - 0.02);
            freeze.source = EffectSource::Auto;
            clean.push(freeze);
            if let Some(sound) = &finish.sound {
                let names = sound.name.list();
                let first = pick_index(&clip.id, 99, names.len());
                let found = (0..names.len()).map(|offset| names[(first + offset) % names.len()]).find_map(|name| library.find(name)).or_else(|| library.pick("", sound.kind));
                if let Some(found) = found {
                    let mut cue = SoundCue::new(start, found.name.clone(), CueSource::Recipe);
                    cue.volume = sound.volume;
                    let moment = crate::sounds::starts(&cue, library, &timeline).unwrap_or(start);
                    if cues.iter().all(|other| (crate::sounds::starts(other, library, &timeline).unwrap_or(other.at) - moment).abs() >= MIN_GAP) {
                        cues.push(cue);
                    }
                }
            }
            ending = Some("hold");
        } else {
            ending = Some("fade");
            audio_fade = Some(finish.fade.unwrap_or(0.2).clamp(0.1, 0.25));
        }
    }
    clean.sort_by(|a, b| a.start.total_cmp(&b.start));
    Planned { name: name.to_string(), effects: clean, cues, ending, audio_fade }
}

/// Whether a freeze from `start` to `end` runs into one of `effects`.
fn effects_clash(effects: &[Effect], start: f64, end: f64) -> bool {
    effects.iter().any(|other| other.kind == EffectKind::Freeze && other.start < end && start < other.end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{ClipWord, Span};
    use crate::picks::Category;

    fn library() -> Library {
        Library::starter().unwrap()
    }

    /// A 24 s clip with a joke line said from 18 to 20.5 s of the stream and its words.
    fn clip(kind: JokeKind, hindi: bool) -> ClipFile {
        let mut clip = made();
        clip.id = "5-test".into();
        clip.kept = vec![Span { start: 10.0, end: 34.0 }];
        clip.cuts.clear();
        clip.video.duration = 100.0;
        clip.video.language = if hindi { "hi" } else { "en" }.into();
        let said = ["so", "he", "drove", "into", "the", "wall", "again"];
        clip.words = said
            .iter()
            .enumerate()
            .map(|(i, text)| ClipWord { text: (*text).into(), start: 18.0 + i as f64 * 0.4, end: 18.0 + i as f64 * 0.4 + 0.35, confidence: 1.0, fix: None })
            .collect();
        let card = clip.scorecard.as_mut().unwrap();
        card.category = Some(Category::Funny);
        card.peak_at = Some(0.5);
        card.joke = Some(Joke { kind, line: "drove into the wall again".into(), why: "he hits the same wall".into(), laugh: 8, pop: "HITS WALL".into(), on_screen: String::new(), start: 18.8, end: 20.75 });
        clip
    }

    fn names(planned: &Planned) -> Vec<&str> {
        planned.cues.iter().map(|cue| cue.name.as_str()).collect()
    }

    #[test]
    fn the_recipe_is_chosen_from_the_kind_of_joke_and_every_kind_has_one_and_raw_has_none_of_them() {
        let set = built_in();
        for kind in JokeKind::ALL.iter().filter(|kind| **kind != JokeKind::None) {
            let found = set.iter().filter(|(_, recipe)| recipe.kinds.iter().any(|name| name == kind.name())).count();
            assert_eq!(found, 1, "{kind:?}");
        }
        for (kind, name) in [(JokeKind::Roast, "sting"), (JokeKind::Fail, "freeze-hit"), (JokeKind::Absurd, "freeze-hit"), (JokeKind::Rage, "punch-shake"), (JokeKind::Reaction, "reveal")] {
            assert_eq!(choose(&set, &clip(kind, false), None), Some(name));
        }
        assert_eq!(choose(&set, &clip(JokeKind::Fail, false), Some("raw")), Some("raw"));
        assert_eq!(choose(&set, &clip(JokeKind::Fail, false), Some("nope")), None);
        let mut bare = clip(JokeKind::Roast, false);
        bare.scorecard.as_mut().unwrap().joke = None;
        bare.scorecard.as_mut().unwrap().category = Some(Category::Fail);
        assert_eq!(choose(&set, &bare, None), Some("freeze-hit"));
        let planned = plan(&clip(JokeKind::Fail, false), &library(), &set, Some("raw"), Some("skull"));
        assert!(planned.cues.is_empty() && planned.effects.is_empty() && planned.name == "raw");
    }

    #[test]
    fn a_sting_lands_after_the_last_word_of_the_line_never_over_it_and_pops_words_in_the_game_panel() {
        let clip = clip(JokeKind::Roast, false);
        let planned = plan(&clip, &library(), &built_in(), None, Some("laughing"));
        assert_eq!(planned.name, "sting");
        // The hit is on the boom of the starter set (a recipe written for meme sounds still plays), a beat after the line's end at 20.75.
        let hit = &planned.cues[0];
        assert!(hit.at >= 20.75 + AFTER_WORD - 1e-9 && hit.at < 21.0, "{}", hit.at);
        assert_eq!(hit.by, CueSource::Recipe);
        assert!(planned.cues.len() <= MOST_SOUNDS);
        let pop = planned.effects.iter().find(|effect| effect.kind == EffectKind::Pop).unwrap();
        assert_eq!(pop.text("text"), Some("HITS WALL"));
        let (x, y) = pop.point("at").unwrap();
        assert!((x - 0.5).abs() < 1e-9 && y > 0.3 && y < 0.95, "{y}");
        assert!(planned.effects.iter().any(|effect| effect.kind == EffectKind::Zoom && (effect.start - 20.81).abs() < 1e-6));
        assert!(planned.effects.iter().any(|effect| effect.kind == EffectKind::Sticker && effect.text("emoji") == Some("laughing")));
        assert!(planned.effects.iter().all(|effect| effect.source == EffectSource::Auto && effect.fault(100.0).is_none()), "{:?}", planned.effects);
        // A sound put by the recipe on the words themselves is moved to the end of the line.
        let mut set = built_in();
        set.get_mut("sting").unwrap().steps[0].offset = -1.0;
        let over = plan(&clip, &library(), &set, None, None);
        assert!(over.cues[0].at >= 20.75, "{}", over.cues[0].at);
    }

    #[test]
    fn at_most_three_sounds_none_closer_than_six_tenths_and_the_earlier_step_wins_a_clash() {
        let clip = clip(JokeKind::Fail, false);
        let planned = plan(&clip, &library(), &built_in(), None, Some("skull"));
        assert!(planned.cues.len() <= MOST_SOUNDS);
        let library = library();
        let timeline = Timeline::new(&clip);
        let starts: Vec<f64> = planned.cues.iter().map(|cue| crate::sounds::starts(cue, &library, &timeline).unwrap()).collect();
        assert!(starts.windows(2).all(|pair| pair[1] - pair[0] >= MIN_GAP - 1e-9), "{starts:?}");
        // The freeze is half a second on the payoff, with a tint and a punch-in over it.
        let freeze = planned.effects.iter().find(|effect| effect.kind == EffectKind::Freeze).unwrap();
        assert!((freeze.seconds() - 0.45).abs() < 1e-9 && (freeze.start - 22.0).abs() < 1e-6, "{freeze:?}");
        assert!(planned.effects.iter().any(|effect| effect.kind == EffectKind::Look && effect.text("name") == Some("bw")));
        // A recipe that asks for five sounds at once gets three.
        let mut crowded = built_in();
        crowded.get_mut("freeze-hit").unwrap().steps = (0..5)
            .map(|n| Step { at: Anchor::Payoff, offset: n as f64 * 0.7, sound: Some(SoundStep { name: Names::One("boom".into()), kind: Kind::Boom, volume: 1.0, over_words: true }), effect: None, when: When::default() })
            .collect();
        assert_eq!(plan(&clip, &library, &crowded, None, None).cues.len(), MOST_SOUNDS);
    }

    #[test]
    fn rage_gets_the_shake_the_red_and_the_flash_and_nothing_starts_in_the_last_fraction_of_the_clip() {
        let clip = clip(JokeKind::Rage, false);
        let planned = plan(&clip, &library(), &built_in(), None, None);
        let kinds: Vec<EffectKind> = planned.effects.iter().map(|effect| effect.kind).collect();
        for wanted in [EffectKind::Zoom, EffectKind::Shake, EffectKind::Look, EffectKind::Flash, EffectKind::Pop] {
            assert!(kinds.contains(&wanted), "{wanted:?} in {kinds:?}");
        }
        assert!(planned.effects.iter().find(|effect| effect.kind == EffectKind::Look).unwrap().text("name") == Some("red"));
        // No emoji given: no sticker.
        assert!(!kinds.contains(&EffectKind::Sticker));
        let mut late = clip.clone();
        late.scorecard.as_mut().unwrap().peak_at = Some(1.0);
        late.scorecard.as_mut().unwrap().joke = None;
        let planned = plan(&late, &library(), &built_in(), Some("punch-shake"), None);
        assert!(planned.effects.iter().chain([]).all(|effect| effect.start <= 34.0 - END_ROOM + 1e-6 && effect.end < 34.0), "{:?}", planned.effects);
        assert!(planned.cues.iter().all(|cue| cue.at <= 34.0 - END_ROOM + 1e-6));
    }

    #[test]
    fn a_hindi_joke_is_shown_as_its_own_words_in_groups_of_three_timed_to_when_they_are_said_and_an_english_one_is_not() {
        let hindi = clip(JokeKind::Roast, true);
        let planned = plan(&hindi, &library(), &built_in(), None, None);
        let pops: Vec<&Effect> = planned.effects.iter().filter(|effect| effect.kind == EffectKind::Pop).collect();
        // "drove into the wall again" is five words: a group of three and a group of two, the first as it starts to be said.
        assert_eq!(pops.len(), 2, "{pops:?}");
        assert_eq!(pops[0].text("text"), Some("DROVE INTO THE"));
        assert_eq!(pops[1].text("text"), Some("WALL AGAIN"));
        assert!((pops[0].start - 18.8).abs() < 1e-6 && pops[0].end <= pops[1].start + 1e-9);
        let english = plan(&clip(JokeKind::Roast, false), &library(), &built_in(), None, None);
        assert!(english.effects.iter().filter(|effect| effect.kind == EffectKind::Pop).all(|effect| effect.text("text") == Some("HITS WALL")));
    }

    #[test]
    fn a_library_with_meme_sounds_gets_them_by_name_and_the_starter_set_gets_its_stand_ins() {
        let folder = crate::process::scratch("edit-library");
        let wav = |frames: usize| -> Vec<u8> {
            let data: Vec<u8> = (0..frames).flat_map(|index| (((index % 50) as i16 - 25) * 100).to_le_bytes()).collect();
            let mut file = b"RIFF".to_vec();
            file.extend((36 + data.len() as u32).to_le_bytes());
            file.extend(b"WAVEfmt ");
            file.extend([16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 48000u32.to_le_bytes().to_vec(), 96000u32.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()].concat());
            file.extend(b"data");
            file.extend((data.len() as u32).to_le_bytes());
            file.extend(data);
            file
        };
        for name in ["vine.wav", "bruh.wav"] {
            std::fs::write(folder.join(name), wav(9600)).unwrap();
        }
        std::fs::write(
            folder.join("sounds.json"),
            r#"{"sounds": [
              {"name": "vine_boom", "file": "vine.wav", "kind": "boom", "loudness": -3, "peak": 0.05, "use": "the punchline"},
              {"name": "bruh", "file": "bruh.wav", "kind": "bruh", "loudness": -4}
            ]}"#,
        )
        .unwrap();
        let own = Library::load(&folder).unwrap();
        let planned = plan(&clip(JokeKind::Roast, false), &own, &built_in(), None, None);
        assert_eq!(names(&planned)[0], "vine_boom");
        // The starter set has no vine boom: its boom plays. And a "bruh" is its falling notes; an air horn has no stand-in and is left out.
        let starter = plan(&clip(JokeKind::Roast, false), &library(), &built_in(), None, None);
        assert_eq!(names(&starter)[0], "boom");
        let fail = plan(&clip(JokeKind::Fail, false), &library(), &built_in(), None, None);
        assert!(names(&fail).contains(&"fail"), "{:?}", names(&fail));
        let sting = plan(&clip(JokeKind::Roast, false), &library(), &built_in(), None, None);
        assert!(!names(&sting).contains(&"airhorn"));
    }
}
