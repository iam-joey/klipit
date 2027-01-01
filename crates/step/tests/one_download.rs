// From the review of p1-voicefix (SECURITY-REVIEW-voicefix.md, M1). The fault is on main as well, so the test is ignored until
// it is fixed: `cargo test -p clipkit-step --test one_download -- --ignored`.
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use serde_json::{json, Value};

fn run(root: &Path, name: &str, input: &Value, ytdlp: &Path) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work"));
    command.env("CLIPKIT_STEP_STORE", format!("fs:{}", root.join("bucket").display())).env("CLIPKIT_FAKE_PICKER", "1").env("CLIPKIT_YTDLP", ytdlp);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{name}: {}", String::from_utf8_lossy(&out.stderr)))
}
fn step(root: &Path, name: &str, input: Value, ytdlp: &Path) {
    let mut asked = input.clone();
    asked["for"] = json!(name);
    let mut input = input;
    input["grant"] = run(root, "grant", &asked, ytdlp)["grant"].clone();
    let done = run(root, name, &input, ytdlp);
    assert!(done["error"].is_null(), "{name}: {done}");
}

#[test]
#[ignore = "fails on main too: one YouTube render asks for its part of the video twice"]
fn a_youtube_render_asks_for_its_part_of_the_video_once() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("clipkit-step-one-download-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    let source = root.join("video.mp4");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=25:duration=90", "-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.3:sample_rate=48000:duration=90", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k"]).arg(&source).status().unwrap().success());
    // A stand-in for yt-dlp that does what yt-dlp does with ffmpeg: parts are stream copies cut at the times asked for.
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

    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "youtube", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ" }, "maxSeconds": 600 });
    let words: Vec<Value> = (0..70).map(|n| json!({ "text": if n % 5 == 4 { "now." } else { "word" }, "start": 0.5 + f64::from(n) * 0.5, "end": 0.8 + f64::from(n) * 0.5, "confidence": 0.9 })).collect();
    let sentences: Vec<Value> = (0..14).map(|s| json!({ "text": "word word word word now.", "start": 0.5 + f64::from(s) * 2.5, "end": 2.8 + f64::from(s) * 2.5, "first_word": s * 5, "word_count": 5 })).collect();
    let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": sentences });
    step(&root, "fetch", json!({ "job": job }), &ytdlp);
    std::fs::write(root.join("bucket/u/u1/j/j1/transcript.json"), transcript.to_string()).unwrap();
    step(&root, "pick", json!({ "job": job }), &ytdlp);
    // A clip in the middle of the video, so that the 10 s on each side do not reach either of its ends.
    let file = root.join("bucket/u/u1/j/j1/clips/1.json");
    let mut clip: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    clip["kept"] = json!([{ "start": 34.2, "end": 47.1 }]);
    clip["parts"] = json!([{ "layout": "auto", "start": 34.2 }]);
    for none in ["cuts", "words", "zooms"] {
        clip[none] = json!([]);
    }
    std::fs::write(&file, clip.to_string()).unwrap();
    step(&root, "render", json!({ "job": job, "clip": 1 }), &ytdlp);
    let asked = std::fs::read_to_string(root.join("asked")).unwrap();
    let parts: Vec<&str> = asked.lines().filter_map(|line| line.split("--download-sections ").nth(1)).map(|rest| rest.split(' ').next().unwrap_or_default()).collect();
    assert_eq!(parts.len(), 1, "the render downloaded its part of the video more than once: {parts:?}");
}
