//! Security review of the AI edit step (`SECURITY-REVIEW-p2engine.md`). Fails while the finding stands.

#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn run(root: &Path, name: &str, input: &Value, vars: &[(&str, &str)]) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work")).envs(vars.iter().copied());
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

/// What an answer says was paid to the model.
fn ai_usd(answer: &Value) -> f64 {
    answer["usage"].as_array().into_iter().flatten().filter(|line| line["kind"] == "ai").filter_map(|line| line["costUsd"].as_f64()).sum()
}

#[test]
fn what_the_model_cost_is_told_also_when_the_patch_cannot_be_saved() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-aiedit-cost-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let job_folder = root.join("bucket/u/u1/j/j1");
    std::fs::create_dir_all(root.join("work")).unwrap();
    // A folder where `patch.json` goes: the write of it fails, as a passing fault of the store would.
    std::fs::create_dir_all(job_folder.join("patch.json")).unwrap();
    let doc = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/editdoc/test/fixtures/podcast-clip.json")).unwrap();
    std::fs::write(job_folder.join("edit.json"), doc).unwrap();
    // A request that was paid for and not yet told of.
    let paid = json!({ "calls": [{ "step": "ai edit", "at": 1, "seconds": 1.0, "answered": true, "usage": { "input_tokens": 1000, "output_tokens": 100, "cost_usd": 0.05 } }] });
    std::fs::write(job_folder.join("pick-usage.json"), paid.to_string()).unwrap();

    let store = format!("fs:{}", root.join("bucket").display());
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } });
    let mut input = json!({ "job": job, "instruction": "make it punchier", "for": "aiedit" });
    input["grant"] = run(&root, "grant", &input, &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    input.as_object_mut().unwrap().remove("for");

    let failed = run(&root, "aiedit", &input, &[("CLIPKIT_FAKE_PICKER", "1")]);
    assert!(!failed["error"].is_null(), "{failed}");
    let later = run(&root, "spent", &json!({ "job": job }), &[("CLIPKIT_STEP_STORE", &store)]);
    let told = ai_usd(&failed) + ai_usd(&later);
    std::fs::remove_dir_all(root).unwrap();
    assert!(told > 0.049, "0.05 USD was paid and {told} was told");
}
