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
    // A build that does not look for the captions program beside the code is told where it is.
    if let Some(captions) = std::env::var_os("CLIPKIT_CAPTIONS") {
        command.env("CLIPKIT_CAPTIONS", captions);
    }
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
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-full-{}", std::process::id())));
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

/// How alike the cover is to the frame of the video a second in (ffmpeg's SSIM: 1 is the same); none when their sizes differ.
fn cover_likeness(folder: &Path) -> Option<f64> {
    let done = Command::new("ffmpeg").args(["-nostdin", "-ss", "1", "-i"]).arg(folder.join("clips/1.mp4")).arg("-i").arg(folder.join("clips/1.jpg"))
        .args(["-lavfi", "ssim", "-frames:v", "1", "-f", "null", "-"]).output().unwrap();
    String::from_utf8_lossy(&done.stderr).split("All:").nth(1)?.split_whitespace().next()?.parse().ok()
}

/// An API from before the faces refuses a document that has them, so they are written only for one that says it reads them.
#[test]
fn the_document_says_where_the_faces_are_only_when_the_api_asks() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-faces-{}", std::process::id())));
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
    for (id, asks) in [("j1", false), ("j2", true)] {
        let mut job = json!({ "jobId": id, "userId": "u1", "r2Prefix": format!("u/u1/j/{id}/"), "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                              "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 60 });
        if asks {
            job["docFaces"] = json!(true);
        }
        let job_folder = root.join("bucket/u/u1/j").join(id);
        let has_faces = || {
            let doc: Value = serde_json::from_slice(&std::fs::read(job_folder.join("doc.json")).unwrap()).unwrap();
            doc["framing"]["f1"].get("faces").is_some()
        };
        let fetched = granted(&root, "fetch", &json!({ "job": job }));
        assert!(fetched["error"].is_null(), "{fetched}");
        std::fs::write(job_folder.join("transcript.json"), transcript().to_string()).unwrap();
        let cleaned = granted(&root, "clean", &json!({ "job": job }));
        assert!(cleaned["error"].is_null(), "{cleaned}");
        assert_eq!(has_faces(), asks, "as cleaned");
        // `render` writes the framing anew.
        let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
        assert!(rendered["error"].is_null(), "{rendered}");
        assert_eq!(has_faces(), asks, "as rendered");
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The clean look: the step reads the sound as well, the video opens with a few words, and its punch-ins are drawn where
/// there is someone to come closer to (a 16:9 video is taken to have one; this 9:16 one shows no face).
#[test]
fn a_clean_recording_opens_with_words_and_is_punched_in_where_it_can_be() {
    for (format, punched) in [("16:9", true), ("9:16", false)] {
        let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-clean-{}-{}", &format[..1], std::process::id())));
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
        // The cover is a frame of the video itself: not the file's name over a face.
        let alike = cover_likeness(&job_folder);
        assert!(alike.is_some_and(|alike| alike > 0.9), "{format}: {alike:?}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Planning the framing of a tall video sets the zooms anew (here none: the picture shows no face). The document, which the
/// editor plays, is given what was drawn, not the zoom at the jump that it was first written with.
#[test]
fn the_document_of_a_plain_edit_has_the_zooms_that_were_drawn() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-zooms-{}", std::process::id())));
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
                      "kind": "edit_full", "autoEdit": { "format": "9:16" }, "maxSeconds": 60 });
    let job_folder = root.join("bucket/u/u1/j/j1");
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    // A long pause after a few seconds: the jump that is cut there is hidden by a zoom.
    let words: Vec<Value> = (0..12).map(|n| { let at = 0.2 + n as f64 * 0.45 + if n >= 8 { 1.5 } else { 0.0 }; json!({ "text": format!("word{n}"), "start": at, "end": at + 0.4, "confidence": 0.9 }) }).collect();
    let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": [{ "text": "word", "start": 0.2, "end": 7.05, "first_word": 0, "word_count": 12 }] });
    std::fs::write(job_folder.join("transcript.json"), transcript.to_string()).unwrap();
    let cleaned = granted(&root, "clean", &json!({ "job": job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");
    let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(job_folder.join(name)).unwrap()).unwrap();
    let zoomed = |doc: &Value| doc["zooms"].as_object().map_or(0, |zooms| zooms.len());
    assert!(zoomed(&read("doc.json")) > 0, "{}", read("clips/1.json"));

    let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
    assert!(rendered["error"].is_null() && rendered["key"].is_string(), "{rendered}");
    assert_eq!(read("clips/1.json")["zooms"], json!([]));
    assert_eq!(zoomed(&read("doc.json")), 0, "{}", read("doc.json"));
    std::fs::remove_dir_all(root).unwrap();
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
        let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-{name}-{}", std::process::id())));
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

/// A recording long enough to be rendered in pieces, each step given only what `grant` gives it: the pieces' pictures and
/// the one sound join into a video as long as the two say, with one clip file and document for the editor.
/// 29 sentences of nine words, none said twice, 1.2 s apart: the pauses are cut, and about two minutes are kept.
fn nine_word_sentences() -> Value {
    let syllables = ["ka", "lo", "mi", "nu", "pe", "ra", "si", "to", "vu", "ze"];
    let (mut words, mut sentences, mut at) = (Vec::new(), Vec::new(), 0.5_f64);
    for sentence in 0..29 {
        let (first, start) = (words.len(), at);
        let mut said = Vec::new();
        for word in 0..9 {
            let n = sentence * 9 + word;
            let mut text = format!("{}{}{}", syllables[n / 100], syllables[n / 10 % 10], syllables[n % 10]);
            if word == 8 {
                text.push('.');
            }
            words.push(json!({ "text": text, "start": at, "end": at + 0.4, "confidence": 0.95 }));
            said.push(text);
            at += 0.45;
        }
        sentences.push(json!({ "text": said.join(" "), "start": start, "end": at - 0.05, "first_word": first, "word_count": 9 }));
        at += 1.2;
    }
    json!({ "language": "en", "model": "test", "words": words, "sentences": sentences })
}

#[test]
fn a_long_recording_is_rendered_in_pieces_and_joined() {
    // A 16:9 video has a size of its own; an upright one of a small picture is 720p, in one piece or in many.
    for (format, width) in [("16:9", 1920), ("9:16", 720)] {
        let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-pieces-{}-{}", &format[..1], std::process::id())));
        let _ = std::fs::remove_dir_all(&root);
        let upload = root.join("bucket/u/u1/uploads/a1");
        std::fs::create_dir_all(&upload).unwrap();
        std::fs::create_dir_all(root.join("work")).unwrap();
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=150", "-f", "lavfi", "-i", "sine=frequency=300:duration=150", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(upload.join("video.mp4"))
            .status();
        // Without ffmpeg there is nothing to try.
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                          "kind": "edit_full", "autoEdit": { "format": format }, "maxSeconds": 300 });
        let folder = root.join("bucket/u/u1/j/j1");
        let fetched = granted(&root, "fetch", &json!({ "job": job }));
        assert!(fetched["error"].is_null(), "{fetched}");

        std::fs::write(folder.join("transcript.json"), nine_word_sentences().to_string()).unwrap();
        let cleaned = granted(&root, "clean", &json!({ "job": job }));
        assert!(cleaned["error"].is_null(), "{cleaned}");

        let weighed = run(&root, "weigh", &json!({ "job": job }));
        assert_eq!(weighed["pieces"], 2, "{weighed}");
        let piece = |piece: Value| json!({ "job": job, "clip": 1, "piece": piece });
        let mut frames = 0;
        for n in 1..=2 {
            let picture = granted(&root, "render", &piece(json!({ "kind": "picture", "n": n, "of": 2 })));
            assert!(picture["error"].is_null(), "{picture}");
            frames += picture["frames"].as_i64().unwrap();
        }
        for step in [json!({ "kind": "sound" }), json!({ "kind": "preview" })] {
            let done = granted(&root, "render", &piece(step));
            assert!(done["error"].is_null(), "{done}");
        }
        let joined = granted(&root, "render", &piece(json!({ "kind": "join", "of": 2 })));
        assert!(joined["error"].is_null(), "{joined}");
        assert_eq!((joined["n"].as_i64(), joined["width"].as_i64(), joined["key"].as_str()), (Some(1), Some(width), Some("u/u1/j/j1/clips/1.mp4")));
        // The video is as long as the pieces' frames say, and it is what was kept of the recording.
        let seconds = frames as f64 / 25.0;
        assert!((joined["seconds"].as_f64().unwrap() - seconds).abs() < 0.06, "{joined} against {frames} frames");
        assert!((115.0..135.0).contains(&seconds), "{seconds}");
        let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(folder.join(name)).unwrap()).unwrap();
        let (clip, doc) = (read("clips/1.json"), read("doc.json"));
        assert_eq!(clip["kept"].as_array().unwrap().len(), doc["video"]["order"].as_array().unwrap().len());
        // The editor's preview is there, and the pieces are not kept.
        assert!(std::fs::metadata(folder.join("preview/1.mp4")).unwrap().len() > 0);
        for name in ["pieces/1.mp4", "pieces/2.mp4", "pieces/sound.m4a"] {
            assert_eq!(std::fs::metadata(folder.join(name)).unwrap().len(), 0, "{name}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A long clean-look video in pieces: the words it opens with are on the first piece only, and its punch-ins are those
/// `clean` wrote, through the join.
#[test]
fn a_long_clean_recording_in_pieces_opens_only_once_and_keeps_its_punch_ins() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-clean-pieces-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=150", "-f", "lavfi", "-i", "sine=frequency=300:duration=150", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(upload.join("video.mp4"))
        .status();
    // Without ffmpeg there is nothing to try.
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                      "kind": "edit_full", "autoEdit": { "format": "16:9", "style": "clean" }, "maxSeconds": 300 });
    let folder = root.join("bucket/u/u1/j/j1");
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    std::fs::write(folder.join("transcript.json"), nine_word_sentences().to_string()).unwrap();
    let cleaned = granted(&root, "clean", &json!({ "job": job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");
    let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(folder.join(name)).unwrap()).unwrap();
    let written = read("clips/1.json");

    let weighed = run(&root, "weigh", &json!({ "job": job }));
    assert_eq!(weighed["pieces"], 2, "{weighed}");
    let piece = |piece: Value| json!({ "job": job, "clip": 1, "piece": piece });
    for n in 1..=2 {
        let picture = granted(&root, "render", &piece(json!({ "kind": "picture", "n": n, "of": 2 })));
        assert!(picture["error"].is_null(), "{picture}");
    }
    let (first, second) = (read("pieces/1.json"), read("pieces/2.json"));
    assert_eq!(first["hook_words"]["text"], "Test opening words");
    assert!(second.get("hook_words").is_none(), "{second}");
    assert_eq!((&first["recipe"]["title"]["mode"], &second["recipe"]["title"]["mode"]), (&json!("off"), &json!("off")));
    for step in [json!({ "kind": "sound" }), json!({ "kind": "join", "of": 2 })] {
        let done = granted(&root, "render", &piece(step));
        assert!(done["error"].is_null(), "{done}");
    }

    let (clip, doc) = (read("clips/1.json"), read("doc.json"));
    assert_eq!(clip["hook_words"]["text"], "Test opening words");
    assert_eq!(doc["texts"]["hook"]["text"], "Test opening words");
    // A 16:9 video is taken to have someone in it: every punch-in is drawn, each once.
    let punches = written["zooms"].as_array().unwrap();
    assert!(punches.len() > 2, "{written}");
    assert_eq!(clip["zooms"], written["zooms"]);
    let closer = punches.iter().filter(|step| step["zoom"].as_f64().unwrap() > 1.0).count();
    assert_eq!(doc["zooms"].as_object().unwrap().len(), closer, "{}", doc["zooms"]);
    std::fs::remove_dir_all(root).unwrap();
}

/// SECURITY-REVIEW-load2, M1. A recording whose picture stops before its sound does is made into a video that ends with
/// the picture, and is paid for only so far (`recordingSeconds`), however it is rendered: in one or in pieces.
#[test]
fn a_long_recording_whose_picture_stops_early_ends_there_and_is_paid_for_only_so_far() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-short-picture-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    // 150 s of sound, 135 s of picture.
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=135", "-f", "lavfi", "-i", "sine=frequency=300:duration=150", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(upload.join("video.mp4"))
        .status();
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                      "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 300 });
    let folder = root.join("bucket/u/u1/j/j1");
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");

    std::fs::write(folder.join("transcript.json"), nine_word_sentences().to_string()).unwrap();
    let cleaned = granted(&root, "clean", &json!({ "job": job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");

    let weighed = run(&root, "weigh", &json!({ "job": job }));
    let of = weighed["pieces"].as_u64().unwrap_or(0);
    let done = if of == 0 {
        granted(&root, "render", &json!({ "job": job, "clip": 1 }))
    } else {
        let piece = |piece: Value| json!({ "job": job, "clip": 1, "piece": piece });
        for n in 1..=of {
            let picture = granted(&root, "render", &piece(json!({ "kind": "picture", "n": n, "of": of })));
            assert!(picture["error"].is_null(), "piece {n} of {of}: {picture}");
        }
        let sound = granted(&root, "render", &piece(json!({ "kind": "sound" })));
        assert!(sound["error"].is_null(), "{sound}");
        granted(&root, "render", &piece(json!({ "kind": "join", "of": of })))
    };
    assert!(done["error"].is_null(), "{done}");
    let paid = done["recordingSeconds"].as_f64().unwrap_or_else(|| panic!("no recordingSeconds: {done}"));
    assert!((132.0..138.0).contains(&paid), "{done}");
    assert!(done["seconds"].as_f64().unwrap() <= paid + 0.1, "{done}");
    std::fs::remove_dir_all(root).unwrap();
}

/// The same for a recording that is still long enough for pieces once it is ended where its picture stops: every run ends it
/// there before it is cut up.
#[test]
fn pieces_of_a_recording_whose_picture_stops_early_end_there() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-edit-short-pieces-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    // 200 s of sound, 180 s of picture.
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=180", "-f", "lavfi", "-i", "sine=frequency=300:duration=200", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(upload.join("video.mp4"))
        .status();
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                      "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 300 });
    let folder = root.join("bucket/u/u1/j/j1");
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");

    // A word every half second, to the end of the sound.
    let words: Vec<Value> = (0..398).map(|n| json!({ "text": format!("word{n}."), "start": 0.5 + f64::from(n) * 0.5, "end": 0.9 + f64::from(n) * 0.5, "confidence": 0.95 })).collect();
    let sentences: Vec<Value> = words.iter().enumerate().map(|(n, word)| json!({ "text": word["text"], "start": word["start"], "end": word["end"], "first_word": n, "word_count": 1 })).collect();
    std::fs::write(folder.join("transcript.json"), json!({ "language": "en", "model": "test", "words": words, "sentences": sentences }).to_string()).unwrap();
    let cleaned = granted(&root, "clean", &json!({ "job": job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");

    let weighed = run(&root, "weigh", &json!({ "job": job }));
    assert_eq!(weighed["pieces"], 2, "{weighed}");
    let piece = |piece: Value| json!({ "job": job, "clip": 1, "piece": piece });
    let mut frames = 0;
    for n in 1..=2 {
        let picture = granted(&root, "render", &piece(json!({ "kind": "picture", "n": n, "of": 2 })));
        assert!(picture["error"].is_null(), "{picture}");
        frames += picture["frames"].as_i64().unwrap();
    }
    for step in [json!({ "kind": "sound" }), json!({ "kind": "preview" })] {
        let done = granted(&root, "render", &piece(step));
        assert!(done["error"].is_null(), "{done}");
    }
    let done = granted(&root, "render", &piece(json!({ "kind": "join", "of": 2 })));
    assert!(done["error"].is_null(), "{done}");
    let paid = done["recordingSeconds"].as_f64().unwrap_or_else(|| panic!("no recordingSeconds: {done}"));
    assert!((178.0..182.0).contains(&paid), "{done}");
    assert!((done["seconds"].as_f64().unwrap() - frames as f64 / 25.0).abs() < 0.06 && done["seconds"].as_f64().unwrap() <= paid + 0.1, "{done}");
    let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(folder.join(name)).unwrap()).unwrap();
    // The document and the preview end with the picture; the clip file keeps all it kept, to be ended again if run again.
    let ends = |list: &Value| list.as_array().into_iter().flatten().chain(list.as_object().into_iter().flatten().map(|(_, value)| value)).filter_map(|part| part["out"].as_f64().or(part["end"].as_f64())).fold(0.0, f64::max);
    let (clip, doc) = (read("clips/1.json"), read("doc.json"));
    assert!(ends(&clip["kept"]) > 190.0, "{}", clip["kept"]);
    assert!(ends(&doc["video"]["segments"]) <= paid + 0.05, "{}", doc["video"]);
    assert!(ends(&doc["video"]["segments"]) > paid - 2.0, "{}", doc["video"]);
    assert!(read("preview/1.json")["end"].as_f64().unwrap() <= paid + 0.1);
    std::fs::remove_dir_all(root).unwrap();
}

/// A plain green video in the test gallery, listed under `ids` as showing "test footage"; returns the list and where it is.
fn green_gallery(root: &Path, (width, height): (u32, u32), ids: std::ops::Range<u64>) -> Option<(Value, std::path::PathBuf)> {
    let gallery = root.join("bucket/gallery");
    std::fs::create_dir_all(&gallery).unwrap();
    // (The name a gallery file has is its hash; here only its form counts.)
    let hash = "ab".repeat(32);
    let file = gallery.join(format!("{hash}.mp4"));
    let picture = format!("color=c=0x00ff00:size={width}x{height}:rate=25:duration=5");
    let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &picture, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]).arg(&file).status();
    if !made.is_ok_and(|status| status.success()) {
        return None;
    }
    let list: Vec<Value> = ids.map(|id| json!({ "source": "pexels", "id": id, "hash": hash, "page": "", "author": "", "words": "test footage", "duration": 5.0, "width": width, "height": height, "fps": 25.0 })).collect();
    Some((json!(list), file))
}

/// Whether the corner of the video at `seconds` is the green of the test footage.
fn green_at(video: &Path, seconds: f64) -> bool {
    let shot = Command::new("ffmpeg").args(["-v", "error", "-ss", &format!("{seconds:.3}"), "-i"]).arg(video)
        .args(["-frames:v", "1", "-vf", "crop=8:8:16:16,format=rgb24", "-f", "rawvideo", "-"]).output().unwrap().stdout;
    shot.len() >= 3 && shot[1] > 200 && shot[0] < 80 && shot[2] < 80
}

/// Where in the finished video the source's moment `src` is, by the document's segments.
fn finished(doc: &Value, src: f64) -> f64 {
    let mut before = 0.0;
    for id in doc["video"]["order"].as_array().unwrap() {
        let segment = &doc["video"]["segments"][id.as_str().unwrap()];
        let (from, to) = (segment["in"].as_f64().unwrap(), segment["out"].as_f64().unwrap());
        if src >= from && src < to {
            return before + src - from;
        }
        before += to - from;
    }
    panic!("{src} is not in the video")
}

#[test]
fn a_recording_asked_for_with_b_roll_is_made_with_it_and_without_it_when_its_footage_is_gone() {
    for (format, size) in [("9:16", (1080, 1920)), ("16:9", (1920, 1080))] {
        let root = std::env::temp_dir().join(format!("clipkit-step-full-broll-{}-{}", &format[..1], std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let upload = root.join("bucket/u/u1/uploads/a1");
        std::fs::create_dir_all(&upload).unwrap();
        std::fs::create_dir_all(root.join("work")).unwrap();
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "color=c=gray:size=640x360:rate=25:duration=8", "-f", "lavfi", "-i", "sine=frequency=300:duration=8", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(upload.join("video.mp4"))
            .status();
        // Without ffmpeg there is nothing to try.
        if !made.is_ok_and(|status| status.success()) {
            return;
        }
        let Some((gallery, footage)) = green_gallery(&root, size, 7..8) else { return };
        let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                          "kind": "edit_full", "autoEdit": { "format": format, "broll": true, "style": "clean" }, "maxSeconds": 60 });
        let job_folder = root.join("bucket/u/u1/j/j1");
        let fetched = granted(&root, "fetch", &json!({ "job": job }));
        assert!(fetched["error"].is_null(), "{fetched}");
        std::fs::write(job_folder.join("gallery.json"), gallery.to_string()).unwrap();
        let words: Vec<Value> = (0..15).map(|n| json!({ "text": format!("word{n}"), "start": 0.2 + n as f64 * 0.5, "end": 0.6 + n as f64 * 0.5, "confidence": 0.9 })).collect();
        let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": [{ "text": "word", "start": 0.2, "end": 7.6, "first_word": 0, "word_count": 15 }] });
        std::fs::write(job_folder.join("transcript.json"), transcript.to_string()).unwrap();
        let cleaned = granted(&root, "clean", &json!({ "job": job }));
        assert!(cleaned["error"].is_null(), "{cleaned}");

        let found = granted(&root, "broll", &json!({ "job": job }));
        assert!(found["error"].is_null() && found["changed"] == true, "{found}");
        let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(job_folder.join(name)).unwrap()).unwrap();
        let (clip, doc) = (read("clips/1.json"), read("doc.json"));
        let insert = &clip["overlays"][0];
        assert_eq!((insert["asset"].as_str(), clip["overlays"].as_array().unwrap().len()), (Some("broll_pexels_7"), 1), "{clip}");
        assert_eq!(doc["overlays"]["broll1"]["from"]["src"], insert["start"]);
        assert_eq!(doc["assets"]["broll_pexels_7"]["kind"], "video");
        let (start, end) = (finished(&doc, insert["start"].as_f64().unwrap()), insert["end"].as_f64().unwrap() - insert["start"].as_f64().unwrap());
        // Not over the opening words.
        assert!(start >= 3.0, "{start}");
        // Run again, as a step that is tried twice is: the same insert, once.
        let again = granted(&root, "broll", &json!({ "job": job }));
        assert!(again["error"].is_null(), "{again}");
        assert_eq!(read("clips/1.json")["overlays"], clip["overlays"]);
        assert_eq!(read("doc.json")["overlays"], doc["overlays"]);

        let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
        assert!(rendered["error"].is_null(), "{rendered}");
        assert_eq!(rendered["broll"], 1, "{rendered}");
        let video = job_folder.join("clips/1.mp4");
        assert!(green_at(&video, start + end / 2.0), "the insert is not on the picture");
        assert!(!green_at(&video, 1.0) && !green_at(&video, start + end + 0.4), "the speaker is not seen");
        assert_eq!(read("doc.json")["overlays"]["broll1"]["asset"], "broll_pexels_7");

        // Footage that cannot be had costs the insert, not the video.
        std::fs::remove_file(footage).unwrap();
        let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
        assert!(rendered["error"].is_null() && rendered["key"].is_string(), "{rendered}");
        assert_eq!(rendered["broll"], 0, "{rendered}");
        let doc = read("doc.json");
        assert!(doc["overlays"].as_object().is_none_or(|all| all.is_empty()) && doc["assets"].get("broll_pexels_7").is_none(), "{doc}");

        // A job that did not ask for b-roll has no such step.
        let mut plain = job.clone();
        plain["autoEdit"] = json!({ "format": format });
        assert!(run(&root, "grant", &json!({ "job": plain, "for": "broll" }))["error"].is_object());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn a_long_recording_with_b_roll_is_rendered_in_pieces_that_each_draw_their_own() {
    let root = std::env::temp_dir().join(format!("clipkit-step-full-broll-pieces-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "color=c=gray:size=320x180:rate=25:duration=150", "-f", "lavfi", "-i", "sine=frequency=300:duration=150", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(upload.join("video.mp4"))
        .status();
    // Without ffmpeg there is nothing to try.
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let Some((gallery, _)) = green_gallery(&root, (1920, 1080), 1..9) else { return };
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                      "kind": "edit_full", "autoEdit": { "format": "16:9", "broll": true }, "maxSeconds": 300 });
    let folder = root.join("bucket/u/u1/j/j1");
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    std::fs::write(folder.join("gallery.json"), gallery.to_string()).unwrap();
    std::fs::write(folder.join("transcript.json"), nine_word_sentences().to_string()).unwrap();
    for step in ["clean", "broll"] {
        let done = granted(&root, step, &json!({ "job": job }));
        assert!(done["error"].is_null(), "{step}: {done}");
    }
    let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(folder.join(name)).unwrap()).unwrap();
    let laid = read("clips/1.json")["overlays"].as_array().unwrap().len();
    assert!(laid >= 4, "{laid}");

    let weighed = run(&root, "weigh", &json!({ "job": job }));
    assert_eq!(weighed["pieces"], 2, "{weighed}");
    let piece = |piece: Value| json!({ "job": job, "clip": 1, "piece": piece });
    for n in 1..=2 {
        let picture = granted(&root, "render", &piece(json!({ "kind": "picture", "n": n, "of": 2 })));
        assert!(picture["error"].is_null(), "{picture}");
    }
    let drawn = |n: usize| read(&format!("pieces/{n}.json"))["overlays"].as_array().map_or(0, Vec::len);
    assert!(drawn(1) > 0 && drawn(2) > 0 && drawn(1) + drawn(2) == laid, "{} + {} of {laid}", drawn(1), drawn(2));
    let sound = granted(&root, "render", &piece(json!({ "kind": "sound" })));
    assert!(sound["error"].is_null(), "{sound}");
    let joined = granted(&root, "render", &piece(json!({ "kind": "join", "of": 2 })));
    assert!(joined["error"].is_null(), "{joined}");
    assert_eq!(joined["broll"], laid, "{joined}");
    let (clip, doc) = (read("clips/1.json"), read("doc.json"));
    assert_eq!(doc["overlays"].as_object().unwrap().len(), laid);
    // The last insert, in the second piece, is on the joined picture.
    let last = &clip["overlays"][laid - 1];
    let middle = finished(&doc, last["start"].as_f64().unwrap()) + (last["end"].as_f64().unwrap() - last["start"].as_f64().unwrap()) / 2.0;
    assert!(green_at(&folder.join("clips/1.mp4"), middle), "{middle}");
    std::fs::remove_dir_all(root).unwrap();
}
