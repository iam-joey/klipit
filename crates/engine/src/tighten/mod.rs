//! "AI edit my video": a whole recording made tight. Filler words, long pauses, false starts and earlier takes are cut,
//! the jumps are eased with small changes of zoom (the sound is already crossfaded at every cut by the export), key lines
//! get a close-up, and the result is one clip file of the whole recording and its edit document, with a record of every
//! cut so that the editor can bring any of them back.
//!
//! [`rules`] finds what needs no judgement; [`model`] asks for the rest, within a small spending cap, and is left out
//! when there is no model. [`motion`] asks, within the same cap, where motion graphics go, when the person wants them.

mod clean;
mod doc;
mod hook;
mod model;
mod motion;
mod rules;
mod sound;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clips::{self, ClipFile, ClipWord, Cut, CutReason, Hide, Part, Rect, Span};
use crate::intake::VideoInfo;
use crate::model::ModelProvider;
use crate::problem::{Code, Problem, OWN_FILE};
use crate::speech::{ms, Transcript, Word};

pub use clean::PUNCH;
pub use doc::{framing, punched_zooms, video};
pub(crate) use hook::ASKS as HOOK_ASKS;
pub use sound::Sound;
pub(crate) use model::ASKS;
pub(crate) use motion::ASKS as MOTION_ASKS;
pub use model::MOST_USD;

/// One number of `crates/engine/limits.json`, which the API (`apps/api/src/pricing.ts`) and the orchestrator
/// (`deploy/modal/orchestrator.py`) read too.
fn limit(name: &str) -> f64 {
    static LIMITS: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../../limits.json")).expect("limits.json is JSON"));
    LIMITS[name].as_f64().expect("limits.json has this number")
}

/// The longest recording that is edited.
pub fn most_recording() -> f64 {
    limit("mostRecordingSeconds")
}

/// What a recording may be over that and still be taken; so also the longest stretch of one that an export may need.
pub fn longest_recording() -> f64 {
    most_recording() + limit("recordingSpareSeconds")
}

/// The most files one recording is joined from (take 1, take 2...).
pub fn most_takes() -> usize {
    limit("mostTakes") as usize
}
pub const MOST_SECONDS: f64 = 600.0;
/// The most parts the video is kept in (the document takes 500, and the person may split some).
const MOST_KEPT: usize = 450;
/// The most parts that may begin within one second.
const KEPT_A_SECOND: usize = 5;
/// A kept part shorter than this with no word in it is not worth keeping.
const SLIVER: f64 = 0.6;
const SHORTEST_SEGMENT: f64 = 0.1;
/// How much of the quiet round a hesitation goes with it.
const BREATHING: f64 = 0.03;
/// Cuts that jump over more than this change the zoom, and no sooner than this after the last change.
const JUMP: f64 = 0.4;
const ZOOM_APART: f64 = 3.0;
const JUMP_ZOOM: f64 = 1.08;
const KEY_ZOOM: f64 = 1.18;
/// Key lines get a close-up no closer together than this (seconds of the finished video).
const KEY_APART: f64 = 20.0;

/// How hard the talk is cut: a cut of the chosen strength or a gentler one is taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    Light,
    #[default]
    Normal,
    Strong,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// Reels, TikTok, Shorts.
    #[default]
    #[serde(rename = "9:16")]
    Tall,
    /// YouTube.
    #[serde(rename = "16:9")]
    Wide,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub strength: Strength,
    pub format: Format,
    /// Whether motion graphics are added (the API asks for them only when it has them on).
    pub motion: bool,
    /// Whether b-roll is laid over it once it is cut (the `broll` step; the cutting itself does nothing with this).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub broll: bool,
    /// One design for the whole video. Without one it is cut and captioned as it always was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// A few opening words, two to four caption words with one highlighted, punch-ins on sentence starts.
    Clean,
}

/// The seconds the clean look's opening words are on. B-roll leaves them to the speaker, in either look.
pub const HOOK_SECONDS: f64 = 3.0;

impl Style {
    /// The accent and the fonts the words are drawn in.
    fn design(self) -> clips::MotionStyle {
        match self {
            Self::Clean => clips::MotionStyle { look: clips::Look::Clean, accent: clips::Accent::YELLOW, fonts: clips::FontPair::Bold },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Filler,
    Pause,
    FalseStart,
    Retake,
}

/// A stretch of the recording that a cut of strength `level` takes out.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    from: f64,
    to: f64,
    reason: Reason,
    level: Strength,
    /// The words it takes, by their places in the transcript.
    words: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// The length of the finished video, and of the recording.
    pub seconds: f64,
    pub recording: f64,
    /// Cuts made at the chosen strength, by reason.
    pub cuts: BTreeMap<Reason, usize>,
    /// Whether the model's judgement is in it; without, only the rules' finds are.
    pub model_used: bool,
    /// The motion graphics added.
    pub motion: usize,
}

#[derive(Debug, Clone)]
pub struct Made {
    pub clip: ClipFile,
    pub doc: Value,
    pub summary: Summary,
}

/// What stays when `cuts` are taken out of a video `duration` seconds long: what lies between them, less the slivers that
/// hold no word.
fn keep(cuts: &[(f64, f64)], words: &[Word], duration: f64) -> Vec<Span> {
    let mut sorted = cuts.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut kept = Vec::new();
    let mut open = 0.0f64;
    let mut next = 0;
    for (from, to) in sorted.into_iter().chain([(duration, duration)]) {
        // Rounding must not take a part past the video's end.
        let (start, end) = (ms(open), ms(from).min(duration));
        if end - start >= SHORTEST_SEGMENT - 1e-9 {
            while words.get(next).is_some_and(|word| (word.start + word.end) / 2.0 < start) {
                next += 1;
            }
            let spoken = words.get(next).is_some_and(|word| (word.start + word.end) / 2.0 < end);
            if spoken || end - start >= SLIVER {
                kept.push(Span { start, end });
            }
        }
        open = open.max(to);
    }
    kept
}

/// The first place where too many parts begin within one second of the finished video, or `None`: from where to where of
/// the recording the parts in it reach.
fn crowded(kept: &[Span]) -> Option<(f64, f64)> {
    let mut starts = Vec::with_capacity(kept.len());
    let mut clock = 0.0;
    for span in kept {
        starts.push(clock);
        clock += span.seconds();
    }
    (KEPT_A_SECOND..starts.len()).find(|&index| starts[index] - starts[index - KEPT_A_SECOND] < 1.0).map(|index| (kept[index - KEPT_A_SECOND].start, kept[index].start))
}

/// The cuts of `strength` among `found`, with the smallest pauses (then fillers) left in where the video would otherwise
/// be in more parts than it may be. Those left in are taken out of `found`: what is recorded at this strength is cut.
fn chosen(found: &mut Vec<Candidate>, strength: Strength, words: &[Word], duration: f64) -> Vec<Span> {
    loop {
        let cuts: Vec<(f64, f64)> = found.iter().filter(|cut| cut.level <= strength).map(|cut| (cut.from, cut.to)).collect();
        let kept = keep(&cuts, words, duration);
        let tight = crowded(&kept);
        if tight.is_none() && kept.len() <= MOST_KEPT {
            return kept;
        }
        let (from, to) = tight.unwrap_or((0.0, duration));
        let smallest = found
            .iter()
            .enumerate()
            .filter(|(_, cut)| cut.level <= strength && cut.to > from && cut.from < to)
            .min_by(|(_, a), (_, b)| (a.reason != Reason::Pause, a.to - a.from).partial_cmp(&(b.reason != Reason::Pause, b.to - b.from)).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(index, _)| index);
        match smallest {
            Some(index) => {
                found.remove(index);
            }
            None => return kept,
        }
    }
}

/// The lines that get a close-up when no model names them: what is said with force.
fn strong_lines(transcript: &Transcript) -> Vec<(usize, usize)> {
    const OPENS: [&str; 6] = ["here s", "the thing is", "the truth is", "remember", "this is why", "my point"];
    transcript
        .sentences
        .iter()
        .filter(|sentence| {
            let spoken: String = sentence.text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
            sentence.word_count >= 4 && sentence.word_count <= 25 && (sentence.text.trim_end().ends_with('!') || OPENS.iter().any(|opens| spoken.starts_with(opens)))
        })
        .map(|sentence| (sentence.first_word, sentence.first_word + sentence.word_count - 1))
        .collect()
}

/// The changes of zoom: in and out at the jumps, and close-ups on the key lines.
fn zooms(kept: &[Span], words: &[Word], lines: &[(usize, usize)]) -> Vec<clips::Zoom> {
    // The stretches of the recording and how close each is shown.
    let mut held: Vec<(f64, f64, f64)> = Vec::new();
    let (mut clock, mut changed, mut close) = (0.0, 0.0, false);
    for (index, span) in kept.iter().enumerate() {
        if index > 0 && span.start - kept[index - 1].end >= JUMP && clock - changed >= ZOOM_APART {
            close = !close;
            changed = clock;
        }
        held.push((span.start, span.end, if close { JUMP_ZOOM } else { 1.0 }));
        clock += span.seconds();
    }
    let mut keys: Vec<(f64, f64)> = Vec::new();
    let mut last_key = f64::NEG_INFINITY;
    let mut sorted = lines.to_vec();
    sorted.sort_unstable();
    for (first, last) in sorted {
        let (Some(first), Some(last)) = (words.get(first), words.get(last)) else { continue };
        // Where it starts in the finished video, when it is in it.
        let mut before = 0.0;
        let at = kept.iter().find_map(|span| {
            let found = (first.start >= span.start && first.start < span.end).then(|| before + first.start - span.start);
            before += span.seconds();
            found
        });
        if let Some(at) = at.filter(|at| at - last_key >= KEY_APART && last.end - first.start >= 1.0) {
            keys.push((first.start, last.end));
            last_key = at;
        }
    }
    let mut steps: Vec<clips::Zoom> = Vec::new();
    for &(from, to, scale) in &held {
        let mut edges: Vec<f64> = keys.iter().flat_map(|&(a, b)| [a, b]).filter(|edge| *edge > from && *edge < to).collect();
        edges.push(from);
        edges.sort_by(f64::total_cmp);
        for edge in edges {
            let zoom = if keys.iter().any(|&(a, b)| a <= edge && edge < b) { KEY_ZOOM } else { scale };
            if zoom != steps.last().map_or(1.0, |step| step.zoom) {
                steps.push(clips::Zoom { at: ms(edge), zoom });
            }
        }
    }
    steps
}

/// The 16:9 frame has one look: the whole picture (its middle, of a video of another shape), the captions near the bottom.
/// A tall video is shown whole instead, in the middle with black at its sides: its middle band would lose the speaker's head.
/// Gives it to the parts of `clip` that have no framing, and notes the clip as planned so that no layout is chosen for it.
pub fn wide(clip: &mut ClipFile) {
    let (width, height) = (clip.video.width, clip.video.height);
    let even = |value: f64| ((value / 2.0).floor() as u32 * 2).max(2);
    let shape = clip.shape().height();
    let tall_video = height > width;
    let mut picture = Rect { x: 0, y: 0, width: 1080, height: shape };
    let crop = if tall_video {
        picture.width = even(f64::from(shape) * f64::from(width) / f64::from(height)).min(1080);
        picture.x = (1080 - picture.width) / 2;
        Rect { x: 0, y: 0, width, height }
    } else if u64::from(width) * 9 >= u64::from(height) * 16 {
        let wide = even(f64::from(height) * 16.0 / 9.0).min(width);
        Rect { x: (width - wide) / 2, y: 0, width: wide, height }
    } else {
        // More of what is above the middle than below it: that is where faces are.
        let tall = even(f64::from(width) * 9.0 / 16.0).min(height);
        Rect { x: 0, y: (height - tall) / 4, width, height: tall }
    };
    // Where a person talking to camera usually has their face: what a close-up closes in on.
    let focus = if tall_video {
        Rect { x: crop.width / 4, y: crop.height / 8, width: (crop.width / 2).max(1), height: (crop.height * 3 / 10).max(1) }
    } else {
        Rect { x: crop.x + crop.width * 2 / 5, y: crop.y + crop.height / 5, width: (crop.width / 5).max(1), height: (crop.height * 7 / 20).max(1) }
    };
    // The same place on the frame, taken for the face: nothing looks for one in a wide video, and what is drawn beside the speaker keeps off it.
    let on_frame = |value: u32, from: u32, to: u32| (u64::from(value) * u64::from(to) / u64::from(from.max(1))) as u32;
    let face = Rect {
        x: picture.x + on_frame(focus.x - crop.x, crop.width, picture.width),
        y: on_frame(focus.y - crop.y, crop.height, picture.height),
        width: on_frame(focus.width, crop.width, picture.width),
        height: on_frame(focus.height, crop.height, picture.height),
    };
    for part in clip.parts.iter_mut().filter(|part| part.layout == "auto" || part.crop.is_empty()) {
        part.layout = "speaker_focus".into();
        // A close-up closes in from the top: nobody looks for the face here, so where the head ends above is not known, and it is not cut off.
        part.crop = BTreeMap::from([("picture".to_string(), crop), ("focus".to_string(), Rect { y: crop.y, ..focus })]);
        part.faces = vec![face];
    }
    let settings = clip.layout_settings.entry("speaker_focus".into()).or_default();
    settings.entry("placement".into()).or_insert_with(|| json!({"picture": picture}));
    settings.entry("safe_zones".into()).or_insert_with(|| json!({"title": {"x": 90, "y": 30, "width": 900, "height": 110}, "captions": {"x": 90, "y": 440, "width": 900, "height": 130}}));
    clip.planned_for = Some(crate::layouts::plan::planned_for(clip.recipe.as_ref()));
}

/// The clip file of the whole recording with `kept` of it.
#[allow(clippy::too_many_arguments)]
fn clip_file(info: &VideoInfo, transcript: &Transcript, words: &[Word], kept: Vec<Span>, found: &[Candidate], settings: Settings, zooms: Vec<clips::Zoom>, moments: Vec<clips::Motion>) -> Result<ClipFile> {
    let cuts = kept
        .windows(2)
        .map(|pair| {
            let why = found.iter().find(|cut| cut.level <= settings.strength && cut.to > pair[0].end && cut.from < pair[1].start).map(|cut| cut.reason);
            let reason = match why {
                Some(Reason::Filler) => CutReason::Filler,
                Some(Reason::Pause) | None => CutReason::Pause,
                Some(Reason::FalseStart | Reason::Retake) => CutReason::Hand,
            };
            Cut { reason, earliest: pair[0].end, latest: pair[1].start, hide: Hide::Zoom }
        })
        .collect();
    let title: String = info.title.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_string();
    let mut recipe = json!({"name": "edit", "tightened": true, "title": {"mode": "off"}});
    if settings.format == Format::Wide {
        recipe["size"] = json!("16:9");
    } else if u64::from(info.height) * 5 >= u64::from(info.width) * 8 {
        // A video that is already tall, about 9:16, fills the frame, with the captions on it: a picture above them would cut it off.
        recipe["frame"] = json!("solo");
    }
    let design = settings.style.map(Style::design);
    match design {
        // The clean look's words have their own font and colour, over a picture that fills the frame (a video too small for
        // that keeps the room under it: `layouts::plan`).
        Some(_) if settings.style == Some(Style::Clean) => {
            if settings.format != Format::Wide {
                recipe["captions"] = json!({"place": clips::CaptionPlace::Chest});
            }
        }
        Some(style) => recipe["brand"] = json!({"font": style.fonts.display(), "accent": style.accent}),
        None => {}
    }
    let start = kept.first().map_or(0.0, |span| span.start);
    let mut clip = ClipFile {
        version: clips::VERSION,
        id: "1-edit".into(),
        video: clips::Video::new(info, transcript),
        parts: vec![Part { start, layout: "auto".into(), crop: BTreeMap::new(), speaker: None, picked: false, faces: Vec::new(), backdrop: None, burned: Vec::new() }],
        kept,
        cuts,
        words: words.iter().map(|word| ClipWord { text: word.text.clone(), start: word.start, end: word.end, confidence: word.confidence.clamp(0.0, 1.0), fix: None }).collect(),
        hook_words: None,
        zoomed_in: false,
        hook: clips::Hook { lines: vec![if title.is_empty() { "My video".into() } else { title }], highlight: Vec::new(), short: None },
        patches: Vec::new(),
        layout_settings: BTreeMap::new(),
        planned_for: None,
        studio_choice: None,
        captions: clips::Captions { style: if settings.style == Some(Style::Clean) { "clean" } else { clips::default_style("podcast") }.into(), keywords: Vec::new(), swears: clips::SwearMode::Show },
        zooms,
        effects: Vec::new(),
        overlays: Vec::new(),
        motion: moments,
        motion_style: design,
        recipe: Some(serde_json::from_value(recipe)?),
        sounds: clips::Sounds { on: false, volume: 1.0, auto: false, cues: Vec::new() },
        voice: Some(clips::Voice::AI_EDIT),
        music: None,
        scorecard: None,
        best_moment: None,
        lead_framed: None,
        post: None,
        mature: Vec::new(),
        blur_mature: None,
        steps: Vec::new(),
    };
    if settings.format == Format::Wide {
        wide(&mut clip);
    }
    clips::check(&clip)?;
    Ok(clip)
}

/// Makes the recording tight. `home` holds the filler lists; what the model uses is counted in `folder`, as for every job.
/// Without a `provider` only the rules cut. With the recording's `sound`, cuts land where it is quiet, and talk that the
/// words do not have is not taken for a pause.
pub fn run(home: &Path, folder: &Path, info: &VideoInfo, transcript: &Transcript, sound: Option<&Sound>, settings: Settings, provider: Option<&dyn ModelProvider>) -> Result<Made> {
    if info.duration > longest_recording() {
        return Err(too_long("The recording is over 15 minutes long, which is more than can be edited for now."));
    }
    // One frame short of the end: a file often holds less than its length says, and parts are rounded to whole frames, so
    // a video cut to the very end came out a frame short and failed its check.
    let fps = if info.fps.is_finite() && info.fps > 0.0 { info.fps } else { 30.0 };
    let duration = ((info.duration * fps + 1e-6).floor() - 1.0).max(1.0) / fps;
    // Words in the order they are said, inside the video.
    // Speech services can time the last words a little past the end, or give a word an end before its start: such times
    // are pulled inside the video (the word's place in the list is kept, as sentences point at it by number).
    if !info.duration.is_finite() || transcript.words.iter().any(|word| !word.start.is_finite() || !word.end.is_finite()) {
        return Err(Problem::new(Code::BadFile, "The words of this recording have broken times.").about(OWN_FILE).into());
    }
    let last = (duration - 0.01).max(0.0);
    let mut words: Vec<Word> = transcript
        .words
        .iter()
        .map(|word| {
            let mut word = word.clone();
            word.start = word.start.clamp(0.0, last);
            word.end = word.end.clamp(word.start, duration.max(word.start));
            word
        })
        .collect();
    if words.is_empty() {
        return Err(Problem::no_speech("Nothing is said in this recording.").into());
    }
    if words.windows(2).any(|pair| pair[1].start < pair[0].start) {
        return Err(Problem::new(Code::BadFile, "The words of this recording are not in order.").about(OWN_FILE).into());
    }
    // The "um"s that speech to text left out are found by ear.
    let mut hesitations = Vec::new();
    if let Some(sound) = sound {
        sound.retime(&mut words);
        hesitations = sound.hesitations(&mut words);
    }
    let rules = clips::Rules::load(home, &transcript.language, "podcast")?;
    let mut found = rules::candidates(&words, &transcript.sentences, duration, &transcript.language, &rules, sound);
    // It is quiet on both sides, where the cut's edges go; never into a word's time.
    found.extend(hesitations.into_iter().map(|(from, to)| {
        let middle = (from + to) / 2.0;
        let (before, after): (Vec<&Word>, Vec<&Word>) = words.iter().partition(|word| word.start + word.end < 2.0 * middle);
        let from = before.iter().map(|word| word.end).fold((from - BREATHING).max(0.0), f64::max);
        let to = after.iter().map(|word| word.start).fold((to + BREATHING).min(duration), f64::min);
        // One with nothing left of it is dropped with the other short cuts.
        Candidate { from, to, reason: Reason::Filler, level: Strength::Normal, words: None }
    }));
    let reply = match provider.filter(|provider| !crate::model::heuristic::is_offline(*provider)) {
        Some(provider) => model::ask(folder, &words, &transcript.sentences, provider)?,
        None => None,
    };
    let lines = match &reply {
        Some(reply) => reply.key_lines.iter().map(|line| (line.from - 1, line.to - 1)).collect(),
        None => strong_lines(transcript),
    };
    for asked in reply.iter().flat_map(|reply| &reply.cuts) {
        let range = (asked.from - 1, asked.to - 1);
        let (reason, level) = match asked.why {
            model::Why::Retake => (Reason::Retake, Strength::Normal),
            model::Why::FalseStart => (Reason::FalseStart, Strength::Normal),
            // Talk off the subject is padding: only a hard cut loses it.
            model::Why::Aside => (Reason::Filler, Strength::Strong),
        };
        let (from, to) = rules::around(&words, range, duration);
        // The rules may have found the same.
        let known = found.iter().any(|cut| cut.level <= level && cut.words.is_some() && (cut.to.min(to) - cut.from.max(from)) >= 0.8 * (to - from));
        if !known {
            found.push(Candidate { from, to, reason, level, words: Some(range) });
        }
    }
    for cut in &mut found {
        if let Some(sound) = sound {
            rules::snap(cut, &words, sound);
        }
        (cut.from, cut.to) = (ms(cut.from.max(0.0)), ms(cut.to).min(duration));
    }
    found.retain(|cut| cut.to - cut.from >= 0.05);
    found.sort_by(|a, b| a.from.total_cmp(&b.from).then(a.level.cmp(&b.level)));
    // Two rules may find the same stretch: one record of it is enough.
    let mut told: Vec<Candidate> = Vec::with_capacity(found.len());
    for cut in found {
        let covers = |a: &Candidate, b: &Candidate| a.level <= b.level && a.from <= b.from + 0.01 && a.to >= b.to - 0.01;
        if !told.iter().rev().take(8).any(|other| covers(other, &cut)) {
            if told.last().is_some_and(|other| covers(&cut, other)) {
                told.pop();
            }
            told.push(cut);
        }
    }
    let mut found = told;
    // A record too many: the smallest pauses are forgotten first.
    if found.len() > doc::MOST_CUTS {
        let mut pauses: Vec<f64> = found.iter().filter(|cut| cut.reason == Reason::Pause).map(|cut| cut.to - cut.from).collect();
        pauses.sort_by(f64::total_cmp);
        let longer = pauses.get(found.len() - doc::MOST_CUTS).copied().unwrap_or(f64::INFINITY);
        found.retain(|cut| cut.reason != Reason::Pause || cut.to - cut.from >= longer);
        found.truncate(doc::MOST_CUTS);
    }
    let kept = chosen(&mut found, settings.strength, &words, duration);
    if kept.is_empty() {
        return Err(Problem::no_speech("Nothing would be left of this recording.").into());
    }
    let seconds: f64 = kept.iter().map(Span::seconds).sum();
    if seconds > MOST_SECONDS {
        return Err(too_long("The edited video would be over 10 minutes long, which is more than can be made for now."));
    }
    let zooms = match settings.style {
        Some(Style::Clean) => clean::punches(&kept, &words, &transcript.sentences),
        None => zooms(&kept, &words, &lines),
    };
    let asked = provider.filter(|provider| !crate::model::heuristic::is_offline(*provider));
    let opening = asked.filter(|_| settings.style == Some(Style::Clean)).and_then(|provider| {
        let said: Vec<&str> = words.iter().filter(|word| kept.iter().any(|span| word.start >= span.start && word.start < span.end)).map(|word| word.text.as_str()).collect();
        hook::write(folder, &said.join(" "), provider)
    });
    let moments = match asked.filter(|_| settings.motion) {
        Some(provider) => motion::pick(folder, &words, &transcript.sentences, &kept, settings.style.map(|style| style.design().look), provider),
        None => Vec::new(),
    };
    let mut clip = clip_file(info, transcript, &words, kept, &found, settings, zooms, moments)?;
    clip.hook_words = opening.map(|text| clips::HookWords { text, seconds: HOOK_SECONDS });
    let doc = doc::document(&clip, info, &found, settings.strength);
    let mut counts = BTreeMap::new();
    for cut in found.iter().filter(|cut| cut.level <= settings.strength) {
        *counts.entry(cut.reason).or_insert(0) += 1;
    }
    let summary = Summary { seconds: (seconds * 10.0).round() / 10.0, recording: duration, cuts: counts, model_used: reply.is_some(), motion: clip.motion.len() };
    Ok(Made { clip, doc, summary })
}

/// Chooses the words the captions of the clean look highlight (`clean::highlights`), with the stresses of the recording's sound at
/// `speech`. Sound that cannot be read leaves them to be chosen from the words alone.
pub fn stress(home: &Path, speech: &Path, made: &mut Made) {
    if !made.clip.clean() {
        return;
    }
    let found = crate::moments::clip::stresses(home, speech, &made.clip).unwrap_or_else(|error| {
        tracing::warn!("no stressed words: {}", crate::logging::redact(&format!("{error:#}")));
        Vec::new()
    });
    let clip = &made.clip;
    let said = clip.words.iter().filter(|word| clip.kept.iter().any(|span| word.start >= span.start && word.start < span.end)).map(|word| word.text.as_str());
    let point = clip.hook_words.as_ref().map_or("", |hook| hook.text.as_str());
    let keywords = clean::highlights(said, found.iter().map(|(word, strength)| (word.as_str(), *strength)), point);
    made.doc["captions"]["keywords"] = json!(keywords);
    made.clip.captions.keywords = keywords;
}

fn too_long(what: &str) -> anyhow::Error {
    Problem::new(Code::TooLong, what).fix("Record it in shorter parts, and edit each.").into()
}
