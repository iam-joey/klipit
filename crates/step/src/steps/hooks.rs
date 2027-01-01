//! `hooks`: opening lines, titles and thumbnail words for a clip being edited (`clipkit_engine::hooks`). Like `aiedit` it opens no media: it reads the
//! document the API put under the job and writes what is suggested beside it, for the API to check and show.

use anyhow::Result;
use clipkit_engine::hooks;
use clipkit_engine::model;
use serde_json::{json, Value};

use super::aiedit::DOC_FILE;
use crate::carry;
use crate::job::Input;
use crate::store::Store;
use crate::work::Work;

/// What is suggested: `{"openings": [...], "titles": [...], "thumbnails": [...]}`.
pub const HOOKS_FILE: &str = "hooks.json";

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let doc: Value = store.get_json(&job.key(DOC_FILE), &work.scratch)?;
    let folder = work.scratch.join("hooks");
    std::fs::create_dir_all(&folder)?;
    // Saved in here: a step whose answer is lost has told nothing, so what the model cost is told later.
    let made = carry::around(job, store, work, &folder, || {
        let made = work.time("model", || hooks::suggest(&folder, &doc, job.language(), model::default_provider))?;
        store.put_json(&job.key(HOOKS_FILE), &made, &work.scratch)?;
        Ok(made)
    })?;
    Ok(json!({ "openings": made.openings.len(), "titles": made.titles.len(), "modelCalls": made.asked }))
}
