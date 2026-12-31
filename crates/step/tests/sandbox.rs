//! The program itself, as a step on a machine of its own runs it: what the programs it starts can see, and what files it
//! can reach.

#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

const SECRETS: [&str; 7] = [
    "CLIPKIT_S3_ACCESS_KEY_ID",
    "CLIPKIT_S3_SECRET_ACCESS_KEY",
    "CLIPKIT_DEEPGRAM_API_KEY",
    "OPENROUTER_API_KEY",
    "CLIPKIT_CALLBACK_SECRET",
    "MODAL_TOKEN_SECRET",
    "AWS_SECRET_ACCESS_KEY",
];

fn folder(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("clipkit-step-sandbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn step(name: &str, input: &Value, vars: &[(&str, &str)]) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).envs(vars.iter().copied());
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

fn job() -> Value {
    json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } })
}

#[test]
fn what_opens_a_strangers_file_sees_no_key() {
    let root = folder("env");
    let (seen, probe) = (root.join("seen"), root.join("ffprobe"));
    script(&probe, &format!("env > '{}'\nexit 1", seen.display()));
    std::fs::write(root.join("talk.mp4"), "not a video").unwrap();
    let grant = json!({ "u/u1/uploads/a1/talk.mp4": { "get": root.join("talk.mp4") } });
    let mut vars: Vec<(&str, &str)> = SECRETS.iter().map(|name| (*name, "do-not-show-me")).collect();
    let probe_path = probe.display().to_string();
    vars.extend([("CLIPKIT_STORAGE", "s3"), ("CLIPKIT_S3_ENDPOINT", "http://127.0.0.1:9"), ("CLIPKIT_FFPROBE", probe_path.as_str())]);
    let answer = step("fetch", &json!({ "job": job(), "grant": grant }), &vars);
    assert_eq!(answer["error"]["code"], "bad_file", "{answer}");
    let seen = std::fs::read_to_string(&seen).unwrap();
    assert!(seen.contains("PATH=") && !seen.contains("do-not-show-me") && !seen.contains("CLIPKIT_S3_") && !seen.contains("CLIPKIT_STORAGE"), "{seen}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_step_reaches_only_the_files_it_was_granted() {
    let root = folder("access");
    let store = format!("fs:{}", root.display());
    let made = step("grant", &json!({ "job": job(), "for": "fetch" }), &[("CLIPKIT_STEP_STORE", &store)]);
    let grant = made["grant"].as_object().unwrap();
    assert_eq!(grant.keys().collect::<Vec<_>>(), ["u/u1/j/j1/audio", "u/u1/j/j1/video.json", "u/u1/uploads/a1/talk.mp4"]);
    assert!(grant["u/u1/uploads/a1/talk.mp4"].get("put").is_none());
    // Without the upload in the grant the step cannot read it, though it is there and the folder is named.
    std::fs::create_dir_all(root.join("u/u1/uploads/a1")).unwrap();
    std::fs::write(root.join("u/u1/uploads/a1/talk.mp4"), "x").unwrap();
    let answer = step("fetch", &json!({ "job": job(), "grant": {} }), &[("CLIPKIT_STEP_STORE", &store)]);
    assert!(answer["error"]["message"].as_str().unwrap().contains("not given access"), "{answer}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_input_with_anything_unknown_is_refused() {
    let mut job = job();
    job["extra"] = json!("--exec=id");
    assert_eq!(step("fetch", &json!({ "job": job, "grant": {} }), &[])["error"]["code"], "bad_input");
}
