//! Security review of the steps (`SECURITY-REVIEW-lane2.md`). Each test says what an attacker does and fails while it works.
//!
//! The attacker assumed here has taken over one step that reads a stranger's media (the threat model says to assume so), and
//! so can write the files that step was granted; or uploads a file built to lie about itself.

#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

const ID: &str = "dQw4w9WgXcQ";

fn folder(name: &str) -> PathBuf {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-security-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    root
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn put(root: &Path, key: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join("bucket").join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Runs a step as the cloud does: its files through a grant made for it, nothing else in its environment.
fn step(root: &Path, name: &str, mut input: Value, vars: &[(&str, &str)]) -> Value {
    let store = format!("fs:{}", root.join("bucket").display());
    let run = |name: &str, input: &Value, vars: &[(&str, &str)]| -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
        command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work")).env("CLIPKIT_MODE", "cloud").envs(vars.iter().copied());
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
    };
    let mut asking = input.clone();
    asking["for"] = json!(name);
    let made = run("grant", &asking, &[("CLIPKIT_STEP_STORE", &store)]);
    input["grant"] = made["grant"].clone();
    assert!(input["grant"].is_object(), "no grant: {made}");
    run(name, &input, vars)
}

fn upload_job() -> Value {
    json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mkv" } })
}

fn link_job() -> Value {
    json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "youtube", "url": format!("https://youtu.be/{ID}") } })
}

/// A `video.json` as `fetch` writes it, which the attacker then changes.
fn record(key: &str, kind: &str, origin: &str, audio: &str) -> Value {
    json!({
        "audio": audio,
        "info": { "key": key, "kind": kind, "origin": origin, "title": "A talk", "channel": null, "duration": 60.0,
                  "width": 1280, "height": 720, "fps": 30.0, "chapters": [], "has_captions": false, "language": null },
    })
}

/// `fetch` (no secrets, opens the file) writes `video.json` with a path for the sound's name. `transcript` (holds the speech
/// and AI keys) then writes the attacker's bytes to that path.
#[test]
fn the_sounds_name_in_video_json_cannot_write_outside_the_work_folder() {
    let root = folder("audio-path");
    let target = root.join("elsewhere/written-by-the-step");
    put(&root, "u/u1/j/j1/video.json", record("upload-j1", "file", "upload", &target.display().to_string()).to_string());
    put(&root, "u/u1/j/j1/audio", "attacker bytes");
    let answer = step(&root, "transcript", json!({ "job": upload_job() }), &[("CLIPKIT_FAKE_SPEECH", "1")]);
    let written = target.exists();
    let _ = std::fs::remove_dir_all(&root);
    assert!(!written, "the step wrote a file where video.json said to: {answer}");
}

#[test]
fn the_videos_key_in_video_json_cannot_make_folders_elsewhere() {
    let root = folder("key-path");
    let target = root.join("elsewhere");
    put(&root, "u/u1/j/j1/video.json", record(&target.display().to_string(), "file", "upload", "audio.m4a").to_string());
    put(&root, "u/u1/j/j1/audio", "attacker bytes");
    let answer = step(&root, "transcript", json!({ "job": upload_job() }), &[("CLIPKIT_FAKE_SPEECH", "1")]);
    let written = target.exists();
    let _ = std::fs::remove_dir_all(&root);
    assert!(!written, "the step made a folder where video.json said to: {answer}");
}

/// The shared cache is read by every user who pastes the same link: one bad record must not travel to their jobs.
#[test]
fn a_shared_record_that_names_other_places_is_not_handed_to_another_users_job() {
    let root = folder("cache");
    put(&root, &format!("cache/yt/{ID}/video.json"), record("../../x", "link", "http://169.254.169.254/latest/", "/tmp/x").to_string());
    put(&root, &format!("cache/yt/{ID}/audio"), "sound");
    let answer = step(&root, "fetch", json!({ "job": link_job() }), &[]);
    let taken = std::fs::read_to_string(root.join("bucket/u/u1/j/j1/video.json")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert!(!taken.contains("169.254.169.254") && !taken.contains("../../x") && !taken.contains("/tmp/x"), "{answer}\n{taken}");
}

/// `render` gives yt-dlp the address written in `video.json`, not the job's link: SSRF, and any extractor yt-dlp has.
#[test]
fn render_asks_yt_dlp_only_for_the_jobs_own_video() {
    let root = folder("ssrf");
    let (asked, ytdlp) = (root.join("asked"), root.join("yt-dlp"));
    script(&ytdlp, &format!("echo \"$*\" >> '{}'\nexit 1", asked.display()));
    put(&root, "u/u1/j/j1/video.json", record(&format!("youtube-{ID}"), "link", "http://169.254.169.254/latest/meta-data/", "audio.m4a").to_string());
    put(&root, "u/u1/j/j1/audio", "sound");
    put(&root, "u/u1/j/j1/picks.json", "{}");
    let clip = json!({
        "version": 2, "id": "one", "cuts": [], "zooms": [], "layout_settings": {},
        "video": { "key": format!("youtube-{ID}"), "origin": "x", "title": "A talk", "duration": 60.0, "width": 1280, "height": 720, "language": "en", "transcript": "fake" },
        "kept": [{ "start": 5.0, "end": 25.0 }],
        "words": [{ "text": "hello", "start": 5.0, "end": 6.0, "confidence": 1.0 }],
        "hook": { "lines": ["Hello"], "highlight": [] },
        "parts": [{ "start": 0.0, "layout": "auto" }],
        "captions": { "style": "plain", "keywords": [] },
        "sounds": { "auto": false, "cues": [] },
        "steps": [],
    });
    put(&root, "u/u1/j/j1/clips/1.json", clip.to_string());
    let path = ytdlp.display().to_string();
    let answer = step(&root, "render", json!({ "job": link_job(), "clip": 1 }), &[("CLIPKIT_YTDLP", &path), ("CLIPKIT_FFMPEG", &path), ("CLIPKIT_FFPROBE", &path)]);
    let asked = std::fs::read_to_string(&asked).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert!(!answer["error"]["message"].as_str().unwrap_or_default().contains("is broken"), "the test's clip file is out of date: {answer}");
    assert!(!asked.contains("169.254.169.254"), "yt-dlp was asked for an internal address: {asked}\n{answer}");
}

/// Requirement E4 (P0): yt-dlp may use the YouTube extractor and no other, also after a redirect.
#[test]
fn yt_dlp_is_held_to_the_youtube_extractor() {
    let root = folder("extractor");
    let (asked, ytdlp) = (root.join("asked"), root.join("yt-dlp"));
    let said = r#"{"id":"dQw4w9WgXcQ","title":"A talk","duration":60,"extractor_key":"Youtube"}"#;
    script(&ytdlp, &format!("echo \"$*\" >> '{}'\necho '{said}'", asked.display()));
    let path = ytdlp.display().to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg("probe").env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", &root).env("CLIPKIT_STEP_WORK", root.join("work")).env("CLIPKIT_YTDLP", &path).env("CLIPKIT_FFMPEG", &path);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(json!({ "source": link_job()["source"] }).to_string().as_bytes()).unwrap();
    child.wait_with_output().unwrap();
    let asked = std::fs::read_to_string(&asked).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert!(asked.contains("--use-extractors youtube"), "{asked}");
}

/// Matroska says its own length in one number that nothing checks. A 2 minute file that says 10 seconds passes a 30 second
/// limit, and all 2 minutes of sound go on to be transcribed: hours, for the price of seconds. The 4 hour limit falls too.
/// Needs ffmpeg and ffprobe.
#[test]
fn a_file_that_says_it_is_shorter_than_it_is_cannot_get_past_max_seconds() {
    let root = folder("short");
    let long = root.join("long.mkv");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=s=64x64:r=1:d=120", "-f", "lavfi", "-i", "sine=f=300:d=120", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(&long)
        .status()
        .expect("ffmpeg is needed for this test");
    assert!(made.success());
    let mut bytes = std::fs::read(&long).unwrap();
    // Segment > Info > Duration: id 0x4489, 8 bytes, a float counted in milliseconds.
    let at = bytes.windows(3).position(|found| found == [0x44, 0x89, 0x88]).expect("the duration element") + 3;
    bytes[at..at + 8].copy_from_slice(&10_000f64.to_be_bytes());
    put(&root, "u/u1/uploads/a1/talk.mkv", bytes);
    let mut job = upload_job();
    job["maxSeconds"] = json!(30);
    let answer = step(&root, "fetch", json!({ "job": job }), &[]);
    let sound = root.join("bucket/u/u1/j/j1/audio");
    let seconds: f64 = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"])
        .arg(&sound)
        .output()
        .ok()
        .and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse().ok())
        .unwrap_or(0.0);
    let _ = std::fs::remove_dir_all(&root);
    assert!(seconds <= 33.0, "maxSeconds is 30, and {seconds} s of sound were passed on to be transcribed: {answer}");
}

// Re-check of the fixes (65ff488).

/// `transcript` holds the speech and AI keys and runs ffmpeg on the job's `audio`, which `fetch` (the step that opens the
/// stranger's file) can write. ffmpeg is started with the step's whole environment, so whatever takes it over has the keys in
/// its own memory: `PR_SET_DUMPABLE` on the parent does not help. Programs that read media should be started without them.
#[test]
fn the_ffmpeg_that_reads_the_jobs_sound_is_not_given_the_ai_keys() {
    let root = folder("keys");
    let (seen, ffmpeg) = (root.join("seen"), root.join("ffmpeg"));
    script(&ffmpeg, &format!("env >> '{}'\nexit 1", seen.display()));
    put(&root, "u/u1/j/j1/video.json", record("upload-j1", "file", "upload", "audio.m4a").to_string());
    put(&root, "u/u1/j/j1/audio", "bytes a taken-over fetch wrote");
    let path = ffmpeg.display().to_string();
    let answer = step(
        &root,
        "transcript",
        json!({ "job": upload_job() }),
        &[("CLIPKIT_FAKE_SPEECH", "1"), ("CLIPKIT_FFMPEG", &path), ("OPENROUTER_API_KEY", "canary-ai"), ("CLIPKIT_DEEPGRAM_API_KEY", "canary-speech")],
    );
    let seen = std::fs::read_to_string(&seen).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert!(!seen.is_empty(), "ffmpeg was not run: {answer}");
    assert!(!seen.contains("canary-ai") && !seen.contains("canary-speech"), "ffmpeg was given the keys");
}

/// ffprobe's message names the file, and the file's name is the uploader's. A broken file called `connection.mp4` is taken
/// for a store that cannot be reached: the API keeps it, the user is told to try again, and the engine watch counts it.
#[test]
fn a_broken_upload_is_not_read_as_an_outage_because_of_its_name() {
    let root = folder("named");
    let key = "u/u1/uploads/a1/connection.mp4";
    put(&root, key, "not a video");
    let answer = step(&root, "probe", json!({ "source": { "type": "upload", "key": key } }), &[]);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(answer["error"]["code"], "bad_file", "{answer}");
}

/// SECURITY-REVIEW-errors.md, E1. The header of this file says all a real one says; only its codec is one nothing decodes.
/// It is refused as a bad file before anything is paid for, not as a fault of ours in `render`. Needs ffmpeg and ffprobe.
#[test]
fn a_video_in_a_codec_nothing_decodes_is_a_bad_file_to_probe_and_fetch() {
    let root = folder("codec");
    let good = root.join("good.mp4");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=s=64x64:r=10:d=3", "-f", "lavfi", "-i", "sine=f=300:d=3", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(&good)
        .status()
        .expect("ffmpeg is needed for this test");
    assert!(made.success());
    let mut bytes = std::fs::read(&good).unwrap();
    let described = bytes.windows(4).position(|found| found == b"stsd").expect("the sample description");
    let tag = described + bytes[described..].windows(4).position(|found| found == b"avc1").expect("the codec's tag");
    put(&root, "u/u1/uploads/a1/good.mp4", &bytes);
    bytes[tag..tag + 4].copy_from_slice(b"zzzz");
    put(&root, "u/u1/uploads/a1/talk.mp4", bytes);
    let ask = |name: &str, file: &str| {
        let key = format!("u/u1/uploads/a1/{file}");
        let mut job = upload_job();
        job["source"]["key"] = json!(key);
        let input = if name == "probe" { json!({ "source": { "type": "upload", "key": key } }) } else { json!({ "job": job }) };
        step(&root, name, input, &[])
    };
    let answers = [ask("probe", "talk.mp4"), ask("fetch", "talk.mp4"), ask("probe", "good.mp4"), ask("fetch", "good.mp4")];
    let _ = std::fs::remove_dir_all(&root);
    for answer in &answers[..2] {
        assert_eq!(answer["error"]["code"], "bad_file", "{answer}");
    }
    for answer in &answers[2..] {
        assert!(answer.get("error").is_none(), "{answer}");
    }
}

/// SECURITY-REVIEW-errors.md, E2. A download that breaks off says what had come through the proxy.
#[test]
fn a_fetch_that_fails_says_what_it_took_through_the_proxy() {
    let root = folder("proxy");
    let ytdlp = root.join("yt-dlp");
    let said = format!(r#"{{"id":"{ID}","title":"A talk","duration":60,"extractor_key":"Youtube"}}"#);
    // Asked to download, it brings 2 MB and then fails.
    script(
        &ytdlp,
        &format!(
            "while [ $# -gt 0 ]; do if [ \"$1\" = -o ]; then head -c 2000000 /dev/zero > \"$(dirname \"$2\")/audio.m4a.part\"; echo 'ERROR: This video is private' >&2; exit 1; fi; shift; done\necho '{said}'"
        ),
    );
    let path = ytdlp.display().to_string();
    let answer = step(&root, "fetch", json!({ "job": link_job() }), &[("CLIPKIT_YTDLP", &path), ("CLIPKIT_YTDLP_PROXY", "http://127.0.0.1:9")]);
    let _ = std::fs::remove_dir_all(&root);
    assert!(answer["error"]["code"].is_string(), "{answer}");
    let taken: f64 = answer["usage"].as_array().into_iter().flatten().filter(|line| line["kind"] == "proxy").filter_map(|line| line["units"].as_f64()).sum();
    assert!(taken >= 0.0035, "{answer}");
}
