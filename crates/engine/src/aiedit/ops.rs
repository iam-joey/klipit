//! The edits there are, and the merge patch they make of an edit document. Only the fields named here are ever written,
//! each held to the limits of `packages/editdoc/src/validate.ts`; assets, framing, layouts, sound files and the canvas
//! are never touched.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::clips::Rules;
use crate::model::untrusted;
use crate::problem::{Code, Problem};

/// The caption styles (`packages/captions/styles`), each with the size of its text.
pub(super) const STYLES: [(&str, u32); 33] = [
    ("big_word", 230), ("bold", 112), ("box", 76), ("cream_side", 150), ("floating", 118), ("gaming", 112), ("gaming_box", 76),
    ("gaming_plain", 62), ("giant_caps", 300), ("glow", 52), ("glow_caps", 40), ("glow_phrase", 56), ("glow_slant", 44),
    ("glow_word", 62), ("minimal", 46), ("neon_phrase", 44), ("neon_word", 62), ("one_word", 92), ("plain", 62), ("red_wall", 230),
    ("scatter", 72), ("script_accent", 150), ("serif", 72), ("serif_glow", 82), ("small_caps", 66), ("soft", 58), ("soft_yellow", 58),
    ("speaker_colour", 73), ("stack_glow", 92), ("story", 46), ("thin_beside", 86), ("thin_word", 64), ("tiny_word", 46),
];
const ANIMATIONS: [&str; 9] = ["onebyone", "twoatatime", "popin", "popline", "buildup", "highlight", "fullline", "softin", "lightup"];
const PLACES: [&str; 9] = ["below", "over", "middle", "top", "low", "chest", "beside", "banner", "behind"];
const SWEARS: [&str; 4] = ["show", "star", "star_mute", "star_bleep"];
const LOOKS: [&str; 7] = ["warm", "cool", "punchy", "bw", "film", "dark", "teal"];

/// The limits of the document (`validate.ts`).
const MOST_SEGMENTS: usize = 500;
const SHORTEST_SEGMENT: f64 = 0.1;
const MOST_SECONDS: f64 = 600.0;
const MOST_ITEMS: usize = 500;
const AT_ONCE: usize = 8;
const SEGMENTS_A_SECOND: usize = 5;
const EFFECTS_A_SECOND: usize = 8;
const MOST_KEYWORDS: usize = 100;
/// The most the API takes of a patch.
const MOST_PATCH_BYTES: usize = 256 * 1024;
/// The most words a question shows: well over ten minutes of talk.
const MOST_WORDS: usize = 3000;

/// A pause longer than this is cut when pauses are asked for: shorter than what making a clip already takes out.
const PAUSE: f64 = 0.6;
/// The silence kept beside a word at a cut.
const MARGIN: f64 = 0.12;
/// A piece shorter than this with no word in it is not worth keeping.
const SLIVER: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Cut,
    CutFillers,
    CutSilences,
    CaptionStyle,
    CaptionAnim,
    CaptionPlace,
    CaptionsOn,
    CaptionsOff,
    Swears,
    Highlight,
    ClearHighlights,
    FixCaption,
    HideCaption,
    Title,
    RemoveTitle,
    Zoom,
    RemoveZooms,
    Flash,
    Shake,
    Emphasis,
    ProgressBar,
    RemoveEffects,
    Look,
    FadeOut,
}

impl Kind {
    pub(super) const NAMES: [&'static str; 24] = [
        "cut", "cut_fillers", "cut_silences", "caption_style", "caption_anim", "caption_place", "captions_on", "captions_off", "swears",
        "highlight", "clear_highlights", "fix_caption", "hide_caption", "title", "remove_title", "zoom", "remove_zooms", "flash", "shake",
        "emphasis", "progress_bar", "remove_effects", "look", "fade_out",
    ];
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Op {
    pub op: Kind,
    pub from: Option<usize>,
    pub to: Option<usize>,
    pub value: Option<String>,
    pub lines: Option<Vec<String>>,
    pub scale: Option<f64>,
}

impl Op {
    pub(super) fn of(op: Kind) -> Self {
        Self { op, from: None, to: None, value: None, lines: None, scale: None }
    }
}

/// The list as the model is told it.
pub(super) fn described() -> String {
    let styles: Vec<String> = STYLES.iter().map(|(name, size)| format!("{name} ({size})")).collect();
    format!(
        "The edits, each an object with \"op\" and what it needs. \"from\" and \"to\" are word numbers (\"to\" is \"from\" when left out).\n\
         - cut (from, to): take these words out of the video, to tighten it or remove a part.\n\
         - cut_fillers: take out every um and uh. cut_silences: take out the long pauses.\n\
         - caption_style (value): one of, with its text size: {}. The size of the text can only be changed by the style.\n\
         - caption_anim (value): {} or default.\n\
         - caption_place (value): {} or default.\n\
         - captions_on, captions_off.\n\
         - swears (value): {}.\n\
         - highlight (from, to): colour these words in the captions; pick the few that carry the point. clear_highlights.\n\
         - fix_caption (from, value): what the caption of one word says instead. hide_caption (from, to): words are heard but not written.\n\
         - title (lines): one to three short lines shown over the clip. remove_title.\n\
         - zoom (from, to, scale 1.05 to 1.6): a close-up held over these words; 1.15 is usual. remove_zooms.\n\
         - flash (from), shake (from, to), emphasis (from, to): for a few strong moments only. progress_bar. remove_effects.\n\
         - look (value): colour grade, {} or none.\n\
         - fade_out: fade the end.\n\
         Reply with \"edits\" (in any order) and \"note\": one short sentence for the person, only needed when something could not be done.\n",
        styles.join(", "),
        ANIMATIONS.join(", "),
        PLACES.join(", "),
        SWEARS.join(", "),
        LOOKS.join(", "),
    )
}

#[derive(Debug, Clone, Deserialize)]
struct Segment {
    asset: String,
    #[serde(rename = "in")]
    from: f64,
    out: f64,
    #[serde(default)]
    volume: Option<Value>,
    #[serde(default)]
    transition: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
struct Video {
    order: Vec<String>,
    segments: BTreeMap<String, Segment>,
}

#[derive(Debug, Clone, Deserialize)]
struct Word {
    #[serde(default)]
    asset: Option<String>,
    s: f64,
    e: f64,
    text: String,
    #[serde(default)]
    show: Option<String>,
    #[serde(default)]
    hidden: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Captions {
    #[serde(default)]
    off: bool,
    style: String,
    #[serde(default)]
    anim: Option<String>,
    #[serde(default)]
    place: Option<String>,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    words: BTreeMap<String, Word>,
}

#[derive(Debug, Clone, Deserialize)]
struct Title {
    lines: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Parsed {
    video: Video,
    captions: Captions,
    #[serde(default)]
    title: Option<Title>,
    #[serde(default)]
    zooms: BTreeMap<String, Value>,
    #[serde(default)]
    effects: BTreeMap<String, Value>,
    #[serde(default)]
    overlays: BTreeMap<String, Value>,
    #[serde(default)]
    texts: BTreeMap<String, Value>,
    #[serde(default)]
    look: Option<Value>,
    #[serde(default)]
    audio: Option<Value>,
}

/// A word as it is heard in the video, in the order of the video.
struct Heard {
    id: String,
    segment: usize,
    /// Seconds of the finished video.
    at: f64,
    word: Word,
}

pub(super) struct Doc {
    parsed: Parsed,
    heard: Vec<Heard>,
    language: String,
}

fn bad() -> anyhow::Error {
    Problem::new(Code::BadFile, "This is not an edit document that can be read.").into()
}

impl Doc {
    pub(super) fn read(doc: &Value, language: Option<&str>) -> Result<Self> {
        if doc["format"] != "clipkit.edit" || doc["version"] != 1 {
            return Err(bad());
        }
        let parsed = Parsed::deserialize(doc).map_err(|_| bad())?;
        let Video { order, segments } = &parsed.video;
        let known = |id: &String| segments.get(id).is_some_and(|segment| segment.from >= 0.0 && segment.out > segment.from && segment.out.is_finite());
        if order.is_empty() || order.len() > MOST_SEGMENTS || !order.iter().all(known) {
            return Err(bad());
        }
        let main = segments[&order[0]].asset.clone();
        let mut heard = Vec::new();
        let mut clock = 0.0;
        for (at, id) in order.iter().enumerate() {
            let segment = &segments[id];
            let mut inside: Vec<(&String, &Word)> = parsed
                .captions
                .words
                .iter()
                .filter(|(_, word)| word.asset.as_ref().unwrap_or(&main) == &segment.asset && within((word.s + word.e) / 2.0, segment.from, segment.out))
                .collect();
            inside.sort_by(|a, b| a.1.s.total_cmp(&b.1.s).then(a.0.cmp(b.0)));
            heard.extend(inside.into_iter().map(|(id, word)| Heard { id: id.clone(), segment: at, at: clock + (word.s - segment.from).max(0.0), word: word.clone() }));
            clock += segment.out - segment.from;
        }
        if heard.len() > MOST_WORDS {
            return Err(Problem::new(Code::TooLong, "This clip has too many words to edit by instruction.").into());
        }
        Ok(Self { parsed, heard, language: language.unwrap_or("en").to_string() })
    }

    /// The words as the model is shown them: numbered, a line for each sentence or dozen words.
    pub(super) fn transcript(&self) -> String {
        let mut text = String::new();
        let mut on_line = 0;
        for (number, heard) in self.heard.iter().enumerate() {
            if on_line == 0 {
                text.push_str(&format!("[{:.1}]", heard.at));
            }
            let word: String = heard.word.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
            text.push_str(&format!(" {}:{word}", number + 1));
            on_line += 1;
            if on_line >= 12 || word.ends_with(['.', '?', '!', '।']) || number + 1 == self.heard.len() {
                text.push('\n');
                on_line = 0;
            }
        }
        text
    }

    /// What the clip looks like now.
    pub(super) fn state(&self) -> String {
        let captions = &self.parsed.captions;
        let seconds: f64 = self.parsed.video.order.iter().map(|id| &self.parsed.video.segments[id]).map(|segment| segment.out - segment.from).sum();
        let title = self.parsed.title.as_ref().map_or_else(|| "none".to_string(), |title| title.lines.join(" / "));
        let kinds: Vec<&str> = self.parsed.effects.values().filter_map(|effect| effect["kind"].as_str()).collect();
        let now = format!(
            "Now: {seconds:.0} seconds; captions {}, style {}, anim {}, place {}; {} close-ups; {} effects {:?}; title: {title}\n",
            if captions.off { "off" } else { "on" },
            captions.style,
            captions.anim.as_deref().unwrap_or("default"),
            captions.place.as_deref().unwrap_or("default"),
            self.parsed.zooms.len(),
            kinds.len(),
            kinds.iter().collect::<BTreeSet<_>>(),
        );
        // The title is words of the video too.
        untrusted::block(&now)
    }

    /// The words from `from` to `to`, which must be words of the clip.
    fn range(&self, op: &Op) -> Result<std::ops::RangeInclusive<usize>, String> {
        let from = op.from.ok_or_else(|| format!("{:?} needs \"from\"", op.op))?;
        let to = op.to.unwrap_or(from);
        if from == 0 || from > to || to > self.heard.len() {
            return Err(format!("the words {from} to {to} are not words of the clip, which has {}", self.heard.len()));
        }
        Ok(from - 1..=to - 1)
    }
}

fn within(at: f64, from: f64, to: f64) -> bool {
    at >= from && at < to
}

fn ms(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// Text that may be shown on the video: one line, and no address of a place, on the web or on a machine.
fn shown(text: &str, most: usize) -> Result<String, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = text.to_lowercase();
    let address = lower.contains("://")
        || lower.contains("www.")
        || text.contains('\\')
        || text.contains("../")
        || lower.split(' ').any(|word| word.starts_with('/') || word.starts_with("~/") || [".com", ".net", ".org", ".io", ".ly", ".gg", ".app", ".xyz"].iter().any(|end| word.split('/').next().is_some_and(|host| host.trim_end_matches(['.', ',', '!', '?']).ends_with(end) && host.len() > end.len())));
    if text.is_empty() || text.chars().count() > most || text.chars().any(|c| c.is_control() || untrusted::unseen(c)) || address {
        return Err(format!("a text to show must be 1 to {most} characters with no web address or path"));
    }
    Ok(text)
}

/// The model's note on what could not be done, as far as it may be shown.
pub(super) fn note(note: &str) -> String {
    shown(note, 200).unwrap_or_else(|_| "Nothing was changed.".into())
}

fn choice<'a>(op: &'a Op, allowed: &[&str]) -> Result<&'a str, String> {
    op.value.as_deref().filter(|value| allowed.contains(value)).ok_or_else(|| format!("{:?} needs \"value\", one of {}", op.op, allowed.join(", ")))
}

fn plural(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// A segment as it will be: its id and the stretch of the source.
#[derive(Debug, Clone)]
struct Piece {
    id: String,
    segment: Segment,
}

struct Cutting {
    pieces: Vec<Piece>,
    fillers: usize,
    pauses: usize,
    words: usize,
    seconds: f64,
}

/// The video with the words of `removed` taken out (by their place in `heard`), and the pauses when asked.
fn cut(doc: &Doc, removed: &BTreeMap<usize, bool>, silences: bool) -> Result<Cutting, String> {
    let Video { order, segments } = &doc.parsed.video;
    // Cuts move as the cuts there already are, so that the export can draw them.
    let joins: Vec<Option<&Value>> = order.iter().skip(1).map(|id| segments[id].transition.as_ref()).collect();
    let moved = joins.first().copied().flatten().filter(|one| joins.iter().all(|join| *join == Some(*one))).cloned();
    let mut used: BTreeSet<String> = segments.keys().cloned().collect();
    let mut next = 0;
    let mut done = Cutting { pieces: Vec::new(), fillers: 0, pauses: 0, words: 0, seconds: 0.0 };
    for (at, id) in order.iter().enumerate() {
        let segment = &segments[id];
        let words: Vec<(bool, &Word)> = doc.heard.iter().enumerate().filter(|(_, heard)| heard.segment == at).map(|(number, heard)| (removed.contains_key(&number), &heard.word)).collect();
        let mut holes: Vec<(f64, f64)> = Vec::new();
        let mut hole = |from: f64, to: f64| {
            let (from, to) = (ms(from.max(segment.from)), ms(to.min(segment.out)));
            let made = to - from >= 0.05;
            if made {
                holes.push((from, to));
            }
            made
        };
        let mut first = 0;
        while first < words.len() {
            let before = first.checked_sub(1).map(|index| words[index].1);
            if words[first].0 {
                let mut last = first;
                while last + 1 < words.len() && words[last + 1].0 {
                    last += 1;
                }
                let after = words.get(last + 1).map(|(_, word)| *word);
                let from = before.map_or(segment.from, |word| (word.e + MARGIN).min(words[first].1.s).max(word.e));
                let to = after.map_or(segment.out, |word| (word.s - MARGIN).max(words[last].1.e).min(word.s));
                hole(from, to);
                first = last + 1;
                continue;
            }
            // The pause before this word, unless what is before it goes (its cut takes the pause with it).
            if silences && !(first > 0 && words[first - 1].0) {
                let from = before.map(|word| word.e);
                if words[first].1.s - from.unwrap_or(segment.from) > PAUSE && hole(from.map_or(segment.from, |end| end + MARGIN), words[first].1.s - MARGIN) {
                    done.pauses += 1;
                }
            }
            first += 1;
        }
        if let Some((false, word)) = words.last() {
            if silences && segment.out - word.e > PAUSE && hole(word.e + MARGIN, segment.out) {
                done.pauses += 1;
            }
        }
        holes.sort_by(|a, b| a.0.total_cmp(&b.0));
        if holes.is_empty() {
            done.pieces.push(Piece { id: id.clone(), segment: segment.clone() });
            continue;
        }
        let mut open = segment.from;
        let mut kept = Vec::new();
        for (from, to) in holes.iter().copied().chain([(segment.out, segment.out)]) {
            let holds_a_word = words.iter().any(|(gone, word)| !gone && within((word.s + word.e) / 2.0, open, from));
            if from - open >= SHORTEST_SEGMENT - 1e-9 && (holds_a_word || from - open >= SLIVER) {
                kept.push((open, from));
            }
            open = open.max(to);
        }
        done.seconds += (segment.out - segment.from) - kept.iter().map(|(from, to)| to - from).sum::<f64>();
        for (number, (from, to)) in kept.into_iter().enumerate() {
            let (piece_id, transition) = if number == 0 {
                (id.clone(), segment.transition.clone())
            } else {
                let fresh = loop {
                    next += 1;
                    let name = format!("cut{next}");
                    if used.insert(name.clone()) {
                        break name;
                    }
                };
                (fresh, moved.clone())
            };
            done.pieces.push(Piece { id: piece_id, segment: Segment { from: ms(from), out: ms(to), transition, ..segment.clone() } });
        }
    }
    done.fillers = removed.values().filter(|filler| **filler).count();
    done.words = removed.len() - done.fillers;
    if done.pieces.is_empty() {
        return Err("nothing of the video would be left".into());
    }
    if done.pieces.len() > MOST_SEGMENTS {
        return Err(format!("that is more cuts than a video can hold ({MOST_SEGMENTS} parts)"));
    }
    Ok(done)
}

/// Where the parts of the finished video are: (id, start in the source, end in the source, start in the video).
fn placed(pieces: &[Piece]) -> (Vec<(&str, f64, f64, f64)>, f64) {
    let mut clock = 0.0;
    let placed = pieces
        .iter()
        .map(|piece| {
            let start = clock;
            clock += piece.segment.out - piece.segment.from;
            (piece.id.as_str(), piece.segment.from, piece.segment.out, start)
        })
        .collect();
    (placed, clock)
}

/// When an item from one anchor to another is on the finished video (`timeline.ts`, `range`); `None` when nothing is left.
fn on_screen(video: &(Vec<(&str, f64, f64, f64)>, f64), from: &Value, to: &Value) -> Option<(f64, f64)> {
    let (segments, duration) = video;
    let run = |a: f64, b: f64| {
        let mut run: Option<(f64, f64)> = None;
        for (_, start, end, at) in segments {
            let (from, to) = (a.max(*start), b.min(*end));
            if from > to || (from == to && a != b) {
                continue;
            }
            let piece = (at + from - start, at + to - start);
            match &mut run {
                Some(run) if piece.0 - run.1 <= 0.05 => run.1 = piece.1,
                Some(_) => break,
                None => run = Some(piece),
            }
        }
        run
    };
    if let (Some(a), Some(b)) = (from["src"].as_f64(), to["src"].as_f64()) {
        return if b > a { run(a, b) } else { None };
    }
    let at = |anchor: &Value| {
        if let Some(t) = anchor["t"].as_f64() {
            Some(t.min(*duration))
        } else if let Some(end) = anchor["end"].as_f64() {
            Some((duration - end).max(0.0))
        } else {
            anchor["src"].as_f64().and_then(|src| run(src, src)).map(|run| run.0)
        }
    };
    let (start, end) = (at(from)?, at(to)?);
    (end > start).then_some((start, end))
}

/// Whether more than `most` of these moments lie within one second of each other.
fn crowded(mut times: Vec<f64>, most: usize) -> bool {
    times.sort_by(f64::total_cmp);
    times.iter().enumerate().any(|(index, at)| index >= most && at - times[index - most] < 1.0 - 1e-6)
}

fn most_at_once(stretches: &[(f64, f64)]) -> usize {
    let mut edges: Vec<(f64, i32)> = stretches.iter().flat_map(|(start, end)| [(*start, 1), (end - 1e-6, -1)]).collect();
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    edges.iter().scan(0i32, |on, (_, step)| {
        *on += step;
        Some(*on)
    })
    .max()
    .unwrap_or(0) as usize
}

/// A new id of `map`'s kind that nothing has.
fn fresh(prefix: &str, taken: &BTreeMap<String, Value>, made: &Map<String, Value>) -> String {
    (1..).map(|number| format!("{prefix}{number}")).find(|id| !taken.contains_key(id) && !made.contains_key(id)).expect("there is always a next number")
}

/// The merge patch that does `ops`, and what it changes in words (`None` when it changes nothing). `Err` says why it
/// cannot be done, in words a model can act on.
pub(super) fn compile(doc: &Doc, ops: &[Op]) -> Result<(Value, Option<String>), String> {
    let parsed = &doc.parsed;
    let mut patch = Map::new();
    let mut captions = Map::new();
    let mut words: Map<String, Value> = Map::new();
    let mut zooms: Map<String, Value> = Map::new();
    let mut effects: Map<String, Value> = Map::new();
    let mut said: Vec<String> = Vec::new();
    let mut removed: BTreeMap<usize, bool> = BTreeMap::new();
    let mut silences = false;
    let mut keywords = parsed.captions.keywords.clone();
    let (mut new_zooms, mut new_effects, mut highlighted, mut fixed, mut hidden) = (0, 0, 0, 0, 0);
    let language = doc.language.split('-').next().unwrap_or("en");
    let fillers = Rules::load(&crate::paths::home(), language, "podcast").map_err(|error| format!("{error:#}"))?;

    // What is taken away goes first, so that an edit that adds in the same answer is not undone by it.
    for op in ops {
        match op.op {
            Kind::RemoveZooms if !parsed.zooms.is_empty() => {
                zooms.extend(parsed.zooms.keys().map(|id| (id.clone(), Value::Null)));
                said.push("removed the close-ups".into());
            }
            Kind::RemoveEffects if !parsed.effects.is_empty() => {
                effects.extend(parsed.effects.keys().map(|id| (id.clone(), Value::Null)));
                said.push("removed the effects".into());
            }
            Kind::ClearHighlights if !keywords.is_empty() => {
                keywords.clear();
                said.push("cleared the highlighted words".into());
            }
            _ => {}
        }
    }
    let cleared_keywords = keywords.len() != parsed.captions.keywords.len();

    for op in ops {
        match op.op {
            Kind::RemoveZooms | Kind::RemoveEffects | Kind::ClearHighlights => {}
            Kind::Cut => removed.extend(doc.range(op)?.map(|number| (number, false))),
            Kind::CutFillers => {
                for (number, heard) in doc.heard.iter().enumerate() {
                    if fillers.is_filler(&heard.word.text) {
                        removed.entry(number).or_insert(true);
                    }
                }
            }
            Kind::CutSilences => silences = true,
            Kind::CaptionStyle => {
                let names: Vec<&str> = STYLES.iter().map(|(name, _)| *name).collect();
                let style = choice(op, &names)?;
                if style != parsed.captions.style {
                    captions.insert("style".into(), json!(style));
                    said.push(format!("changed the captions to the {} style", style.replace('_', " ")));
                }
            }
            Kind::CaptionAnim => {
                let anim = choice(op, &[&ANIMATIONS[..], &["default"]].concat())?;
                captions.insert("anim".into(), if anim == "default" { Value::Null } else { json!(anim) });
                said.push("changed how the captions come in".into());
            }
            Kind::CaptionPlace => {
                let place = choice(op, &[&PLACES[..], &["default"]].concat())?;
                captions.insert("place".into(), if place == "default" { Value::Null } else { json!(place) });
                said.push("moved the captions".into());
            }
            Kind::CaptionsOn | Kind::CaptionsOff => {
                let off = op.op == Kind::CaptionsOff;
                if off != parsed.captions.off {
                    captions.insert("off".into(), if off { json!(true) } else { Value::Null });
                    said.push(format!("turned the captions {}", if off { "off" } else { "on" }));
                }
            }
            Kind::Swears => {
                captions.insert("swears".into(), json!(choice(op, &SWEARS)?));
                said.push("changed how swear words are shown".into());
            }
            Kind::Highlight => {
                for number in doc.range(op)? {
                    let heard = &doc.heard[number].word;
                    let word = heard.show.as_deref().unwrap_or(&heard.text).trim_matches(|c: char| !c.is_alphanumeric()).to_string();
                    if !word.is_empty() && word.chars().count() <= 60 && !keywords.iter().any(|kept| kept.eq_ignore_ascii_case(&word)) && keywords.len() < MOST_KEYWORDS {
                        keywords.push(word);
                        highlighted += 1;
                    }
                }
            }
            Kind::FixCaption => {
                let number = *doc.range(op)?.start();
                let value = shown(op.value.as_deref().unwrap_or_default(), 60)?;
                words.insert(doc.heard[number].id.clone(), json!({"show": value, "hidden": null}));
                fixed += 1;
            }
            Kind::HideCaption => {
                for number in doc.range(op)? {
                    if !doc.heard[number].word.hidden {
                        words.insert(doc.heard[number].id.clone(), json!({"hidden": true}));
                        hidden += 1;
                    }
                }
            }
            Kind::Title => {
                let lines = op.lines.as_deref().filter(|lines| (1..=3).contains(&lines.len())).ok_or("title needs one to three \"lines\"")?;
                let lines = lines.iter().map(|line| shown(line, 60)).collect::<Result<Vec<_>, _>>()?;
                // The old words that stood out, and the old short title, were of the old one.
                patch.insert("title".into(), json!({"lines": lines, "highlight": [], "short": null}));
                said.push("wrote a new title".into());
            }
            Kind::RemoveTitle => {
                if parsed.title.is_some() {
                    patch.insert("title".into(), Value::Null);
                    said.push("removed the title".into());
                }
            }
            Kind::Zoom => {
                let range = doc.range(op)?;
                let scale = op.scale.unwrap_or(1.15);
                if !(1.05..=1.6).contains(&scale) {
                    return Err("a zoom's scale is 1.05 to 1.6".into());
                }
                let (from, to) = (doc.heard[*range.start()].word.s, doc.heard[*range.end()].word.e);
                if to > from {
                    let id = fresh("aiz", &parsed.zooms, &zooms);
                    zooms.insert(id, json!({"from": {"src": ms(from)}, "to": {"src": ms(to)}, "keys": [{"at": 0, "scale": scale}]}));
                    new_zooms += 1;
                }
            }
            Kind::Flash | Kind::Shake | Kind::Emphasis => {
                let range = doc.range(op)?;
                let from = doc.heard[*range.start()].word.s;
                let to = doc.heard[*range.end()].word.e.max(from + 0.2);
                let kind = match op.op {
                    Kind::Flash => "flash",
                    Kind::Shake => "shake",
                    _ => "emphasis",
                };
                let mut effect = json!({"kind": kind, "from": {"src": ms(from)}, "to": {"src": ms(to)}});
                if op.op == Kind::Emphasis {
                    effect["params"] = json!({});
                }
                let id = fresh("aie", &parsed.effects, &effects);
                effects.insert(id, effect);
                new_effects += 1;
            }
            Kind::ProgressBar => {
                let there = parsed.effects.iter().any(|(id, effect)| effect["kind"] == "progress_bar" && effects.get(id) != Some(&Value::Null));
                if !there && !effects.values().any(|effect| effect["kind"] == "progress_bar") {
                    let id = fresh("aie", &parsed.effects, &effects);
                    effects.insert(id, json!({"kind": "progress_bar", "from": {"t": 0}, "to": {"end": 0}}));
                    said.push("added a progress bar".into());
                }
            }
            Kind::Look => {
                let look = choice(op, &[&LOOKS[..], &["none"]].concat())?;
                // A look over all of it leaves room for no other.
                let others = parsed.effects.iter().filter(|(_, effect)| effect["kind"] == "look");
                effects.extend(others.map(|(id, _)| (id.clone(), Value::Null)));
                if look == "none" {
                    if parsed.look.is_some() {
                        patch.insert("look".into(), Value::Null);
                        said.push("removed the colour look".into());
                    }
                } else {
                    patch.insert("look".into(), json!({"name": look}));
                    said.push(format!("added the {look} colour look"));
                }
            }
            Kind::FadeOut => {
                patch.insert("ending".into(), json!({"fade_out": 0.5, "audio_fade": 0.3}));
                said.push("added a fade at the end".into());
            }
        }
    }

    // The video itself.
    let cutting = cut(doc, &removed, silences)?;
    let Video { order, segments } = &parsed.video;
    let ids: Vec<&String> = cutting.pieces.iter().map(|piece| &piece.id).collect();
    let mut changed = Map::new();
    for piece in &cutting.pieces {
        let now = &piece.segment;
        match segments.get(&piece.id) {
            Some(old) if old.from == now.from && old.out == now.out => {}
            Some(_) => {
                changed.insert(piece.id.clone(), json!({"in": now.from, "out": now.out}));
            }
            None => {
                let mut segment = json!({"asset": now.asset, "in": now.from, "out": now.out});
                if let Some(volume) = &now.volume {
                    segment["volume"] = volume.clone();
                }
                if let Some(transition) = &now.transition {
                    segment["transition"] = transition.clone();
                }
                changed.insert(piece.id.clone(), segment);
            }
        }
    }
    let gone: BTreeSet<&String> = segments.keys().filter(|id| !ids.contains(id)).collect();
    changed.extend(gone.iter().map(|id| ((*id).clone(), Value::Null)));
    if !changed.is_empty() {
        let mut video = json!({"segments": changed});
        if ids.len() != order.len() || ids.iter().zip(order).any(|(a, b)| *a != b) {
            video["order"] = json!(ids);
        }
        patch.insert("video".into(), video);
        if cutting.fillers > 0 {
            said.push(format!("removed {}", plural(cutting.fillers, "filler word")));
        }
        if cutting.words > 0 {
            said.push(format!("cut {}", plural(cutting.words, "word")));
        }
        if cutting.pauses > 0 {
            said.push(format!("cut {}", plural(cutting.pauses, "pause")));
        }
        said.push(format!("{:.1} seconds shorter", cutting.seconds));
    }

    // Things pinned to a part that is gone are pinned to the moment alone.
    let lists: [(&str, &BTreeMap<String, Value>, &[&str]); 4] =
        [("overlays", &parsed.overlays, &["from", "to"]), ("texts", &parsed.texts, &["from", "to"]), ("zooms", &parsed.zooms, &["from", "to"]), ("effects", &parsed.effects, &["from", "to"])];
    let unpinned = |anchor: &Value| anchor["seg"].as_str().is_some_and(|seg| gone.contains(&seg.to_string()));
    for (name, items, ends) in lists {
        for (id, item) in items {
            for end in ends.iter().filter(|end| unpinned(&item[**end])) {
                let made = match name {
                    "zooms" => &mut zooms,
                    "effects" => &mut effects,
                    _ => patch.entry(name).or_insert_with(|| json!({})).as_object_mut().expect("made as an object"),
                };
                if made.get(id) != Some(&Value::Null) {
                    made.entry(id.clone()).or_insert_with(|| json!({}))[*end] = json!({"seg": null});
                }
            }
        }
    }
    let sounds = parsed.audio.as_ref().and_then(|audio| audio["sfx"].as_object());
    let pinned: Map<String, Value> = sounds.into_iter().flatten().filter(|(_, sound)| unpinned(&sound["at"])).map(|(id, _)| (id.clone(), json!({"at": {"seg": null}}))).collect();
    if !pinned.is_empty() {
        patch.insert("audio".into(), json!({"sfx": pinned}));
    }

    if highlighted > 0 {
        said.push(format!("highlighted {}", plural(highlighted, "word")));
    }
    if highlighted > 0 || cleared_keywords {
        captions.insert("keywords".into(), json!(keywords));
    }
    if fixed > 0 {
        said.push(format!("corrected {}", plural(fixed, "caption word")));
    }
    if hidden > 0 {
        said.push(format!("hid {}", plural(hidden, "caption word")));
    }
    if !words.is_empty() {
        captions.insert("words".into(), Value::Object(words));
    }
    if !captions.is_empty() {
        patch.insert("captions".into(), Value::Object(captions));
    }
    if new_zooms > 0 {
        said.push(format!("added {}", plural(new_zooms, "close-up")));
    }
    if new_effects > 0 {
        said.push(format!("added {}", plural(new_effects, "effect")));
    }

    limits(doc, &cutting.pieces, &zooms, &effects)?;
    if !zooms.is_empty() {
        patch.insert("zooms".into(), Value::Object(zooms));
    }
    if !effects.is_empty() {
        patch.insert("effects".into(), Value::Object(effects));
    }
    let patch = Value::Object(patch);
    if patch.to_string().len() > MOST_PATCH_BYTES {
        return Err("that changes too much at once".into());
    }
    let changes = patch.as_object().is_some_and(|patch| !patch.is_empty());
    let summary = changes.then(|| {
        let text = if said.is_empty() { "updated the clip".to_string() } else { said.join(", ") };
        let mut letters = text.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).chain(['.']).collect()).unwrap_or_default()
    });
    Ok((patch, summary))
}

/// What the document may not go past once the change is made.
fn limits(doc: &Doc, pieces: &[Piece], zooms: &Map<String, Value>, effects: &Map<String, Value>) -> Result<(), String> {
    let video = placed(pieces);
    if video.1 > MOST_SECONDS + 1e-6 {
        return Err("the video would be over 10 minutes".into());
    }
    if crowded(video.0.iter().map(|segment| segment.3).collect(), SEGMENTS_A_SECOND) {
        return Err("the cuts would come too fast: cut fewer, longer stretches".into());
    }
    for (name, old, new, a_second) in [("close-ups", &doc.parsed.zooms, zooms, None), ("effects", &doc.parsed.effects, effects, Some(EFFECTS_A_SECOND))] {
        let items: Vec<&Value> = old.iter().filter(|(id, _)| new.get(*id) != Some(&Value::Null)).map(|(_, item)| item).chain(new.iter().filter(|(id, item)| !old.contains_key(*id) && !item.is_null()).map(|(_, item)| item)).collect();
        if items.len() > MOST_ITEMS {
            return Err(format!("there would be too many {name}"));
        }
        let shown: Vec<(f64, f64)> = items.iter().filter_map(|item| on_screen(&video, &item["from"], &item["to"])).collect();
        if most_at_once(&shown) > AT_ONCE || a_second.is_some_and(|most| crowded(shown.iter().map(|run| run.0).collect(), most)) {
            return Err(format!("too many {name} would be on at once: add fewer, apart from each other"));
        }
    }
    Ok(())
}
