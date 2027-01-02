//! The edits there are, and the merge patch they make of an edit document. Only the fields named here are ever written,
//! each held to the limits of `packages/editdoc/src/validate.ts`; assets, framing, layouts, sound files and the canvas
//! are never touched.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::clips::{MotionKind, Rules, MOST_MOTION, MOTION_PREFIXES, MOTION_SECONDS, MOTION_STICKERS, MOTION_SUB, MOTION_SUFFIXES};
use crate::model::untrusted;
use crate::problem::{Code, Problem};

/// The caption styles (`packages/captions/styles`), each with the size of its text.
pub(super) const STYLES: [(&str, u32); 35] = [
    ("big_word", 230), ("bold", 112), ("box", 76), ("clean", 102), ("clean_plain", 56), ("cream_side", 150), ("floating", 118), ("gaming", 112), ("gaming_box", 76),
    ("gaming_plain", 62), ("giant_caps", 300), ("glow", 52), ("glow_caps", 40), ("glow_phrase", 56), ("glow_slant", 44),
    ("glow_word", 62), ("minimal", 46), ("neon_phrase", 44), ("neon_word", 62), ("one_word", 92), ("plain", 62), ("red_wall", 230),
    ("scatter", 72), ("script_accent", 150), ("serif", 72), ("serif_glow", 82), ("small_caps", 66), ("soft", 58), ("soft_yellow", 58),
    ("speaker_colour", 73), ("stack_glow", 92), ("story", 46), ("thin_beside", 86), ("thin_word", 64), ("tiny_word", 46),
];
const ANIMATIONS: [&str; 9] = ["onebyone", "twoatatime", "popin", "popline", "buildup", "highlight", "fullline", "softin", "lightup"];
const PLACES: [&str; 9] = ["below", "over", "middle", "top", "low", "chest", "beside", "banner", "behind"];
const SWEARS: [&str; 4] = ["show", "star", "star_mute", "star_bleep"];
/// The looks that are offered: the lookup tables, which have a strength (`validate.ts`, `LUT_LOOKS`).
const LOOKS: [&str; 7] = ["warm_film", "teal_orange", "clean", "moody", "mono", "vintage", "cinema"];

/// The limits of the document (`validate.ts`).
const MOST_SEGMENTS: usize = 500;
const SHORTEST_SEGMENT: f64 = 0.1;
const MOST_SECONDS: f64 = 600.0;
const MOST_ITEMS: usize = 500;
const AT_ONCE: usize = 8;
const SEGMENTS_A_SECOND: usize = 5;
const EFFECTS_A_SECOND: usize = 8;
const SOUNDS_A_SECOND: usize = 4;
const STICKERS_AT_ONCE: usize = 4;
const MOST_STICKER_PICTURES: f64 = 1800.0;
const OVERLAYS_AT_ONCE: usize = 4;
const MOST_KEYWORDS: usize = 100;
/// The most the API takes of a patch.
const MOST_PATCH_BYTES: usize = 256 * 1024;
/// The most words a question shows: well over ten minutes of talk.
const MOST_WORDS: usize = 3000;

/// A pause longer than this is cut when pauses are asked for: shorter than what making a clip already takes out.
const PAUSE: f64 = 0.6;
/// The silence kept beside a word at a cut.
pub(crate) const MARGIN: f64 = 0.12;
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
    SideText,
    Count,
    Gauge,
    Quote,
    Emoji,
    RemoveMotion,
}

impl Kind {
    /// Every edit; the last [`Kind::MOTION`] are the motion moments', offered only where they are switched on.
    pub(super) const NAMES: [&'static str; 30] = [
        "cut", "cut_fillers", "cut_silences", "caption_style", "caption_anim", "caption_place", "captions_on", "captions_off", "swears",
        "highlight", "clear_highlights", "fix_caption", "hide_caption", "title", "remove_title", "zoom", "remove_zooms", "flash", "shake",
        "emphasis", "progress_bar", "remove_effects", "look", "fade_out", "side_text", "count", "gauge", "quote", "emoji", "remove_motion",
    ];
    pub(super) const MOTION: usize = 6;

    /// The names of the edits on offer.
    pub(super) fn offered(motion: bool) -> &'static [&'static str] {
        &Self::NAMES[..Self::NAMES.len() - if motion { 0 } else { Self::MOTION }]
    }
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
    /// How much of a look, in hundredths.
    pub strength: Option<u32>,
    /// What a counted number counts to, or where a meter's needle stops.
    pub number: Option<f64>,
}

impl Op {
    pub(super) fn of(op: Kind) -> Self {
        Self { op, from: None, to: None, value: None, lines: None, scale: None, strength: None, number: None }
    }
}

/// The list as the model is told it.
pub(super) fn described(motion: bool) -> String {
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
         - look (value, strength 5 to 100): colour grade, {} or none. warm_film is a warm film, teal_orange is teal shadows with orange light, \
         clean is brighter, moody is darker and muted, mono is black and white, vintage is faded, cinema is a cinematic vlog grade (warm light, \
         deep blacks). \"Warmer\" is warm_film, \"cinematic\" is cinema. strength is 100 when left out; about 50 for \"a little\".\n\
         - fade_out: fade the end.\n\
         {moments}Reply with \"edits\" (in any order) and \"note\": one short sentence for the person, only needed when something could not be done.\n",
        styles.join(", "),
        ANIMATIONS.join(", "),
        PLACES.join(", "),
        SWEARS.join(", "),
        LOOKS.join(", "),
        moments = if motion { moments() } else { String::new() },
    )
}

/// The motion moments, as the model is told them.
fn moments() -> String {
    format!(
        "- Motion graphics, drawn over the picture for the seconds of the words \"from\" to \"to\", one at a time. Add them when the person asks for \
         motion graphics or for one of these: where a number, a list or a quotable line is said. At most 4 unless more are asked for.\n\
         - side_text (from, to, lines [keyword of 1 to 4 words, optional short line under it]): big words beside the speaker, such as one item of a list.\n\
         - count (from, to, number, value: unit {units} or left out, lines [optional few words under it]): a big number counting up, for a number that is said.\n\
         - gauge (from, to, number 0 to 100, lines [optional title]): a meter from low to high, for how much or how strong something is.\n\
         - quote (from, to, lines [the quote, up to 140 characters, in the words said]): a quote card typed out, for the line worth keeping.\n\
         - emoji (from, value: one of {stickers}): a big emoji on a strong word. remove_motion: take every motion graphic off.\n",
        units = MOTION_PREFIXES.iter().chain(&MOTION_SUFFIXES).copied().collect::<Vec<_>>().join(" "),
        stickers = MOTION_STICKERS.join(", "),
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

/// A record of something cut, of which only what the person brought back matters here.
#[derive(Debug, Clone, Deserialize)]
struct SpeechCut {
    #[serde(default)]
    asset: Option<String>,
    #[serde(rename = "in")]
    from: f64,
    out: f64,
    #[serde(default)]
    keep: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Parsed {
    #[serde(default)]
    cuts: BTreeMap<String, SpeechCut>,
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
    motion: BTreeMap<String, Value>,
    #[serde(default, rename = "motionOff")]
    motion_off: bool,
    #[serde(default)]
    look: Option<Value>,
    #[serde(default)]
    audio: Option<Value>,
    #[serde(default)]
    canvas: Value,
    #[serde(default)]
    assets: Value,
}

/// A word of the finished video, and where its picture is in the source.
pub(crate) struct Spoken<'a> {
    /// What the caption says there.
    pub text: &'a str,
    /// Seconds of the finished video.
    pub at: f64,
    pub end: f64,
    /// Where it starts in `asset`, in `segment`, which ends `segment_end` seconds into the finished video.
    pub src: f64,
    pub asset: &'a str,
    pub segment: &'a str,
    pub segment_end: f64,
}

/// A word as it is heard in the video, in the order of the video.
struct Heard {
    id: String,
    segment: usize,
    /// Seconds of the finished video.
    at: f64,
    word: Word,
}

pub(crate) struct Doc {
    /// The document as it came.
    raw: Value,
    parsed: Parsed,
    heard: Vec<Heard>,
    language: String,
}

fn bad() -> anyhow::Error {
    Problem::new(Code::BadFile, "This is not an edit document that can be read.").about(crate::problem::OWN_FILE).into()
}

impl Doc {
    pub(crate) fn read(doc: &Value, language: Option<&str>) -> Result<Self> {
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
        Ok(Self { raw: doc.clone(), parsed, heard, language: language.unwrap_or("en").to_string() })
    }

    /// The words as the model is shown them: numbered, a line for each sentence or dozen words.
    pub(crate) fn transcript(&self) -> String {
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

    /// The words in the order they are heard, the same numbering as [`Doc::transcript`].
    pub(crate) fn spoken(&self) -> Vec<Spoken<'_>> {
        let mut ends = Vec::new();
        for id in &self.parsed.video.order {
            let segment = &self.parsed.video.segments[id];
            ends.push(ends.last().copied().unwrap_or(0.0) + segment.out - segment.from);
        }
        self.heard
            .iter()
            .map(|heard| {
                let id = &self.parsed.video.order[heard.segment];
                let segment = &self.parsed.video.segments[id];
                let src = heard.word.s.max(segment.from);
                Spoken { text: heard.word.show.as_deref().unwrap_or(&heard.word.text), at: heard.at, end: heard.at + (heard.word.e.min(segment.out) - src).max(0.0), src, asset: &segment.asset, segment: id, segment_end: ends[heard.segment] }
            })
            .collect()
    }

    /// How long the video is, and when something already lies over it.
    pub(crate) fn covered(&self) -> (f64, Vec<(f64, f64)>) {
        let pieces: Vec<Piece> = self.parsed.video.order.iter().map(|id| Piece { id: id.clone(), at: 0, segment: self.parsed.video.segments[id].clone() }).collect();
        let video = placed(&pieces);
        let shown = self.parsed.overlays.values().filter_map(|overlay| on_screen(&video, &overlay["from"], &overlay["to"])).collect();
        (video.1, shown)
    }

    /// The width and height of the canvas.
    pub(crate) fn canvas(&self) -> (f64, f64) {
        let side = |name: &str, usual: f64| self.parsed.canvas[name].as_f64().filter(|side| *side > 0.0).unwrap_or(usual);
        (side("width", 1080.0), side("height", 1920.0))
    }

    /// Until when the opening words ("hook") are on, in seconds of the finished video; 0 without them.
    pub(crate) fn hook_end(&self) -> f64 {
        self.parsed.texts.get("hook").and_then(|hook| hook["to"]["t"].as_f64()).unwrap_or(0.0)
    }

    /// Whether the document already has an asset or an overlay of this name.
    pub(crate) fn has(&self, list: &str, id: &str) -> bool {
        !self.raw[list][id].is_null()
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
        let look = self.parsed.look.as_ref().map_or_else(String::new, |look| format!("colour look {} at strength {:.0}\n", look["name"].as_str().unwrap_or("?"), look["strength"].as_f64().unwrap_or(1.0) * 100.0));
        let now = now + &look;
        // The title is words of the video too.
        untrusted::block(&now)
    }

    /// The stretches of `asset` the person brought back after they were cut, in the order of the source: nothing cuts
    /// into them again.
    fn kept(&self, asset: &str) -> Vec<(f64, f64)> {
        let main = &self.parsed.video.segments[&self.parsed.video.order[0]].asset;
        let mut kept: Vec<(f64, f64)> = self.parsed.cuts.values().filter(|cut| cut.keep && cut.asset.as_ref().unwrap_or(main) == asset).map(|cut| (cut.from, cut.out)).collect();
        kept.sort_by(|a, b| a.0.total_cmp(&b.0));
        kept
    }

    /// Whether the word is in a stretch that was brought back.
    fn stays(&self, heard: &Heard) -> bool {
        let asset = &self.parsed.video.segments[&self.parsed.video.order[heard.segment]].asset;
        self.kept(asset).iter().any(|&(from, out)| within((heard.word.s + heard.word.e) / 2.0, from, out))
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

/// Whether the text holds something that could be followed to a place: a link, a path, a host name with any ending, or a
/// machine's address.
pub fn address(text: &str) -> bool {
    // The other dots, colons and slashes a link can be written with.
    let plain: String = text
        .chars()
        .map(|c| match c {
            '\u{3002}' | '\u{ff0e}' | '\u{ff61}' | '\u{2024}' | '\u{fe52}' => '.',
            '\u{ff1a}' => ':',
            '\u{ff0f}' | '\u{2044}' | '\u{2215}' => '/',
            other => other,
        })
        .collect::<String>()
        .to_lowercase();
    let letters: Vec<char> = plain.chars().collect();
    // `name.ending`: something before the dot, two letters or more after it ("e.g." and "3.5" are not).
    let host = letters.windows(4).any(|four| (four[0].is_alphanumeric() || matches!(four[0], '-' | '_')) && four[1] == '.' && four[2].is_alphabetic() && four[3].is_alphabetic());
    let numbered = plain.split(|c: char| !(c.is_ascii_digit() || c == '.')).any(|run| {
        let parts: Vec<&str> = run.trim_matches('.').split('.').collect();
        parts.len() == 4 && parts.iter().all(|part| (1..=3).contains(&part.len()))
    });
    host || numbered
        || ["://", "www.", "mailto:", "localhost", "../", "\\"].iter().any(|part| plain.contains(part))
        || plain.split_whitespace().map(|word| word.trim_start_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '~'))).any(|word| word.starts_with('/') || word.starts_with("~/"))
}

/// Text that may be shown on the video: one line, and no address of a place, on the web or on a machine.
pub(crate) fn shown(text: &str, most: usize) -> Result<String, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || text.chars().count() > most || text.chars().any(|c| c.is_control() || untrusted::unseen(c)) || address(&text) {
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
    /// The place in the order of the segment it is of.
    at: usize,
    segment: Segment,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    /// Words asked for by their numbers: cut, or the edit cannot be made.
    Asked,
    /// Filler words, or a pause: stays in where cutting it would make more happen at once than a video may hold.
    Fillers,
    Pause,
}

/// A stretch of one segment (by its place in the order) to take out of the source.
struct Hole {
    at: usize,
    from: f64,
    to: f64,
    what: What,
}

/// The stretches that take out the words of `removed` (by their place in `heard`), and the pauses when asked.
fn holes(doc: &Doc, removed: &BTreeMap<usize, bool>, silences: bool) -> Vec<Hole> {
    let Video { order, segments } = &doc.parsed.video;
    let mut holes = Vec::new();
    for (at, id) in order.iter().enumerate() {
        let segment = &segments[id];
        // Whether each word goes, and as a filler.
        let words: Vec<(Option<bool>, &Word)> = doc.heard.iter().enumerate().filter(|(_, heard)| heard.segment == at).map(|(number, heard)| (removed.get(&number).copied(), &heard.word)).collect();
        let kept = doc.kept(&segment.asset);
        let mut hole = |from: f64, to: f64, what: What| {
            let (mut open, end) = (ms(from.max(segment.from)), ms(to.min(segment.out)));
            for &(a, b) in kept.iter().chain([&(end, end)]) {
                let up_to = ms(a).min(end);
                if up_to - open >= 0.05 {
                    holes.push(Hole { at, from: open, to: up_to, what });
                }
                open = open.max(ms(b));
            }
        };
        // Until when the words that stay are heard: two people may speak at once.
        let mut heard_to: Option<f64> = None;
        let mut first = 0;
        while first < words.len() {
            if words[first].0.is_some() {
                let mut last = first;
                while last + 1 < words.len() && words[last + 1].0.is_some() {
                    last += 1;
                }
                let after = words.get(last + 1).map(|(_, word)| *word);
                let from = heard_to.map_or(segment.from, |end| (end + MARGIN).min(words[first].1.s).max(end));
                let to = after.map_or(segment.out, |word| (word.s - MARGIN).max(words[last].1.e).min(word.s));
                let fillers = words[first..=last].iter().all(|(gone, _)| *gone == Some(true));
                hole(from, to, if fillers { What::Fillers } else { What::Asked });
                first = last + 1;
                continue;
            }
            // The pause before this word, unless what is before it goes (its cut takes the pause with it).
            let word = words[first].1;
            if silences && !(first > 0 && words[first - 1].0.is_some()) && word.s - heard_to.unwrap_or(segment.from) > PAUSE {
                hole(heard_to.map_or(segment.from, |end| end + MARGIN), word.s - MARGIN, What::Pause);
            }
            heard_to = Some(heard_to.map_or(word.e, |end| end.max(word.e)));
            first += 1;
        }
        if let (true, Some((None, _)), Some(end)) = (silences, words.last(), heard_to) {
            if segment.out - end > PAUSE {
                hole(end + MARGIN, segment.out, What::Pause);
            }
        }
    }
    holes
}

/// The video with the holes marked in `taken` cut out of it.
fn cut(doc: &Doc, holes: &[Hole], taken: &[bool]) -> Vec<Piece> {
    let Video { order, segments } = &doc.parsed.video;
    // Cuts move as the cuts there already are, so that the export can draw them.
    let joins: Vec<Option<&Value>> = order.iter().skip(1).map(|id| segments[id].transition.as_ref()).collect();
    let moved = joins.first().copied().flatten().filter(|one| joins.iter().all(|join| *join == Some(*one))).cloned();
    let mut used: BTreeSet<String> = segments.keys().cloned().collect();
    let mut next = 0;
    let mut pieces = Vec::new();
    for (at, id) in order.iter().enumerate() {
        let segment = &segments[id];
        let mut here: Vec<(f64, f64)> = holes.iter().zip(taken).filter(|(hole, taken)| **taken && hole.at == at).map(|(hole, _)| (hole.from, hole.to)).collect();
        if here.is_empty() {
            pieces.push(Piece { id: id.clone(), at, segment: segment.clone() });
            continue;
        }
        here.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut open = segment.from;
        let mut kept = Vec::new();
        for (from, to) in here.into_iter().chain([(segment.out, segment.out)]) {
            let holds_a_word = doc.heard.iter().any(|heard| heard.segment == at && within((heard.word.s + heard.word.e) / 2.0, open, from));
            if from - open >= SHORTEST_SEGMENT - 1e-9 && (holds_a_word || from - open >= SLIVER) {
                kept.push((open, from));
            }
            open = open.max(to);
        }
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
            pieces.push(Piece { id: piece_id, at, segment: Segment { from: ms(from), out: ms(to), transition, ..segment.clone() } });
        }
    }
    pieces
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
    let (segments, _) = video;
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
    let (start, end) = (moment(video, from)?, moment(video, to)?);
    (end > start).then_some((start, end))
}

/// When one anchor is on the finished video (`timeline.ts`, `at`); `None` when its moment was cut out.
fn moment(video: &(Vec<(&str, f64, f64, f64)>, f64), anchor: &Value) -> Option<f64> {
    let (segments, duration) = video;
    if let Some(t) = anchor["t"].as_f64() {
        Some(t.min(*duration))
    } else if let Some(end) = anchor["end"].as_f64() {
        Some((duration - end).max(0.0))
    } else {
        let src = anchor["src"].as_f64()?;
        segments.iter().find(|(_, from, to, _)| src >= *from && src <= *to).map(|(_, from, _, at)| at + src - from)
    }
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

/// The shortest a motion moment is made, and how long each kind is on when the words it is said over are shorter.
const SHORTEST_MOMENT: f64 = 0.8;

/// The moment an edit asks for: where it starts and ends in the source, and what it holds.
fn motion_moment(doc: &Doc, op: &Op) -> Result<(f64, f64, Value), String> {
    let range = doc.range(op)?;
    let (kind, name, long) = match op.op {
        Kind::SideText => (MotionKind::SideText, "side_text", 2.5),
        Kind::Count => (MotionKind::Count, "count", 3.0),
        Kind::Gauge => (MotionKind::Gauge, "gauge", 4.0),
        Kind::Quote => (MotionKind::Quote, "quote", 4.0),
        _ => (MotionKind::Pop, "emoji", 1.6),
    };
    let lines = op.lines.as_deref().unwrap_or_default();
    let mut held = json!({"kind": if kind == MotionKind::Pop { "pop" } else { name }});
    let number = |most: f64| op.number.filter(|number| (0.0..=most).contains(number)).ok_or_else(|| format!("{name} needs \"number\", from 0 to {most}"));
    match kind {
        MotionKind::SideText | MotionKind::Quote => {
            let words = lines.first().ok_or_else(|| format!("{name} needs \"lines\""))?;
            held["text"] = json!(shown(words, kind.most_text())?);
            if let (MotionKind::SideText, Some(sub)) = (kind, lines.get(1).filter(|sub| !sub.trim().is_empty())) {
                held["sub"] = json!(shown(sub, MOTION_SUB)?);
            }
        }
        MotionKind::Count | MotionKind::Gauge => {
            held["value"] = json!(number(if kind == MotionKind::Count { 1e12 } else { 100.0 })?);
            if let Some(words) = lines.first().filter(|words| !words.trim().is_empty()) {
                held["text"] = json!(shown(words, kind.most_text())?);
            }
            if let (MotionKind::Count, Some(unit)) = (kind, op.value.as_deref().filter(|unit| !unit.is_empty())) {
                if MOTION_PREFIXES.contains(&unit) {
                    held["prefix"] = json!(unit);
                } else if MOTION_SUFFIXES.contains(&unit) {
                    held["suffix"] = json!(unit);
                } else {
                    return Err(format!("a count's unit is one of {} {}, or left out", MOTION_PREFIXES.join(" "), MOTION_SUFFIXES.join(" ")));
                }
            }
        }
        MotionKind::Pop => held["emoji"] = json!(choice(op, &MOTION_STICKERS)?),
    }
    let from = doc.heard[*range.start()].word.s;
    let to = doc.heard[*range.end()].word.e.max(from + long).min(from + MOTION_SECONDS);
    Ok((from, to, held))
}

/// The moments asked for, put among those the clip has: one at a time, so each ends where the next starts.
fn place_moments(doc: &Doc, mut asked: Vec<(f64, f64, Value)>, motion: &mut Map<String, Value>) -> Result<(), String> {
    let main = &doc.parsed.video.segments[&doc.parsed.video.order[0]].asset;
    let there: Vec<(f64, f64)> = doc
        .parsed
        .motion
        .iter()
        .filter(|(id, item)| motion.get(*id) != Some(&Value::Null) && item["from"]["asset"].as_str().is_none_or(|asset| asset == main))
        .filter_map(|(_, item)| Some((item["from"]["src"].as_f64()?, item["to"]["src"].as_f64()?)))
        .collect();
    asked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let starts: Vec<f64> = asked.iter().map(|one| one.0).chain(there.iter().map(|one| one.0)).collect();
    let mut before = f64::MIN;
    for (from, to, mut held) in asked {
        let next = starts.iter().copied().filter(|start| *start > from).fold(to, f64::min);
        if from < before || there.iter().any(|&(start, end)| from >= start && from < end) || next - from < SHORTEST_MOMENT {
            return Err("two motion graphics would be on at once: put them on words further apart".into());
        }
        before = next;
        held["from"] = json!({"src": ms(from)});
        held["to"] = json!({"src": ms(next)});
        motion.insert(fresh("aim", &doc.parsed.motion, motion), held);
    }
    Ok(())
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
    let mut motion: Map<String, Value> = Map::new();
    let mut moments: Vec<(f64, f64, Value)> = Vec::new();
    let mut removed: BTreeMap<usize, bool> = BTreeMap::new();
    let mut silences = false;
    let mut keywords = parsed.captions.keywords.clone();
    let language = doc.language.split('-').next().unwrap_or("en");
    let fillers = Rules::load(&crate::paths::home(), language, "podcast").map_err(|error| format!("{error:#}"))?;

    // What is taken away goes first, so that an edit that adds in the same answer is not undone by it.
    for op in ops {
        match op.op {
            Kind::RemoveZooms if !parsed.zooms.is_empty() => {
                zooms.extend(parsed.zooms.keys().map(|id| (id.clone(), Value::Null)));
            }
            Kind::RemoveEffects if !parsed.effects.is_empty() => {
                effects.extend(parsed.effects.keys().map(|id| (id.clone(), Value::Null)));
            }
            Kind::ClearHighlights if !keywords.is_empty() => {
                keywords.clear();
            }
            Kind::RemoveMotion => {
                motion.extend(parsed.motion.keys().map(|id| (id.clone(), Value::Null)));
            }
            _ => {}
        }
    }
    for op in ops {
        match op.op {
            Kind::RemoveZooms | Kind::RemoveEffects | Kind::RemoveMotion | Kind::ClearHighlights => {}
            Kind::SideText | Kind::Count | Kind::Gauge | Kind::Quote | Kind::Emoji => moments.push(motion_moment(doc, op)?),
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
                captions.insert("style".into(), json!(style));
            }
            Kind::CaptionAnim => {
                let anim = choice(op, &[&ANIMATIONS[..], &["default"]].concat())?;
                captions.insert("anim".into(), if anim == "default" { Value::Null } else { json!(anim) });
            }
            Kind::CaptionPlace => {
                let place = choice(op, &[&PLACES[..], &["default"]].concat())?;
                captions.insert("place".into(), if place == "default" { Value::Null } else { json!(place) });
            }
            Kind::CaptionsOn | Kind::CaptionsOff => {
                let off = op.op == Kind::CaptionsOff;
                // The last of them holds.
                if off == parsed.captions.off {
                    captions.remove("off");
                } else {
                    captions.insert("off".into(), if off { json!(true) } else { Value::Null });
                }
            }
            Kind::Swears => {
                captions.insert("swears".into(), json!(choice(op, &SWEARS)?));
            }
            Kind::Highlight => {
                for number in doc.range(op)? {
                    let heard = &doc.heard[number].word;
                    let word = heard.show.as_deref().unwrap_or(&heard.text).trim_matches(|c: char| !c.is_alphanumeric()).to_string();
                    if !word.is_empty() && word.chars().count() <= 60 && !keywords.iter().any(|kept| kept.eq_ignore_ascii_case(&word)) && keywords.len() < MOST_KEYWORDS {
                        keywords.push(word);
                    }
                }
            }
            Kind::FixCaption => {
                let number = *doc.range(op)?.start();
                let value = shown(op.value.as_deref().unwrap_or_default(), 60)?;
                words.insert(doc.heard[number].id.clone(), json!({"show": value, "hidden": null}));
            }
            Kind::HideCaption => {
                for number in doc.range(op)? {
                    if !doc.heard[number].word.hidden {
                        words.insert(doc.heard[number].id.clone(), json!({"hidden": true}));
                    }
                }
            }
            Kind::Title => {
                let lines = op.lines.as_deref().filter(|lines| (1..=3).contains(&lines.len())).ok_or("title needs one to three \"lines\"")?;
                let lines = lines.iter().map(|line| shown(line, 60)).collect::<Result<Vec<_>, _>>()?;
                // The old words that stood out, and the old short title, were of the old one.
                if parsed.title.as_ref().is_none_or(|title| title.lines != lines) {
                    patch.insert("title".into(), json!({"lines": lines, "highlight": [], "short": null}));
                }
            }
            Kind::RemoveTitle => {
                patch.insert("title".into(), Value::Null);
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
            }
            Kind::ProgressBar => {
                let there = parsed.effects.iter().any(|(id, effect)| effect["kind"] == "progress_bar" && effects.get(id) != Some(&Value::Null));
                if !there && !effects.values().any(|effect| effect["kind"] == "progress_bar") {
                    let id = fresh("aie", &parsed.effects, &effects);
                    effects.insert(id, json!({"kind": "progress_bar", "from": {"t": 0}, "to": {"end": 0}}));
                }
            }
            Kind::Look => {
                let look = choice(op, &[&LOOKS[..], &["none"]].concat())?;
                // A look over all of it leaves room for no other.
                let others = parsed.effects.iter().filter(|(_, effect)| effect["kind"] == "look");
                effects.extend(others.map(|(id, _)| (id.clone(), Value::Null)));
                let strength = op.strength.unwrap_or(100);
                if !(5..=100).contains(&strength) {
                    return Err("a look's strength is 5 to 100".into());
                }
                // Left out of the document, it is the whole look.
                let strength = (strength < 100).then(|| f64::from(strength) / 100.0);
                patch.insert("look".into(), if look == "none" { Value::Null } else { json!({"name": look, "strength": strength}) });
            }
            Kind::FadeOut => {
                patch.insert("ending".into(), json!({"fade_out": 0.5, "audio_fade": 0.3}));
            }
        }
    }

    place_moments(doc, moments, &mut motion)?;

    // The video itself. Where cutting every filler and pause would crowd what is on screen, those that would are left.
    removed.retain(|&number, _| !doc.stays(&doc.heard[number]));
    let holes = holes(doc, &removed, silences);
    let fits = |taken: &[bool]| {
        let pieces = cut(doc, &holes, taken);
        limits(doc, &pieces, &zooms, &effects, &motion).map(|()| pieces)
    };
    let mut taken = vec![true; holes.len()];
    let pieces = match fits(&taken) {
        Ok(pieces) => pieces,
        Err(_) => {
            taken = holes.iter().map(|hole| hole.what == What::Asked).collect();
            let mut pieces = fits(&taken)?;
            for index in 0..holes.len() {
                if !taken[index] {
                    taken[index] = true;
                    match fits(&taken) {
                        Ok(more) => pieces = more,
                        Err(_) => taken[index] = false,
                    }
                }
            }
            pieces
        }
    };
    // A word is gone when its middle is in no part that stays; one said over another may still be heard.
    let gone: Vec<bool> = removed
        .iter()
        .filter(|(number, _)| {
            let heard = &doc.heard[**number];
            let middle = (heard.word.s + heard.word.e) / 2.0;
            !pieces.iter().any(|piece| piece.at == heard.segment && within(middle, piece.segment.from, piece.segment.out))
        })
        .map(|(_, filler)| *filler)
        .collect();
    let left = gone.len() < removed.len() || taken.contains(&false);
    let Video { order, segments } = &parsed.video;
    let length = |segment: &Segment| segment.out - segment.from;
    let cuts = Cuts {
        fillers: gone.iter().filter(|filler| **filler).count(),
        words: gone.iter().filter(|filler| !**filler).count(),
        pauses: holes.iter().zip(&taken).filter(|(hole, taken)| **taken && hole.what == What::Pause).count(),
        seconds: order.iter().map(|id| length(&segments[id])).sum::<f64>() - pieces.iter().map(|piece| length(&piece.segment)).sum::<f64>(),
    };
    let ids: Vec<&String> = pieces.iter().map(|piece| &piece.id).collect();
    let mut changed = Map::new();
    for piece in &pieces {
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
    }

    // Things pinned to a part that is gone are pinned to the moment alone.
    let lists: [(&str, &BTreeMap<String, Value>, &[&str]); 5] = [
        ("overlays", &parsed.overlays, &["from", "to"]),
        ("texts", &parsed.texts, &["from", "to"]),
        ("zooms", &parsed.zooms, &["from", "to"]),
        ("effects", &parsed.effects, &["from", "to"]),
        ("motion", &parsed.motion, &["from", "to"]),
    ];
    let unpinned = |anchor: &Value| anchor["seg"].as_str().is_some_and(|seg| gone.contains(&seg.to_string()));
    for (name, items, ends) in lists {
        for (id, item) in items {
            for end in ends.iter().filter(|end| unpinned(&item[**end])) {
                let made = match name {
                    "zooms" => &mut zooms,
                    "effects" => &mut effects,
                    "motion" => &mut motion,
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

    if keywords != parsed.captions.keywords {
        captions.insert("keywords".into(), json!(keywords));
    }
    if !words.is_empty() {
        captions.insert("words".into(), Value::Object(words));
    }
    if !captions.is_empty() {
        patch.insert("captions".into(), Value::Object(captions));
    }
    if !zooms.is_empty() {
        patch.insert("zooms".into(), Value::Object(zooms));
    }
    if !effects.is_empty() {
        patch.insert("effects".into(), Value::Object(effects));
    }
    if !motion.is_empty() {
        // Moments that were switched off would not be seen.
        if parsed.motion_off && motion.values().any(|moment| moment.get("kind").is_some()) {
            patch.insert("motionOff".into(), Value::Null);
        }
        patch.insert("motion".into(), Value::Object(motion));
    }
    prune(&mut patch, &doc.raw);
    let said = said(doc, &patch, &cuts);
    let patch = Value::Object(patch);
    if patch.to_string().len() > MOST_PATCH_BYTES {
        return Err("that changes too much at once".into());
    }
    let changes = patch.as_object().is_some_and(|patch| !patch.is_empty());
    let summary = if changes {
        let text = if said.is_empty() { "updated the clip".to_string() } else { said.join(", ") };
        let mut letters = text.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).chain(['.']).collect())
    } else {
        left.then(|| "Nothing was cut: it would crowd what is on screen, or clip what someone else is saying.".to_string())
    };
    Ok((patch, summary))
}

/// What the document may not go past once the change is made (`validate.ts`). Cuts bring what is pinned to the video
/// closer together, so everything that is on it is looked at, changed by this edit or not.
fn limits(doc: &Doc, pieces: &[Piece], zooms: &Map<String, Value>, effects: &Map<String, Value>, motion: &Map<String, Value>) -> Result<(), String> {
    let parsed = &doc.parsed;
    if pieces.is_empty() {
        return Err("nothing of the video would be left".into());
    }
    if pieces.len() > MOST_SEGMENTS {
        return Err(format!("that is more cuts than a video can hold ({MOST_SEGMENTS} parts)"));
    }
    let video = placed(pieces);
    if video.1 > MOST_SECONDS + 1e-6 {
        return Err("the video would be over 10 minutes".into());
    }
    if crowded(video.0.iter().map(|segment| segment.3).collect(), SEGMENTS_A_SECOND) {
        return Err("the cuts would come too fast: cut fewer, longer stretches".into());
    }
    let stretches = |items: &[&Value]| -> Vec<(f64, f64)> { items.iter().filter_map(|item| on_screen(&video, &item["from"], &item["to"])).collect() };
    let after = |old: &'_ BTreeMap<String, Value>, new: &'_ Map<String, Value>| -> Vec<Value> {
        old.iter().filter(|(id, _)| new.get(*id) != Some(&Value::Null)).map(|(_, item)| item).chain(new.iter().filter(|(id, item)| !old.contains_key(*id) && !item.is_null()).map(|(_, item)| item)).cloned().collect()
    };
    let (zooms, effects, motion) = (after(&parsed.zooms, zooms), after(&parsed.effects, effects), after(&parsed.motion, motion));
    if motion.len() > MOST_MOTION {
        return Err(format!("a video has at most {MOST_MOTION} motion graphics"));
    }
    let stickers: Vec<&Value> = effects.iter().filter(|effect| effect["kind"] == "sticker").collect();
    let lists: [(&str, Vec<&Value>, usize, Option<usize>); 6] = [
        ("close-ups", zooms.iter().collect(), AT_ONCE, None),
        ("effects", effects.iter().collect(), AT_ONCE, Some(EFFECTS_A_SECOND)),
        ("stickers", stickers.clone(), STICKERS_AT_ONCE, None),
        ("pictures over the video", parsed.overlays.values().collect(), OVERLAYS_AT_ONCE, None),
        ("texts", parsed.texts.values().collect(), AT_ONCE, None),
        ("motion graphics", motion.iter().collect(), 1, None),
    ];
    for (name, items, at_once, a_second) in lists {
        if items.len() > MOST_ITEMS {
            return Err(format!("there would be too many {name}"));
        }
        let shown = stretches(&items);
        if most_at_once(&shown) > at_once || a_second.is_some_and(|most| crowded(shown.iter().map(|run| run.0).collect(), most)) {
            return Err(format!("too many {name} would be on at once: add fewer, apart from each other"));
        }
    }
    let seconds = |items: &[&Value]| stretches(items).iter().map(|(from, to)| to - from).sum::<f64>();
    let asset = &pieces[0].segment.asset;
    let fps = parsed.canvas["fps"].as_f64().unwrap_or(0.0).max(parsed.assets[asset.as_str()]["fps"].as_f64().unwrap_or(0.0));
    if seconds(&parsed.overlays.values().collect::<Vec<_>>()) > MOST_SECONDS + 1e-6 || seconds(&stickers) * fps > MOST_STICKER_PICTURES + 1e-6 {
        return Err("too much would be drawn over the video".into());
    }
    let sounds = parsed.audio.as_ref().and_then(|audio| audio["sfx"].as_object());
    if crowded(sounds.into_iter().flatten().filter_map(|(_, sound)| moment(&video, &sound["at"])).collect(), SOUNDS_A_SECOND) {
        return Err("sounds would come too close together: cut less around them".into());
    }
    Ok(())
}

/// Takes out of a merge patch what would change nothing, so that what is said of it is true.
fn prune(patch: &mut Map<String, Value>, doc: &Value) {
    patch.retain(|key, value| {
        let old = &doc[key.as_str()];
        match value {
            Value::Null => !old.is_null(),
            Value::Object(inner) if old.is_object() => {
                prune(inner, old);
                !inner.is_empty()
            }
            value => value != old,
        }
    });
}

/// What a video gets shorter by.
struct Cuts {
    fillers: usize,
    words: usize,
    pauses: usize,
    seconds: f64,
}

/// What the patch does, in words for the person: only what it holds is claimed.
fn said(doc: &Doc, patch: &Map<String, Value>, cuts: &Cuts) -> Vec<String> {
    let parsed = &doc.parsed;
    let mut said: Vec<String> = Vec::new();
    let none = Map::new();
    let part = |name: &str| patch.get(name).and_then(Value::as_object).unwrap_or(&none);
    let (captions, zooms, effects) = (part("captions"), part("zooms"), part("effects"));
    let removed = |items: &Map<String, Value>| items.iter().filter(|(_, item)| item.is_null()).map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let added = |items: &Map<String, Value>, old: &BTreeMap<String, Value>| items.iter().filter(|(id, item)| !old.contains_key(*id) && !item.is_null()).map(|(_, item)| item.clone()).collect::<Vec<_>>();
    if !removed(zooms).is_empty() {
        said.push("removed the close-ups".into());
    }
    let gone = removed(effects);
    let looks = gone.iter().filter(|id| parsed.effects.get(*id).is_some_and(|effect| effect["kind"] == "look")).count();
    if gone.len() > looks {
        said.push("removed the effects".into());
    } else if looks > 0 && !patch.contains_key("look") {
        said.push("removed the colour look".into());
    }
    let keywords = captions.get("keywords").and_then(Value::as_array).map(|now| now.iter().filter_map(Value::as_str).collect::<Vec<_>>());
    if keywords.as_ref().is_some_and(|now| parsed.captions.keywords.iter().any(|old| !now.contains(&old.as_str()))) {
        said.push("cleared the highlighted words".into());
    }
    if let Some(style) = captions.get("style").and_then(Value::as_str) {
        said.push(format!("changed the captions to the {} style", style.replace('_', " ")));
    }
    if captions.contains_key("anim") {
        said.push("changed how the captions come in".into());
    }
    if captions.contains_key("place") {
        said.push("moved the captions".into());
    }
    if let Some(off) = captions.get("off") {
        said.push(format!("turned the captions {}", if off == &Value::Bool(true) { "off" } else { "on" }));
    }
    if captions.contains_key("swears") {
        said.push("changed how swear words are shown".into());
    }
    match patch.get("title") {
        Some(Value::Null) => said.push("removed the title".into()),
        Some(title) if !title["lines"].is_null() => said.push("wrote a new title".into()),
        _ => {}
    }
    match patch.get("look") {
        Some(Value::Null) => said.push("removed the colour look".into()),
        Some(look) => said.push(look["name"].as_str().map_or_else(|| "changed how strong the colour look is".into(), |name| format!("added the {} colour look", name.replace('_', " ")))),
        None => {}
    }
    let new = added(effects, &parsed.effects);
    let bars = new.iter().filter(|effect| effect["kind"] == "progress_bar").count();
    if bars > 0 {
        said.push("added a progress bar".into());
    }
    let motion = part("motion");
    if !removed(motion).is_empty() && motion.values().all(Value::is_null) {
        said.push("removed the motion graphics".into());
    }
    let moments = motion.values().filter(|moment| moment.get("kind").is_some()).count();
    if moments > 0 {
        said.push(format!("added {}", plural(moments, "motion graphic")));
    }
    if patch.contains_key("ending") {
        said.push("added a fade at the end".into());
    }
    if patch.contains_key("video") {
        for (count, verb, what) in [(cuts.fillers, "removed", "filler word"), (cuts.words, "cut", "word"), (cuts.pauses, "cut", "pause")] {
            if count > 0 {
                said.push(format!("{verb} {}", plural(count, what)));
            }
        }
        said.push(format!("{:.1} seconds shorter", cuts.seconds));
    }
    let words = captions.get("words").and_then(Value::as_object).unwrap_or(&none);
    let count = |of: &dyn Fn(&Value) -> bool| words.values().filter(|word| of(word)).count();
    let highlighted = keywords.map_or(0, |now| now.iter().filter(|word| !parsed.captions.keywords.iter().any(|old| old == *word)).count());
    for (count, verb, what) in [
        (highlighted, "highlighted", "word"),
        (count(&|word| word.get("show").is_some()), "corrected", "caption word"),
        (count(&|word| word["hidden"] == true), "hid", "caption word"),
        (added(zooms, &parsed.zooms).len(), "added", "close-up"),
        (new.len() - bars, "added", "effect"),
    ] {
        if count > 0 {
            said.push(format!("{verb} {}", plural(count, what)));
        }
    }
    said
}
