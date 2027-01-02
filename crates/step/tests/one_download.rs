// From the review of p1-voicefix (SECURITY-REVIEW-voicefix.md): a link's part of the video is paid for by the byte, so it
// is downloaded once for a job and every byte that came is counted (M1); and what is heard is what is seen (L1).
#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

/// About what the step counts for reading the video's page, in GB.
const PAGE_GB: f64 = 0.0015;
/// A proxy that is configured and never reached: the stand-in downloader opens no connection.
const PROXY: (&str, &str) = ("CLIPKIT_YTDLP_PROXY", "http://127.0.0.1:9");

fn run(root: &Path, name: &str, input: &Value, env: &[(&str, &str)]) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work"));
    command.env("CLIPKIT_STEP_STORE", format!("fs:{}", root.join("bucket").display())).env("CLIPKIT_FAKE_PICKER", "1").env("CLIPKIT_YTDLP", root.join("yt-dlp"));
    // A build that does not look for the captions program beside the code is told where it is.
    if let Some(captions) = std::env::var_os("CLIPKIT_CAPTIONS") {
        command.env("CLIPKIT_CAPTIONS", captions);
    }
    command.envs(env.iter().copied());
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{name}: {}", String::from_utf8_lossy(&out.stderr)))
}

/// The step, with the addresses `grant` gives it, and done without a fault.
fn step(root: &Path, name: &str, input: Value, env: &[(&str, &str)]) -> Value {
    let mut asked = input.clone();
    asked["for"] = json!(name);
    let mut input = input;
    input["grant"] = run(root, "grant", &asked, env)["grant"].clone();
    let done = run(root, name, &input, env);
    assert!(done["error"].is_null(), "{name}: {done}");
    done
}

/// A folder with `video` (what the lavfi inputs `picture` and `sound` make, 90 seconds) and a stand-in for yt-dlp that does
/// what yt-dlp does with ffmpeg: parts are stream copies cut at the times asked for. None without ffmpeg.
fn set_up(name: &str, picture: &str, sound: &str) -> Option<(PathBuf, PathBuf)> {
    let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("bucket/u/u1/uploads/a1")).unwrap();
    let source = root.join("bucket/u/u1/uploads/a1/video.mp4");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", sound, "-t", "90"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k"])
        .arg(&source)
        .status();
    if !made.is_ok_and(|status| status.success()) {
        return None;
    }
    let ytdlp = root.join("yt-dlp");
    std::fs::write(&ytdlp, format!(r#"#!/usr/bin/env python3
import sys, subprocess
a = sys.argv[1:]
src = "{src}"
open("{log}", "a").write(" ".join(a) + "\n")
if "--dump-single-json" in a:
    print('{{"id": "dQw4w9WgXcQ", "title": "x", "duration": 90, "width": 640, "height": 360, "fps": 25, "extractor_key": "Youtube", "extractor": "youtube", "language": "en"}}')
    sys.exit(0)
out = a[a.index("-o") + 1]
if "--download-sections" in a:
    start, end = a[a.index("--download-sections") + 1][1:].split("-")
    t = str(float(end) - float(start))
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", start, "-t", t, "-i", src, "-ss", start, "-t", t, "-i", src, "-map", "0:v:0", "-map", "1:a:0", "-c", "copy", out.replace("%(ext)s", "mp4")], check=True)
else:
    f = out.replace("%(ext)s", "m4a")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", src, "-vn", "-c:a", "aac", "-b:a", "64k", f], check=True)
    mark = a[a.index("--print") + 1].split(":", 1)[1]
    print(mark.replace("%(filepath)s", f))
"#, src = source.display(), log = root.join("asked").display())).unwrap();
    std::fs::set_permissions(&ytdlp, std::fs::Permissions::from_mode(0o755)).unwrap();
    Some((root, source))
}

fn link_job() -> Value {
    json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "youtube", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ" }, "maxSeconds": 600 })
}

/// Fetches and picks, and leaves clip 1 as 34.2 to 47.1 seconds: in the middle of the video, so that the 10 s on each side
/// of it reach neither of its ends. Returns what the fetch answered.
fn pick_a_clip(root: &Path, job: &Value, env: &[(&str, &str)]) -> Value {
    let words: Vec<Value> = (0..70).map(|n| json!({ "text": if n % 5 == 4 { "now." } else { "word" }, "start": 0.5 + f64::from(n) * 0.5, "end": 0.8 + f64::from(n) * 0.5, "confidence": 0.9 })).collect();
    let sentences: Vec<Value> = (0..14).map(|s| json!({ "text": "word word word word now.", "start": 0.5 + f64::from(s) * 2.5, "end": 2.8 + f64::from(s) * 2.5, "first_word": s * 5, "word_count": 5 })).collect();
    let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": sentences });
    let fetched = step(root, "fetch", json!({ "job": job }), env);
    std::fs::write(root.join("bucket/u/u1/j/j1/transcript.json"), transcript.to_string()).unwrap();
    step(root, "pick", json!({ "job": job }), env);
    let file = root.join("bucket/u/u1/j/j1/clips/1.json");
    let mut clip: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    clip["kept"] = json!([{ "start": 34.2, "end": 47.1 }]);
    clip["parts"] = json!([{ "layout": "auto", "start": 34.2 }]);
    for none in ["cuts", "words", "zooms"] {
        clip[none] = json!([]);
    }
    clip["sounds"] = json!({ "on": false, "volume": 1.0, "auto": false, "cues": [] });
    // A style, which the export of an edit asks for.
    clip["recipe"] = json!({ "name": "edit", "title": { "mode": "off" } });
    std::fs::write(&file, clip.to_string()).unwrap();
    fetched
}

/// The parts of the video the stand-in was asked for.
fn parts_asked(root: &Path) -> Vec<String> {
    let asked = std::fs::read_to_string(root.join("asked")).unwrap();
    asked.lines().filter_map(|line| line.split("--download-sections ").nth(1)).map(|rest| rest.split(' ').next().unwrap_or_default().to_string()).collect()
}

/// What a step says went through the proxy, in GB.
fn proxied(answer: &Value) -> f64 {
    answer["usage"].as_array().into_iter().flatten().filter(|line| line["kind"] == "proxy").filter_map(|line| line["units"].as_f64()).sum()
}

const PICTURE: &str = "testsrc=size=640x360:rate=25:duration=90";
const SOUND: &str = "anoisesrc=color=pink:amplitude=0.3:sample_rate=48000:duration=90";

#[test]
fn a_youtube_render_asks_for_its_part_of_the_video_once() {
    let Some((root, _)) = set_up("one-download", PICTURE, SOUND) else { return };
    let job = link_job();
    pick_a_clip(&root, &job, &[]);
    step(&root, "render", json!({ "job": job, "clip": 1 }), &[]);
    let parts = parts_asked(&root);
    assert_eq!(parts.len(), 1, "the render downloaded its part of the video more than once: {parts:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_part_is_kept_for_the_job_and_every_byte_that_came_is_counted_once() {
    let Some((root, _)) = set_up("kept-part", PICTURE, SOUND) else { return };
    let (job, env) = (link_job(), [PROXY]);
    let folder = root.join("bucket/u/u1/j");
    let fetched = pick_a_clip(&root, &job, &env);
    // The page, and the sound.
    assert!(proxied(&fetched) > PAGE_GB, "{fetched}");
    // The clip file as the picker left it, which a try after a fault reads again (a render writes over it last of all).
    let picked = std::fs::read(folder.join("j1/clips/1.json")).unwrap();
    let put_back = || std::fs::write(folder.join("j1/clips/1.json"), &picked).unwrap();

    let first = step(&root, "render", json!({ "job": job, "clip": 1 }), &env);
    let kept = std::fs::metadata(folder.join("j1/parts/1.mp4")).unwrap().len() as f64 / 1e9;
    assert!((proxied(&first) - (PAGE_GB + kept)).abs() < 1e-6, "{} against {kept}", proxied(&first));

    // Run again (a try after a fault, on another machine): nothing is downloaded and nothing is counted.
    put_back();
    let again = step(&root, "render", json!({ "job": job, "clip": 1 }), &env);
    assert_eq!((parts_asked(&root).len(), proxied(&again)), (1, 0.0), "{again}");

    // So for the export of an edit of the clip, which is a job of its own.
    let mut edit = job.clone();
    edit["jobId"] = json!("j2");
    edit["r2Prefix"] = json!("u/u1/j/j2/");
    edit["kind"] = json!("edit");
    edit["edit"] = json!({ "sourcePrefix": "u/u1/j/j1/", "clip": 1, "clipKey": "u/u1/j/j2/edit.json" });
    std::fs::create_dir_all(folder.join("j2")).unwrap();
    std::fs::write(folder.join("j2/edit.json"), &picked).unwrap();
    put_back();
    let edited = step(&root, "render", json!({ "job": edit, "clip": 1 }), &env);
    assert_eq!((parts_asked(&root).len(), proxied(&edited)), (1, 0.0), "{edited}");

    // A part that is not the one recorded is downloaded again.
    std::fs::write(folder.join("j1/parts/1.mp4"), b"cut off").unwrap();
    put_back();
    let renewed = step(&root, "render", json!({ "job": job, "clip": 1 }), &env);
    assert!(parts_asked(&root).len() == 2 && proxied(&renewed) > PAGE_GB, "{renewed}");
    let _ = std::fs::remove_dir_all(root);
}

/// When each flash begins in `file`, and when each beep does.
fn flashes_and_beeps(file: &Path) -> (Vec<f64>, Vec<f64>) {
    let decode = |args: &[&str]| Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(file).args(args).arg("-").output().unwrap().stdout;
    // The middle of the picture, which every framing of a white frame keeps white.
    let grey = decode(&["-vf", "crop=iw/2:ih/4,scale=1:1,format=gray", "-r", "100", "-f", "rawvideo"]);
    let flashes = grey.iter().enumerate().filter(|&(at, &light)| light > 170 && (at == 0 || grey[at - 1] <= 170)).map(|(at, _)| at as f64 / 100.0).collect();
    let sound = decode(&["-ac", "1", "-ar", "8000", "-f", "f32le"]);
    let mut beeps: Vec<f64> = Vec::new();
    let mut last = -1.0;
    for (at, bytes) in sound.chunks_exact(4).enumerate() {
        if f32::from_le_bytes(bytes.try_into().unwrap()).abs() > 0.15 {
            let now = at as f64 / 8000.0;
            if now - last > 0.3 {
                beeps.push(now);
            }
            last = now;
        }
    }
    (flashes, beeps)
}

/// SECURITY-REVIEW-voicefix.md, L1. The clips start far into the video, where a part does not begin at the video's start.
#[test]
fn what_is_heard_is_what_is_seen_in_a_delivered_clip() {
    let at = [36.0, 37.3, 40.1, 44.8];
    let when: Vec<String> = at.iter().map(|at| format!("between(t,{at},{})", at + 0.2)).collect();
    let when = when.join("+");
    let picture = format!("color=c=black:size=640x360:rate=25:duration=90,drawbox=color=white:t=fill:enable='{when}'");
    let sound = format!("aevalsrc='0.6*sin(2*PI*1000*t)*({when})+0.008*(random(0)-0.5)':s=48000:d=90");
    let upload = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" }, "maxSeconds": 600 });
    for (name, job) in [("sync-upload", upload), ("sync-link", link_job())] {
        let Some((root, _)) = set_up(name, &picture, &sound) else { return };
        pick_a_clip(&root, &job, &[]);
        step(&root, "render", json!({ "job": job, "clip": 1 }), &[]);
        let (flashes, beeps) = flashes_and_beeps(&root.join("bucket/u/u1/j/j1/clips/1.mp4"));
        assert_eq!((flashes.len(), beeps.len()), (at.len(), at.len()), "{name}: flashes {flashes:?}, beeps {beeps:?}");
        for ((flash, beep), at) in flashes.iter().zip(&beeps).zip(at) {
            assert!((flash - beep).abs() < 0.07, "{name}: the flash at {flash:.3} s is heard at {beep:.3} s");
            assert!((beep - (at - 34.2)).abs() < 0.15, "{name}: {beep:.3} s, and {:.3} s was expected", at - 34.2);
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
