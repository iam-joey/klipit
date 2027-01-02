//! `pick` with clips handed on while it goes, run as the program against a model service that stands on this computer.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

/// A sentence every five seconds.
const SENTENCES: usize = 360;

fn folder(name: &str) -> PathBuf {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-pick-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    root
}

fn put(root: &Path, key: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join("bucket").join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn read(root: &Path, key: &str) -> Value {
    serde_json::from_slice(&std::fs::read(root.join("bucket").join(key)).unwrap()).unwrap()
}

/// A value that satisfies `schema` as far as the engine's schemas go.
fn filled(schema: &Value) -> Value {
    if let Some(choices) = schema.get("enum").and_then(Value::as_array) {
        return choices[0].clone();
    }
    match schema["type"].as_str() {
        Some("object") => schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|name| (name.to_string(), filled(&schema["properties"][name]))).collect::<serde_json::Map<_, _>>().into(),
        Some("array") => json!((0..schema["minItems"].as_u64().unwrap_or(0)).map(|_| filled(&schema["items"])).collect::<Vec<_>>()),
        Some("integer" | "number") => json!(schema["minimum"].as_u64().unwrap_or(0)),
        Some("boolean") => json!(false),
        _ => json!("x".repeat(schema["minLength"].as_u64().unwrap_or(1) as usize)),
    }
}

/// What a model might say to `asked`, a prompt with the reply's schema at its end.
fn said(asked: &str) -> Value {
    let (prompt, schema) = asked.split_once("It must match this JSON schema:\n").unwrap();
    let schema: Value = serde_json::from_str(schema).unwrap();
    let ids: Vec<&str> = prompt.lines().filter_map(|line| line.strip_prefix("id ")).collect();
    let item = &schema["properties"]["clips"]["items"];
    if !schema["properties"]["posts"].is_null() {
        let posts: Vec<Value> = ids.iter().map(|id| json!({"id": id, "post": "A caption for this test clip, long enough. #podcastclips"})).collect();
        return json!({"posts": posts});
    }
    let clips: Vec<Value> = if prompt.contains("only the opening of a longer video") {
        let mut clip = filled(item);
        clip["first"] = json!(40);
        clip["last"] = json!(47);
        clip["title"] = json!("Test clip from the opening");
        clip["length_kind"] = json!("long");
        for score in clip["scores"].as_object_mut().unwrap().values_mut() {
            *score = json!(9);
        }
        vec![clip]
    } else if prompt.contains("This is a quick first pass") {
        let numbers: Vec<usize> = prompt.split("Transcript:\n").nth(1).unwrap().lines().filter_map(|line| line.split_whitespace().next()?.parse().ok()).collect();
        (0..6)
            .map(|at| numbers[0] + at * numbers.len() / 6 + 2)
            // Past five minutes: before that these much alike sentences read as a teaser, which no clip may come from.
            .filter(|start| *start > 60 && start + 7 <= *numbers.last().unwrap())
            .map(|start| json!({"first": start, "last": start + 7, "category": "funny", "length_kind": "long", "score": 9, "why": "A fixed test moment.", "sponsor_or_intro": false}))
            .collect()
    } else if prompt.contains("\nProposed: sentences ") {
        prompt
            .lines()
            .filter_map(|line| {
                let mut parts = line.strip_prefix("Proposed: sentences ")?.split_whitespace();
                let (first, last): (usize, usize) = (parts.next()?.parse().ok()?, parts.nth(1)?.parse().ok()?);
                let mut clip = filled(item);
                clip["first"] = json!(first);
                clip["last"] = json!(last);
                clip["title"] = json!(format!("Test clip from sentence {first}"));
                clip["length_kind"] = json!("long");
                for score in clip["scores"].as_object_mut()?.values_mut() {
                    *score = json!(9);
                }
                Some(clip)
            })
            .collect()
    } else if prompt.contains("CLIP ENDS HERE") {
        (1..=schema["properties"]["clips"]["maxItems"].as_u64().unwrap()).map(|id| json!({"id": id, "reason": "It lands.", "finished": true, "end": 0, "end_finishes": false})).collect()
    } else {
        (1..=ids.len()).map(|id| json!({"id": id, "hook": 8, "moment": 8, "stands_alone": 8, "energy": 8, "share": 8})).collect()
    };
    json!({"clips": clips})
}

/// An OpenRouter of our own: answers every request, and counts them.
fn model() -> (String, Arc<AtomicUsize>) {
    model_but(|_| None)
}

/// [`model`], where `instead` may give the answer to a question itself.
fn model_but(instead: impl Fn(&str) -> Option<Value> + Send + Sync + 'static) -> (String, Arc<AtomicUsize>) {
    let instead = Arc::new(instead);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (count, instead) = (count.clone(), instead.clone());
            std::thread::spawn(move || {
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
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let content = &body["messages"].as_array().unwrap().last().unwrap()["content"];
                let text = content.as_str().or_else(|| content.as_array()?.last()?["text"].as_str()).unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                let reply = json!({"choices": [{"message": {"content": instead(text).unwrap_or_else(|| said(text)).to_string()}}], "usage": {"prompt_tokens": 100, "completion_tokens": 100, "cost": 0.001}}).to_string();
                let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
            });
        }
    });
    (address, asked)
}

/// Settles which finds are judged ahead of the rest, which otherwise goes by the order the first pass happens to be answered
/// in. In this talk the first minutes read as the show's cold open (the lines differ only by a number), so nothing of the
/// first window can be handed on: the middle window of the three is answered at once, and the other two only once its finds
/// have been asked about.
fn middle_window_first(instead: impl Fn(&str) -> Option<Value> + Send + Sync + 'static) -> impl Fn(&str) -> Option<Value> + Send + Sync + 'static {
    let (judged, told) = (Mutex::new(false), Condvar::new());
    move |asked| {
        if asked.contains("\nProposed: sentences ") {
            *judged.lock().unwrap() = true;
            told.notify_all();
        } else if let Some(lines) = asked.contains("This is a quick first pass").then(|| asked.split("Transcript:\n").nth(1).unwrap()) {
            let mut numbers = lines.lines().filter_map(|line| line.split_whitespace().next()?.parse::<usize>().ok());
            if numbers.any(|number| number == 1 || number == SENTENCES) {
                // The limit only ends a test that would otherwise hang.
                let waited = told.wait_timeout_while(judged.lock().unwrap(), Duration::from_secs(120), |judged| !*judged).unwrap().1;
                assert!(!waited.timed_out(), "the middle window's finds were not judged ahead");
            }
        }
        instead(asked)
    }
}

fn job() -> Value {
    json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" },
        "options": { "contentType": "podcast", "maxClips": 6 } })
}

/// Runs a step as the cloud does, with a grant made for it. Gives every line it printed.
fn step(root: &Path, name: &str, mut input: Value, vars: &[(&str, &str)]) -> Vec<Value> {
    let store = format!("fs:{}", root.join("bucket").display());
    let run = |name: &str, input: &Value, vars: &[(&str, &str)]| -> Vec<Value> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
        command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work")).envs(vars.iter().copied());
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8(out.stdout).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let mut asking = input.clone();
    asking["for"] = json!(name);
    input["grant"] = run("grant", &asking, &[("CLIPKIT_STEP_STORE", &store)])[0]["grant"].clone();
    run(name, &input, vars)
}

/// What `fetch` and `transcript` leave.
fn ready(root: &Path) {
    let duration = SENTENCES * 5;
    put(root, "u/u1/j/j1/video.json", json!({ "audio": "audio.m4a", "info": { "key": "upload-j1", "kind": "file", "origin": "upload", "title": "A talk",
        "channel": null, "duration": duration, "width": 1280, "height": 720, "fps": 30.0, "chapters": [], "has_captions": false, "language": null } }).to_string());
    let (mut words, mut sentences) = (Vec::new(), Vec::new());
    for at in 0..SENTENCES {
        let text = format!("Kai said thing {} about the way the show works.", at + 1);
        let (start, first_word) = (at as f64 * 5.0, words.len());
        words.extend(text.split(' ').enumerate().map(|(word, said)| json!({"text": said, "start": start + word as f64 * 0.45, "end": start + word as f64 * 0.45 + 0.45, "confidence": 0.99})));
        sentences.push(json!({"text": text, "start": start, "end": start + 4.5, "first_word": first_word, "word_count": words.len() - first_word}));
    }
    put(root, "u/u1/j/j1/transcript.json", json!({ "language": "en", "model": "fake", "words": words, "sentences": sentences }).to_string());
    let sound = root.join("bucket/u/u1/j/j1/audio");
    let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=sample_rate=8000:duration={duration}"), "-c:a", "aac", "-f", "mp4"]).arg(sound).status().unwrap();
    assert!(made.success());
}

#[test]
fn clips_are_handed_on_while_picking_told_again_by_a_later_try_and_rendered_without_the_picks() {
    let root = folder("streamed");
    ready(&root);
    let (address, asked) = model_but(middle_window_first(|_| None));
    let vars = [("CLIPKIT_OPENROUTER_BASE_URL", address.as_str()), ("CLIPKIT_OPENROUTER_API_KEY", "test"), ("CLIPKIT_AI_BACKOFF_MS", "1")];
    let lines = step(&root, "pick", json!({ "job": job() }), &vars);
    let (result, before) = lines.split_last().unwrap();
    let listed = result["clips"].as_array().unwrap_or_else(|| panic!("{result}"));
    // First the clip that will most likely be number 1, so that its render can start; its cut is the one then told.
    let (likely, before) = before.split_first().unwrap();
    assert!(likely["told"]["likely"].is_string() && likely["told"]["n"] == 1, "{lines:?}");
    assert_eq!(likely["told"]["likely"], before[0]["told"]["cut"], "{lines:?}");
    // Each clip is told twice: at once, so that its render can start, and again with its caption.
    assert!(!before.is_empty() && before.len() <= 6 && before.len() % 2 == 0, "{lines:?}");
    for (at, pair) in before.chunks(2).enumerate() {
        let (clip, caption) = (&pair[0]["told"], &pair[1]["told"]);
        assert_eq!((&clip["n"], &caption["n"]), (&json!(at + 1), &json!(at + 1)), "{pair:?}");
        assert!(clip["post"].is_null() && caption["post"].is_string(), "{pair:?}");
        let mut whole = clip.clone();
        assert!(whole.as_object_mut().unwrap().remove("cut").is_some_and(|cut| cut.is_string()), "{clip}");
        whole["post"] = caption["post"].clone();
        assert_eq!(whole, listed[at], "what was told stands in the result");
    }
    // A clip told early that the final ranking leaves out of the six comes on top of them (`picks::early::kept_first`). Which of
    // these much alike clips that is turns on how loud ffmpeg hears them, which differs from one version to the next.
    assert!(listed.len() > before.len() / 2 && listed.len() <= 6 + before.len() / 2, "{listed:?}");
    for (at, clip) in listed.iter().enumerate() {
        assert_eq!(clip["n"], at + 1);
        assert_eq!(read(&root, &format!("u/u1/j/j1/clips/{}.json", at + 1))["post"], clip["post"]);
    }
    assert!(!read(&root, "u/u1/j/j1/pick-answers.json")["handed_on"].as_array().unwrap().is_empty());

    // A second try, as after a lost machine: the same clips under the same numbers, and nothing paid for twice.
    let paid = asked.load(Ordering::SeqCst);
    let again = step(&root, "pick", json!({ "job": job() }), &vars);
    // What was handed on is known by now: there is no guess.
    assert_eq!(&again[..again.len() - 1], before);
    assert_eq!(again.last().unwrap()["clips"], result["clips"]);
    assert_eq!(asked.load(Ordering::SeqCst), paid);

    // A render that starts while the picking goes on has no picks yet: it gets as far as fetching its part of the video.
    std::fs::remove_file(root.join("bucket/u/u1/j/j1/picks.json")).unwrap();
    put(&root, "u/u1/uploads/a1/talk.mp4", "a video");
    let mut video = read(&root, "u/u1/j/j1/video.json");
    video["format"] = json!("mov");
    put(&root, "u/u1/j/j1/video.json", video.to_string());
    let (seen, probe) = (root.join("seen"), root.join("ffmpeg"));
    std::fs::write(&probe, format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", seen.display())).unwrap();
    std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let rendered = step(&root, "render", json!({ "job": job(), "clip": 1 }), &[("CLIPKIT_FFMPEG", &probe.display().to_string())]);
    let called = std::fs::read_to_string(&seen).unwrap_or_default();
    assert!(called.contains("talk.mp4"), "{rendered:?} {called}");
    std::fs::remove_dir_all(root).unwrap();
}

// SECURITY-REVIEW-faster.md L1. It states what must hold and fails until fixed. A render now starts before its clip's
// caption is written, and the caption arrives while it runs (here: as the render first opens the video). It renders a
// real clip, so it needs `packages/captions` installed and built, and takes a few minutes in a debug build.
#[test]
fn a_caption_written_while_its_clip_renders_is_still_on_the_clip_afterwards() {
    let root = folder("caption-meanwhile");
    ready(&root);
    // A shorter talk than `ready` makes, ten minutes, and sound as a camera records it (the export's checks need it).
    const SECONDS: u64 = 600;
    let mut transcript = read(&root, "u/u1/j/j1/transcript.json");
    let words = transcript["sentences"][SECONDS as usize / 5]["first_word"].as_u64().unwrap() as usize;
    transcript["sentences"].as_array_mut().unwrap().truncate(SECONDS as usize / 5);
    transcript["words"].as_array_mut().unwrap().truncate(words);
    put(&root, "u/u1/j/j1/transcript.json", transcript.to_string());
    let mut talk = read(&root, "u/u1/j/j1/video.json");
    talk["info"]["duration"] = json!(SECONDS);
    put(&root, "u/u1/j/j1/video.json", talk.to_string());
    let heard = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=frequency=440:sample_rate=48000:duration={SECONDS}"), "-c:a", "aac", "-f", "mp4"])
        .arg(root.join("bucket/u/u1/j/j1/audio"))
        .status()
        .unwrap();
    assert!(heard.success());
    let (address, _) = model();
    let vars = [("CLIPKIT_OPENROUTER_BASE_URL", address.as_str()), ("CLIPKIT_OPENROUTER_API_KEY", "test"), ("CLIPKIT_AI_BACKOFF_MS", "1")];
    step(&root, "pick", json!({ "job": job() }), &vars);
    let key = "u/u1/j/j1/clips/1.json";
    let captioned = read(&root, key);
    let post = captioned["post"].clone();
    assert!(post.is_string(), "{captioned}");
    // What the render finds when it starts: the clip as `pick` first uploaded it, with no caption yet.
    let mut early = captioned.clone();
    early.as_object_mut().unwrap().remove("post");
    put(&root, key, early.to_string());
    std::fs::write(root.join("captioned.json"), captioned.to_string()).unwrap();

    let upload = root.join("bucket/u/u1/uploads/a1/talk.mp4");
    std::fs::create_dir_all(upload.parent().unwrap()).unwrap();
    // As long as the part of the video the clip comes from.
    let end = captioned["kept"].as_array().unwrap().iter().map(|span| span["end"].as_f64().unwrap()).fold(0.0, f64::max);
    let picture = format!("testsrc2=size=1280x720:rate=30:duration={:.0}", end + 30.0);
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={:.0}", end + 30.0);
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", &tone])
        .args(["-shortest", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&upload)
        .status()
        .unwrap();
    assert!(made.success());
    let mut video = read(&root, "u/u1/j/j1/video.json");
    video["format"] = json!("mov");
    put(&root, "u/u1/j/j1/video.json", video.to_string());
    // `pick` finishes the caption and uploads the clip again just as the render, which has read it, opens the video.
    let ffmpeg = root.join("ffmpeg");
    let (from, to) = (root.join("captioned.json"), root.join("bucket").join(key));
    std::fs::write(&ffmpeg, format!("#!/bin/sh\ncase \"$*\" in *talk.mp4*) cp '{}' '{}';; esac\nexec ffmpeg \"$@\"\n", from.display(), to.display())).unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();

    let rendered = step(&root, "render", json!({ "job": job(), "clip": 1 }), &[("CLIPKIT_FFMPEG", &ffmpeg.display().to_string())]);
    assert!(rendered.last().unwrap()["key"].is_string(), "the clip rendered: {rendered:?}");
    assert_eq!(read(&root, key)["post"], post, "the caption is gone from the clip's file");

    // A render begun before its clip was certain: another cut takes its place while it runs, and that file stays.
    put(&root, key, early.to_string());
    let mut other = captioned.clone();
    other["hook"]["lines"] = json!(["Another cut"]);
    std::fs::write(root.join("captioned.json"), other.to_string()).unwrap();
    let rendered = step(&root, "render", json!({ "job": job(), "clip": 1 }), &[("CLIPKIT_FFMPEG", &ffmpeg.display().to_string())]);
    assert!(rendered.last().unwrap()["key"].is_string(), "the clip rendered: {rendered:?}");
    assert_eq!(read(&root, key), other, "the early render wrote over the clip that took its place");
    // SECURITY-REVIEW-clipsux.md. The job makes its clips from what `render` says, so the "why" has to be in it.
    let why = &captioned["scorecard"]["reason"];
    assert!(why.is_string(), "{captioned}");
    assert_eq!(rendered.last().unwrap()["reason"], other["scorecard"]["reason"], "the render does not say why the clip was picked: {rendered:?}");
    std::fs::remove_dir_all(root).unwrap();
}

// A render that starts early may end before its clip's caption is written: the caption is added to what it wrote. And a
// Hindi caption is shown in Roman letters, whatever the model wrote.
#[test]
fn a_caption_written_after_its_clip_was_rendered_keeps_what_the_render_wrote_and_is_shown_in_roman_letters() {
    let root = folder("caption-after");
    ready(&root);
    let file = root.join("bucket/u/u1/j/j1/clips/1.json");
    let (address, _) = model_but(middle_window_first(move |asked| {
        let (prompt, schema) = asked.split_once("It must match this JSON schema:\n")?;
        serde_json::from_str::<Value>(schema).ok()?["properties"]["posts"].as_object()?;
        // What the render of the first clip leaves, just as its caption is asked for.
        if let Ok(mut clip) = serde_json::from_slice::<Value>(&std::fs::read(&file).ok()?) {
            if clip["post"].is_null() {
                clip["rendered"] = json!(true);
                std::fs::write(&file, clip.to_string()).unwrap();
            }
        }
        let posts: Vec<Value> = prompt.lines().filter_map(|line| line.strip_prefix("id ")).map(|id| json!({"id": id, "post": "नमस्ते दोस्तों, यह एक अच्छा क्लिप है। #podcastclips"})).collect();
        Some(json!({"posts": posts}))
    }));
    let vars = [("CLIPKIT_OPENROUTER_BASE_URL", address.as_str()), ("CLIPKIT_OPENROUTER_API_KEY", "test"), ("CLIPKIT_AI_BACKOFF_MS", "1")];
    let lines = step(&root, "pick", json!({ "job": job() }), &vars);
    let clip = read(&root, "u/u1/j/j1/clips/1.json");
    assert_eq!(clip["rendered"], true, "{clip}");
    assert!(clip["post"].is_string(), "{clip}");
    let roman = |post: &Value| post.as_str().is_some_and(|post| post.contains("#podcastclips") && !post.chars().any(|letter| ('\u{0900}'..='\u{097F}').contains(&letter)));
    let listed = &lines.last().unwrap()["clips"];
    assert!(listed.as_array().unwrap().iter().all(|clip| roman(&clip["post"])), "{listed}");
    assert!(lines.iter().filter_map(|line| line["told"].get("post")).filter(|post| !post.is_null()).all(roman), "{lines:?}");
    std::fs::remove_dir_all(root).unwrap();
}

// SECURITY-REVIEW-speed.md. A render begun ahead reads the clip's file once more and then writes its own over it. What
// `pick` uploads between the two (the cut that replaced it) must stay: the render that follows reads it from there.
#[test]
fn a_cut_put_up_just_as_a_superseded_render_writes_its_clip_back_stays() {
    let root = folder("superseded-race");
    ready(&root);
    const SECONDS: u64 = 600;
    let mut transcript = read(&root, "u/u1/j/j1/transcript.json");
    let words = transcript["sentences"][SECONDS as usize / 5]["first_word"].as_u64().unwrap() as usize;
    transcript["sentences"].as_array_mut().unwrap().truncate(SECONDS as usize / 5);
    transcript["words"].as_array_mut().unwrap().truncate(words);
    put(&root, "u/u1/j/j1/transcript.json", transcript.to_string());
    let mut talk = read(&root, "u/u1/j/j1/video.json");
    talk["info"]["duration"] = json!(SECONDS);
    put(&root, "u/u1/j/j1/video.json", talk.to_string());
    let heard = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=frequency=440:sample_rate=48000:duration={SECONDS}"), "-c:a", "aac", "-f", "mp4"])
        .arg(root.join("bucket/u/u1/j/j1/audio"))
        .status()
        .unwrap();
    assert!(heard.success());
    let (address, _) = model();
    let vars = [("CLIPKIT_OPENROUTER_BASE_URL", address.as_str()), ("CLIPKIT_OPENROUTER_API_KEY", "test"), ("CLIPKIT_AI_BACKOFF_MS", "1")];
    step(&root, "pick", json!({ "job": job() }), &vars);
    let key = "u/u1/j/j1/clips/1.json";
    let early = read(&root, key);
    let mut other = early.clone();
    other["hook"]["lines"] = json!(["Another cut"]);

    let upload = root.join("bucket/u/u1/uploads/a1/talk.mp4");
    std::fs::create_dir_all(upload.parent().unwrap()).unwrap();
    let end = early["kept"].as_array().unwrap().iter().map(|span| span["end"].as_f64().unwrap()).fold(0.0, f64::max);
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size=1280x720:rate=30:duration={:.0}", end + 30.0)])
        .args(["-f", "lavfi", "-i", &format!("sine=frequency=440:sample_rate=48000:duration={:.0}", end + 30.0)])
        .args(["-shortest", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&upload)
        .status()
        .unwrap();
    assert!(made.success());
    let mut video = read(&root, "u/u1/j/j1/video.json");
    video["format"] = json!("mov");
    put(&root, "u/u1/j/j1/video.json", video.to_string());

    // The clip's file in a bucket of its own: right after the second read of it (the one before the write back) the
    // picking's upload lands. It keeps a version, so that a write on the condition of the version read is refused too.
    let stored = Arc::new(Mutex::new((early.to_string(), 1u64)));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/clip.json", listener.local_addr().unwrap());
    let (held, replacement) = (stored.clone(), other.to_string());
    std::thread::spawn(move || {
        let mut reads = 0;
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let (mut first, mut length, mut wanted) = (String::new(), 0, None);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                let line = line.to_ascii_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if let Some(value) = line.strip_prefix("if-match:") {
                    wanted = value.trim().trim_matches('"').parse::<u64>().ok();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let mut held = held.lock().unwrap();
            if first.starts_with("GET") {
                let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nETag: \"{}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", held.1, held.0.len(), held.0);
                reads += 1;
                if reads == 2 {
                    *held = (replacement.clone(), held.1 + 1);
                }
            } else if wanted.is_some_and(|version| version != held.1) {
                let _ = write!(reader.get_mut(), "HTTP/1.1 412 Precondition Failed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            } else {
                *held = (String::from_utf8(body).unwrap(), held.1 + 1);
                let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        }
    });

    let run = |name: &str, input: &Value, var: (&str, &str)| -> Vec<Value> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
        command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", &root).env("CLIPKIT_STEP_WORK", root.join("work")).env(var.0, var.1);
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8(out.stdout).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let folder_store = format!("fs:{}", root.join("bucket").display());
    let mut input = json!({ "job": job(), "clip": 1, "for": "render" });
    input["grant"] = run("grant", &input, ("CLIPKIT_STEP_STORE", &folder_store))[0]["grant"].clone();
    input.as_object_mut().unwrap().remove("for");
    input["grant"][key] = json!({ "get": address, "put": address });
    let rendered = run("render", &input, ("CLIPKIT_FFMPEG", "ffmpeg"));
    assert!(rendered.last().unwrap()["key"].is_string(), "the clip rendered: {rendered:?}");
    let now: Value = serde_json::from_str(&stored.lock().unwrap().0).unwrap();
    assert_eq!(now["hook"]["lines"], other["hook"]["lines"], "the superseded render put its clip back over the one that took its place");
    std::fs::remove_dir_all(root).unwrap();
}
