//! Runs the black-screen pass of a gaming video's saved picks (picks.json of its folder) and prints each clip's old and new start and end.
//!
//!     cargo run --example blank_check -- <video folder> [--count 18] [--stats <pick number>]
//!
//! `--stats` prints the looks of the last seconds of that pick (1-based): second, mean, spread, change, black or not.

use std::path::PathBuf;

use clipkit_engine::gaming;
use clipkit_engine::picks::Pick;
use clipkit_engine::speech::Transcript;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().ok_or_else(|| {
        anyhow::anyhow!("usage: blank_check <video folder> [--count N] [--stats N]")
    })?);
    let (mut count, mut stats) = (18usize, None::<usize>);
    while let Some(flag) = args.next() {
        let value: usize = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("{flag} needs a value"))?
            .parse()?;
        match flag.as_str() {
            "--count" => count = value,
            "--stats" => stats = Some(value),
            _ => anyhow::bail!("unknown option {flag}"),
        }
    }
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("picks.json"))?)?;
    let mut picks: Vec<Pick> = serde_json::from_value(saved["picks"].clone())?;
    picks.truncate(count);
    let transcript: Transcript =
        serde_json::from_str(&std::fs::read_to_string(folder.join("transcript.json"))?)?;
    let signals =
        gaming::saved(&folder).ok_or_else(|| anyhow::anyhow!("no gaming signals saved"))?;
    let manifest = clipkit_engine::intake::open(&folder)?;
    if let Some(number) = stats {
        let pick = &picks[number - 1];
        let ((hf, head), (tf, tail)) =
            gaming::blank::read_ends(&folder, &manifest, pick.start, pick.end)?;
        for (from, looks) in [(hf, head), (tf, tail)] {
            for (index, look) in looks.iter().enumerate() {
                let like = if index > 0 {
                    gaming::blank::alike(&looks[index - 1], look)
                } else {
                    0.0
                };
                println!(
                    "{:9.2}  mean {:6.1}  spread {:6.1}  change {:6.1}  like {:5.2}  {}",
                    from + index as f64 / 4.0,
                    look.mean,
                    look.spread,
                    look.change,
                    like,
                    if look.is_black() { "BLACK" } else { "" }
                );
            }
            println!();
        }
        return Ok(());
    }
    let before: Vec<(f64, f64)> = picks.iter().map(|pick| (pick.start, pick.end)).collect();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let report = gaming::blank::apply(
        &folder,
        &mut picks,
        &transcript,
        &signals,
        manifest.info.duration,
        &cancel,
    )?;
    println!("clip   old start   new start   old end     new end    change");
    for (index, pick) in picks.iter().enumerate() {
        let (start, end) = before[index];
        let note = report
            .moved
            .iter()
            .find(|change| change.pick == index)
            .map(|change| change.why.as_str())
            .unwrap_or("");
        let left = pick
            .adjustments
            .iter()
            .filter(|a| {
                a.reason.starts_with(gaming::blank::MARK) && a.reason.contains("left as it is")
            })
            .map(|a| a.reason.as_str())
            .next()
            .unwrap_or("");
        println!(
            "{:>4}  {:10.2}  {:10.2}  {:10.2}  {:10.2}  {:+7.2}  {note}{left}",
            index + 1,
            start,
            pick.start,
            end,
            pick.end,
            pick.end - end
        );
    }
    println!(
        "moved {}, left {}, unread {}",
        report.moved.len(),
        report.left,
        report.unread
    );
    Ok(())
}
