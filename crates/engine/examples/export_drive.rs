//! Exports clips of a scratch home the way the app's Export button does (the export job of the runner, into the export folder of the settings),
//! and prints where the dialog would say they go, what was made, and what the Results screen then shows as exported. Nothing is sent anywhere.
//!
//!     CLIPKIT_HOME=<scratch home> cargo run --example export_drive -- <video key> <size: 720, 1080 or 2160> <clip name>...
//!
//! The scratch home needs the video's folder (`videos/<key>`, with its `video.json`); the video is put in the library from it.

use std::time::{Duration, Instant};

use clipkit_engine::library::{JobState, Library};
use clipkit_engine::results;
use clipkit_engine::runner::{Request, Runner};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(key), Some(size)) = (args.next(), args.next()) else {
        anyhow::bail!("usage: export_drive <video key> <size> <clip name>...");
    };
    let ids: Vec<String> = args.collect();
    anyhow::ensure!(
        std::env::var_os("CLIPKIT_HOME").is_some(),
        "set CLIPKIT_HOME to a scratch home"
    );
    clipkit_engine::logging::init("export-drive");

    let folder = results::folder_of(&key);
    let info: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("video.json"))?)?;
    let info = &info["info"];
    Library::open()?.upsert_video(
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
    results::sync_clips(&key, &folder)?;

    let place = results::export_place(&key)?;
    println!("save to   {}", place.folder.display());
    println!("problem   {}", place.problem.as_deref().unwrap_or("none"));
    anyhow::ensure!(place.problem.is_none(), "the folder cannot be saved in");

    let runner = Runner::start(|_| {})?;
    let job = runner.submit(Request::Export {
        video: key.clone(),
        ids: ids.clone(),
        size,
    })?;
    let began = Instant::now();
    let end = loop {
        std::thread::sleep(Duration::from_millis(400));
        if let Some(view) = runner.job(job.id).filter(|view| view.state.is_finished()) {
            break view;
        }
        anyhow::ensure!(
            began.elapsed() < Duration::from_secs(3600),
            "the export took too long"
        );
    };
    anyhow::ensure!(
        end.state == JobState::Done,
        "the export {:?}: {:?}",
        end.state,
        end.problem
    );
    println!(
        "exported  {} clips in {:.0} s",
        end.clips_done,
        began.elapsed().as_secs_f64()
    );

    results::sync_clips(&key, &folder)?;
    let opened = results::open(&key, None)?;
    println!(
        "notice    {} clips exported to {}",
        end.clips_done,
        opened.export_folder.display()
    );
    // The library's own list, which is what the Results screen, the delete dialog and autopilot read (a clip with no preview has no card).
    for clip in Library::open()?.clips(&key)? {
        for (size, file) in clip.exported {
            println!(
                "{} {size:6} {}",
                if ids.contains(&clip.id) {
                    "now   "
                } else {
                    "before"
                },
                file.display()
            );
        }
    }
    Ok(())
}
