//! "Edit my video" of several files (take 1, take 2...): `fetch` joins them into one recording with the first one's shape, and
//! the steps after it go on as they do for one file. The takes are made by ffmpeg: each is black and silent but for one
//! moment where the picture turns white and a tone sounds, so that where each lands, and that the two still agree, can be
//! read off the result.

#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn run(root: &Path, name: &str, input: &Value) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clipkit-step"));
    command.arg(name).env_clear().env("PATH", std::env::var("PATH").unwrap_or_default()).env("HOME", root).env("CLIPKIT_STEP_WORK", root.join("work"));
    command.env("CLIPKIT_STEP_STORE", format!("fs:{}", root.join("bucket").display())).env("CLIPKIT_FAKE_PICKER", "1");
    if let Some(captions) = std::env::var_os("CLIPKIT_CAPTIONS") {
        command.env("CLIPKIT_CAPTIONS", captions);
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

/// The step, with no bucket but the addresses `grant` gives it.
fn granted(root: &Path, name: &str, input: &Value) -> Value {
    let mut asked = input.clone();
    asked["for"] = json!(name);
    let mut input = input.clone();
    input["grant"] = run(root, "grant", &asked)["grant"].clone();
    assert!(input["grant"].is_object(), "no grant for {name}");
    run(root, name, &input)
}

fn ffmpeg(args: &[&str]) -> bool {
    Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y"]).args(args).status().is_ok_and(|status| status.success())
}

/// A take of `seconds` that is black and silent but for a white picture and a tone from `at` for 0.2 s. `sound`: the
/// channels and rate of its sound, none for a take without any.
fn take(file: &Path, size: &str, rate: &str, seconds: f64, at: f64, sound: Option<(u32, u32)>, codecs: &[&str]) -> bool {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let flash = format!("color=black:size={size}:rate={rate}:duration={seconds},drawbox=c=white:t=fill:enable='between(t,{:.3},{:.3})'", at - 0.005, at + 0.195);
    let mut args: Vec<String> = ["-f", "lavfi", "-i", &flash].map(String::from).to_vec();
    if let Some((channels, hz)) = sound {
        let layout = if channels == 1 { "mono" } else { "stereo" };
        let tone = format!("sine=frequency=1000:sample_rate={hz}:duration={seconds},volume=0:enable='not(between(t,{at},{:.3}))',aformat=channel_layouts={layout}", at + 0.2);
        args.extend(["-f", "lavfi", "-i", &tone, "-shortest"].map(String::from));
    }
    args.extend(codecs.iter().map(|arg| arg.to_string()));
    args.push(file.display().to_string());
    ffmpeg(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

const H264: [&str; 8] = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"];

/// The seconds at which each bright stretch of the picture starts, and the number of pictures.
fn flashes(file: &Path, fps: f64) -> (Vec<f64>, usize) {
    let out = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:v:0", "-vf", "signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-", "-f", "null", "-"]).output().unwrap();
    let levels: Vec<f64> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| line.strip_prefix("lavfi.signalstats.YAVG=")?.parse().ok()).collect();
    let starts = (0..levels.len()).filter(|&n| levels[n] > 50.0 && (n == 0 || levels[n - 1] <= 50.0)).map(|n| n as f64 / fps).collect();
    (starts, levels.len())
}

/// The seconds at which each tone starts, and how long the sound is.
fn tones(file: &Path) -> (Vec<f64>, f64) {
    let out = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"]).output().unwrap();
    let samples: Vec<i16> = out.stdout.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect();
    let (mut starts, mut quiet_since) = (Vec::new(), 0);
    for (n, sample) in samples.iter().enumerate() {
        if sample.unsigned_abs() > 800 {
            // A tone after at least a tenth of a second of quiet.
            if starts.is_empty() || n - quiet_since > 4800 {
                starts.push(n as f64 / 48000.0);
            }
            quiet_since = n;
        }
    }
    (starts, samples.len() as f64 / 48000.0)
}

fn probe(file: &Path, entries: &str) -> String {
    let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", entries, "-of", "csv=p=0"]).arg(file).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn near(found: &[f64], wanted: &[f64], within: f64) {
    assert!(found.len() == wanted.len() && found.iter().zip(wanted).all(|(found, wanted)| (found - wanted).abs() <= within), "found {found:?}, wanted {wanted:?}");
}

#[test]
fn several_takes_become_one_recording_in_step_and_are_edited_as_one() {
    let root = std::env::temp_dir().join(format!("clipkit-step-takes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    let uploads = root.join("bucket/u/u1/uploads");
    // Without ffmpeg there is nothing to try.
    let sideways = root.join("sideways.mp4");
    if !take(&uploads.join("a1/video.mp4"), "640x360", "25", 3.0, 1.0, Some((1, 44100)), &H264) {
        return;
    }
    // Filmed upright: stored lying down, with a note to turn it. Another rate, another sound.
    assert!(take(&sideways, "640x360", "30", 3.0, 1.5, Some((2, 48000)), &H264));
    std::fs::create_dir_all(uploads.join("a2")).unwrap();
    assert!(ffmpeg(&["-display_rotation", "90", "-i", sideways.to_str().unwrap(), "-c", "copy", uploads.join("a2/video.mov").to_str().unwrap()]));
    // No sound track at all, and filmed in HDR (ten bits, the wide colours).
    // (Newer ffmpegs take these from the pictures themselves, not from the output's options.)
    let hdr = ["-vf", "format=yuv420p10le,setparams=range=tv:color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc", "-c:v", "libx264", "-preset", "ultrafast", "-color_primaries", "bt2020", "-color_trc", "arib-std-b67", "-colorspace", "bt2020nc"];
    assert!(take(&uploads.join("a3/video.mp4"), "320x240", "30000/1001", 2.0, 0.5, None, &hdr));
    assert_eq!(probe(&uploads.join("a3/video.mp4"), "stream=color_transfer,color_primaries"), "arib-std-b67,bt2020");
    // A browser's recording.
    assert!(take(&uploads.join("a4/video.webm"), "480x270", "24", 3.0, 0.5, Some((2, 48000)), &["-c:v", "libvpx", "-b:v", "300k", "-pix_fmt", "yuv420p", "-c:a", "libopus"]));

    let keys = ["u/u1/uploads/a1/video.mp4", "u/u1/uploads/a2/video.mov", "u/u1/uploads/a3/video.mp4", "u/u1/uploads/a4/video.webm"];
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 60,
                      "source": { "type": "upload", "key": "u/u1/uploads/j1/joined.mp4", "name": "Take 1.mov", "takes": keys } });
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    // The first file's shape and rate.
    assert_eq!((&fetched["video"]["width"], &fetched["video"]["height"], &fetched["video"]["fps"]), (&json!(640), &json!(360), &json!(25.0)), "{fetched}");
    assert_eq!(fetched["video"]["title"], "Take 1");

    let joined = uploads.join("j1/joined.mp4");
    assert_eq!(probe(&joined, "stream=width,height,sample_aspect_ratio,r_frame_rate"), "640,360,1:1,25/1");
    assert_eq!(probe(&joined, "stream=pix_fmt,color_primaries"), "yuv420p,bt709");
    let job_folder = root.join("bucket/u/u1/j/j1");
    let video: Value = serde_json::from_slice(&std::fs::read(job_folder.join("video.json")).unwrap()).unwrap();
    let starts: Vec<f64> = video["takes"].as_array().unwrap().iter().map(|start| start.as_f64().unwrap()).collect();
    near(&starts, &[0.0, 3.0, 6.0, 8.0], 0.05);
    // Each take's moment lands where its take starts, and picture and sound agree after every join.
    let (white, pictures) = flashes(&joined, 25.0);
    let (heard, seconds) = tones(&joined);
    near(&white, &[1.0, starts[1] + 1.5, starts[2] + 0.5, starts[3] + 0.5], 0.045);
    near(&heard, &[1.0, starts[1] + 1.5, starts[3] + 0.5], 0.03);
    assert!((seconds - pictures as f64 / 25.0).abs() < 0.05, "sound {seconds}, pictures {pictures}");
    assert!((seconds - 11.0).abs() < 0.15, "{seconds}");

    // Transcribed and cut as one recording: a cut may cross a join.
    let words: Vec<Value> = (0..14).map(|n| json!({ "text": format!("word{n}"), "start": 0.3 + n as f64 * 0.7, "end": 0.8 + n as f64 * 0.7, "confidence": 0.9 })).collect();
    let transcript = json!({ "language": "en", "model": "test", "words": words, "sentences": [{ "text": "word", "start": 0.3, "end": 9.9, "first_word": 0, "word_count": 14 }] });
    std::fs::write(job_folder.join("transcript.json"), transcript.to_string()).unwrap();
    let cleaned = granted(&root, "clean", &json!({ "job": job }));
    assert!(cleaned["error"].is_null(), "{cleaned}");
    let read = |name: &str| serde_json::from_slice::<Value>(&std::fs::read(job_folder.join(name)).unwrap()).unwrap();
    assert_eq!(read("doc.json")["takes"], video["takes"]);
    let rendered = granted(&root, "render", &json!({ "job": job, "clip": 1 }));
    assert!(rendered["error"].is_null() && rendered["key"].is_string(), "{rendered}");
    assert_eq!(read("doc.json")["takes"], video["takes"], "kept through the render");
    assert!(job_folder.join("clips/1.mp4").exists());

    // Several files are only for a whole recording.
    let mut clips = job.clone();
    clips.as_object_mut().unwrap().remove("kind");
    clips.as_object_mut().unwrap().remove("autoEdit");
    assert_eq!(run(&root, "fetch", &json!({ "job": clips }))["error"]["code"], "bad_input");
    // More than was paid for, and more than is edited, are refused before it is all joined.
    let mut short = job.clone();
    short["maxSeconds"] = json!(4);
    assert_eq!(granted(&root, "fetch", &json!({ "job": short }))["error"]["code"], "too_long_for_credits");
    // A file that cannot be used is named by its place.
    std::fs::write(uploads.join("a2/video.mov"), b"not a video").unwrap();
    let refused = granted(&root, "fetch", &json!({ "job": job }));
    assert_eq!(refused["error"]["code"], "bad_file", "{refused}");
    assert!(refused["error"]["message"].as_str().unwrap().starts_with("File 2: "), "{refused}");

    // None with sound: there is nothing to edit from.
    assert!(take(&uploads.join("b1/video.mp4"), "320x240", "25", 1.0, 0.5, None, &H264[..6]));
    let mut mute = job.clone();
    mute["source"]["takes"] = json!(["u/u1/uploads/b1/video.mp4", "u/u1/uploads/a3/video.mp4"]);
    assert_eq!(granted(&root, "fetch", &json!({ "job": mute }))["error"]["code"], "no_speech");

    // A file with no sound is taken by the price check only as one of several.
    let asked = |silent: bool| {
        let mut input = json!({ "source": { "type": "upload", "key": "u/u1/uploads/a3/video.mp4" }, "userId": "u1" });
        if silent {
            input["silentOk"] = json!(true);
        }
        granted(&root, "probe", &input)
    };
    assert_eq!(asked(false)["error"]["code"], "no_speech");
    let looked = asked(true);
    assert_eq!((&looked["sound"], &looked["hdr"]), (&json!(false), &json!(true)), "{looked}");
    assert!((looked["durationSeconds"].as_f64().unwrap() - 2.0).abs() < 0.1, "{looked}");
    std::fs::remove_dir_all(root).unwrap();
}

/// The brightness of the picture (its luma) in a patch round `x`, `seconds` into the file.
fn level(file: &Path, seconds: f64, x: u32) -> f64 {
    let filter = format!("crop=40:40:{}:100,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-", x - 20);
    let out = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-ss", &seconds.to_string(), "-i"]).arg(file).args(["-map", "0:v:0", "-frames:v", "1", "-vf", &filter, "-f", "null", "-"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().find_map(|line| line.strip_prefix("lavfi.signalstats.YAVG=")?.parse().ok()).unwrap()
}

/// A recording of two takes of the same size, which `fetch` joins; `None` without ffmpeg.
fn joined(name: &str, first_rate: &str, second: impl FnOnce(&Path)) -> Option<(std::path::PathBuf, std::path::PathBuf, Value)> {
    let root = std::env::temp_dir().join(format!("clipkit-step-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    let uploads = root.join("bucket/u/u1/uploads");
    if !take(&uploads.join("a1/video.mp4"), "320x240", first_rate, 2.0, 1.0, Some((2, 48000)), &H264) {
        return None;
    }
    std::fs::create_dir_all(uploads.join("a2")).unwrap();
    second(&uploads.join("a2/video.mp4"));
    let job = json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "kind": "edit_full", "autoEdit": { "format": "16:9" }, "maxSeconds": 60,
                      "source": { "type": "upload", "key": "u/u1/uploads/j1/joined.mp4", "takes": ["u/u1/uploads/a1/video.mp4", "u/u1/uploads/a2/video.mp4"] } });
    let fetched = granted(&root, "fetch", &json!({ "job": job }));
    assert!(fetched["error"].is_null(), "{fetched}");
    Some((root.clone(), uploads.join("j1/joined.mp4"), fetched))
}

#[test]
fn a_first_take_of_a_few_frames_a_second_does_not_slow_the_others() {
    let second = |file: &Path| assert!(take(file, "320x240", "30", 2.0, 0.5, Some((2, 48000)), &H264));
    let Some((root, made, fetched)) = joined("slow", "3", second) else { return };
    assert_eq!(fetched["video"]["fps"], json!(24.0), "{fetched}");
    assert_eq!(probe(&made, "stream=r_frame_rate"), "24/1");
    // The second take's moment is still where it was.
    let (white, _) = flashes(&made, 24.0);
    near(&white, &[1.0, 2.5], 0.07);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_hdr_take_of_the_pq_kind_is_shown_as_an_ordinary_screen_shows_it() {
    // Three greys, as PQ codes them in ten bits: 100, 203 (white paper) and 1000 nits.
    let pq = |file: &Path| {
        let bars = "nullsrc=size=320x240:rate=25:duration=2,format=yuv420p10le,geq=lum='if(lt(X,107),509,if(lt(X,214),573,723))':cb=512:cr=512,\
                    setparams=range=tv:color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc";
        assert!(ffmpeg(&["-f", "lavfi", "-i", bars, "-c:v", "libx264", "-preset", "ultrafast", "-qp", "0", "-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc", file.to_str().unwrap()]));
        assert_eq!(probe(file, "stream=color_transfer"), "smpte2084");
    };
    let Some((root, made, _)) = joined("pq", "25", pq) else { return };
    assert_eq!(probe(&made, "stream=pix_fmt,color_space,color_transfer,color_primaries"), "yuv420p,bt709,bt709,bt709");
    // Read as an ordinary curve they would all be dull (100 nits about 125, white paper about 140).
    for (x, wanted) in [(53, 179.0), (160, 216.0), (267, 232.0)] {
        let found = level(&made, 3.0, x);
        assert!((found - wanted).abs() <= 4.0, "at {x}: {found}, wanted {wanted}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
