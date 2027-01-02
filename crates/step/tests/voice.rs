//! What is heard in a delivered video is the recording's own sound: its rate, its two channels and what lies above 8 kHz.
//! `fetch` keeps a 16 kHz mono copy for speech to text, and no export may take its voice from that. Each way a video is
//! made from an upload is run as the cloud runs it: "Edit my video", a clip, and the export of an edit.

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
fn step(root: &Path, name: &str, input: Value) -> Value {
    let mut asked = input.clone();
    asked["for"] = json!(name);
    let mut input = input;
    input["grant"] = run(root, "grant", &asked)["grant"].clone();
    let done = run(root, name, &input);
    assert!(done["error"].is_null(), "{name}: {done}");
    done
}

/// How loud what is left of one channel of `file` is after `filter`, in dB.
fn level(file: &Path, channel: usize, filter: &str) -> f64 {
    let filter = format!("pan=mono|c0=c{channel},{filter},astats=measure_perchannel=none");
    let out = Command::new("ffmpeg").args(["-nostdin", "-hide_banner", "-i"]).arg(file).args(["-map", "0:a:0", "-af", &filter, "-f", "null", "-"]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let line = said.lines().find(|line| line.contains("RMS level dB")).unwrap_or_else(|| panic!("no level of {}: {said}", file.display()));
    line.rsplit(' ').next().unwrap().parse().unwrap_or(-200.0)
}

/// How much of a channel lies above 9 kHz, against all of it, in dB.
fn highs(file: &Path, channel: usize) -> f64 {
    level(file, channel, "highpass=f=9000,highpass=f=9000,highpass=f=9000") - level(file, channel, "anull")
}

/// Holds the delivered `file` to the recording it was made from, `source`.
fn full_band(file: &Path, source: &Path) {
    let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=sample_rate,channels", "-of", "csv=p=0"]).arg(file).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let (rate, channels) = said.trim().split_once(',').unwrap();
    assert!(rate.parse::<u32>().unwrap() >= 44_100 && channels == "2", "{}: {said}", file.display());
    for (channel, own, other) in [(0, 12_000, 15_000), (1, 15_000, 12_000)] {
        let (had, has) = (highs(source, channel), highs(file, channel));
        assert!(has > had - 10.0, "{}: above 9 kHz channel {channel} has {has:.1} dB of all, and the recording {had:.1}", file.display());
        // Each channel still has its own tone, and not the other's.
        let tone = |hz: u32| level(file, channel, &format!("bandpass=f={hz}:width_type=h:w=200,bandpass=f={hz}:width_type=h:w=200"));
        assert!(tone(own) > tone(other) + 10.0, "{}: channel {channel}: {} against {}", file.display(), tone(own), tone(other));
    }
}

#[test]
fn a_delivered_video_keeps_the_recordings_rate_channels_and_highs() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-voice-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    let source = upload.join("video.mp4");
    // Noise in both channels, with a tone of 12 kHz on the left and one of 15 kHz on the right.
    let sound = "anoisesrc=color=pink:amplitude=0.1:seed=5:duration=8:sample_rate=48000[n];[n]asplit[a][b];sine=frequency=12000:sample_rate=48000:duration=8[l];\
                 sine=frequency=15000:sample_rate=48000:duration=8[r];[a][l]amix=normalize=0[x];[b][r]amix=normalize=0[y];[x][y]join=inputs=2:channel_layout=stereo[out]";
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25:duration=8", "-filter_complex", sound, "-map", "0:v", "-map", "[out]"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-shortest"])
        .arg(&source)
        .status();
    // Without ffmpeg there is nothing to try.
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = |id: &str| json!({ "jobId": id, "userId": "u1", "r2Prefix": format!("u/u1/j/{id}/"), "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" }, "maxSeconds": 60 });
    let folder = |id: &str| root.join("bucket/u/u1/j").join(id);

    let mut whole = job("j1");
    whole["kind"] = json!("edit_full");
    whole["autoEdit"] = json!({ "format": "9:16" });
    step(&root, "fetch", json!({ "job": whole }));
    let said = [("Today", 0.5), ("we", 0.9), ("talk", 1.3), ("about", 1.7), ("money.", 2.1), ("It", 4.6), ("matters", 5.0), ("a", 5.4), ("great", 5.8), ("lot.", 6.2)];
    let words: Vec<Value> = said.iter().map(|(text, start)| json!({ "text": text, "start": start, "end": start + 0.3, "confidence": 0.9 })).collect();
    let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": [
        { "text": "Today we talk about money.", "start": 0.5, "end": 2.4, "first_word": 0, "word_count": 5 },
        { "text": "It matters a great lot.", "start": 4.6, "end": 6.5, "first_word": 5, "word_count": 5 },
    ] });
    std::fs::write(folder("j1").join("transcript.json"), transcript.to_string()).unwrap();
    step(&root, "clean", json!({ "job": whole }));
    step(&root, "render", json!({ "job": whole, "clip": 1 }));
    full_band(&folder("j1").join("clips/1.mp4"), &source);

    // A clip, from a clip file as the picking writes one.
    let clips = job("j2");
    step(&root, "fetch", json!({ "job": clips }));
    std::fs::create_dir_all(folder("j2").join("clips")).unwrap();
    let read = |file: std::path::PathBuf| serde_json::from_slice::<Value>(&std::fs::read(file).unwrap()).unwrap();
    let mut clip = read(folder("j1").join("clips/1.json"));
    clip["video"]["key"] = read(folder("j2").join("video.json"))["info"]["key"].clone();
    std::fs::write(folder("j2").join("clips/1.json"), clip.to_string()).unwrap();
    std::fs::write(folder("j2").join("transcript.json"), transcript.to_string()).unwrap();
    step(&root, "render", json!({ "job": clips, "clip": 1 }));
    full_band(&folder("j2").join("clips/1.mp4"), &source);

    // The export of that clip as edited (what the editor's and the AI's changes are rendered by).
    let mut edit = job("j3");
    edit["kind"] = json!("edit");
    edit["edit"] = json!({ "sourcePrefix": "u/u1/j/j2/", "clip": 1, "clipKey": "u/u1/j/j3/edit.json" });
    std::fs::create_dir_all(folder("j3")).unwrap();
    std::fs::copy(folder("j2").join("clips/1.json"), folder("j3").join("edit.json")).unwrap();
    step(&root, "render", json!({ "job": edit, "clip": 1 }));
    full_band(&folder("j3").join("clips/1.mp4"), &source);
    std::fs::remove_dir_all(root).unwrap();
}

/// A long recording's video has its one sound made apart from its pictures (the "sound" piece), and it too is the
/// recording's own, as are the preview's cleaned sounds.
#[test]
fn the_sound_of_a_video_made_in_pieces_is_the_recordings_own() {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-voice-pieces-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    let upload = root.join("bucket/u/u1/uploads/a1");
    std::fs::create_dir_all(&upload).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    let source = upload.join("video.mp4");
    let sound = "anoisesrc=color=pink:amplitude=0.1:seed=5:duration=150:sample_rate=48000[n];[n]asplit[a][b];sine=frequency=12000:sample_rate=48000:duration=150[l];\
                 sine=frequency=15000:sample_rate=48000:duration=150[r];[a][l]amix=normalize=0[x];[b][r]amix=normalize=0[y];[x][y]join=inputs=2:channel_layout=stereo[out]";
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=150", "-filter_complex", sound, "-map", "0:v", "-map", "[out]"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-shortest"])
        .arg(&source)
        .status();
    // Without ffmpeg there is nothing to try.
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" },
                      "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 300 });
    let folder = root.join("bucket/u/u1/j/j1");
    step(&root, "fetch", json!({ "job": job }));
    // A word every half second, to the end.
    let words: Vec<Value> = (0..290).map(|n| json!({ "text": format!("word{n}."), "start": 0.5 + f64::from(n) * 0.5, "end": 0.9 + f64::from(n) * 0.5, "confidence": 0.9 })).collect();
    let sentences: Vec<Value> = words.iter().enumerate().map(|(n, word)| json!({ "text": word["text"], "start": word["start"], "end": word["end"], "first_word": n, "word_count": 1 })).collect();
    std::fs::write(folder.join("transcript.json"), json!({ "language": "en", "model": "test", "words": words, "sentences": sentences }).to_string()).unwrap();
    step(&root, "clean", json!({ "job": job }));
    assert_eq!(run(&root, "weigh", &json!({ "job": job }))["pieces"], 2);
    for kind in ["sound", "preview"] {
        step(&root, "render", json!({ "job": job, "clip": 1, "piece": { "kind": kind } }));
    }
    full_band(&folder.join("pieces/sound.m4a"), &source);
    for name in ["light", "strong"] {
        let file = folder.join(format!("preview/1.voice-{name}.m4a"));
        let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=sample_rate", "-of", "csv=p=0"]).arg(&file).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).trim().parse::<u32>().unwrap() >= 44_100, "{name}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
