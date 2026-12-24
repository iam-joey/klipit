//! Applies Style Studio choices to clips of a scratch home through the path the app uses (the restyle job of the runner: `adjust::restyle`, then
//! the layouts, captions and preview of each clip), and copies each preview video out. Nothing is sent anywhere and no model is asked.
//!
//!     CLIPKIT_HOME=<scratch home> cargo run --example studio_drive -- <video key> <cases.json> <out folder>
//!
//! `STUDIO_KIND=gaming` makes it a gaming video (a podcast one otherwise): a case with no `style` then starts from the gaming defaults.
//!
//! With `STUDIO_LOOKS=<folder>` set, what the studio screen is given for each clip afterwards (`studio::look_for_video`) is written there as `<case>.json`.
//!
//! `cases.json` is a list of `{"name", "clip", "style": <ready-made style id, optional>, "choice": <fields of a StyleChoice over it, optional>}`. A case with
//! `"find": true` makes the video's clips again from its saved picks the way a new video takes a look (`make::Options::studio`; with `"my_style": true` the
//! choice is saved as the person's own style first and read back; with a `"clip"`, only that clip is laid out, drawn and exported).
//! The scratch home needs the video's folder (`videos/<key>`, with its `video.json`); the video is put in the library from it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clipkit_engine::adjust::Restyle;
use clipkit_engine::library::{JobState, Library};
use clipkit_engine::results;
use clipkit_engine::runner::{Request, Runner};
use clipkit_engine::studio::StyleChoice;
use serde_json::Value;

/// Copies the previews of the video that were written since `before` into `out`: as `<name>-<n>.mp4` when several are wanted (`several`), else as
/// `<name>.mp4`. Returns the files made.
fn copy_new_previews(
    folder: &std::path::Path,
    out: &std::path::Path,
    name: &str,
    before: std::time::SystemTime,
    several: bool,
) -> anyhow::Result<Vec<PathBuf>> {
    let mut copied = Vec::new();
    for entry in std::fs::read_dir(folder.join(results::PREVIEWS_FOLDER))?.flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "mp4")
            && entry.metadata()?.modified()? >= before
        {
            let target = out.join(if several {
                format!("{name}-{}.mp4", copied.len())
            } else {
                format!("{name}.mp4")
            });
            std::fs::copy(entry.path(), &target)?;
            copied.push(target);
        }
    }
    Ok(copied)
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (key, cases, out) = match (args.next(), args.next(), args.next()) {
        (Some(key), Some(cases), Some(out)) => (key, PathBuf::from(cases), PathBuf::from(out)),
        _ => anyhow::bail!("usage: studio_drive <video key> <cases.json> <out folder>"),
    };
    anyhow::ensure!(
        std::env::var_os("CLIPKIT_HOME").is_some(),
        "set CLIPKIT_HOME to a scratch home"
    );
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
        (
            info["duration"].as_f64().unwrap_or(0.0),
            info["width"].as_u64().unwrap_or(0) as u32,
            info["height"].as_u64().unwrap_or(0) as u32,
        ),
    )?;
    let kind = std::env::var("STUDIO_KIND").unwrap_or_else(|_| "podcast".into());
    library.set_content_type(&key, &kind)?;

    let runner = Runner::start(|_| {})?;
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(&cases)?)?;
    let mut failed = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap_or("case").to_string();
        // A clip is named by the start of its id.
        let clip = case["clip"].as_str().and_then(|start| {
            std::fs::read_dir(folder.join("clips"))
                .ok()?
                .flatten()
                .find_map(|entry| {
                    let id = entry.path().file_stem()?.to_string_lossy().into_owned();
                    id.starts_with(start).then_some(id)
                })
        });
        let mut choice = match case["style"].as_str() {
            Some(style) => serde_json::to_value(StyleChoice::of_style(style)?)?,
            None => serde_json::to_value(StyleChoice::defaults(&kind))?,
        };
        if let (Some(over), Some(base)) = (case["choice"].as_object(), choice.as_object_mut()) {
            base.extend(over.clone());
        }
        let choice: StyleChoice = serde_json::from_value(choice)?;
        let started = Instant::now();
        let before = std::time::SystemTime::now();
        // "find": the way a new video takes a look (`make::Options::studio`, which the find job hands the choice to): the clips are made again from the
        // saved picks with the choice (`"my_style": true`: saved as the person's own style first and read back from the home folder, as a find with
        // no choice of its own does). The find job itself would first ask for the picking model, which is not wanted here.
        if case["find"].as_bool().unwrap_or(false) {
            let home = clipkit_engine::paths::home();
            let _ = std::fs::remove_dir_all(folder.join("clips"));
            if case["my_style"].as_bool().unwrap_or(false) {
                clipkit_engine::studio::save_my_style(&home, &choice)?;
            }
            let look = if case["my_style"].as_bool().unwrap_or(false) {
                clipkit_engine::studio::my_style(&home)
            } else {
                Some(choice.clone())
            };
            // The find job plans every clip with the layout the choice names (`Look::of`).
            let layout = look.as_ref().and_then(|choice| choice.layout(&kind));
            let options = clipkit_engine::make::Options {
                layout: layout.as_deref(),
                studio: look.as_ref(),
                keep_style: true,
                clip: clip.as_deref(),
                mode: clipkit_engine::export::Mode::Preview,
                out_in_work_folder: Some(results::PREVIEWS_FOLDER),
                ..Default::default()
            };
            let made = clipkit_engine::make::run(
                info["origin"].as_str().unwrap_or_default(),
                &options,
                &clipkit_engine::export::Cancel::default(),
                &mut |_| {},
            );
            match made {
                Ok(_) => {
                    let copied = copy_new_previews(&folder, &out, &name, before, true)?;
                    println!(
                        "ok   {name}: {} clips made in {:.0}s",
                        copied.len(),
                        started.elapsed().as_secs_f64()
                    );
                }
                Err(error) => {
                    failed += 1;
                    println!("FAIL {name}: {error:#}");
                }
            }
            continue;
        }
        let request = Request::Restyle {
            video: key.clone(),
            change: Restyle {
                studio: Some(choice),
                clip: clip.clone(),
                ..Restyle::default()
            },
        };
        let job = runner.submit(request);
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
            println!(
                "FAIL {name}: {:?} {}",
                end.state,
                end.problem
                    .map(|problem| format!("{problem:?}"))
                    .unwrap_or_default()
            );
            continue;
        }
        // What the studio screen would be given for the clip now: for looking at its preview beside the finished clip.
        if let (Some(dir), Some(id)) = (std::env::var_os("STUDIO_LOOKS"), clip.as_deref()) {
            let look = clipkit_engine::studio::look_for_video(&key, id, &kind, None)?;
            std::fs::create_dir_all(&dir)?;
            std::fs::write(
                PathBuf::from(dir).join(format!("{name}.json")),
                serde_json::to_string(&look)?,
            )?;
        }
        // "export": a size (`1080p`): the clip is then exported at final quality, as the Export button does, and the file is copied out too.
        if let (Some(size), Some(id)) = (case["export"].as_str(), clip.as_deref()) {
            let job = runner.submit(Request::Export {
                video: key.clone(),
                ids: vec![id.to_string()],
                size: size.to_string(),
            })?;
            let exporting = Instant::now();
            let end = loop {
                std::thread::sleep(Duration::from_millis(400));
                if let Some(view) = runner.job(job.id).filter(|view| view.state.is_finished()) {
                    break view;
                }
                anyhow::ensure!(
                    exporting.elapsed() < Duration::from_secs(1800),
                    "{name}: the export took too long"
                );
            };
            anyhow::ensure!(
                end.state == JobState::Done,
                "{name}: the export {:?}",
                end.state
            );
            let made = clipkit_engine::export::batch::exported_file(
                &folder,
                id,
                (
                    clipkit_engine::export::Mode::Final,
                    clipkit_engine::export::Songs::default(),
                ),
                clipkit_engine::export::Size::parse(size)?,
            );
            if let Some(file) = made {
                std::fs::copy(&file, out.join(format!("{name}-final.mp4")))?;
            }
            println!(
                "ok   {name}: exported at {size} in {:.0}s",
                exporting.elapsed().as_secs_f64()
            );
        }
        let copied = copy_new_previews(&folder, &out, &name, before, false)?;
        for target in &copied {
            println!(
                "ok   {name}: {} in {:.0}s -> {}",
                clip.as_deref().unwrap_or("all"),
                started.elapsed().as_secs_f64(),
                target.display()
            );
        }
        if copied.len() != 1 {
            println!("WARN {name}: {} preview files changed", copied.len());
        }
    }
    println!("{failed} failed");
    std::process::exit(i32::from(failed > 0))
}
