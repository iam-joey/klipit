//! `broll`: stock footage for a finished clip (`clipkit_engine::broll`). It reads the edit document and the list of our
//! gallery the API put under the job, and writes the videos it had to download and the change that shows them, for the API
//! to check and to offer the person. It opens nothing of the person's video.

use std::path::Path;

use anyhow::Result;
use clipkit_engine::broll::{self, Allowed, Footage, Held, Sources};
use clipkit_engine::export::Cancel;
use clipkit_engine::model;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::aiedit::{DOC_FILE, PATCH_FILE};
use crate::carry;
use crate::job::Input;
use crate::store::Store;
use crate::work::Work;

/// What our gallery holds, as the API wrote it; none when it is not there.
pub const GALLERY_FILE: &str = "gallery.json";

/// Where the `n`th downloaded video is left, from 1. The name says nothing of the video: a grant names every file ahead.
pub fn slot(n: usize) -> String {
    format!("broll/slot-{n}.mp4")
}

fn sha256(file: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    std::io::copy(&mut std::fs::File::open(file)?, &mut digest)?;
    Ok(digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let doc: Value = store.get_json(&job.key(DOC_FILE), &work.scratch)?;
    let gallery: Vec<Held> = if store.exists(&job.key(GALLERY_FILE))? { store.get_json(&job.key(GALLERY_FILE), &work.scratch)? } else { Vec::new() };
    let folder = work.scratch.join("broll");
    std::fs::create_dir_all(&folder)?;
    let (cache, allowed, cancel) = (work.scratch.join("stock"), Allowed::stock(), Cancel::default());
    let stocks = broll::from_env();
    let sources = Sources { folder: &folder, cache: &cache, stocks: &stocks, gallery: &gallery, allowed: &allowed, cancel: &cancel };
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
        Ok(added)
    })?;
    Ok(json!({ "summary": added.summary, "changed": !added.clips.is_empty(), "modelCalls": added.asked }))
}
