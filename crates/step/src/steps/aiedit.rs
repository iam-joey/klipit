//! `aiedit`: one instruction for a finished clip made into one change of its edit document (`clipkit_engine::aiedit`).
//! It opens no media: it reads the document the API put under the job, and writes the change beside it for the API to
//! check, apply and be able to undo.

use anyhow::Result;
use clipkit_engine::aiedit::{self, Request};
use clipkit_engine::model;
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::carry;
use crate::job::Input;
use crate::store::Store;
use crate::work::Work;

/// The document to change, as the API wrote it.
pub const DOC_FILE: &str = "edit.json";
/// The change: `{"patch": {...}, "summary": "..."}`.
pub const PATCH_FILE: &str = "patch.json";

pub fn run(input: &Input, store: &Store, work: &Work) -> Result<Value> {
    let job = &input.job;
    let instruction = input.instruction.as_deref().ok_or_else(|| Problem::new(Code::BadInput, "What to change was not said."))?;
    let doc: Value = store.get_json(&job.key(DOC_FILE), &work.scratch)?;
    let folder = work.scratch.join("aiedit");
    std::fs::create_dir_all(&folder)?;
    let request = Request { doc: &doc, instruction, language: job.language(), motion: input.motion };
    // The patch is saved in here: a step whose patch is lost has told nothing, so what the model cost is told later.
    let edited = carry::around(job, store, work, &folder, || {
        let edited = work.time("model", || aiedit::edit(&folder, &request, model::default_provider))?;
        store.put_json(&job.key(PATCH_FILE), &json!({ "patch": &edited.patch, "summary": &edited.summary }), &work.scratch)?;
        Ok(edited)
    })?;
    let changed = edited.patch.as_object().is_some_and(|patch| !patch.is_empty());
    Ok(json!({ "summary": edited.summary, "changed": changed, "modelCalls": edited.asked }))
}
