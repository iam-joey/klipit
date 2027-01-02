//! A render writes its clip file back with the history of what it changed. That file is read again: by the same render run
//! once more (a try after a fault), and by every export of an edit of the clip.

#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn run(root: &Path, name: &str, input: &Value) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work"));
    command.env("CLIPKIT_STEP_STORE", format!("fs:{}", root.join("bucket").display())).env("CLIPKIT_FAKE_PICKER", "1");
    // A build that does not look for the captions program beside the code is told where it is.
    if let Some(captions) = std::env::var_os("CLIPKIT_CAPTIONS") {
        command.env("CLIPKIT_CAPTIONS", captions);
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

/// The step, with the addresses `grant` gives it, and done without a fault.
fn step(root: &Path, name: &str, input: Value) {
    let mut asked = input.clone();
    asked["for"] = json!(name);
    let mut input = input;
    input["grant"] = run(root, "grant", &asked)["grant"].clone();
    let done = run(root, name, &input);
    assert!(done["error"].is_null(), "{name}: {done}");
}

/// How alike the cover is to the frame of the video a second in (ffmpeg's SSIM: 1 is the same), both at one size.
fn likeness(folder: &Path) -> Option<f64> {
    let done = Command::new("ffmpeg").args(["-nostdin", "-ss", "1", "-i"]).arg(folder.join("1.mp4")).arg("-i").arg(folder.join("1.jpg"))
        .args(["-lavfi", "[0:v]scale=360:640[video];[1:v]scale=360:640[cover];[video][cover]ssim", "-frames:v", "1", "-f", "null", "-"]).output().unwrap();
    String::from_utf8_lossy(&done.stderr).split("All:").nth(1)?.split_whitespace().next()?.parse().ok()
}

#[test]
fn a_clip_is_rendered_again_and_edited_and_exported_again_and_again() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-rerender-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25:duration=40", "-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.3:sample_rate=48000:duration=40"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(upload.join("video.mp4"))
        .status();
    // Without ffmpeg there is nothing to try.
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" }, "maxSeconds": 60 });
    let words: Vec<Value> = (0..70).map(|n| json!({ "text": if n % 5 == 4 { "now." } else { "word" }, "start": 0.5 + f64::from(n) * 0.5, "end": 0.8 + f64::from(n) * 0.5, "confidence": 0.9 })).collect();
    let sentences: Vec<Value> = (0..14).map(|s| json!({ "text": "word word word word now.", "start": 0.5 + f64::from(s) * 2.5, "end": 2.8 + f64::from(s) * 2.5, "first_word": s * 5, "word_count": 5 })).collect();
    let jobs = root.join("bucket/u/u1/j");
    let read = |file: &str| serde_json::from_slice::<Value>(&std::fs::read(jobs.join(file)).unwrap()).unwrap();
    step(&root, "fetch", json!({ "job": job }));
    std::fs::write(jobs.join("j1/transcript.json"), json!({ "language": "en", "model": "test", "words": words, "sentences": sentences }).to_string()).unwrap();
    step(&root, "pick", json!({ "job": job }));

    step(&root, "render", json!({ "job": job, "clip": 1 }));
    let written = read("j1/clips/1.json");
    // The history is what a later read of the file must get past.
    assert!(written["steps"].to_string().contains("\"path\":\"/"), "{}", written["steps"]);
    // The same render once more, from the file it wrote.
    step(&root, "render", json!({ "job": job, "clip": 1 }));

    // An edit is exported, the clip is edited again and that is exported too; and one export is run again.
    for (id, title) in [("j2", "One title"), ("j3", "Another title"), ("j3", "Another title")] {
        let mut edit = job.clone();
        edit["jobId"] = json!(id);
        edit["r2Prefix"] = json!(format!("u/u1/j/{id}/"));
        edit["kind"] = json!("edit");
        edit["edit"] = json!({ "sourcePrefix": "u/u1/j/j1/", "clip": 1, "clipKey": format!("u/u1/j/{id}/edit.json") });
        // As the API writes the document down: the clip with its changes, a style, and no history.
        let mut edited = read("j1/clips/1.json");
        edited["steps"] = json!([]);
        edited["recipe"] = json!({ "name": "edit", "title": { "mode": "off" } });
        edited["hook"]["lines"] = json!([title]);
        std::fs::create_dir_all(jobs.join(id)).unwrap();
        std::fs::write(jobs.join(id).join("edit.json"), edited.to_string()).unwrap();
        step(&root, "render", json!({ "job": edit, "clip": 1 }));
        assert_eq!(read(&format!("{id}/clips/1.json"))["hook"]["lines"], json!([title]));
        // An edited clip of a picked one keeps a cover of its own (its title over the picture): the frame a second in is the
        // cover of a whole recording only, whose title is its file's name. An edit's recipe is called "edit" as well.
        let alike = likeness(&jobs.join(id).join("clips"));
        assert!(alike.is_some_and(|alike| alike < 0.9), "{id}: the edited clip's cover is a bare frame of its video ({alike:?})");
    }
    std::fs::remove_dir_all(root).unwrap();
}
