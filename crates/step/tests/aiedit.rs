//! `aiedit` run as the program, with the test model.

#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn folder() -> PathBuf {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-aiedit-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("bucket/u/u1/j/j1")).unwrap();
    root
}

fn step(root: &Path, mut input: Value) -> Value {
    let store = format!("fs:{}", root.join("bucket").display());
    let run = |name: &str, input: &Value, vars: &[(&str, &str)]| -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
        command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work")).envs(vars.iter().copied());
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
    };
    let mut asking = input.clone();
    asking["for"] = json!("aiedit");
    input["grant"] = run("grant", &asking, &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    run("aiedit", &input, &[("CLIPKIT_FAKE_PICKER", "1")])
}

#[test]
fn an_instruction_becomes_a_patch_beside_the_document() {
    let root = folder();
    let doc = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/editdoc/test/fixtures/podcast-clip.json")).unwrap();
    std::fs::write(root.join("bucket/u/u1/j/j1/edit.json"), doc).unwrap();
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } });
    let patch = || -> Value { serde_json::from_slice(&std::fs::read(root.join("bucket/u/u1/j/j1/patch.json")).unwrap()).unwrap() };

    let answer = step(&root, json!({ "job": job, "instruction": "make it punchier" }));
    assert_eq!((&answer["changed"], &answer["modelCalls"]), (&json!(true), &json!(1)), "{answer}");
    assert_eq!(patch()["patch"]["title"]["lines"], json!(["A test title"]));
    assert_eq!(patch()["summary"], answer["summary"]);

    let answer = step(&root, json!({ "job": job, "instruction": "cut the pauses" }));
    assert_eq!(answer["modelCalls"], 0, "{answer}");
    assert!(patch()["patch"]["video"]["segments"].is_object());

    let answer = step(&root, json!({ "job": job }));
    assert_eq!(answer["error"]["code"], "bad_input", "{answer}");
    std::fs::remove_dir_all(root).unwrap();
}
