//! Runs the old and the new way of picking clips on the same transcript and writes what each picked and cost as an HTML page.
//!
//! `pick-compare <video folder or transcript.json> [--out report.html] [--count 10] [--provider openrouter]`
//! `pick-compare <...> --fake` for a trial with no model and no cost.

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use clipkit_engine::picks::compare;

#[derive(Parser)]
#[command(name = "pick-compare", about = "Old and new way of picking clips, side by side")]
struct Args {
    /// A video's work folder, or a transcript.json
    input: PathBuf,
    /// Where to write the page
    #[arg(long, default_value = "pick-compare.html")]
    out: PathBuf,
    /// How many clips to ask for
    #[arg(long)]
    count: Option<usize>,
    /// The thinking model's provider (the usual one when not given)
    #[arg(long)]
    provider: Option<String>,
    /// Stand-in answers and estimated costs: nothing is sent anywhere
    #[arg(long)]
    fake: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let work = compare::work_dir();
    let result = compare::compare(&compare::Setup { input: args.input, provider: args.provider, count: args.count, fake: args.fake, work: work.clone() });
    let _ = std::fs::remove_dir_all(&work);
    let comparison = result?;
    std::fs::write(&args.out, comparison.html())?;
    for run in [&comparison.old, &comparison.new] {
        println!("{}: {} clips, ${:.3}, {} requests, {:.0} s", run.name, run.clips.len(), run.cost.ai_usd, run.cost.calls, run.seconds);
    }
    println!("{} of the old way's clips found again. Page: {}", comparison.found_again(), args.out.display());
    Ok(())
}
