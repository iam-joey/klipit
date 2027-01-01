//! Reading the clip files of the prototype, so that the clips made by hand
//! there are not lost.
//!
//! A prototype clips file holds many clips, and what it knows about a clip
//! is spread over the clip, a `gaming` block shared by all of them, and a
//! `speakers` map. It also leaves the words to a transcript of its own. So a
//! clip is first bundled with everything it needs into a "version 0" clip
//! ([`version_0`]); the step from version 0 to version 1 ([`to_version_1`]) is
//! then the first step of the upgrade path, like any later one.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    clip_words, default_style, upgrade, Captions, ClipFile, CueSource, Cut, CutReason, Hide, Hook,
    Part, Rect, Scorecard, SoundCue, Sounds, Span, SwearMode, Video, Zoom,
};
use crate::intake::VideoInfo;
use crate::picks::{Category, Scores};
use crate::problem::{Code, Problem};
use crate::speech::{plain, Transcript, Word};

/// A fix in the prototype names a word by the time it starts, to a hundredth
/// of a second. Our transcript is a different one, so a word that starts this
/// close counts when none starts at exactly that time.
const FIX_TOLERANCE: f64 = 0.05;
/// The prototype's own transcript used another speech model, so its words
/// may start a little before the first kept range does.
const WORDS_FROM: f64 = 0.02;

/// A clip file made by the prototype and a clip it came from, with what it needs.
#[derive(Deserialize)]
struct Zero {
    id: String,
    clip: Prototype,
    gaming: Option<Gaming>,
    speakers: Option<BTreeMap<String, String>>,
    video: Video,
    words: Vec<Word>,
}

/// One clip as the prototype wrote it. What the new format has no place for is not read.
#[derive(Deserialize)]
struct Prototype {
    #[serde(default)]
    title: Vec<String>,
    #[serde(default)]
    title_accent: Vec<String>,
    layout: Option<String>,
    style: Option<String>,
    keep: Vec<(f64, f64)>,
    #[serde(default)]
    speaker: Vec<(f64, String)>,
    #[serde(default)]
    fixes: BTreeMap<String, String>,
    #[serde(default)]
    zooms: Vec<(f64, f64)>,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    face_zones: Vec<(f64, [u32; 4])>,
    score: Option<Score>,
    category: Option<String>,
    reason: Option<String>,
    sfx: Option<Sfx>,
    broll: Option<Vec<Value>>,
}

#[derive(Deserialize)]
struct Score {
    hook: Option<u8>,
    moment: Option<u8>,
    standalone: Option<u8>,
    energy: Option<u8>,
    share: Option<u8>,
    total: f32,
}

#[derive(Deserialize)]
struct Sfx {
    #[serde(default)]
    auto: bool,
    #[serde(default)]
    beats: Vec<(f64, String)>,
}

/// The block of numbers that places the faces and the game on the screen in the gaming layout.
/// Rectangles are [width, height, x, y], as in ffmpeg's crop.
#[derive(Deserialize)]
struct Gaming {
    face_src: [u32; 4],
    game_src: [u32; 4],
    chip_src: Option<[u32; 4]>,
    chip: Option<[u32; 2]>,
    face_y: u32,
    face_h: u32,
    game_y: u32,
    game_h: u32,
    cap_y: u32,
}

fn rect([width, height, x, y]: [u32; 4]) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn not_a_prototype(what: impl Into<String>) -> Problem {
    Problem::new(
        Code::BadFile,
        format!(
            "This is not a prototype clips file Clipkit can read: {}.",
            what.into()
        ),
    )
}

/// A prototype clips file as version 0 clips, one for each clip in it, each
/// bundled with the words of `transcript` it covers. `video` is the video the
/// clips are of; the file itself only names a path of the prototype's.
pub fn version_0(file: &Value, video: &VideoInfo, transcript: &Transcript) -> Result<Vec<Value>> {
    let clips = file
        .get("clips")
        .and_then(Value::as_array)
        .ok_or_else(|| not_a_prototype("it has no list of clips"))?;
    let (gaming, speakers) = (
        file.get("gaming").cloned().unwrap_or(Value::Null),
        file.get("speakers").cloned().unwrap_or(Value::Null),
    );
    let video = serde_json::to_value(Video::new(video, transcript))?;
    clips
        .iter()
        .map(|clip| {
            let id = clip.get("id").and_then(Value::as_str).ok_or_else(|| not_a_prototype("a clip has no id"))?;
            let keep: Vec<(f64, f64)> = serde_json::from_value(clip.get("keep").cloned().unwrap_or(Value::Null)).map_err(|_| not_a_prototype(format!("clip {id} has no list of kept ranges")))?;
            let (Some(first), Some(last)) = (keep.first(), keep.last()) else {
                return Err(not_a_prototype(format!("clip {id} keeps nothing")).into());
            };
            let words: Vec<&Word> = transcript.words.iter().filter(|word| word.start >= first.0 - WORDS_FROM && word.start < last.1).collect();
            Ok(json!({
                "version": 0, "id": id, "clip": clip, "gaming": gaming, "speakers": speakers, "video": video,
                "words": words,
            }))
        })
        .collect()
}

/// The step from version 0 to version 1.
pub fn to_version_1(zero: Value) -> Result<Value> {
    Ok(convert(zero)?.0)
}

/// A clip file made from a prototype clip, and what could not be carried over.
pub struct Converted {
    pub clip: ClipFile,
    pub notes: Vec<String>,
}

/// Version 1 clip files for every clip in a prototype clips file.
pub fn convert_file(
    file: &Value,
    video: &VideoInfo,
    transcript: &Transcript,
) -> Result<Vec<Converted>> {
    version_0(file, video, transcript)?
        .into_iter()
        .map(|zero| {
            let (clip, notes) = convert(zero)?;
            let clip: ClipFile = serde_json::from_value(upgrade(clip)?).map_err(|error| {
                Problem::new(
                    Code::BadFile,
                    "A converted clip does not fit the clip file format.",
                )
                .detail(error.to_string())
            })?;
            super::check(&clip)?;
            Ok(Converted { clip, notes })
        })
        .collect()
}

fn convert(zero: Value) -> Result<(Value, Vec<String>)> {
    let Zero {
        id,
        clip,
        gaming,
        speakers,
        video,
        words,
    } = serde_json::from_value(zero).map_err(|error| {
        not_a_prototype("a clip is missing something").detail(error.to_string())
    })?;
    let mut notes = Vec::new();
    let kept: Vec<Span> = clip
        .keep
        .iter()
        .map(|&(start, end)| Span { start, end })
        .collect();
    let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
        return Err(not_a_prototype(format!("clip {id} keeps nothing")).into());
    };
    let say = |note: String| format!("{id}: {note}");

    // The cut between two kept ranges may move through the silence between the
    // words either side of it, as far as it can without clipping one.
    let cuts: Vec<Cut> = kept
        .windows(2)
        .map(|pair| {
            let earliest = words
                .iter()
                .rfind(|word| word.start < pair[0].end)
                .map_or(pair[0].end, |word| word.end.min(pair[0].end));
            let latest = words
                .iter()
                .find(|word| word.end > pair[1].start)
                .map_or(pair[1].start, |word| word.start.max(pair[1].start));
            Cut {
                reason: CutReason::Hand,
                earliest,
                latest,
                hide: Hide::Zoom,
            }
        })
        .collect();

    // Fixes name words by their start time in the prototype's transcript.
    let mut changed = BTreeMap::new();
    for (time, text) in &clip.fixes {
        match find_word(&words, time, &changed) {
            Some(index) => {
                changed.insert(index, text.clone());
            }
            None => notes.push(say(format!("the fix at {time} (\"{text}\") matches no word of this transcript, so it was not applied"))),
        }
    }

    let lines = if clip.title.is_empty() {
        vec![id.clone()]
    } else {
        clip.title.clone()
    };
    let title_words: Vec<String> = lines
        .iter()
        .flat_map(|line| line.split_whitespace().map(plain))
        .collect();
    let mut highlight: Vec<usize> = Vec::new();
    for phrase in &clip.title_accent {
        let wanted: Vec<String> = phrase.split_whitespace().map(plain).collect();
        let found = (0..title_words
            .len()
            .saturating_sub(wanted.len().saturating_sub(1)))
            .find(|&at| {
                !wanted.is_empty()
                    && title_words[at..at + wanted.len()] == wanted[..]
                    && (at..at + wanted.len()).all(|number| !highlight.contains(&number))
            });
        match found {
            Some(at) => highlight.extend(at..at + wanted.len()),
            None => notes.push(say(format!("the highlighted phrase \"{phrase}\" is not in the title, so it was not highlighted"))),
        }
    }
    highlight.sort_unstable();

    let layout = clip.layout.clone().unwrap_or_else(|| "auto".into());
    // The gaming block only means something in the gaming layout.
    let gaming = gaming.filter(|_| layout == "gaming");
    let mut layout_settings: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    if let Some(gaming) = &gaming {
        let numbers = layout_settings.entry("gaming".into()).or_default();
        for (name, value) in [
            ("face_y", gaming.face_y),
            ("face_h", gaming.face_h),
            ("game_y", gaming.game_y),
            ("game_h", gaming.game_h),
            ("cap_y", gaming.cap_y),
        ] {
            numbers.insert(name.into(), json!(value));
        }
        if let Some([width, height]) = gaming.chip {
            numbers.insert("chip".into(), json!([width, height]));
        }
    }
    if let Some(speakers) = speakers.filter(|speakers| !speakers.is_empty()) {
        layout_settings
            .entry(layout.clone())
            .or_default()
            .insert("speakers".into(), json!(speakers));
    }

    let scorecard = clip.score.as_ref().map(|score| Scorecard {
        category: clip
            .category
            .as_deref()
            .and_then(|name| match Category::parse(name) {
                Ok(category) => Some(category),
                Err(_) => {
                    notes.push(say(format!(
                        "the category \"{name}\" is not one of the known ones"
                    )));
                    None
                }
            }),
        scores: match (
            score.hook,
            score.moment,
            score.standalone,
            score.energy,
            score.share,
        ) {
            (Some(hook), Some(moment), Some(stands_alone), Some(energy), Some(share)) => {
                Some(Scores {
                    hook,
                    moment,
                    stands_alone,
                    energy,
                    share,
                })
            }
            _ => None,
        },
        total: score.total,
        reason: clip.reason.clone().unwrap_or_default(),
        punchline: String::new(),
        punchlines: Vec::new(),
        joke: None,
        risky: false,
        opening_note: None,
        hook_type: None,
        length_kind: None,
        share_reason: None,
        mood: None,
        peak_at: None,
        striking_at: None,
        adjustments: Vec::new(),
        length_note: None,
    });
    if clip.score.is_none() && (clip.category.is_some() || clip.reason.is_some()) {
        notes.push(say("it has a category or reason but no score, and a scorecard needs a total, so it has no scorecard".into()));
    }
    if clip.broll.as_ref().is_some_and(|broll| !broll.is_empty()) {
        notes.push(say(
            "it has b-roll, which the clip file has no place for yet, so it was left out".into(),
        ));
    }

    let made = ClipFile {
        // This step makes a version 1 file; the steps after it bring it up to date.
        version: 1,
        id: id.clone(),
        video,
        parts: parts(&clip, gaming.as_ref(), &layout, first.start, last.end),
        patches: Vec::new(),
        cuts,
        words: clip_words(&words, &changed),
        hook_words: None,
        zoomed_in: false,
        hook: Hook { lines, highlight, short: None },
        layout_settings,
        planned_for: None,
        studio_choice: None,
        captions: Captions {
            style: clip.style.clone().unwrap_or_else(|| {
                default_style(if gaming.is_some() {
                    "gaming"
                } else {
                    "podcast"
                })
                .into()
            }),
            keywords: clip.keywords.clone(),
            swears: SwearMode::Show,
        },
        zooms: clip
            .zooms
            .iter()
            .map(|&(at, zoom)| Zoom { at, zoom })
            .collect(),
        overlays: Vec::new(),
        motion: Vec::new(),
        motion_style: None,
        effects: Vec::new(),
        recipe: None,
        sounds: match &clip.sfx {
            Some(sfx) => Sounds {
                on: false,
                volume: 1.0,
                auto: sfx.auto,
                cues: sfx
                    .beats
                    .iter()
                    .map(|(at, name)| SoundCue::new(*at, name.clone(), CueSource::Manual))
                    .collect(),
            },
            None => Sounds {
                on: false,
                volume: 1.0,
                auto: true,
                cues: Vec::new(),
            },
        },
        voice: None,
        music: None,
        scorecard,
        best_moment: None,
        lead_framed: None,
        post: None,
        mature: Vec::new(),
        blur_mature: None,
        steps: Vec::new(),
        kept,
    };
    Ok((serde_json::to_value(made)?, notes))
}

/// The word that starts at `time` (a hundredth of a second, as text) and has
/// not been given a fix yet; failing that, the nearest one that starts close to it.
fn find_word(words: &[Word], time: &str, taken: &BTreeMap<usize, String>) -> Option<usize> {
    let wanted: f64 = time.parse().ok()?;
    let free = |index: &usize| !taken.contains_key(index);
    let exact = (0..words.len())
        .filter(free)
        .find(|&index| format!("{:.2}", words[index].start) == format!("{wanted:.2}"));
    exact.or_else(|| {
        let distance = |index: usize| (words[index].start - wanted).abs();
        (0..words.len())
            .filter(free)
            .filter(|&index| distance(index) <= FIX_TOLERANCE)
            .min_by(|&one, &other| distance(one).total_cmp(&distance(other)))
    })
}

/// A part starts wherever the speaker changes or the face moves, and is
/// shown with the layout and the crops that hold from there.
fn parts(
    clip: &Prototype,
    gaming: Option<&Gaming>,
    layout: &str,
    from: f64,
    until: f64,
) -> Vec<Part> {
    // Changes that were made before the clip starts hold from its start.
    let mut starts: Vec<f64> = clip
        .speaker
        .iter()
        .map(|change| change.0)
        .chain(clip.face_zones.iter().map(|zone| zone.0))
        .map(|time| time.max(from))
        .filter(|&time| time < until)
        .collect();
    starts.push(from);
    starts.sort_by(f64::total_cmp);
    starts.dedup();
    starts
        .into_iter()
        .map(|start| {
            let speaker = clip
                .speaker
                .iter()
                .rfind(|change| change.0 <= start)
                .map(|change| change.1.clone());
            let mut crop = BTreeMap::new();
            if let Some(gaming) = gaming {
                let face = clip
                    .face_zones
                    .iter()
                    .rfind(|zone| zone.0 <= start)
                    .map_or(gaming.face_src, |zone| zone.1);
                crop.insert("face".to_string(), rect(face));
                crop.insert("game".to_string(), rect(gaming.game_src));
                if let Some(chip) = gaming.chip_src {
                    crop.insert("chip".to_string(), rect(chip));
                }
            }
            Part {
                start,
                layout: layout.to_string(),
                crop,
                speaker,
                picked: false,
                faces: Vec::new(),
                backdrop: None,
                burned: Vec::new(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{info, transcript};
    use super::super::{caption, check, load, save, VERSION};
    use super::*;
    use crate::process::scratch;

    /// A prototype file with two clips, the second in the gaming layout.
    fn file() -> Value {
        json!({
            "source": "work/src.mp4",
            "speakers": {"host": "left", "guest": "right"},
            "gaming": {"face_src": [388, 218, 2, 351], "face_y": 290, "face_h": 607, "game_src": [1214, 1080, 396, 0], "game_y": 897, "game_h": 960, "chip_src": null, "chip": null, "cap_y": 838},
            "clips": [
                {
                    "id": "1-wild", "title": ["That was wild,", "honestly!"], "title_accent": ["wild,", "nothing here"], "layout": "full", "style": "bold_keyword",
                    "keep": [[9.9, 10.42], [10.9, 12.6]], "speaker": [[9.0, "host"], [11.0, "guest"]],
                    "fixes": {"10.00": "Well", "10.50": "", "11.02": "THAT", "30.00": "lost"}, "zooms": [[11.0, 1.12]], "keywords": ["wild"],
                    "broll": [{"at": 5.0}]
                },
                {
                    "id": "2-ended", "title": ["Then it ended"], "title_accent": ["ended"], "layout": "gaming", "style": "gaming_bold",
                    "keep": [[14.9, 16.1]], "speaker": [[14.9, "guest"]], "fixes": {}, "zooms": [], "keywords": [],
                    "face_zones": [[14.9, [388, 218, 2, 351]], [15.5, [800, 450, 0, 415]]],
                    "score": {"hook": 9, "moment": 7, "standalone": 9, "energy": 8, "share": 9, "total": 8.4}, "category": "first_reaction", "reason": "A reason.",
                    "sfx": {"auto": true, "beats": [[15.4, "impact"]]}
                }
            ]
        })
    }

    fn converted() -> Vec<Converted> {
        convert_file(&file(), &info(), &transcript()).unwrap()
    }

    #[test]
    fn every_clip_of_a_prototype_file_becomes_a_checked_clip_file() {
        let clips = converted();
        assert_eq!(
            clips
                .iter()
                .map(|made| made.clip.id.as_str())
                .collect::<Vec<_>>(),
            ["1-wild", "2-ended"]
        );
        assert!(clips.iter().all(|made| check(&made.clip).is_ok()
            && made.clip.version == VERSION
            && made.clip.steps.is_empty()));
    }

    #[test]
    fn the_ranges_words_fixes_and_title_come_across() {
        let one = &converted()[0];
        let clip = &one.clip;
        assert_eq!(
            clip.kept,
            [
                Span {
                    start: 9.9,
                    end: 10.42
                },
                Span {
                    start: 10.9,
                    end: 12.6
                }
            ]
        );
        // The cut can move from the end of "um"'s neighbour to the start of "that".
        assert_eq!(
            (
                clip.cuts[0].reason,
                clip.cuts[0].earliest,
                clip.cuts[0].latest,
                clip.cuts[0].hide
            ),
            (CutReason::Hand, 10.3, 11.0, Hide::Zoom)
        );
        // "Well," is fixed at 10.00, "um" removed at 10.50, "that" changed at 11.02 (the nearest word); the swear is left as said.
        assert_eq!(caption(&clip.words[0]), Some("Well"));
        assert_eq!(caption(&clip.words[1]), None);
        assert_eq!(caption(&clip.words[2]), Some("THAT"));
        assert_eq!(caption(&clip.words[4]), Some("fucking"));
        assert_eq!(
            (clip.hook.lines.clone(), clip.hook.highlight.clone()),
            (
                vec!["That was wild,".to_string(), "honestly!".to_string()],
                vec![2]
            )
        );
        assert_eq!(
            (clip.captions.style.as_str(), clip.captions.keywords.clone()),
            ("bold_keyword", vec!["wild".to_string()])
        );
        assert_eq!(
            clip.zooms,
            [Zoom {
                at: 11.0,
                zoom: 1.12
            }]
        );
        assert_eq!(clip.video.key, "youtube-test");
        assert!(clip.scorecard.is_none());
    }

    #[test]
    fn the_layout_speakers_and_crops_come_across_as_parts() {
        let clips = converted();
        // Two speakers in the first clip: one part each, the first from the start of the clip.
        let parts = &clips[0].clip.parts;
        assert_eq!(
            parts
                .iter()
                .map(|part| (part.start, part.speaker.as_deref(), part.layout.as_str()))
                .collect::<Vec<_>>(),
            [(9.9, Some("host"), "full"), (11.0, Some("guest"), "full")]
        );
        assert!(parts.iter().all(|part| part.crop.is_empty()));
        assert_eq!(
            clips[0].clip.layout_settings["full"]["speakers"],
            json!({"host": "left", "guest": "right"})
        );
        // The gaming clip: the face moves at 15.5, and the placement numbers are kept.
        let gaming = &clips[1].clip;
        assert_eq!(gaming.parts.len(), 2);
        assert_eq!(
            gaming.parts[0].crop["face"],
            Rect {
                x: 2,
                y: 351,
                width: 388,
                height: 218
            }
        );
        assert_eq!(
            gaming.parts[1].crop["face"],
            Rect {
                x: 0,
                y: 415,
                width: 800,
                height: 450
            }
        );
        assert_eq!(
            gaming.parts[1].crop["game"],
            Rect {
                x: 396,
                y: 0,
                width: 1214,
                height: 1080
            }
        );
        assert_eq!(gaming.layout_settings["gaming"]["cap_y"], json!(838));
        let card = gaming.scorecard.as_ref().unwrap();
        assert_eq!(
            (card.category, card.scores.unwrap().stands_alone, card.total),
            (Some(Category::FirstReaction), 9, 8.4)
        );
        assert_eq!(
            (gaming.sounds.auto, gaming.sounds.cues.clone()),
            (true, vec![SoundCue::new(15.4, "impact", CueSource::Manual)])
        );
    }

    #[test]
    fn what_could_not_come_across_is_said() {
        let notes = &converted()[0].notes;
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes
            .iter()
            .any(|note| note.contains("30.00") && note.contains("matches no word")));
        assert!(notes.iter().any(|note| note.contains("nothing here")));
        assert!(notes.iter().any(|note| note.contains("b-roll")));
        assert!(converted()[1].notes.is_empty());
    }

    #[test]
    fn the_first_step_of_the_upgrade_path_is_this_conversion() {
        let zero = version_0(&file(), &info(), &transcript()).unwrap();
        assert_eq!(zero[0]["version"], 0);
        assert_eq!(to_version_1(zero[0].clone()).unwrap()["version"], 1);
        assert_eq!(upgrade(zero[0].clone()).unwrap()["version"], VERSION);
    }

    #[test]
    fn a_converted_clip_is_saved_and_opens_again() {
        let path = scratch("clips-prototype-open").join("one.json");
        let one = &converted()[0].clip;
        save(&path, one).unwrap();
        assert_eq!(&load(&path).unwrap(), one);
    }

    #[test]
    fn a_file_that_is_not_a_prototype_one_is_refused_in_plain_words() {
        for bad in [
            json!({}),
            json!({"clips": [{"title": []}]}),
            json!({"clips": [{"id": "x", "keep": []}]}),
        ] {
            let problem = Problem::of(&version_0(&bad, &info(), &transcript()).unwrap_err());
            assert_eq!(problem.code, Code::BadFile);
            assert!(
                problem.message.contains("not a prototype clips file"),
                "{}",
                problem.message
            );
        }
    }
}
