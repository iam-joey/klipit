//! "AI edit my video" (`kind: "edit_full"`): a whole recording is fetched as any upload is, and `clean` makes it tight from
//! its words: one clip file for `render`, and the edit document with a record of every cut. The model is the test model.

#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn run(root: &Path, name: &str, input: &Value) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work"));
    command.env("CLIPKIT_STEP_STORE", format!("fs:{}", root.join("bucket").display())).env("CLIPKIT_FAKE_PICKER", "1");
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

/// The step, with no bucket but the addresses `grant` gives it: what it needs and no more.
fn granted(root: &Path, name: &str, input: &Value) -> Value {
    let mut asked = input.clone();
    asked["for"] = json!(name);
    let mut input = input.clone();
    input["grant"] = run(root, "grant", &asked)["grant"].clone();
    assert!(input["grant"].is_object(), "no grant for {name}");
    run(root, name, &input)
}

/// "Um today we talk about money. (2 s) It matters a lot."
fn transcript() -> Value {
    let said = [("Um", 0.5), ("today", 0.9), ("we", 1.3), ("talk", 1.7), ("about", 2.1), ("money.", 2.5), ("It", 5.0), ("matters", 5.4), ("a", 5.8), ("lot.", 6.2)];
    let words: Vec<Value> = said.iter().map(|(text, start)| json!({ "text": text, "start": start, "end": start + 0.3, "confidence": 0.9 })).collect();
    json!({
        "language": "en", "model": "test", "words": words,
        "sentences": [
            { "text": "Um today we talk about money.", "start": 0.5, "end": 2.8, "first_word": 0, "word_count": 6 },
            { "text": "It matters a lot.", "start": 5.0, "end": 6.5, "first_word": 6, "word_count": 4 },
        ],
    })
}

#[test]
fn a_recording_is_made_tight_into_one_clip_and_its_document() {
    let root = std::env::temp_dir().join(format!("clipkit-step-edit-full-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25:duration=8", "-f", "lavfi", "-i", "sine=frequency=300:duration=8", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(upload.join("video.mp4"))
        .status();
    // Without ffmpeg there is nothing to try.
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                      "kind": "edit_full", "autoEdit": { "strength": "normal", "format": "16:9" }, "maxSeconds": 60 });
    let job_folder = root.join("bucket/u/u1/j/j1");
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    std::fs::write(job_folder.join("transcript.json"), transcript().to_string()).unwrap();

    let cleaned = granted(&root, "clean", &json!({ "job": job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");
    assert_eq!(cleaned["clips"], 1);
    assert_eq!(cleaned["cuts"], json!({ "filler": 1, "pause": 2 }), "{cleaned}");
    assert_eq!(cleaned["modelUsed"], true);
    // Motion graphics were not asked for.
    assert_eq!(cleaned["motion"], 0);

    let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(job_folder.join(name)).unwrap()).unwrap();
    let (clip, doc) = (read("clips/1.json"), read("doc.json"));
    assert_eq!(clip["recipe"]["size"], "16:9");
    assert_eq!(clip["kept"].as_array().unwrap().len(), doc["video"]["order"].as_array().unwrap().len());
    assert_eq!(doc["format"], "clipkit.edit");
    assert_eq!(doc["canvas"]["height"], 608);
    assert_eq!(doc["cutStrength"], "normal");
    assert_eq!(doc["captions"]["words"].as_object().unwrap().len(), 10);
    for cut in doc["cuts"].as_object().unwrap().values() {
        assert!(cut["out"].as_f64().unwrap() - cut["in"].as_f64().unwrap() >= 0.01 && cut["level"].is_string(), "{cut}");
    }

    assert!(clip.get("motion").is_none() && doc.get("motion").is_none());

    // With motion graphics: the model picks them from the words that are left, into the clip and its document alike.
    let motion_job = json!({ "jobId": "j3", "userId": "u1", "r2Prefix": "u/u1/j/j3/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                             "kind": "edit_full", "autoEdit": { "format": "9:16", "motion": true }, "maxSeconds": 60 });
    let motion_folder = root.join("bucket/u/u1/j/j3");
    let fetched = granted(&root, "fetch", &json!({ "job": motion_job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    let said = "We asked people about money and what they would do with it all today.";
    let words: Vec<Value> = said.split(' ').enumerate().map(|(n, text)| json!({ "text": text, "start": 0.2 + n as f64 * 0.5, "end": 0.6 + n as f64 * 0.5, "confidence": 0.9 })).collect();
    let longer = json!({ "language": "en", "model": "test", "words": words, "sentences": [{ "text": said, "start": 0.2, "end": 7.1, "first_word": 0, "word_count": words.len() }] });
    std::fs::write(motion_folder.join("transcript.json"), longer.to_string()).unwrap();
    let cleaned = granted(&root, "clean", &json!({ "job": motion_job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");
    // (Seven seconds take one.)
    assert_eq!(cleaned["motion"], 1, "{cleaned}");
    let read_motion = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(motion_folder.join(name)).unwrap()).unwrap();
    let (clip, doc) = (read_motion("clips/1.json"), read_motion("doc.json"));
    assert_eq!((clip["motion"][0]["kind"].as_str(), clip["motion"][0]["text"].as_str()), (Some("side_text"), Some("Test words")));
    assert_eq!(doc["motion"]["m1"]["kind"], "side_text");
    assert_eq!(doc["motion"]["m1"]["from"]["src"], clip["motion"][0]["start"]);

    // Only a whole recording is cleaned, and it is never picked from.
    let clips_job = json!({ "jobId": "j2", "userId": "u1", "r2Prefix": "u/u1/j/j2/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" } });
    assert_eq!(run(&root, "clean", &json!({ "job": clips_job }))["error"]["code"], "bad_input");
    assert_eq!(run(&root, "pick", &json!({ "job": job }))["error"]["code"], "bad_input");
    // A link is not taken, and nor is a recording that is too long.
    let mut link = job.clone();
    link["source"] = json!({ "type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ" });
    assert_eq!(run(&root, "fetch", &json!({ "job": link }))["error"]["code"], "bad_input");
    std::fs::remove_dir_all(root).unwrap();
}

/// The clean look: the step reads the sound as well, the video opens with a few words, and its punch-ins are drawn where
/// there is someone to come closer to (a 16:9 video is taken to have one; this 9:16 one shows no face).
#[test]
fn a_clean_recording_opens_with_words_and_is_punched_in_where_it_can_be() {
    for (format, punched) in [("16:9", true), ("9:16", false)] {
        let root = std::env::temp_dir().join(format!("clipkit-step-clean-{}-{}", &format[..1], std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let upload = root.join("bucket/u/u1/uploads/a1");
        std::fs::create_dir_all(&upload).unwrap();
        std::fs::create_dir_all(root.join("work")).unwrap();
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25:duration=8", "-f", "lavfi", "-i", "sine=frequency=300:duration=8", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(upload.join("video.mp4"))
            .status();
        // Without ffmpeg there is nothing to try.
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                          "kind": "edit_full", "autoEdit": { "format": format, "style": "clean" }, "maxSeconds": 60 });
        let job_folder = root.join("bucket/u/u1/j/j1");
        let fetched = granted(&root, "fetch", &json!({ "job": job }));
        assert!(fetched["error"].is_null(), "{fetched}");
        let words: Vec<Value> = (0..15).map(|n| json!({ "text": format!("word{n}"), "start": 0.2 + n as f64 * 0.5, "end": 0.6 + n as f64 * 0.5, "confidence": 0.9 })).collect();
        let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": [{ "text": "word", "start": 0.2, "end": 7.6, "first_word": 0, "word_count": 15 }] });
        std::fs::write(job_folder.join("transcript.json"), transcript.to_string()).unwrap();
        let cleaned = granted(&root, "clean", &json!({ "job": job }));
        assert!(cleaned["error"].is_null(), "{cleaned}");
        let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(job_folder.join(name)).unwrap()).unwrap();
        let (clip, doc) = (read("clips/1.json"), read("doc.json"));
        assert_eq!(doc["motionStyle"]["look"], "clean");
        assert_eq!(doc["captions"]["style"], "clean");
        assert_eq!(doc["captions"]["place"], if punched { Value::Null } else { json!("chest") }, "{format}");
        assert_eq!(doc["texts"]["hook"]["text"], "Test opening words");
        assert_eq!(clip["zooms"].as_array().unwrap().len(), 1, "{clip}");

        let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
        assert!(rendered["error"].is_null() && rendered["key"].is_string(), "{rendered}");
        // The document says what was drawn.
        let doc = read("doc.json");
        assert_eq!(doc["zooms"].as_object().map_or(0, |zooms| zooms.len()), usize::from(punched), "{format}: {doc}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// An upload whose stated length runs a little past its sound or its picture (a stream that starts late or ends early, as
/// phones and editors write them), with the talk reaching the very end: the video is still made and passes its checks.
/// Missing sound is silence, however much of it. Missing picture is the last frame held for up to 2 s; past that the
/// video ends where its picture does, and one with next to no picture is refused.
#[test]
fn a_file_whose_stated_length_runs_past_its_streams_still_renders_when_the_talk_reaches_the_end() {
    // (name, how late the picture starts, how long the picture runs, how long the sound runs, where the video must end:
    // `None` for the file's stated end, nothing at all for a file that is refused)
    let files = [
        ("late-picture", "0.04", "8", "8", Some(None)),
        ("sound-0.7-early", "0", "8", "7.3", Some(None)),
        ("sound-3-early", "0", "8", "5", Some(None)),
        ("picture-1-early", "0", "7", "8", Some(None)),
        ("picture-5-early", "0", "7", "12", Some(Some(7.0))),
        ("hardly-any-picture", "0", "0.4", "8", None),
    ];
    for (name, late, picture_for, sound_for, ends) in files {
        let root = std::env::temp_dir().join(format!("clipkit-step-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let upload = root.join("bucket/u/u1/uploads/a1");
        std::fs::create_dir_all(&upload).unwrap();
        std::fs::create_dir_all(root.join("work")).unwrap();
        let picture = format!("testsrc2=size=640x360:rate=25:duration={picture_for}");
        let sound = format!("sine=frequency=300:sample_rate=48000:duration={sound_for}");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-itsoffset", late, "-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", &sound, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
            .arg(upload.join("video.mp4"))
            .status();
        // Without ffmpeg there is nothing to try.
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                          "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 60 });
        let job_folder = root.join("bucket/u/u1/j/j1");
        let fetched = granted(&root, "fetch", &json!({ "job": job }));
        assert!(fetched["error"].is_null(), "{name}: {fetched}");
        let stated = fetched["video"]["duration"].as_f64().unwrap();
        // A pause to cut in the middle, and a last word that ends where the file says it ends.
        let said = [("Today", 0.2), ("we", 0.6), ("test", 1.0), ("a", 1.4), ("file", 1.8), ("that", 4.6), ("says", 5.0), ("it", 5.4), ("is", 5.8), ("longer", 6.2), ("than", 6.6), ("this.", 7.4)];
        let mut words: Vec<Value> = said.iter().map(|(text, start)| json!({ "text": text, "start": start, "end": start + 0.3, "confidence": 0.9 })).collect();
        words[11]["end"] = json!(stated);
        let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": [
            { "text": "Today we test a file", "start": 0.2, "end": 2.1, "first_word": 0, "word_count": 5 },
            { "text": "that says it is longer than this.", "start": 4.6, "end": stated, "first_word": 5, "word_count": 7 },
        ] });
        std::fs::write(job_folder.join("transcript.json"), transcript.to_string()).unwrap();
        let cleaned = granted(&root, "clean", &json!({ "job": job }));
        assert!(cleaned["error"].is_null(), "{name}: {cleaned}");

        let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
        let Some(ends) = ends else {
            assert_eq!(rendered["error"]["code"], "cut_short", "{name}, said to be {stated} s: {rendered}");
            std::fs::remove_dir_all(root).unwrap();
            continue;
        };
        assert!(rendered["error"].is_null() && rendered["key"].is_string(), "{name}, said to be {stated} s: {rendered}");
        // Only a video ended early says how much of the recording it is of: that is what is paid for.
        let recorded = rendered["recordingSeconds"].as_f64();
        assert_eq!(recorded.is_some(), ends.is_some(), "{name}: {rendered}");
        assert!(recorded.is_none_or(|seconds| (seconds - ends.unwrap()).abs() < 0.15), "{name}: {rendered}");
        // The document and the video end at the same place.
        let read = |file: &str| serde_json::from_slice::<Value>(&std::fs::read(job_folder.join(file)).unwrap()).unwrap();
        let (doc, clip) = (read("doc.json"), read("clips/1.json"));
        let segments: Vec<(f64, f64)> = doc["video"]["order"].as_array().unwrap().iter().map(|id| {
            let segment = &doc["video"]["segments"][id.as_str().unwrap()];
            (segment["in"].as_f64().unwrap(), segment["out"].as_f64().unwrap())
        }).collect();
        let last = segments.last().unwrap().1;
        assert!((last - ends.unwrap_or(stated)).abs() < 0.15, "{name}, said to be {stated} s: {segments:?}");
        // The clip file keeps all, so a render run again cuts the same and says the same.
        assert!(clip["kept"].as_array().unwrap().last().unwrap()["end"].as_f64().unwrap() >= last, "{name}");
        if recorded.is_some() {
            let again = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
            assert_eq!(again["recordingSeconds"], rendered["recordingSeconds"], "{name}: {again}");
        }
        let kept: f64 = segments.iter().map(|(from, to)| to - from).sum();
        assert!((rendered["seconds"].as_f64().unwrap() - kept).abs() < 0.2, "{name}: {kept} s kept, {rendered}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
