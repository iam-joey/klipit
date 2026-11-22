use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use clipkit_engine::model::{self, AskOptions, ProviderStatus};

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

fn main() -> Result<()> {
    match Cli::parse().command {
        Commands::Doctor { json } => doctor(json),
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
