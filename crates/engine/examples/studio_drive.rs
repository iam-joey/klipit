//! Applies Style Studio choices to clips of a scratch home through the path the app uses (the restyle job of the runner: `adjust::restyle`, then
//! the layouts, captions and preview of each clip), and copies each preview video out. Nothing is sent anywhere and no model is asked.
//!
//!     CLIPKIT_HOME=<scratch home> cargo run --example studio_drive -- <video key> <cases.json> <out folder>
//!
//! With `STUDIO_LOOKS=<folder>` set, what the studio screen is given for each clip afterwards (`studio::look_for_video`) is written there as `<case>.json`.
//!
//! `cases.json` is a list of `{"name", "clip", "style": <ready-made style id, optional>, "choice": <fields of a StyleChoice over it, optional>}`.
//! The scratch home needs the video's folder (`videos/<key>`, with its `video.json`); the video is put in the library from it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clipkit_engine::adjust::Restyle;
use clipkit_engine::library::{JobState, Library};
use clipkit_engine::runner::{Request, Runner};
use clipkit_engine::studio::StyleChoice;
use clipkit_engine::results;
use serde_json::Value;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (key, cases, out) = match (args.next(), args.next(), args.next()) {
        (Some(key), Some(cases), Some(out)) => (key, PathBuf::from(cases), PathBuf::from(out)),
        _ => anyhow::bail!("usage: studio_drive <video key> <cases.json> <out folder>"),
    };
    anyhow::ensure!(std::env::var_os("CLIPKIT_HOME").is_some(), "set CLIPKIT_HOME to a scratch home");
    std::fs::create_dir_all(&out)?;
    clipkit_engine::logging::init("studio-drive");

    let folder = results::folder_of(&key);
    let info: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("video.json"))?)?;
    let info = &info["info"];
    let library = Library::open()?;
    library.upsert_video(
        &key,
        info["origin"].as_str().unwrap_or_default(),
        info["title"].as_str().unwrap_or("video"),
        info["channel"].as_str(),
        (info["duration"].as_f64().unwrap_or(0.0), info["width"].as_u64().unwrap_or(0) as u32, info["height"].as_u64().unwrap_or(0) as u32),
    )?;
    library.set_content_type(&key, "podcast")?;

    let runner = Runner::start(|_| {})?;
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&cases)?)?;
    let mut failed = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap_or("case").to_string();
        // A clip is named by the start of its id.
        let clip = case["clip"].as_str().and_then(|start| {
            std::fs::read_dir(folder.join("clips")).ok()?.flatten().find_map(|entry| {
                let id = entry.path().file_stem()?.to_string_lossy().into_owned();
                id.starts_with(start).then_some(id)
            })
        });
        let mut choice = match case["style"].as_str() {
            Some(style) => serde_json::to_value(StyleChoice::of_style(style)?)?,
            None => serde_json::to_value(StyleChoice::default())?,
        };
        if let (Some(over), Some(base)) = (case["choice"].as_object(), choice.as_object_mut()) {
            base.extend(over.clone());
        }
        let choice: StyleChoice = serde_json::from_value(choice)?;
        let started = Instant::now();
        let before = std::time::SystemTime::now();
        let job = runner.submit(Request::Restyle {
            video: key.clone(),
            change: Restyle { studio: Some(choice), clip: clip.clone(), ..Restyle::default() },
        });
        let job = match job {
            Ok(job) => job,
            Err(error) => {
                println!("FAIL {name}: refused: {error:#}");
                failed += 1;
                continue;
            }
        };
        let end = loop {
            std::thread::sleep(Duration::from_millis(400));
            if let Some(view) = runner.job(job.id) {
                if view.state.is_finished() {
                    break view;
                }
            }
            if started.elapsed() > Duration::from_secs(900) {
                anyhow::bail!("{name}: took too long");
            }
        };
        if end.state != JobState::Done {
            failed += 1;
            println!("FAIL {name}: {:?} {}", end.state, end.problem.map(|problem| format!("{problem:?}")).unwrap_or_default());
            continue;
        }
        // What the studio screen would be given for the clip now: for looking at its preview beside the finished clip.
        if let (Some(dir), Some(id)) = (std::env::var_os("STUDIO_LOOKS"), clip.as_deref()) {
            let look = clipkit_engine::studio::look_for_video(&key, id, "podcast")?;
            std::fs::create_dir_all(&dir)?;
            std::fs::write(PathBuf::from(dir).join(format!("{name}.json")), serde_json::to_string(&look)?)?;
        }
        let mut copied = 0;
        for entry in std::fs::read_dir(folder.join(results::PREVIEWS_FOLDER))?.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "mp4") && entry.metadata()?.modified()? >= before {
                let target = out.join(format!("{name}.mp4"));
                std::fs::copy(&path, &target)?;
                copied += 1;
                println!("ok   {name}: {} in {:.0}s -> {}", clip.as_deref().unwrap_or("all"), started.elapsed().as_secs_f64(), target.display());
            }
        }
        if copied != 1 {
            println!("WARN {name}: {copied} preview files changed");
        }
    }
    println!("{failed} failed");
    std::process::exit(i32::from(failed > 0))
}
