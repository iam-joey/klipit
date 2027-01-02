//! The steps of a video from an idea, run as the program, with the test model, voice, speech and pictures. Nothing is paid for.

#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn folder(name: &str) -> PathBuf {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-faceless-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("bucket")).unwrap();
    root
}

/// Grants `name` its files and runs it, as the orchestrator does.
fn step(root: &Path, name: &str, mut input: Value) -> Value {
    let store = format!("fs:{}", root.join("bucket").display());
    let captions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/captions").display().to_string();
    let run = |name: &str, input: &Value, vars: &[(&str, &str)]| -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
        command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work")).envs(vars.iter().copied());
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
    };
    let mut asking = input.clone();
    asking["for"] = json!(name);
    let granted = run("grant", &asking, &[("CLIPKIT_STEP_STORE", &store)]);
    if granted.get("error").is_some() {
        return granted;
    }
    input["grant"] = granted["grant"].clone();
    let fakes = [("CLIPKIT_FAKE_PICKER", "1"), ("CLIPKIT_FAKE_SPEECH", "1"), ("CLIPKIT_FAKE_VOICE", "1"), ("CLIPKIT_FAKE_PICTURES", "1"), ("CLIPKIT_CAPTIONS", captions.as_str())];
    run(name, &input, &fakes)
}

/// `spent`, which the orchestrator runs itself, with the store.
fn spent(root: &Path, job: &Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_clipkit-step"))
        .arg("spent")
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("CLIPKIT_STEP_WORK", root.join("work"))
        .env("CLIPKIT_STEP_STORE", format!("fs:{}", root.join("bucket").display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(json!({ "job": job }).to_string().as_bytes()).unwrap();
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

fn job(id: &str, kind: &str, language: &str, max_usd: f64, words: Value) -> Value {
    let mut faceless = json!({ "language": language, "seconds": 30, "maxLines": 8, "maxWords": 85, "maxChars": 600 });
    faceless.as_object_mut().unwrap().extend(words.as_object().unwrap().clone());
    json!({
        "jobId": id, "userId": "u1", "r2Prefix": format!("u/u1/j/{id}/"), "source": { "type": "faceless" }, "kind": kind,
        "options": { "language": language, "maxClips": 1 }, "maxSeconds": 38, "maxUsd": max_usd, "faceless": faceless,
    })
}

fn video(id: &str, max_usd: f64) -> Value {
    job(id, "faceless", "en", max_usd, json!({ "scriptKey": format!("u/u1/j/{id}/script.json") }))
}

fn put_script(root: &Path, id: &str, script: &Value) {
    let folder = root.join("bucket/u/u1/j").join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("script.json"), script.to_string()).unwrap();
}

fn script_of(lines: &[&str]) -> Value {
    json!({ "title": "Why the sky is blue", "lines": lines.iter().map(|text| json!({ "text": text })).collect::<Vec<_>>() })
}

const LINES: [&str; 3] = ["Sunlight looks white, but it holds every colour.", "The air scatters the blue part the most.", "So blue reaches your eyes from everywhere."];

fn kinds(answer: &Value) -> Vec<&str> {
    answer["usage"].as_array().into_iter().flatten().filter_map(|line| line["kind"].as_str()).collect()
}

#[test]
fn an_idea_becomes_a_script_and_the_script_a_video() {
    let root = folder("whole");
    let idea = job("s1", "faceless_script", "hinglish", 0.03, json!({ "idea": "why the sky is blue" }));
    let answer = step(&root, "script", json!({ "job": idea, "spentUsd": 0 }));
    assert_eq!(answer["lines"], json!(5), "{answer}");
    let script: Value = serde_json::from_slice(&std::fs::read(root.join("bucket/u/u1/j/s1/script.json")).unwrap()).unwrap();
    assert!(script["title"].is_string() && script["lines"][0]["say"].is_string(), "{script}");

    // The API copies the approved script to the video job.
    put_script(&root, "v1", &script);
    let mut video = video("v1", 0.12);
    video["faceless"]["language"] = json!("hinglish");
    video["options"]["language"] = json!("hinglish");
    let input = |spent: f64| json!({ "job": video, "spentUsd": spent, "clip": 1 });

    let answer = step(&root, "say", input(0.0));
    assert_eq!(answer["lines"], json!(5), "{answer}");
    let answer = step(&root, "speak", json!({ "job": video, "gpuSeconds": 200 }));
    assert_eq!(answer["lines"], json!(5), "{answer}");
    let answer = step(&root, "voice", input(0.01));
    let seconds = answer["seconds"].as_f64().unwrap_or_else(|| panic!("{answer}"));
    assert!(seconds > 3.0 && seconds <= 38.0, "{answer}");
    let answer = step(&root, "pictures", input(0.02));
    assert_eq!((&answer["pictures"], kinds(&answer).contains(&"pictures")), (&json!(5), true), "{answer}");
    let told = answer["usage"].as_array().unwrap().iter().find(|line| line["kind"] == "pictures").unwrap();
    assert_eq!((told["units"].as_f64(), told["costUsd"].as_f64()), (Some(5.0), Some(0.025)), "{answer}");

    let answer = step(&root, "render", input(0.05));
    assert_eq!((&answer["n"], &answer["key"], &answer["title"]), (&json!(1), &json!("u/u1/j/v1/clips/1.mp4"), &script["title"]), "{answer}");
    let made = root.join("bucket/u/u1/j/v1");
    assert!(["clips/1.mp4", "clips/1.jpg", "clips/1.json", "voice.m4a", "voice.json", "pictures/5.jpg"].iter().all(|name| made.join(name).metadata().is_ok_and(|file| file.len() > 0)));
    let probed = Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=width,height:format_tags=comment", "-of", "csv=p=0"]).arg(made.join("clips/1.mp4")).output().unwrap();
    let probed = String::from_utf8_lossy(&probed.stdout).into_owned();
    assert!(probed.contains("1080,1920") && probed.contains("Made with AI"), "{probed}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_second_try_neither_draws_nor_bills_a_picture_again() {
    let root = folder("again");
    put_script(&root, "v1", &script_of(&LINES));
    let input = |spent: f64| json!({ "job": video("v1", 0.12), "spentUsd": spent });
    let first = step(&root, "pictures", input(0.0));
    assert_eq!((&first["pictures"], kinds(&first).contains(&"pictures")), (&json!(3), true), "{first}");
    let again = step(&root, "pictures", input(0.015));
    assert_eq!((&again["pictures"], kinds(&again).contains(&"pictures")), (&json!(3), false), "{again}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn words_that_may_not_be_made_are_refused_before_anything_is_drawn() {
    let root = folder("refused");
    let idea = job("s1", "faceless_script", "en", 0.03, json!({ "idea": "write to me at someone@example.com" }));
    let answer = step(&root, "script", json!({ "job": idea }));
    assert_eq!(answer["error"]["code"], json!("not_allowed"), "{answer}");
    assert!(!root.join("bucket/u/u1/j/s1/script.json").exists());

    // What the person typed over the script is judged again, by each step that uses it.
    for (id, bad) in [("v1", "Visit us at 42 Baker Street today."), ("v2", "This one says refuse me to the judge.")] {
        put_script(&root, id, &script_of(&[LINES[0], LINES[1], bad]));
        for name in ["say", "pictures"] {
            let answer = step(&root, name, json!({ "job": video(id, 0.12) }));
            assert_eq!(answer["error"]["code"], json!("not_allowed"), "{name}: {answer}");
        }
        assert!(!root.join(format!("bucket/u/u1/j/{id}/pictures")).exists() && !root.join(format!("bucket/u/u1/j/{id}/voice-lines.json")).exists());
    }

    // A description the person's words did not give away is judged with the rest.
    let mut script = script_of(&LINES);
    script["lines"][1]["picture"] = json!("the logo of a phone maker on a wall, refuse me");
    put_script(&root, "v3", &script);
    let answer = step(&root, "pictures", json!({ "job": video("v3", 0.12) }));
    assert_eq!(answer["error"]["code"], json!("not_allowed"), "{answer}");
    assert!(!root.join("bucket/u/u1/j/v3/pictures").exists());

    // The painter flags it, twice.
    script["lines"][1]["picture"] = json!("a quiet field, flag me");
    put_script(&root, "v4", &script);
    let answer = step(&root, "pictures", json!({ "job": video("v4", 0.12) }));
    assert_eq!(answer["error"]["code"], json!("not_allowed"), "{answer}");
    // Both drawings were paid for, and the job says so.
    let told = spent(&root, &video("v4", 0.12));
    let pictures = told["usage"].as_array().into_iter().flatten().find(|line| line["kind"] == "pictures");
    assert_eq!(pictures.map(|line| (line["units"].as_f64(), line["costUsd"].as_f64())), Some((Some(3.0), Some(0.015))), "{answer} {told}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn nothing_is_started_past_what_the_job_may_cost() {
    let root = folder("spend");
    put_script(&root, "v1", &script_of(&LINES));
    for (max_usd, spent) in [(0.012, 0.0), (0.12, 0.11)] {
        let answer = step(&root, "pictures", json!({ "job": video("v1", max_usd), "spentUsd": spent }));
        assert_eq!(answer["error"]["code"], json!("spend_limit"), "{answer}");
        assert!(!root.join("bucket/u/u1/j/v1/pictures").exists());
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_job_has_only_the_steps_of_its_kind_and_its_own_script() {
    let root = folder("kinds");
    put_script(&root, "v1", &script_of(&LINES));
    let clipping = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" } });
    let idea = job("s1", "faceless_script", "en", 0.03, json!({ "idea": "the sea" }));
    for (job, name) in [(&clipping, "pictures"), (&clipping, "say"), (&video("v1", 0.12), "pick"), (&video("v1", 0.12), "script"), (&idea, "pictures"), (&idea, "render")] {
        let answer = step(&root, name, json!({ "job": job }));
        assert_eq!(answer["error"]["code"], json!("bad_input"), "{name}: {answer}");
    }
    // Another job's script, and an address in place of a key.
    for key in ["u/u2/j/v1/script.json", "u/u1/j/v2/script.json", "https://example.com/script.json"] {
        let mut job = video("v1", 0.12);
        job["faceless"]["scriptKey"] = json!(key);
        let answer = step(&root, "say", json!({ "job": job }));
        assert_eq!(answer["error"]["code"], json!("bad_input"), "{key}: {answer}");
    }
    // No limit on the money, or too large a one.
    for max_usd in [json!(null), json!(0), json!(5)] {
        let mut job = video("v1", 0.12);
        job["maxUsd"] = max_usd;
        let answer = step(&root, "say", json!({ "job": job }));
        assert_eq!(answer["error"]["code"], json!("bad_input"), "{answer}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
