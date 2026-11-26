//! `clipkit-autopilot`: a personal helper that is not part of the Mac app. Send a video link to its Telegram bot, approve the clips it
//! brings back, and they are posted to Instagram at the times given. See `docs/autopilot.md`.

mod accounts;
mod app;
mod bot;
mod config;
mod doctor;
mod engine;
mod ig;
mod intent;
mod jobs;
mod log;
mod media;
mod queue;
mod secrets;
mod service;
mod store;
mod telegram;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
mod when;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

use crate::config::Config;
use crate::secrets::Secrets;
use crate::store::Store;

#[derive(Parser)]
#[command(name = "clipkit-autopilot", version, about = "Send a video link to Telegram, approve the clips, and they are posted to Instagram.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the bot and the posting queue (this is what the background service runs).
    Run,
    /// Check that everything needed is in place.
    Doctor,
    /// Show the pairing code to type in Telegram.
    Pair,
    /// The Telegram bot.
    Telegram {
        #[command(subcommand)]
        action: TelegramAction,
    },
    /// The Instagram pages.
    Accounts {
        #[command(subcommand)]
        action: AccountAction,
    },
    /// Show or change a setting.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Install the background service (starts at login, restarts after a crash).
    InstallService,
    /// Stop and remove the background service.
    UninstallService,
}

#[derive(Subcommand)]
enum TelegramAction {
    /// Save the bot's token (from @BotFather) in the Keychain.
    SetToken,
}

#[derive(Subcommand)]
enum AccountAction {
    /// The pages that are set up.
    List,
    /// Connect an Instagram page (asks one question at a time).
    Add,
    /// Forget a page and its saved login.
    Remove { name: String },
}

#[derive(Subcommand)]
enum ConfigAction {
    Show,
    /// Set timezone, owner_user_id, late_hours, meta_app_id, graph_version or music_folder.
    Set { key: String, value: String },
}

/// The autopilot's own home folder, which is also the engine's home so that the Mac app's library is never touched.
fn home() -> Result<PathBuf> {
    let home = match std::env::var_os("CLIPKIT_HOME").filter(|home| !home.is_empty()) {
        Some(home) => PathBuf::from(home),
        None => clipkit_engine::paths::user_home().join("Library/Application Support/Clipkit Autopilot"),
    };
    // The engine reads this variable for every file it keeps: set before any other thread exists.
    std::env::set_var("CLIPKIT_HOME", &home);
    clipkit_engine::paths::private_dir(&home)?;
    Ok(home)
}

fn logs_dir() -> PathBuf {
    match std::env::var_os("CLIPKIT_AUTOPILOT_LOGS") {
        Some(dir) => PathBuf::from(dir),
        None => log::dir(),
    }
}

fn telegram_base() -> String {
    std::env::var("CLIPKIT_AUTOPILOT_TELEGRAM_BASE").unwrap_or_else(|_| telegram::API.to_string())
}

fn open_store(home: &std::path::Path) -> Result<Store> {
    Store::open(&home.join("autopilot.db"))
}

fn publisher(config: &Config, secrets: &Arc<Secrets>) -> ig::Router {
    ig::Router { live: Box::new(ig::Graph::new(ig::GraphSettings::new(&config.graph_version), secrets.clone())), dry: Box::new(ig::DryRun) }
}

/// What the engine needs to know to make clips that are ready to post: the song in the video, and the music from the chosen folder.
fn prepare_engine(config: &Config) -> Result<()> {
    let mut settings = clipkit_engine::settings::load();
    // The finished videos stay in the autopilot's own folder, not in the Mac app's `~/Movies/Clipkit`.
    settings.export_folder = Some(clipkit_engine::paths::home().join("exports"));
    settings.setup_done = true;
    settings.export_songs = clipkit_engine::export::Songs::With;
    if config.music_folder.is_some() {
        settings.music_folder = config.music_folder.clone();
    }
    clipkit_engine::settings::save(&settings)
}

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(cli) {
        eprintln!("Error: {}", log::clean(format!("{error:#}")));
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let home = home()?;
    let secrets = Arc::new(Secrets::keychain());
    match cli.command {
        Command::Run => {
            log::init(&logs_dir());
            let config = Config::load(&home);
            // Only one copy may run: two would fight over Telegram and could post twice.
            let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(home.join("autopilot.lock"))?;
            if lock.try_lock().is_err() {
                bail!("Clipkit Autopilot is already running (see `launchctl list | grep clipkit`).");
            }
            let token = secrets.telegram_token().context("There is no Telegram bot token yet. Get one from @BotFather and run: clipkit-autopilot telegram set-token")?;
            prepare_engine(&config)?;
            let store = open_store(&home)?;
            let engine = engine::RunnerEngine::start()?;
            let ctx = app::Ctx::new(store, telegram::Telegram::new(&telegram_base(), &token), Box::new(engine), Box::new(publisher(&config, &secrets)), config)?;
            tracing::info!(home = %home.display(), version = env!("CARGO_PKG_VERSION"), "clipkit-autopilot starting");
            println!("Clipkit Autopilot is running. Press Ctrl-C to stop.");
            app::run(Arc::new(ctx), Arc::new(AtomicBool::new(false)))
        }
        Command::Doctor => {
            let config = Config::load(&home);
            let store = open_store(&home)?;
            let bad = doctor::run(&home, &config, &store, &secrets, &publisher(&config, &secrets), &telegram_base());
            if bad > 0 {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Pair => {
            let store = open_store(&home)?;
            let config = Config::load(&home);
            if config.owner_user_id.is_some() || store.get("owner").is_some() {
                println!("Already paired. Only one Telegram account can use the bot.");
                return Ok(());
            }
            match store.get("pairing").and_then(|saved| saved.split_once('|').map(|(code, until)| (code.to_string(), until.parse::<i64>().unwrap_or(0)))) {
                Some((code, until)) if until > store::now() => println!("Pairing code: {code}\nType it in the Telegram chat with the bot (it works for {} more minutes).", (until - store::now()) / 60),
                _ => println!("No pairing code yet. Open the bot in Telegram and send /start: the code is made then."),
            }
            Ok(())
        }
        Command::Telegram { action: TelegramAction::SetToken } => {
            let mut prompt = accounts::Prompter { input: std::io::stdin().lock(), out: std::io::stdout(), hide_secrets: true };
            let token = prompt.ask_secret("Paste the bot token from @BotFather")?;
            secrets.set(secrets::TELEGRAM_ACCOUNT, &token)?;
            match telegram::Telegram::new(&telegram_base(), &token).me() {
                Ok(me) => println!("Saved. The bot is @{}. Now send it /start in Telegram.", me["username"].as_str().unwrap_or("?")),
                Err(error) => println!("Saved, but Telegram did not accept it: {error}. Copy the token again from @BotFather."),
            }
            Ok(())
        }
        Command::Accounts { action } => {
            let store = open_store(&home)?;
            match action {
                AccountAction::List => {
                    let accounts = store.all_accounts()?;
                    if accounts.is_empty() {
                        println!("No pages yet: posts are only pretended. Connect one with: clipkit-autopilot accounts add");
                    }
                    for account in accounts {
                        println!("{} ({}) — {}", account.name, account.kind, match (account.live, account.enabled) { (true, _) => "connected to Instagram", (false, true) => "practice page (nothing is really posted)", _ => "practice page, put away" });
                    }
                    Ok(())
                }
                AccountAction::Add => {
                    let mut config = Config::load(&home);
                    let graph = ig::Graph::new(ig::GraphSettings::new(&config.graph_version), secrets.clone());
                    let mut prompt = accounts::Prompter { input: std::io::stdin().lock(), out: std::io::stdout(), hide_secrets: true };
                    accounts::add(&mut prompt, &store, &secrets, &mut config, &home, &graph)
                }
                AccountAction::Remove { name } => {
                    let found = store.account(&name)?;
                    let Some(account) = found else { bail!("There is no page called \"{name}\".") };
                    let _ = secrets.remove(&secrets::instagram_account(&account.name));
                    store.remove_account(&account.name)?;
                    println!("Removed \"{}\" and its saved login.", account.name);
                    Ok(())
                }
            }
        }
        Command::Config { action } => {
            let mut config = Config::load(&home);
            match action {
                ConfigAction::Show => println!("{}", serde_json::to_string_pretty(&config)?),
                ConfigAction::Set { key, value } => {
                    config.set(&key, &value)?;
                    config.save(&home)?;
                    println!("Saved. Restart the service for it to apply: clipkit-autopilot install-service");
                }
            }
            Ok(())
        }
        Command::InstallService => {
            let exe = std::env::current_exe()?;
            let resources = service::find_resources(&exe);
            if resources.is_none() {
                println!("Note: I did not find the Clipkit programs (ffmpeg, yt-dlp ...). Install the Clipkit app in /Applications, or set CLIPKIT_RESOURCES, then install again.");
            }
            let spec = service::Spec {
                exe,
                home: home.clone(),
                logs: logs_dir(),
                resources,
                // launchd gives a service almost no PATH: the usual places for Claude Code and Homebrew programs are added.
                path: std::env::join_paths(clipkit_engine::process::search_dirs()).map_or_else(|_| "/opt/homebrew/bin:/usr/bin:/bin".into(), |path| path.to_string_lossy().into_owned()),
            };
            let file = service::install(&spec)?;
            println!("Installed and started: {}\nLogs: {}\nCheck it with: clipkit-autopilot doctor", file.display(), spec.logs.display());
            Ok(())
        }
        Command::UninstallService => {
            println!("{}", if service::uninstall()? { "The service is stopped and removed." } else { "The service was not installed." });
            Ok(())
        }
    }
}
