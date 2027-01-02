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
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-sandbox-{name}-{}", std::process::id())));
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
fn a_probe_reads_what_is_said_of_a_video_and_downloads_nothing() {
    let root = folder("probe");
    let (asked, seen, ytdlp) = (root.join("asked"), root.join("seen"), root.join("yt-dlp"));
    let said = r#"{"id":"dQw4w9WgXcQ","title":"A talk","duration":3725,"width":1920,"height":1080,"extractor_key":"Youtube"}"#;
    script(&ytdlp, &format!("echo \"$*\" >> '{}'\nenv > '{}'\necho '{said}'", asked.display(), seen.display()));
    let ytdlp_path = ytdlp.display().to_string();
    let mut vars: Vec<(&str, &str)> = SECRETS.iter().map(|name| (*name, "do-not-show-me")).collect();
    // ffmpeg is only named to yt-dlp, never run.
    vars.extend([("CLIPKIT_YTDLP", ytdlp_path.as_str()), ("CLIPKIT_FFMPEG", ytdlp_path.as_str()), ("CLIPKIT_MODE", "cloud")]);
    let link = json!({ "source": { "type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ?si=--exec" } });
    let answer = step("probe", &link, &vars);
    assert_eq!((&answer["durationSeconds"], &answer["title"], &answer["width"]), (&json!(3725.0), &json!("A talk"), &json!(1920)), "{answer}");
    let asked = std::fs::read_to_string(&asked).unwrap();
    assert!(asked.trim().ends_with("--dump-single-json -- https://www.youtube.com/watch?v=dQw4w9WgXcQ"), "{asked}");
    assert!(!asked.contains("cookies") && !asked.contains("si="), "{asked}");
    assert!(!std::fs::read_to_string(&seen).unwrap().contains("do-not-show-me"));

    // Why it cannot be had, in the engine's codes.
    for (body, code) in [
        (r#"echo '{"id":"x","is_live":true,"extractor_key":"Youtube"}'"#, "live_stream"),
        (r#"echo '{"id":"x","duration":0,"extractor_key":"Youtube"}'"#, "live_stream"),
        ("echo \"ERROR: [youtube] x: Sign in to confirm you're not a bot\" >&2\nexit 1", "blocked"),
        ("echo 'ERROR: [youtube] x: Private video' >&2\nexit 1", "private"),
    ] {
        script(&ytdlp, body);
        assert_eq!(step("probe", &link, &vars)["error"]["code"], code, "{body}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_probe_of_an_upload_reads_only_that_upload() {
    let root = folder("probe-upload");
    let store = format!("fs:{}", root.display());
    let source = json!({ "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" });
    let made = step("grant", &json!({ "source": source, "for": "probe" }), &[("CLIPKIT_STEP_STORE", &store)]);
    let grant = made["grant"].as_object().unwrap();
    assert_eq!(grant.keys().collect::<Vec<_>>(), ["u/u1/uploads/a1/talk.mp4"]);
    assert!(grant["u/u1/uploads/a1/talk.mp4"].get("put").is_none());

    let ffprobe = root.join("ffprobe");
    let said = r#"{"streams":[{"codec_type":"video","width":1280,"height":720},{"codec_type":"audio"}],"format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"600.5","nb_streams":2}}"#;
    script(&ffprobe, &format!("echo '{said}'"));
    let ffprobe_path = ffprobe.display().to_string();
    // One frame comes out, as of a file that can be decoded.
    let ffmpeg = root.join("ffmpeg");
    script(&ffmpeg, "echo '0, 0, 0, 1, 6, 0x0'");
    let ffmpeg_path = ffmpeg.display().to_string();
    let vars = [("CLIPKIT_FFPROBE", ffprobe_path.as_str()), ("CLIPKIT_FFMPEG", ffmpeg_path.as_str())];
    let input = json!({ "source": source, "grant": grant });
    assert_eq!(step("probe", &input, &vars)["error"]["code"], "not_found");
    std::fs::create_dir_all(root.join("u/u1/uploads/a1")).unwrap();
    std::fs::write(root.join("u/u1/uploads/a1/talk.mp4"), "x").unwrap();
    let answer = step("probe", &input, &vars);
    assert_eq!((&answer["durationSeconds"], &answer["title"], &answer["height"]), (&json!(600.5), &json!("talk"), &json!(720)), "{answer}");
    assert!(step("probe", &json!({ "source": source, "grant": {} }), &vars)["error"]["message"].as_str().unwrap().contains("not given access"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_input_with_anything_unknown_is_refused() {
    let mut job = job();
    job["extra"] = json!("--exec=id");
    assert_eq!(step("fetch", &json!({ "job": job, "grant": {} }), &[])["error"]["code"], "bad_input");
}

fn put(root: &Path, key: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn ffmpeg(args: &[&str]) {
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).status().expect("ffmpeg is needed for this test").success());
}

fn seconds_of(file: &Path) -> f64 {
    let out = Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"]).arg(file).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0.0)
}

/// Ten minutes of sound in a Matroska file whose header says one second (the 8 bytes of its `Duration` element).
fn lying_file(root: &Path) -> Vec<u8> {
    let long = root.join("long.mkv");
    let path = long.display().to_string();
    ffmpeg(&["-f", "lavfi", "-i", "color=s=64x64:r=1:d=600", "-f", "lavfi", "-i", "sine=f=300:sample_rate=16000:d=600", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", &path]);
    let mut bytes = std::fs::read(&long).unwrap();
    let at = bytes.windows(3).position(|found| found == [0x44, 0x89, 0x88]).expect("the duration element") + 3;
    bytes[at..at + 8].copy_from_slice(&1000f64.to_be_bytes());
    bytes
}

#[test]
fn a_header_that_says_one_second_is_priced_and_refused_by_what_is_really_there() {
    let root = folder("forged");
    let bucket = root.join("bucket");
    let store = format!("fs:{}", bucket.display());
    let key = "u/u1/uploads/a1/talk.mp4";
    put(&bucket, key, lying_file(&root));
    let source = json!({ "type": "upload", "key": key });
    let grant = step("grant", &json!({ "source": source, "for": "probe" }), &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    let answer = step("probe", &json!({ "source": source, "userId": "u1", "grant": grant }), &[]);
    let priced = answer["durationSeconds"].as_f64().unwrap();
    assert!((599.0..=602.0).contains(&priced), "{answer}");
    let other = step("probe", &json!({ "source": source, "userId": "u2", "grant": grant }), &[]);
    assert_eq!(other["error"]["code"], "bad_input", "not that person's upload: {other}");

    // Whatever `probe` said, `fetch` holds the job to what it paid for.
    let mut job = job();
    job["maxSeconds"] = json!(60);
    let grant = step("grant", &json!({ "job": job, "for": "fetch" }), &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    let answer = step("fetch", &json!({ "job": job, "grant": grant }), &[]);
    assert_eq!(answer["error"]["code"], "too_long_for_credits", "{answer}");
    assert!(!bucket.join("u/u1/j/j1/audio").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_is_transcribed_is_cut_at_what_the_job_paid_for() {
    let root = folder("trim");
    let bucket = root.join("bucket");
    let store = format!("fs:{}", bucket.display());
    let mut job = job();
    job["maxSeconds"] = json!(20);
    // As a `fetch` that had been taken over might leave them: an hour paid for as 20 seconds.
    let video = json!({ "audio": "audio.m4a", "info": { "key": "upload-j1", "kind": "file", "origin": "upload", "title": "talk",
        "channel": null, "duration": 20.0, "width": 64, "height": 64, "fps": 1.0, "chapters": [], "has_captions": false, "language": null } });
    put(&bucket, "u/u1/j/j1/video.json", video.to_string());
    let sound = bucket.join("u/u1/j/j1/audio");
    ffmpeg(&["-f", "lavfi", "-i", "sine=d=120", "-c:a", "aac", "-f", "mp4", &sound.display().to_string()]);
    // The sound the engine is handed, as the fake speech sees its folder, is measured where the step leaves its work.
    let (seen, probe) = (root.join("seen"), root.join("ffmpeg"));
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v ffmpeg"]).output().unwrap().stdout).unwrap();
    script(&probe, &format!("'{}' \"$@\" || exit 1\nfor last; do :; done\ncase \"$last\" in *speech.wav) cp \"$last\" '{}';; esac", real.trim(), seen.display()));
    let probe_path = probe.display().to_string();
    let grant = step("grant", &json!({ "job": job, "for": "transcript" }), &[("CLIPKIT_STEP_STORE", &store)])["grant"].clone();
    step("transcript", &json!({ "job": job, "grant": grant }), &[("CLIPKIT_FAKE_SPEECH", "1"), ("CLIPKIT_FFMPEG", &probe_path)]);
    let heard = seconds_of(&seen);
    assert!((19.0..=25.0).contains(&heard), "{heard} s of sound for a job that paid for 20");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_shared_cache_is_written_once_and_taken_only_as_it_was_written() {
    let root = folder("shared");
    let store = format!("fs:{}", root.display());
    let link = |id: &str, more: Value| {
        let mut job = json!({ "jobId": id, "userId": "u1", "r2Prefix": format!("u/u1/j/{id}/"), "source": { "type": "youtube", "url": "https://youtu.be/dQw4w9WgXcQ" } });
        job.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        job
    };
    let cache = |job: Value, mode: &str| step("cache", &json!({ "job": job, "mode": mode }), &[("CLIPKIT_STEP_STORE", &store)]);
    assert_eq!(cache(link("j1", json!({})), "take")["hit"], false);
    let video = json!({ "audio": "audio.m4a", "info": { "key": "youtube-dQw4w9WgXcQ", "kind": "link", "origin": "x", "title": "A talk",
        "channel": "C", "duration": 600.0, "width": 1920, "height": 1080, "fps": 30.0, "chapters": [], "has_captions": false, "language": "en" } });
    put(&root, "u/u1/j/j1/video.json", video.to_string());
    put(&root, "u/u1/j/j1/audio", "the sound");
    put(&root, "u/u1/j/j1/transcript.json", json!({ "language": "en", "model": "fake", "words": [], "sentences": [], "extra": "private" }).to_string());
    let kept = cache(link("j1", json!({})), "keep");
    assert_eq!(kept["kept"], true, "{kept}");

    let taken = cache(link("j2", json!({})), "take");
    assert_eq!((&taken["hit"], &taken["transcriptCached"], &taken["video"]["duration"]), (&json!(true), &json!(true), &json!(600.0)), "{taken}");
    assert_eq!(std::fs::read_to_string(root.join("u/u1/j/j2/audio")).unwrap(), "the sound");
    assert!(!std::fs::read_to_string(root.join("u/u1/j/j2/transcript.json")).unwrap().contains("private"));
    assert!(std::fs::read_to_string(root.join("u/u1/j/j2/video.json")).unwrap().contains("watch?v=dQw4w9WgXcQ"));
    // A language someone chose gets words of its own, and a video longer than was paid for is refused.
    assert_eq!(cache(link("j3", json!({ "options": { "language": "hi" } })), "take")["transcriptCached"], false);
    assert_eq!(cache(link("j4", json!({ "maxSeconds": 60 })), "take")["error"]["code"], "too_long_for_credits");

    // What is there is not written over, and a file that is not the one its record names is not handed on.
    let record = std::fs::read_to_string(root.join("cache/yt/dQw4w9WgXcQ/video.json")).unwrap();
    put(&root, "u/u1/j/j5/video.json", video.to_string());
    put(&root, "u/u1/j/j5/audio", "other sound");
    cache(link("j5", json!({})), "keep");
    assert_eq!(std::fs::read_to_string(root.join("cache/yt/dQw4w9WgXcQ/video.json")).unwrap(), record);
    let sha = serde_json::from_str::<Value>(&record).unwrap()["audio"].as_str().unwrap().to_string();
    put(&root, &format!("cache/yt/dQw4w9WgXcQ/blob/{sha}"), "poison");
    let taken = cache(link("j6", json!({})), "take");
    assert!(taken["error"]["message"].is_string(), "{taken}");
    assert!(!root.join("u/u1/j/j6/audio").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_a_killed_step_used_is_told_once() {
    let root = folder("spent");
    let store = format!("fs:{}", root.display());
    let call = json!({ "step": "window 1 of 1", "at": 1, "seconds": 1.0, "answered": true, "model": "Sonnet",
        "usage": { "input_tokens": 1000, "output_tokens": 100, "cost_usd": 0.25 } });
    // As the step saved it while it ran, before it was killed.
    put(&root, "u/u1/j/j1/pick-usage.json", json!({ "calls": [call] }).to_string());
    let spent = || step("spent", &json!({ "job": job() }), &[("CLIPKIT_STEP_STORE", &store)]);
    let first = spent();
    assert_eq!((&first["usage"][0]["kind"], &first["usage"][0]["costUsd"], &first["usage"][0]["units"]), (&json!("ai"), &json!(0.25), &json!(1100.0)), "{first}");
    assert_eq!(spent()["usage"], json!([]));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_a_job_stores_is_held_to_what_it_can_need() {
    let root = folder("sweep");
    let audio = root.join("u/u1/j/j1/audio");
    put(&root, "u/u1/j/j1/audio", "");
    put(&root, "u/u1/j/j1/clips/1.mp4", "clip");
    put(&root, "u/u1/uploads/a1/talk.mp4", "theirs");
    // Longer than ten minutes of sound can be, without writing the bytes.
    std::fs::File::options().write(true).open(&audio).unwrap().set_len(900 << 20).unwrap();
    let store = format!("fs:{}", root.display());
    let mut job = job();
    job["maxSeconds"] = json!(600);
    let found = step("sweep", &json!({ "job": job }), &[("CLIPKIT_STEP_STORE", &store)]);
    assert_eq!((found["removed"].as_u64(), found["bytes"].as_u64()), (Some(1), Some((900 << 20) + 4)), "{found}");
    assert!(!audio.exists() && root.join("u/u1/j/j1/clips/1.mp4").exists() && root.join("u/u1/uploads/a1/talk.mp4").exists());
    std::fs::remove_dir_all(root).unwrap();
}
