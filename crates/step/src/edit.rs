//! A render of an edited clip (`job.kind` "edit", `docs/phase2-editing.md`). The clip file is the one the API lowered the
//! person's edit into. It is checked again here, against what was measured of the video and against limits of this step's
//! own, and what an edit cannot say is taken from the clip it is an edit of.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{anyhow, Result};
use clipkit_engine::clips::{self, ClipFile, Part, Recipe, Shape, Title};
use clipkit_engine::{layouts, tighten};
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::checked::{self, SPARE};
use crate::job::{Edit, Job};
use crate::steps::pieces;
use crate::store::Store;
use crate::work::{Video, Work};

/// The longest a clip file may be: a full document lowers to about 3 MB.
const MOST_FILE: u64 = 8 * 1024 * 1024;
/// The longest the kept parts may run together (`packages/editdoc`, `MOST_SECONDS`).
const MOST_SECONDS: f64 = 600.0;
// The most of each thing, as `packages/editdoc` allows. Each costs time or memory to draw.
const MOST_KEPT: usize = 500;
const MOST_WORDS: usize = 30_000;
const MOST_PARTS: usize = 2000;
const MOST_ZOOMS: usize = 4000;
const MOST_CUES: usize = 200;
const MOST_LAYOUTS: usize = 40;
const MOST_PIECES: usize = 16;

/// An edit that would be longer than the credits held for it pay for.
#[derive(Debug)]
pub struct OverHeld;

impl std::fmt::Display for OverHeld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This edit is longer than what was held for it.")
    }
}

impl std::error::Error for OverHeld {}

fn bad(what: &str) -> anyhow::Error {
    Problem::new(Code::BadInput, "This edit cannot be exported.").detail(what).into()
}

/// What an edit's render has to do, for the orchestrator to choose its machine by: how much of the source is fetched, how
/// often it goes back in it, how large its picture is and whether framing is left to plan. No media is opened.
pub fn weigh(job: &Job, store: &Store, work: &Work) -> Result<Value> {
    // A whole recording made tight: in how many pieces it is rendered.
    if job.whole() {
        return Ok(json!({ "pieces": pieces::count(job, store, work)? }));
    }
    let edit = job.edit.as_ref().ok_or_else(|| bad("the job is not an edit"))?;
    let video = work.video(job, store)?;
    let file = work.scratch.join("edit.json");
    store.get(&edit.clip_key, &file)?;
    if std::fs::metadata(&file)?.len() > MOST_FILE {
        return Err(bad("the clip file is too large"));
    }
    let clip: Value = serde_json::from_slice(&std::fs::read(&file)?).map_err(|_| bad("the clip file is not JSON"))?;
    Ok(load(&clip, &video))
}

fn load(clip: &Value, video: &Video) -> Value {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let kept: Vec<(f64, f64)> = list(&clip["kept"]).iter().filter_map(|span| Some((span["start"].as_f64()?, span["end"].as_f64()?))).collect();
    let first = kept.iter().map(|span| span.0).fold(f64::INFINITY, f64::min);
    let last = kept.iter().map(|span| span.1).fold(f64::NEG_INFINITY, f64::max);
    let jumps = kept.windows(2).filter(|pair| pair[1].0 < pair[0].0).count();
    let replan = list(&clip["parts"]).iter().any(|part| {
        let layout = part["layout"].as_str().unwrap_or_default();
        layout == "auto" || part["crop"].as_object().is_none_or(|crop| crop.is_empty()) || clip["layout_settings"][layout].as_object().is_none_or(|settings| settings.is_empty())
    });
    json!({ "span": (last - first).max(0.0), "jumps": jumps, "width": video.info.width, "height": video.info.height, "replan": replan })
}

/// The clip to render for `edit`: the edited file, checked, with the rest of the clip it is an edit of.
pub fn clip(job: &Job, edit: &Edit, store: &Store, work: &Work, video: &Video) -> Result<ClipFile> {
    let fetched = work.scratch.join("original.json");
    store.get(&job.source_key(&format!("clips/{}.json", edit.clip)), &fetched)?;
    let original = original_clip(&fetched, video)?;
    let lowered = work.scratch.join("edit.json");
    store.get(&edit.clip_key, &lowered)?;
    let edited = read(&lowered, video)?;
    held(&edited, job.max_seconds.unwrap_or(0.0))?;
    let clip = merge(original, edited)?;
    clips::check(&clip)?;
    Ok(clip)
}

/// The clip file the earlier render left at `file`, checked as every clip file is.
fn original_clip(file: &Path, video: &Video) -> Result<ClipFile> {
    crate::steps::render::trusted_clip(file, video)?;
    clips::load(file)
}

/// The edited clip file at `file`. It names no path and no address, and what it says of the video is what was measured: its
/// kept parts and crops are then held to that by the engine's own checker.
fn read(file: &Path, video: &Video) -> Result<ClipFile> {
    if std::fs::metadata(file)?.len() > MOST_FILE {
        return Err(bad("the clip file is too large"));
    }
    let mut value: Value = serde_json::from_slice(&std::fs::read(file)?).map_err(|_| bad("the clip file is not JSON"))?;
    let said = value.as_object_mut().and_then(|fields| fields.remove("video")).ok_or_else(|| bad("no video is named"))?;
    if names_an_address(&value, "") {
        return Err(bad("it names an address"));
    }
    if said["key"].as_str() != Some(video.info.key.as_str()) {
        return Err(bad("it is an edit of another video"));
    }
    if value.get("music").is_some_and(|music| !music.is_null()) {
        return Err(bad("music cannot be exported"));
    }
    let info = &video.info;
    value["video"] = json!({
        "key": info.key, "origin": info.origin, "title": info.title, "duration": info.duration,
        "width": info.width, "height": info.height, "language": said["language"], "transcript": said["transcript"],
    });
    std::fs::write(file, value.to_string())?;
    crate::steps::render::trusted_clip(file, video)?;
    clips::load(file)
}

/// Whether a field other than what people said or wrote holds a web address: ffmpeg must never be given one.
fn names_an_address(value: &Value, field: &str) -> bool {
    match value {
        Value::String(text) => !checked::PROSE.contains(&field) && text.contains("://"),
        Value::Array(items) => items.iter().any(|item| names_an_address(item, field)),
        Value::Object(fields) => fields.iter().any(|(name, item)| name.contains("://") || names_an_address(item, name)),
        _ => false,
    }
}

/// The limits on what an edit may ask of the render. `most` is how long the finished video may be. The end card and the
/// opening moment a clip's style adds are not counted: the API's figure does not have them, and both are a few seconds.
fn held(clip: &ClipFile, most: f64) -> Result<()> {
    let counts = [
        (clip.kept.len(), MOST_KEPT, "kept parts"),
        (clip.words.len(), MOST_WORDS, "words"),
        (clip.parts.len(), MOST_PARTS, "layout parts"),
        (clip.zooms.len(), MOST_ZOOMS, "zooms"),
        (clip.sounds.cues.len(), MOST_CUES, "sounds"),
        (clip.layout_settings.len(), MOST_LAYOUTS, "layouts"),
        (clip.captions.keywords.len(), 100, "keywords"),
        (clip.hook.lines.len(), 6, "title lines"),
    ];
    if let Some((_, _, what)) = counts.iter().find(|(count, most, _)| count > most) {
        return Err(bad(&format!("too many {what}")));
    }
    let (first, last) = clip.extent();
    // The longest stretch of the source, from the first kept moment to the last: it is all fetched. As the longest recording,
    // and the API's own limit (`apps/api/src/edits.ts`).
    if last - first > tighten::longest_recording() {
        return Err(Problem::new(Code::BadInput, "The parts of this edit lie too far apart in the video to export.").fix("Keep them within 15 minutes of each other.").into());
    }
    let seconds = clip.seconds();
    if seconds > MOST_SECONDS + 1.0 {
        return Err(bad("the video would be over 10 minutes long"));
    }
    if seconds > most + SPARE {
        return Err(OverHeld.into());
    }
    let long = |text: &str, most: usize| text.chars().count() > most;
    if clip.words.iter().any(|word| long(&word.text, 100) || matches!(&word.fix, Some(clips::Fix::Text { text }) if long(text, 100))) {
        return Err(bad("a word is too long"));
    }
    if clip.hook.lines.iter().any(|line| long(line, 120)) || clip.hook.short.as_deref().is_some_and(|short| long(short, 60)) {
        return Err(bad("the title is too long"));
    }
    if clip.zooms.iter().any(|zoom| !(1.0..=4.0).contains(&zoom.zoom)) {
        return Err(bad("a zoom is not from 1 to 4"));
    }
    let height = clip.shape().height();
    if !clip.layout_settings.values().all(|settings| settings.iter().all(|(name, value)| setting(name, value, height))) {
        return Err(bad("a layout places the picture outside the frame, or has a setting that is not one"));
    }
    Ok(())
}

/// Whether a layout's setting is one a document may hold, within the 1080 x `height` frame.
fn setting(name: &str, value: &Value, height: u32) -> bool {
    let entries = |test: &dyn Fn(&Value) -> bool, most: usize| value.as_object().is_some_and(|fields| fields.len() <= most && fields.values().all(test));
    let number = |value: &Value, from: f64, to: f64| value.as_f64().is_some_and(|number| (from..=to).contains(&number));
    let rect = |rect: &Value| {
        let of = |side: &str| rect[side].as_u64().filter(|value| *value <= u64::from(height.max(1080)));
        match (of("x"), of("y"), of("width"), of("height")) {
            (Some(x), Some(y), Some(wide), Some(high)) => wide > 0 && high > 0 && x + wide <= 1080 && y + high <= u64::from(height),
            _ => false,
        }
    };
    match name {
        "placement" | "safe_zones" => entries(&rect, MOST_PIECES),
        "corners" => entries(&|value| number(value, 0.0, 1080.0), MOST_PIECES),
        "measures" => entries(&|value| number(value, -1920.0, 1920.0), 64),
        "enlargement" => number(value, 0.0, 100.0),
        _ => false,
    }
}

/// The style of the edited clip: the original's, but for the fields a document says.
fn style(original: Option<&Recipe>, edited: Option<&Recipe>) -> Result<Recipe> {
    let edited = edited.ok_or_else(|| bad("it has no style"))?;
    let mut recipe = match original {
        Some(recipe) => recipe.clone(),
        None => serde_json::from_value(json!({ "name": edited.name }))?,
    };
    recipe.name.clone_from(&edited.name);
    recipe.captions.off = edited.captions.off;
    recipe.captions.anim = edited.captions.anim;
    recipe.captions.place = edited.captions.place;
    recipe.brand.clone_from(&edited.brand);
    // A document only says whether there is a title: one that was off and now is not is the caption style's own.
    if matches!(edited.title, Some(Title::Off)) {
        recipe.title = Some(Title::Off);
    } else if matches!(recipe.title, Some(Title::Off)) {
        recipe.title = None;
    }
    recipe.ending = edited.ending.clone();
    recipe.size = edited.size;
    recipe.cuts = edited.cuts;
    // Whether the video opens with its best moment is the document's to say too.
    recipe.best_first = edited.best_first;
    Ok(recipe)
}

/// The edit, with what a document cannot say taken from the clip it is an edit of.
fn merge(original: ClipFile, mut clip: ClipFile) -> Result<ClipFile> {
    clip.recipe = Some(style(original.recipe.as_ref(), clip.recipe.as_ref())?);
    // Crops and placements made for a frame of another height do not fit this one: those the person did not change are
    // planned again, with the same layouts.
    if original.shape() != clip.shape() {
        for part in &mut clip.parts {
            if original.parts.iter().any(|was| was.layout == part.layout && was.crop == part.crop) {
                part.crop.clear();
            }
        }
        clip.layout_settings.retain(|name, settings| original.layout_settings.get(name) != Some(settings));
    }
    // What the render's layouts scan saw of a framing that was not changed.
    for part in &mut clip.parts {
        let was = original.parts.iter().rfind(|was| was.start <= part.start + 1e-6);
        if let Some(was) = was.filter(|was| was.layout == part.layout && was.crop == part.crop) {
            part.faces.clone_from(&was.faces);
            part.backdrop.clone_from(&was.backdrop);
            part.burned.clone_from(&was.burned);
        } else {
            // The document's faces are where they were in another framing.
            part.faces.clear();
        }
    }
    clip.patches = original.patches;
    clip.mature = original.mature;
    clip.blur_mature = original.blur_mature;
    clip.post = original.post;
    // Without the punchlines: the sounds of the video are the ones the document holds, and none is planned from them again.
    clip.scorecard = original.scorecard.map(|mut card| {
        card.punchlines.clear();
        card
    });
    // (The document's own moment when it opens with one, else the one picking named.)
    clip.best_moment = clip.best_moment.take().or(original.best_moment).filter(|moment| clip.kept.iter().any(|span| span.start <= moment.start && moment.end <= span.end));
    clip.sounds.auto = false;
    clip.studio_choice = None;
    clip.steps = Vec::new();
    // The person's framing is not planned over.
    clip.planned_for = Some(layouts::plan::planned_for(clip.recipe.as_ref()));
    Ok(clip)
}

/// Whether how a part is framed is left to the engine.
fn unframed(part: &Part) -> bool {
    part.layout == "auto" || part.crop.is_empty()
}

/// Whether anything of the framing has to be planned: a part's, or the places of a layout the edit says nothing of (one the
/// person has just chosen).
fn to_plan(clip: &ClipFile) -> bool {
    clip.parts.iter().any(|part| unframed(part) || clip.layout_settings.get(&part.layout).is_none_or(|settings| settings.is_empty()))
}

/// Frames the parts of the clip file at `file` that are not framed, from the picture, and leaves the others as the person
/// has them. The picture of the clip's stretch is in `folder`.
pub fn frame(file: &Path, work: &Work, folder: &Path, content_type: &str) -> Result<()> {
    let mut clip = clips::load(file)?;
    if !to_plan(&clip) {
        return Ok(());
    }
    // A 16:9 video has one look, and nothing is planned for it.
    if clip.shape() == Shape::Wide {
        tighten::wide(&mut clip);
        return clips::save(file, &clip);
    }
    // A copy is planned as a new clip is: a layout the person chose is kept and given its crops, "auto" is chosen.
    let mut copy = clip.clone();
    for part in &mut copy.parts {
        part.picked = part.layout != "auto";
    }
    let planning = work.scratch.join("framing.json");
    clips::save(&planning, &copy)?;
    let options = layouts::run::Options { content_type, layout: None, quality: 1080 };
    layouts::run::run_files(&work.home, folder, vec![planning.clone()], &options, &AtomicBool::new(false), &mut |_| {})?;
    let planned = clips::load(&planning)?;
    if planned.parts.is_empty() {
        return Err(anyhow!("no framing was planned"));
    }
    splice(&mut clip, planned);
    clips::save(file, &clip)?;
    Ok(())
}

/// Puts the planned framing into the stretches of `clip` that have none.
fn splice(clip: &mut ClipFile, planned: ClipFile) {
    let mut parts = Vec::new();
    for (index, part) in clip.parts.iter().enumerate() {
        if !unframed(part) {
            parts.push(part.clone());
            continue;
        }
        let end = clip.parts.get(index + 1).map_or(f64::INFINITY, |next| next.start);
        // The planned part that holds the stretch's start, and those that begin within it.
        let holding = planned.parts.iter().rposition(|found| found.start <= part.start + 1e-6).unwrap_or(0);
        for (at, found) in planned.parts.iter().enumerate().skip(holding).take_while(|(at, found)| *at == holding || found.start < end - 1e-6) {
            let mut found = found.clone();
            if at == holding {
                found.start = part.start;
            }
            found.picked = false;
            parts.push(found);
        }
    }
    clip.parts = parts;
    // What the planned layouts need; what the document already says of a layout is kept.
    for (layout, settings) in planned.layout_settings {
        let kept = clip.layout_settings.entry(layout).or_default();
        for (name, value) in settings {
            kept.entry(name).or_insert(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use clipkit_engine::clips::{BestMoment, MomentBy, Shape};

    use super::*;

    /// What `toClipFile` makes of the sample document (`packages/editdoc`), without its song.
    fn lowered() -> Value {
        let all: Value = serde_json::from_str(include_str!("../../../packages/editdoc/test/fixtures/lowered.json")).unwrap();
        let mut clip = all[0].clone();
        clip.as_object_mut().unwrap().remove("music");
        clip
    }

    fn video() -> Video {
        serde_json::from_value(json!({
            "audio": "audio.m4a",
            "info": { "key": "a-video-1", "kind": "file", "origin": "upload", "title": "Measured", "channel": null, "duration": 60.0,
                      "width": 1920, "height": 1080, "fps": 30.0, "chapters": [], "has_captions": false, "language": "en" },
        }))
        .unwrap()
    }

    fn taken(clip: &Value) -> Result<ClipFile> {
        let file = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-{}-{:?}.json", std::process::id(), std::thread::current().id())));
        std::fs::write(&file, clip.to_string()).unwrap();
        let read = read(&file, &video()).and_then(|clip| held(&clip, 60.0).map(|()| clip));
        std::fs::remove_file(file).unwrap();
        read
    }

    fn with(change: impl FnOnce(&mut Value)) -> Result<ClipFile> {
        let mut clip = lowered();
        change(&mut clip);
        taken(&clip)
    }

    #[test]
    fn an_edit_is_weighed_by_what_its_render_has_to_do() {
        let mut clip = lowered();
        let found = load(&clip, &video());
        assert_eq!((found["span"].as_f64().map(f64::round), &found["jumps"], &found["width"], &found["replan"]), (Some(20.0), &json!(0), &json!(1920), &json!(false)));
        clip["kept"] = json!([{ "start": 40, "end": 45 }, { "start": 4, "end": 12 }]);
        clip["parts"][0]["layout"] = json!("auto");
        let found = load(&clip, &video());
        assert_eq!((&found["span"], &found["jumps"], &found["replan"]), (&json!(41.0), &json!(1), &json!(true)));
    }

    #[test]
    fn a_lowered_clip_is_taken_with_what_was_measured_of_the_video() {
        let clip = taken(&lowered()).unwrap();
        assert_eq!((clip.video.origin.as_str(), clip.video.title.as_str()), ("upload", "Measured"));
        // What the file says of the video's size counts for nothing.
        assert_eq!(with(|clip| clip["video"]["duration"] = json!(9000)).unwrap().video.duration, 60.0);
    }

    #[test]
    fn an_edit_is_held_to_the_video_and_names_no_path_or_address() {
        let refused = |what: &str, change: fn(&mut Value)| assert!(with(change).is_err(), "{what}");
        refused("past the end", |clip| {
            clip["video"]["duration"] = json!(9000);
            clip["kept"][1]["end"] = json!(70);
        });
        refused("a crop outside the picture", |clip| clip["parts"][0]["crop"]["picture"]["width"] = json!(4000));
        refused("another video", |clip| clip["video"]["key"] = json!("a-video-2"));
        refused("an address", |clip| clip["captions"]["style"] = json!("https://example.com/x"));
        refused("a path", |clip| clip["captions"]["style"] = json!("/etc/passwd"));
        refused("an address as a name", |clip| clip["layout_settings"]["http://x"] = json!({}));
        refused("a song", |clip| clip["music"] = json!({ "track": "x" }));
        refused("a zoom too close", |clip| clip["zooms"] = json!([{ "at": 5, "zoom": 40 }]));
        refused("a placement outside the frame", |clip| clip["layout_settings"]["band_on_black"]["placement"]["picture"]["width"] = json!(30_000));
        refused("a setting that is not one", |clip| clip["layout_settings"]["band_on_black"]["extra"] = json!("x"));
        refused("a long title", |clip| clip["hook"] = json!({ "lines": ["x".repeat(500)], "highlight": [] }));
        // What people said or wrote may look like anything.
        assert!(with(|clip| clip["hook"] = json!({ "lines": ["see http://example.com /now"], "highlight": [] })).is_ok());
    }

    #[test]
    fn what_a_person_typed_may_look_like_a_path_or_an_address() {
        for typed in ["~2x faster", "/etc/passwd", "../up", "\\server", "file: a.txt", "see http://example.com"] {
            let clip = with(|clip| {
                clip["motion"] = json!([{ "kind": "side_text", "start": 5, "end": 7, "text": typed, "sub": typed }]);
                clip["parts"][0]["speaker"] = json!(typed);
                clip["words"][0]["text"] = json!(typed);
                clip["words"][1]["fix"] = json!({ "change": "text", "text": typed });
                clip["captions"]["keywords"] = json!([typed]);
                clip["hook"] = json!({ "lines": [typed], "highlight": [], "short": typed });
                clip["hook_words"] = json!({ "text": typed, "seconds": 2 });
                clip["recipe"]["ending"] = json!({ "card": { "seconds": 2, "text": typed }, "follow": { "text": typed }, "logo": { "text": typed } });
            })
            .unwrap_or_else(|error| panic!("{typed}: {error:#}"));
            assert_eq!((clip.motion[0].sub.as_deref(), clip.parts[0].speaker.as_deref()), (Some(typed), Some(typed)));
        }
    }

    #[test]
    fn what_a_model_wrote_about_a_clip_may_look_like_a_path() {
        let file = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-said-{}.json", std::process::id())));
        for typed in ["~2x faster", "/etc/passwd"] {
            let mut clip = lowered();
            clip["video"]["origin"] = json!("upload");
            clip["scorecard"] = json!({
                "total": 8.0, "reason": typed, "punchline": typed, "risky": false, "opening_note": typed,
                "punchlines": [{ "start": 5.0, "end": 6.0, "kind": "punchline", "words": typed }],
            });
            clip["post"] = json!(typed);
            std::fs::write(&file, clip.to_string()).unwrap();
            let taken = original_clip(&file, &video()).unwrap_or_else(|error| panic!("{typed}: {error:#}"));
            assert_eq!(taken.scorecard.unwrap().punchline, typed);
        }
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn an_edit_is_no_longer_than_what_was_held_for_it_and_its_stretch_no_longer_than_15_minutes() {
        let clip = taken(&lowered()).unwrap();
        assert!(held(&clip, 15.0).is_ok());
        assert!(held(&clip, 10.0).unwrap_err().downcast_ref::<OverHeld>().is_some());
        let stretched = |seconds: f64| {
            let mut spread = clip.clone();
            spread.kept[1].end = spread.kept[0].start + seconds;
            spread.kept[1].start = spread.kept[1].end - 5.0;
            held(&spread, 60.0)
        };
        // A recording of up to 901 s is taken (`crates/engine/limits.json`), so an edit of all of it exports.
        assert!(stretched(900.0).is_ok());
        assert!(stretched(901.0).is_ok());
        assert!(stretched(902.0).is_err());
    }

    fn original() -> ClipFile {
        let mut clip = taken(&lowered()).unwrap();
        clip.recipe = Some(serde_json::from_value(json!({
            "name": "podcast_punch", "captions": { "mode": "phrase", "words": 3, "anim": "popin" }, "title": { "mode": "bar", "emoji": "skull" },
            "frame": "close", "ending": { "fade_out": 1.0 }, "size": "9:16",
        }))
        .unwrap());
        clip.post = Some("Post this".into());
        clip.mature = serde_json::from_value(json!([{ "start": 5.0, "end": 6.0, "kind": "nudity", "reason": "shown" }])).unwrap();
        clip.blur_mature = Some(false);
        clip.scorecard = Some(serde_json::from_value(json!({
            "total": 8.0, "reason": "good", "punchline": "ha", "risky": false, "punchlines": [{ "start": 5.0, "end": 6.0, "kind": "punchline", "words": "ha" }],
        }))
        .unwrap());
        clip.best_moment = Some(BestMoment { start: 16.0, end: 22.0, by: MomentBy::Model });
        clip.parts[0].faces = vec![serde_json::from_value(json!({ "x": 1, "y": 2, "width": 3, "height": 4 })).unwrap()];
        clip
    }

    #[test]
    fn what_an_edit_cannot_say_comes_from_the_clip_it_is_an_edit_of() {
        let mut edited = taken(&lowered()).unwrap();
        edited.sounds.auto = true;
        let clip = merge(original(), edited.clone()).unwrap();
        let recipe = clip.recipe.as_ref().unwrap();
        assert_eq!((recipe.name.as_str(), recipe.captions.words, recipe.captions.anim), ("edit", Some(3), None));
        assert!(matches!(recipe.title, Some(Title::Bar { .. })) && recipe.frame.is_some() && recipe.ending.fade_out.is_none() && recipe.size.is_none());
        assert_eq!((clip.post.as_deref(), clip.mature.len(), clip.blur_mature), (Some("Post this"), 1, Some(false)));
        // The score stays; the sounds are the document's alone.
        assert!(clip.scorecard.as_ref().is_some_and(|card| card.total == 8.0 && card.punchlines.is_empty()) && !clip.sounds.auto);
        assert_eq!(clip.best_moment.map(|moment| moment.start), Some(16.0));
        assert_eq!(clip.parts[0].faces.len(), 1);
        assert_eq!(clip.planned_for, Some(layouts::plan::planned_for(clip.recipe.as_ref())));
        assert!(!to_plan(&clip));
        clips::check(&clip).unwrap();

        // A title that is turned off, and one turned on again.
        let mut untitled = edited.clone();
        untitled.recipe.as_mut().unwrap().title = Some(Title::Off);
        assert_eq!(merge(original(), untitled).unwrap().recipe.unwrap().title, Some(Title::Off));
        let mut was_off = original();
        was_off.recipe.as_mut().unwrap().title = Some(Title::Off);
        assert_eq!(merge(was_off, edited.clone()).unwrap().recipe.unwrap().title, None);

        // "Open with the best moment" is the document's: on with its own moment, and off where the clip had it on.
        let mut opening = edited.clone();
        opening.recipe.as_mut().unwrap().best_first = true;
        opening.best_moment = Some(BestMoment { start: 17.0, end: 23.0, by: MomentBy::Manual });
        let clip = merge(original(), opening).unwrap();
        assert!(clip.recipe.unwrap().best_first);
        assert_eq!(clip.best_moment.map(|moment| moment.start), Some(17.0));
        let mut was_first = original();
        was_first.recipe.as_mut().unwrap().best_first = true;
        assert!(!merge(was_first, edited.clone()).unwrap().recipe.unwrap().best_first);

        // The best moment was cut out.
        let mut cut = edited.clone();
        cut.kept[1].end = 20.0;
        assert!(merge(original(), cut).unwrap().best_moment.is_none());

        // A frame of another height: what was made for the old one is planned again, with the same layouts.
        edited.recipe.as_mut().unwrap().size = Some(Shape::Portrait);
        let resized = merge(original(), edited).unwrap();
        assert!(resized.parts.iter().all(|part| part.crop.is_empty() && part.layout != "auto"));
        assert!(resized.layout_settings.is_empty() && to_plan(&resized));
    }

    #[test]
    fn only_the_stretches_left_to_the_engine_take_the_planned_framing() {
        let mut clip = taken(&lowered()).unwrap();
        clip.parts[1].layout = "auto".into();
        clip.parts[1].crop.clear();
        let mine = clip.parts.clone();
        let mut planned = clip.clone();
        let part = |start: f64| {
            let mut part = mine[3].clone();
            part.start = start;
            part.picked = true;
            part
        };
        planned.parts = vec![part(0.0), part(11.0), part(14.0), part(16.0)];
        planned.layout_settings.get_mut("band_on_black").unwrap().insert("enlargement".into(), json!(2.0));
        planned.layout_settings.get_mut("speaker_focus").unwrap().insert("placement".into(), json!({}));
        splice(&mut clip, planned);
        let starts: Vec<f64> = clip.parts.iter().map(|part| part.start).collect();
        // The second part (9.8 to 15) takes the plan's; the others are the person's.
        assert_eq!(starts, [0.0, 9.8, 11.0, 14.0, 15.0, 18.2]);
        assert_eq!((&clip.parts[0], &clip.parts[4]), (&mine[0], &mine[2]));
        assert!(clip.parts[1].layout == "band_on_black" && !clip.parts[1].picked);
        // What the document says of a layout stays; what it does not is the plan's.
        assert_eq!(clip.layout_settings["speaker_focus"]["placement"]["picture"]["width"], 1080);
        assert_eq!(clip.layout_settings["band_on_black"]["enlargement"], 2.0);
    }

    #[test]
    fn the_history_of_a_rendered_clip_is_not_read_as_paths() {
        let mut clip = lowered();
        clip["steps"] = json!([{ "changes": [{ "path": "/recipe" }] }]);
        clip["video"]["origin"] = json!("upload");
        let file = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-history-{}.json", std::process::id())));
        std::fs::write(&file, clip.to_string()).unwrap();
        assert!(original_clip(&file, &video()).unwrap().steps.is_empty());
        std::fs::remove_file(file).unwrap();
    }
}
