//! Prints how bright the game picture of each saved pick of a gaming video is (the mean grey outside the camera, of 255, over the pick's seconds), from the
//! downloaded parts of the stream.
//!
//!     CLIPKIT_HOME=<home> cargo run --example bright_check -- <video folder> [--count 15]

use std::path::PathBuf;

use clipkit_engine::gaming::{self, visual};
use clipkit_engine::picks::Pick;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("usage: bright_check <video folder> [--count N]"))?,
    );
    let mut count = 15usize;
    while let Some(flag) = args.next() {
        let value: usize = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("{flag} needs a value"))?
            .parse()?;
        match flag.as_str() {
            "--count" => count = value,
            _ => anyhow::bail!("unknown option {flag}"),
        }
    }
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("picks.json"))?)?;
    let mut picks: Vec<Pick> = serde_json::from_value(saved["picks"].clone())?;
    picks.truncate(count);
    let manifest = clipkit_engine::intake::open(&folder)?;
    let signals =
        gaming::saved(&folder).ok_or_else(|| anyhow::anyhow!("no gaming signals saved"))?;
    println!("clip  start      end      mean   dark share (<25)   penalty   title");
    if let Some(v) = signals.visual.as_ref() {
        let read = v.bright.iter().filter(|b| **b >= 0.0).count();
        println!(
            "(the saved signals hold a brightness for {read} of {} seconds)",
            v.bright.len()
        );
    }
    for (index, pick) in picks.iter().enumerate() {
        let part = clipkit_engine::layouts::scan::part_for(
            &folder,
            &manifest,
            pick.start,
            pick.end,
            gaming::LOOK_WIDTH,
        )?;
        let camera = gaming::camera::saved_at(&folder, (pick.start + pick.end) / 2.0)
            .filter(|found| !found.none)
            .map(|found| found.camera);
        let mut track = visual::Track::new(signals.seconds);
        visual::measure(
            &part.file,
            part.file_from,
            pick.end - pick.start,
            pick.start,
            camera,
            &mut track,
        )?;
        let (from, to) = (pick.start.round() as usize, pick.end.round() as usize);
        let seconds: Vec<f32> = (from..to.min(track.bright.len()))
            .map(|s| track.bright[s])
            .filter(|b| *b >= 0.0)
            .collect();
        let mean = seconds.iter().sum::<f32>() / seconds.len().max(1) as f32;
        let dark =
            seconds.iter().filter(|b| **b < 25.0).count() as f32 / seconds.len().max(1) as f32;
        let penalty = gaming::gate::dark_penalty(&track, from, to).map_or(0.0, |found| found.1);
        println!(
            "{:>3}  {:8.1}  {:8.1}  {:6.1}  {:6.2}             {:5.2}     {}",
            index + 1,
            pick.start,
            pick.end,
            mean,
            dark,
            penalty,
            pick.title
        );
    }
    Ok(())
}
