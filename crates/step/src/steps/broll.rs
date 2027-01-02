//! `broll`: stock footage for a finished clip (`clipkit_engine::broll`). It reads the edit document and the list of our
//! gallery the API put under the job, and writes the videos it had to download and the change that shows them, for the API
//! to check and to offer the person. It opens nothing of the person's video.
//!
//! For a whole recording asked for with b-roll ("AI edit my video") it runs after `clean` and lays what it found over the
//! video itself: the inserts go into the clip file `render` exports and into the edit document. `render` brings their
//! footage ([`export`]), and makes the video without any it cannot use.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;
use clipkit_engine::broll::{self, Added, Allowed, Footage, Held, Sources, MOST_INSERTS};
use clipkit_engine::clips::{self, ClipFile, Fit, Overlay, OverlayKind};
use clipkit_engine::export::batch::Exported;
use clipkit_engine::export::{overlays, Cancel};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::{model, tighten};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::aiedit::{DOC_FILE, PATCH_FILE};
use super::{clean, render};
use crate::carry;
use crate::job::{Input, Job};
use crate::store::Store;
use crate::work::{Video, Work};

/// What our gallery holds, as the API wrote it; none when it is not there.
pub const GALLERY_FILE: &str = "gallery.json";

/// Where the `n`th downloaded video is left, from 1. The name says nothing of the video: a grant names every file ahead.
pub fn slot(n: usize) -> String {
    format!("broll/slot-{n}.mp4")
}

/// Whether the job is a whole recording asked for with b-roll.
pub fn asked(job: &Job) -> bool {
    job.whole() && job.auto_edit.is_some_and(|settings| settings.broll)
}

fn sha256(file: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    std::io::copy(&mut std::fs::File::open(file)?, &mut digest)?;
    Ok(digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let whole = job.whole();
    let mut doc: Value = store.get_json(&job.key(if whole { clean::DOC_FILE } else { DOC_FILE }), &work.scratch)?;
    // An earlier try may have laid its inserts already.
    if whole {
        unlay(&mut doc, |_| false);
    }
    let gallery: Vec<Held> = if store.exists(&job.key(GALLERY_FILE))? { store.get_json(&job.key(GALLERY_FILE), &work.scratch)? } else { Vec::new() };
    let folder = work.scratch.join("broll");
    std::fs::create_dir_all(&folder)?;
    let (cache, allowed, cancel) = (work.scratch.join("stock"), Allowed::stock(), Cancel::default());
    let stocks = broll::from_env();
    // Nobody looks at what goes into a whole recording's video before it is made: its opening is left alone for longer,
    // and a service's video is taken only when it says it shows what was searched for.
    let opening = if whole { tighten::HOOK_SECONDS } else { 0.0 };
    let sources = Sources { folder: &folder, cache: &cache, stocks: &stocks, gallery: &gallery, allowed: &allowed, cancel: &cancel, opening, strict: whole };
    let added = carry::around(job, store, work, &folder, || {
        let added = work.time("broll", || broll::add(&sources, &doc, job.language(), model::default_provider))?;
        let mut clips = Vec::new();
        let mut downloaded = 0;
        for clip in &added.clips {
            let mut told = serde_json::to_value(clip)?;
            match &clip.footage {
                Footage::Fetched(file) => {
                    downloaded += 1;
                    store.put(&job.key(&slot(downloaded)), file)?;
                    told["slot"] = json!(downloaded);
                    // The name it gets in the gallery; the store holds the copy to it.
                    told["hash"] = json!(sha256(file)?);
                }
                Footage::Gallery(hash) => told["hash"] = json!(hash),
            }
            clips.push(told);
        }
        store.put_json(&job.key(PATCH_FILE), &json!({ "patch": &added.patch, "summary": &added.summary, "clips": clips }), &work.scratch)?;
        if whole {
            lay(job, store, work, &mut doc, &added)?;
        }
        Ok(added)
    })?;
    Ok(json!({ "summary": added.summary, "changed": !added.clips.is_empty(), "modelCalls": added.asked }))
}

/// Puts what was found into the whole recording's document and, last, into the clip file the render exports.
fn lay(job: &Job, store: &Store, work: &Work, doc: &mut Value, added: &Added) -> Result<()> {
    let mut inserts = Vec::new();
    for list in ["assets", "overlays"] {
        for (id, one) in added.patch[list].as_object().into_iter().flatten() {
            if !doc[list].is_object() {
                doc[list] = Value::Object(Map::new());
            }
            doc[list][id] = one.clone();
            if let (true, Some(asset), Some(start), Some(end)) = (list == "overlays", one["asset"].as_str(), one["from"]["src"].as_f64(), one["to"]["src"].as_f64()) {
                inserts.push(Overlay { asset: asset.into(), kind: OverlayKind::Video, start, end, from: 0.0, fit: Fit::Cover, rect: None, opacity: 1.0 });
            }
        }
    }
    store.put_json(&job.key(clean::DOC_FILE), doc, &work.scratch)?;
    let file = work.scratch.join("laid.json");
    store.get(&job.key("clips/1.json"), &file)?;
    let mut clip = clips::load(&file)?;
    inserts.sort_by(|a, b| a.start.total_cmp(&b.start));
    clip.overlays = inserts;
    clips::save(&file, &clip)?;
    store.put(&job.key("clips/1.json"), &file)
}

/// Takes the b-roll `stays` does not name off a document: its overlays, and the assets nothing shows any more.
pub fn unlay(doc: &mut Value, stays: impl Fn(&Value) -> bool) {
    let stock = |id: &str| id.starts_with("broll_");
    let mut shown = BTreeSet::new();
    if let Some(all) = doc.get_mut("overlays").and_then(Value::as_object_mut) {
        all.retain(|_, overlay| !overlay["asset"].as_str().is_some_and(stock) || stays(overlay));
        shown = all.values().filter_map(|overlay| overlay["asset"].as_str().map(str::to_string)).collect();
    }
    if let Some(assets) = doc.get_mut("assets").and_then(Value::as_object_mut) {
        assets.retain(|id, _| !stock(id) || shown.contains(id));
    }
}

/// Where the footage of each asset the step brought lies, by what it wrote in `patch.json`: a download of this job, or a
/// video of the gallery.
pub fn footage(patch: &Value) -> BTreeMap<String, Result<usize, String>> {
    let mut found = BTreeMap::new();
    for clip in patch["clips"].as_array().into_iter().flatten().take(MOST_INSERTS) {
        let Some(asset) = clip["asset"].as_str() else { continue };
        let place = match (clip["slot"].as_u64(), clip["hash"].as_str()) {
            (Some(n), _) if (1..=MOST_INSERTS as u64).contains(&n) => Ok(n as usize),
            (None, Some(hash)) if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => Err(format!("gallery/{hash}.mp4")),
            _ => continue,
        };
        found.insert(asset.to_string(), place);
    }
    found
}

/// Brings the footage of the clip's inserts and has the engine check it and put it where the export reads. An insert whose
/// footage cannot be had or used is taken off the clip.
fn bring(job: &Job, store: &Store, work: &Work, folder: &Path, clip: &mut ClipFile) -> Result<()> {
    let patch: Value = store.get_json(&job.key(PATCH_FILE), &work.scratch)?;
    let places = footage(&patch);
    let assets: BTreeSet<String> = clip.overlays.iter().map(|overlay| overlay.asset.clone()).collect();
    let mut kept = BTreeSet::new();
    for asset in assets {
        let made = places.get(&asset).ok_or_else(|| anyhow::anyhow!("nothing says where it is")).and_then(|place| {
            let key = match place {
                Ok(n) => job.key(&slot(*n)),
                Err(gallery) => gallery.clone(),
            };
            let file = work.scratch.join("assets").join(&asset);
            store.get(&key, &file)?;
            let mut one = clip.clone();
            one.overlays.retain(|overlay| overlay.asset == asset);
            overlays::prepare(folder, &mut one, &BTreeMap::from([(asset.clone(), file)]))?;
            Ok(())
        });
        match made {
            Ok(()) => {
                kept.insert(asset);
            }
            Err(error) => tracing::warn!("a b-roll insert is left out: {}", clipkit_engine::logging::redact(&format!("{error:#}"))),
        }
    }
    clip.overlays.retain(|overlay| overlay.kind == OverlayKind::Video && kept.contains(&overlay.asset));
    Ok(())
}

/// [`render::make_one`] of the clip saved at `file`. A whole recording's inserts get their footage first; one that cannot
/// be made with them is made without them, so that b-roll never costs the person their video.
#[allow(clippy::too_many_arguments)]
pub fn export(job: &Job, store: &Store, work: &Work, video: &Video, folder: &Path, file: &Path, content_type: Option<&str>, picture_only: bool) -> Result<Exported> {
    let mut clip = clips::load(file)?;
    if !job.whole() || clip.overlays.is_empty() {
        return render::make_one(work, video, &clip, content_type, picture_only);
    }
    if let Err(error) = work.time("download_assets", || bring(job, store, work, folder, &mut clip)) {
        tracing::warn!("the b-roll is left out: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
        clip.overlays.clear();
    }
    clips::save(file, &clip)?;
    match render::make_one(work, video, &clip, content_type, picture_only) {
        Err(error) if !clip.overlays.is_empty() && Problem::of(&error).code != Code::Cancelled => {
            tracing::warn!("the video is made without its b-roll: {}", clipkit_engine::logging::redact(&format!("{error:#}")));
            let mut clip = clips::load(file)?;
            clip.overlays.clear();
            clips::save(file, &clip)?;
            render::make_one(work, video, &clip, content_type, picture_only)
        }
        made => made,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footage_of_an_insert_is_a_download_of_this_job_or_a_gallery_video_and_nothing_else() {
        let hash = "a".repeat(64);
        let patch = json!({ "clips": [
            { "asset": "broll_pexels_1", "slot": 2, "hash": hash },
            { "asset": "broll_pexels_2", "hash": hash },
            { "asset": "broll_pexels_3", "slot": 99, "hash": hash },
            { "asset": "broll_pexels_4", "hash": "../../u/other/broll/x" },
        ] });
        let found = footage(&patch);
        assert_eq!(found.len(), 2);
        assert_eq!(found["broll_pexels_1"], Ok(2));
        assert_eq!(found["broll_pexels_2"], Err(format!("gallery/{hash}.mp4")));
    }

    #[test]
    fn taking_b_roll_off_a_document_leaves_the_rest() {
        let mut doc = json!({
            "assets": { "main": {}, "brand_logo": {}, "broll_pexels_1": {}, "broll_pexels_2": {} },
            "overlays": { "logo": { "asset": "brand_logo" }, "broll1": { "asset": "broll_pexels_1" }, "broll2": { "asset": "broll_pexels_2" } },
        });
        unlay(&mut doc, |overlay| overlay["asset"] == "broll_pexels_2");
        assert_eq!(doc, json!({ "assets": { "main": {}, "brand_logo": {}, "broll_pexels_2": {} }, "overlays": { "logo": { "asset": "brand_logo" }, "broll2": { "asset": "broll_pexels_2" } } }));
        let mut none = json!({ "assets": { "main": {} } });
        unlay(&mut none, |_| false);
        assert_eq!(none, json!({ "assets": { "main": {} } }));
    }
}
