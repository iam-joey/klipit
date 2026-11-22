use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use clipkit_engine::intake;
use clipkit_engine::model::{self, AskOptions, ProviderStatus};
use clipkit_engine::speech::{self, models};

#[derive(Parser)]
#[command(name = "clipkit", version, about = "Turns a long video into scored, captioned vertical clips.")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Check which models are installed and signed in.
    Doctor {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Bring a video in from a link or a file: its details and its sound.
    Fetch {
        /// A video link, or the path of a video file.
        input: String,
        /// Also fetch the picture for these ranges, in source seconds: 61.4-90.2,99.8-134
        #[arg(long)]
        sections: Option<String>,
        /// The tallest picture to download for those ranges.
        #[arg(long, default_value_t = 1080)]
        quality: u32,
    },
    /// Write down every word said in a video, with the time it is said.
    Transcribe {
        /// A video link, or the path of a video file.
        input: String,
        /// Which speech model to use, by the name `clipkit models` shows.
        #[arg(long, default_value = models::DEFAULT)]
        model: String,
        /// The spoken language as a two-letter code, such as en or hi; detected when not given.
        #[arg(long)]
        language: Option<String>,
        /// Use the site's own captions instead of a speech model: ready in
        /// seconds, but only good enough for picking clips.
        #[arg(long)]
        quick: bool,
    },
    /// List the speech models, or download or remove one.
    Models {
        #[command(subcommand)]
        action: Option<ModelAction>,
    },
    /// Send one prompt to the model and print its JSON reply.
    Ask {
        /// File holding the JSON schema the reply must match.
        #[arg(long)]
        schema: PathBuf,
        /// File holding the prompt; read from stdin when not given.
        #[arg(long)]
        prompt: Option<PathBuf>,
        /// Which model to use, by the name `clipkit doctor` shows; the first
        /// one that is ready when not given.
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        system: Option<String>,
        /// Seconds to wait for a reply.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
}

#[derive(Subcommand)]
enum ModelAction {
    /// Download a speech model, carrying on from where an earlier download stopped.
    Download { id: String },
    /// Delete a speech model from this Mac.
    Remove { id: String },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Commands::Doctor { json } => doctor(json),
        Commands::Fetch { input, sections, quality } => fetch(&input, sections.as_deref(), quality),
        Commands::Transcribe { input, model, language, quick } => transcribe(&input, &model, language.as_deref(), quick),
        Commands::Models { action: None } => {
            for spec in models::CATALOGUE {
                let state = if spec.installed() { "downloaded" } else { "not downloaded" };
                println!("{:26} {:>5} MB  {state:14}  {}. {}", spec.id, spec.approx_mb, spec.label, spec.good_for);
            }
            Ok(())
        }
        Commands::Models { action: Some(ModelAction::Download { id }) } => {
            let spec = speech_model(&id)?;
            let mut shown = None;
            let path = spec.download(&mut |done, total| {
                let percent = (done * 100).checked_div(total).unwrap_or(0);
                if shown != Some(percent) {
                    eprintln!("Downloading {} {percent}% ({} of {} MB)", spec.label, done / 1_000_000, total / 1_000_000);
                    shown = Some(percent);
                }
            })?;
            println!("{}", path.display());
            Ok(())
        }
        Commands::Models { action: Some(ModelAction::Remove { id }) } => {
            let spec = speech_model(&id)?;
            println!("{}", if spec.remove()? { format!("Removed {}.", spec.label) } else { format!("{} was not downloaded.", spec.label) });
            Ok(())
        }
        Commands::Ask { schema, prompt, provider, model, system, timeout } => {
            let schema: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(&schema).with_context(|| format!("could not read {}", schema.display()))?,
            )
            .context("the schema file is not valid JSON")?;
            let prompt = match prompt {
                Some(path) => std::fs::read_to_string(&path).with_context(|| format!("could not read {}", path.display()))?,
                None => std::io::read_to_string(std::io::stdin())?,
            };
            if prompt.trim().is_empty() {
                bail!("the prompt is empty");
            }
            let providers = model::providers();
            let id = match provider {
                Some(id) => id,
                None => {
                    let statuses: Vec<ProviderStatus> = providers.iter().map(|provider| provider.status()).collect();
                    model::first_ready(&statuses)
                        .ok_or_else(|| anyhow!("no model is ready; run `clipkit doctor` to see why"))?
                        .to_string()
                }
            };
            let provider = providers
                .iter()
                .find(|provider| provider.id() == id)
                .ok_or_else(|| anyhow!("there is no model called \"{id}\"; run `clipkit doctor` to list them"))?;
            let options = AskOptions { system, model, timeout: Duration::from_secs(timeout) };
            let reply = model::ask_json(provider.as_ref(), &prompt, &schema, &options)?;
            println!("{}", serde_json::to_string_pretty(&reply)?);
            Ok(())
        }
    }
}

fn fetch(input: &str, sections: Option<&str>, quality: u32) -> Result<()> {
    let mut last = None;
    let mut show = |progress: intake::Progress| {
        // One line per step, part and whole percent, so a long download does not flood the terminal.
        let point = (progress.step, progress.part, progress.percent.map(|percent| percent as u32));
        if last != Some(point) {
            let part = progress.part.map(|(number, of)| format!(" part {number} of {of}")).unwrap_or_default();
            let percent = point.2.map(|percent| format!(" {percent}%")).unwrap_or_default();
            eprintln!("{:?}{part}{percent} {}", progress.step, progress.detail);
            last = Some(point);
        }
    };
    let (folder, mut manifest) = intake::fetch(input, &mut show)?;
    if let Some(text) = sections {
        let ranges = parse_ranges(text)?;
        manifest = intake::fetch_sections(&folder, &ranges, quality, &mut show)?;
    }
    eprintln!("Work folder: {}", folder.display());
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

fn speech_model(id: &str) -> Result<&'static models::ModelSpec> {
    models::find(id).map_err(|err| anyhow!("{err}; run `clipkit models` to list them"))
}

fn transcribe(input: &str, model: &str, language: Option<&str>, quick: bool) -> Result<()> {
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let started = Instant::now();
    let (file, transcript) = if quick {
        speech::from_captions(&folder)?.ok_or_else(|| anyhow!("this video has no captions with word timings; run it again without --quick"))?
    } else {
        let spec = speech_model(model)?;
        if !spec.installed() {
            bail!("{} is not downloaded yet; run `clipkit models download {}`", spec.label, spec.id);
        }
        let mut shown = None;
        speech::transcribe(&folder, models::open(spec).as_ref(), language, &mut |done| {
            let percent = (done * 100.0).round() as u32;
            if shown != Some(percent) {
                eprintln!("Transcribing {percent}%");
                shown = Some(percent);
            }
        })?
    };
    let doubtful = transcript.words.iter().filter(|word| word.doubtful()).count();
    eprintln!(
        "{} words in {} sentences, language {}, {doubtful} doubtful, by {} in {:.0} seconds",
        transcript.words.len(),
        transcript.sentences.len(),
        transcript.language,
        transcript.model,
        started.elapsed().as_secs_f64()
    );
    println!("{}", file.display());
    Ok(())
}

/// "61.4-90.2,99.8-134" -> [(61.4, 90.2), (99.8, 134.0)]
fn parse_ranges(text: &str) -> Result<Vec<(f64, f64)>> {
    text.split(',')
        .map(|range| {
            let (start, end) = range.trim().split_once('-').ok_or_else(|| anyhow!("\"{range}\" is not a range like 61.4-90.2"))?;
            let (start, end): (f64, f64) = (start.trim().parse()?, end.trim().parse()?);
            if end <= start {
                bail!("the range {range} ends before it starts");
            }
            Ok((start, end))
        })
        .collect()
}

fn doctor(json: bool) -> Result<()> {
    let statuses: Vec<ProviderStatus> = model::providers().iter().map(|provider| provider.status()).collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&statuses)?);
        return Ok(());
    }
    for status in &statuses {
        let name = format!("{} ({})", status.label, status.id);
        if status.ready() {
            let plan = status.plan.as_deref().map(|plan| format!(", {plan} plan")).unwrap_or_default();
            println!("{name}: ready{plan}");
        } else {
            println!("{name}: {}", status.problem.as_deref().unwrap_or("not ready"));
        }
    }
    match model::first_ready(&statuses) {
        Some(id) => println!("Clipkit will use {id}."),
        None => println!("No model is ready yet."),
    }
    Ok(())
}
