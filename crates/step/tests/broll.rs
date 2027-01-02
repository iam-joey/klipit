//! `broll` run as the program, against a model service that stands on this computer and a gallery that already holds the
//! footage: no stock service is set up, and nothing outside is asked.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn folder() -> PathBuf {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-broll-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("bucket/u/u1/j/j1")).unwrap();
    root
}

/// An OpenRouter of our own that names one moment, on the words `from` and `from + 1`.
fn model(from: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let said = json!({"moments": [{"from": from, "to": from + 1, "query": "lion walking"}]});
            let reply = json!({"choices": [{"message": {"content": said.to_string()}}], "usage": {"prompt_tokens": 100, "completion_tokens": 100, "cost": 0.001}}).to_string();
            let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    address
}

fn step(root: &Path, mut input: Value, vars: &[(&str, &str)]) -> Value {
    let store = format!("fs:{}", root.join("bucket").display());
    let run = |name: &str, input: &Value, vars: &[(&str, &str)]| -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
        command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work")).envs(vars.iter().copied());
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
    };
    let mut asking = input.clone();
    asking["for"] = json!("broll");
    input["grant"] = run("grant", &asking, &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    run("broll", &input, vars)
}

#[test]
fn footage_of_the_gallery_becomes_a_patch_beside_the_document() {
    let root = folder();
    let job_folder = root.join("bucket/u/u1/j/j1");
    let doc = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/editdoc/test/fixtures/podcast-clip.json")).unwrap();
    std::fs::write(job_folder.join("edit.json"), doc).unwrap();
    let hash = "ab".repeat(32);
    let held = json!([{ "source": "pixabay", "id": 42, "hash": hash, "page": "https://pixabay.com/videos/id-42/", "author": "Bo", "words": "lion walking", "duration": 9.0, "width": 1080, "height": 1920, "fps": 25.0 }]);
    std::fs::write(job_folder.join("gallery.json"), held.to_string()).unwrap();
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } });

    // Which word can hold an insert depends on the example: the first that does.
    let (answer, patch) = (1..40)
        .map(|from| {
            let base = model(from);
            let vars = [("CLIPKIT_OPENROUTER_BASE_URL", base.as_str()), ("CLIPKIT_OPENROUTER_API_KEY", "sk-or-test-not-a-key"), ("CLIPKIT_MODE", "api")];
            let answer = step(&root, json!({ "job": job }), &vars);
            let patch: Value = serde_json::from_slice(&std::fs::read(job_folder.join("patch.json")).unwrap_or_else(|_| panic!("{answer}"))).unwrap();
            (answer, patch)
        })
        .find(|(answer, _)| answer["changed"] == true)
        .expect("a word of the example takes an insert");

    assert_eq!(answer["summary"], "Added 1 b-roll insert.", "{answer}");
    assert_eq!(patch["patch"]["overlays"]["broll1"]["asset"], "broll_pixabay_42");
    assert_eq!((&patch["clips"][0]["hash"], &patch["clips"][0]["asset"], patch["clips"][0].get("slot")), (&json!(hash), &json!("broll_pixabay_42"), None));
    // Nothing was downloaded, and the key is in nothing the step left.
    assert!(!job_folder.join("broll").exists());
    assert!(!patch.to_string().contains("sk-or-test"));
    std::fs::remove_dir_all(root).unwrap();
}
