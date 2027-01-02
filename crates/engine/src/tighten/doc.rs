//! The edit document (`packages/editdoc`) of a tightened recording: the clip as the editor changes it, with a record of
//! every cut. It says what the API's reading of the clip file would (`apps/api/src/seed.ts`), and the cuts besides.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use crate::clips::{ClipFile, Motion, Rect};
use crate::intake::VideoInfo;

use super::{Candidate, Strength};

/// The most a document records (`packages/editdoc`, `MOST_CUTS`).
pub(super) const MOST_CUTS: usize = 2000;
/// The most close-ups a document takes (`packages/editdoc`, `zooms`).
pub(super) const MOST_ZOOMS: usize = 500;
/// The id the engine gives: the API gives the document its own.
const ID: &str = "edit";

/// One line of at most `most` characters.
fn line(text: &str, most: usize) -> String {
    text.replace(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'), " ").chars().take(most).collect::<String>().trim().to_string()
}

fn by_number(prefix: &str, items: impl IntoIterator<Item = Value>) -> Map<String, Value> {
    items.into_iter().enumerate().map(|(index, item)| (format!("{prefix}{}", index + 1), item)).collect()
}

/// The `framing` and `layouts` of a document from the clip's parts and layout settings. A clip not framed yet is said to
/// be on the speaker.
pub fn framing(clip: &ClipFile) -> (Value, Value) {
    let mut layouts: BTreeMap<String, Value> = clip
        .layout_settings
        .iter()
        .map(|(name, settings)| {
            let kept: Map<String, Value> = ["placement", "safe_zones", "corners", "measures", "enlargement"]
                .iter()
                .filter_map(|key| Some((key.to_string(), settings.get(*key).filter(|value| !value.is_null())?.clone())))
                .collect();
            (name.clone(), Value::Object(kept))
        })
        .collect();
    let mut starts = BTreeSet::new();
    let parts = clip.parts.iter().filter(|part| part.start <= clip.video.duration && starts.insert((part.start.max(0.0) * 1000.0).round() as i64)).map(|part| {
        let layout = if part.layout == "auto" { "speaker_focus" } else { &part.layout };
        layouts.entry(layout.to_string()).or_insert_with(|| json!({}));
        let mut framed = json!({"asset": "main", "at": part.start.max(0.0), "layout": layout});
        if !part.crop.is_empty() {
            framed["crop"] = json!(part.crop);
        }
        if let Some(speaker) = part.speaker.as_deref().map(|speaker| line(speaker, 40)).filter(|speaker| !speaker.is_empty()) {
            framed["speaker"] = json!(speaker);
        }
        // Where the faces are on the frame, so that the editor's preview keeps off them as the export does.
        let tall = clip.shape().height();
        // (One over the edge of the frame is cut back to it; one outside it is left out.)
        let faces: Vec<Rect> = part
            .faces
            .iter()
            .map(|face| Rect { width: face.width.min(1080_u32.saturating_sub(face.x)), height: face.height.min(tall.saturating_sub(face.y)), ..*face })
            .filter(|face| face.width > 0 && face.height > 0)
            .take(8)
            .collect();
        if !faces.is_empty() {
            framed["faces"] = json!(faces);
        }
        framed
    });
    let parts = by_number("f", parts.collect::<Vec<_>>());
    (Value::Object(parts), json!(layouts))
}

/// The clip file's steps of zoom as the document holds them: each close-up from where it starts to the next step. Of more
/// than a document takes, those kept are spread evenly over the video, so that its end has them as its start does.
pub fn punched_zooms(clip: &ClipFile) -> Value {
    let end = clip.kept.iter().map(|span| span.end).fold(0.0, f64::max);
    let mut held: Vec<(f64, f64, f64)> = clip
        .zooms
        .iter()
        .enumerate()
        .filter_map(|(index, step)| {
            let to = clip.zooms.get(index + 1).map_or(end, |next| next.at);
            (step.zoom > 1.0 && to > step.at).then_some((step.at, to, step.zoom))
        })
        .collect();
    if held.len() > MOST_ZOOMS {
        held = (0..MOST_ZOOMS).map(|n| held[n * held.len() / MOST_ZOOMS]).collect();
    }
    Value::Object(by_number("z", held.into_iter().map(|(from, to, scale)| json!({"from": {"src": from}, "to": {"src": to}, "keys": [{"at": 0, "scale": scale}]}))))
}

/// A motion moment of the clip file as the document holds it: pinned to the words of the recording it is over.
fn moment(motion: &Motion) -> Value {
    let mut held = json!(motion);
    if let Some(fields) = held.as_object_mut() {
        fields.remove("start");
        fields.remove("end");
        fields.insert("from".into(), json!({"src": motion.start}));
        fields.insert("to".into(), json!({"src": motion.end}));
    }
    held
}

/// What `clip` keeps, as the document's `video`: a segment for each kept part, in order.
pub fn video(clip: &ClipFile) -> Value {
    let segments = by_number("s", clip.kept.iter().map(|span| json!({"asset": "main", "in": span.start, "out": span.end})));
    let mut order: Vec<&String> = segments.keys().collect();
    order.sort_by_key(|id| id[1..].parse::<usize>().unwrap_or(0));
    json!({"order": order, "segments": segments})
}

/// The document of `clip`, a tightened recording of the video `info`, with its `cuts` at the chosen `strength`.
pub(super) fn document(clip: &ClipFile, info: &VideoInfo, cuts: &[Candidate], strength: Strength) -> Value {
    let fps = if info.fps.is_finite() && info.fps > 0.0 { info.fps } else { 30.0 };
    let words = by_number(
        "w",
        clip.words.iter().filter_map(|word| {
            let text = line(&word.text, 100);
            let start = word.start.max(0.0);
            (!text.is_empty() && start <= clip.video.duration).then(|| json!({"s": start, "e": word.end.max(start), "text": text}))
        }),
    );
    let records = by_number("c", cuts.iter().map(|cut| json!({"in": cut.from, "out": cut.to, "reason": cut.reason, "level": cut.level})));
    let zooms = punched_zooms(clip);
    let (framing, layouts) = framing(clip);
    let mut doc = json!({
        "format": "clipkit.edit",
        "version": 1,
        "id": ID,
        "rev": 0,
        "canvas": {"width": 1080, "height": clip.shape().height(), "fps": fps.clamp(1.0, 60.0)},
        "assets": {"main": {"kind": "video", "width": clip.video.width, "height": clip.video.height, "duration": clip.video.duration, "fps": fps.clamp(1.0, 240.0)}},
        "video": video(clip),
        "framing": framing,
        "layouts": layouts,
        "captions": {"style": clip.captions.style, "keywords": clip.captions.keywords, "words": words},
        "cuts": records,
        "cutStrength": strength,
    });
    if let Some(place) = clip.recipe.as_ref().and_then(|recipe| recipe.captions.place) {
        doc["captions"]["place"] = json!(place);
    }
    if let Some(voice) = clip.voice {
        doc["audio"] = json!({ "voice": voice });
    }
    if zooms.as_object().is_some_and(|zooms| !zooms.is_empty()) {
        doc["zooms"] = zooms;
    }
    if let Some(hook) = &clip.hook_words {
        doc["texts"] = json!({"hook": {"kind": "text", "text": hook.text, "from": {"t": 0}, "to": {"t": hook.seconds}, "x": 0.5, "y": 0.2}});
    }
    if let Some(style) = clip.motion_style {
        doc["motionStyle"] = json!(style);
    }
    if !clip.motion.is_empty() {
        doc["motion"] = Value::Object(by_number("m", clip.motion.iter().map(moment)));
    }
    doc
}
