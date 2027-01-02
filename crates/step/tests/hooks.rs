//! `hooks` run as the program, with the test model.

#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn folder() -> PathBuf {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-hooks-{}", std::process::id())));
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
    asking["for"] = json!("hooks");
    input["grant"] = run("grant", &asking, &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    run("hooks", &input, &[("CLIPKIT_FAKE_PICKER", "1")])
}

#[test]
fn suggestions_are_written_beside_the_document() {
    let root = folder();
    let doc = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/editdoc/test/fixtures/podcast-clip.json")).unwrap();
    std::fs::write(root.join("bucket/u/u1/j/j1/edit.json"), doc).unwrap();
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } });

    let answer = step(&root, json!({ "job": job }));
    assert_eq!((&answer["openings"], &answer["titles"], &answer["modelCalls"]), (&json!(3), &json!(3), &json!(1)), "{answer}");
    let made: Value = serde_json::from_slice(&std::fs::read(root.join("bucket/u/u1/j/j1/hooks.json")).unwrap()).unwrap();
    assert!(made["openings"][0]["words"].is_string() && made["openings"][0]["line"].is_string(), "{made}");
    assert_eq!(made["thumbnails"].as_array().map(Vec::len), Some(3), "{made}");
    std::fs::remove_dir_all(root).unwrap();
}
