//! `clipkit-autopilot doctor`: says what works and what does not, and what to do about it. Prints no secret.

use crate::config::Config;
use crate::ig::{Failure, Publisher};
use crate::secrets::Secrets;
use crate::store::Store;
use crate::telegram::Telegram;

enum Mark {
    Good,
    Warn,
    Bad,
}

struct Report {
    bad: usize,
}

impl Report {
    fn line(&mut self, mark: Mark, text: impl std::fmt::Display) {
        let sign = match mark {
            Mark::Good => "✓",
            Mark::Warn => "!",
            Mark::Bad => {
                self.bad += 1;
                "✗"
            }
        };
        println!("  {sign} {text}");
    }
}

/// Runs every check. Returns the number of things that are wrong (0 is a healthy setup).
pub fn run(home: &std::path::Path, config: &Config, store: &Store, secrets: &Secrets, publisher: &dyn Publisher, telegram_base: &str) -> usize {
    let mut report = Report { bad: 0 };
    println!("Clipkit Autopilot — checking this Mac\n");
    println!("Home folder");
    report.line(Mark::Good, format!("{}", home.display()));
    match config.zone() {
        Ok(_) => report.line(Mark::Good, format!("times are understood in {}", config.timezone)),
        Err(error) => report.line(Mark::Bad, error),
    }

    println!("\nTelegram");
    match secrets.telegram_token() {
        None => report.line(Mark::Bad, "no bot token saved. Get one from @BotFather, then run: clipkit-autopilot telegram set-token"),
        Some(token) => {
            report.line(Mark::Good, "a bot token is saved in the Keychain");
            match Telegram::new(telegram_base, &token).me() {
                Ok(me) => report.line(Mark::Good, format!("Telegram answers: the bot is @{}", me["username"].as_str().unwrap_or("?"))),
                Err(error) => report.line(Mark::Bad, format!("could not use the token: {error}")),
            }
        }
    }
    match config.owner_user_id.map(|_| true).or_else(|| store.get("owner").map(|_| true)) {
        Some(_) => report.line(Mark::Good, "paired: only you can use the bot"),
        None => report.line(Mark::Warn, "not paired yet. Send /start to the bot, then type the code that `clipkit-autopilot pair` shows"),
    }

    println!("\nClip making (the engine)");
    for name in ["ffmpeg", "ffprobe", "node", "yt-dlp"] {
        match clipkit_engine::tools::find(name) {
            Some(path) => report.line(Mark::Good, format!("{name}: {}", path.display())),
            None => report.line(Mark::Bad, format!("{name} not found. Install the Clipkit app, or set CLIPKIT_RESOURCES to its Resources folder")),
        }
    }
    if clipkit_engine::tools::find("whisper-cli").is_none() {
        report.line(Mark::Warn, "whisper-cli not found (only needed for the on-Mac speech models)");
    }
    let statuses: Vec<_> = clipkit_engine::model::providers().iter().map(|provider| provider.status()).collect();
    match clipkit_engine::model::first_ready(&statuses) {
        Some(id) => report.line(Mark::Good, format!("thinking model ready: {id}")),
        None => report.line(Mark::Bad, "no thinking model is ready: sign in to Claude Code on this Mac (run: claude)"),
    }
    let sources = clipkit_engine::speech::sources::list();
    match sources.iter().find(|source| source.ready) {
        Some(source) => report.line(Mark::Good, format!("speech to text ready: {}", source.label)),
        None => {
            let app_models = clipkit_engine::paths::user_home().join("Library/Application Support/Clipkit/models/speech");
            let hint = if app_models.is_dir() {
                format!(" (the Clipkit app has models: you can share them with: ln -s \"{}\" \"{}\")", app_models.display(), clipkit_engine::paths::speech_models_dir().display())
            } else {
                " (save a Deepgram key with `clipkit keys set deepgram`, or download a model with `clipkit models download <id>`)".to_string()
            };
            report.line(Mark::Bad, format!("no speech to text is ready{hint}"));
        }
    }
    match &config.music_folder {
        Some(folder) if folder.is_dir() => report.line(Mark::Good, format!("music folder: {}", folder.display())),
        Some(folder) => report.line(Mark::Bad, format!("the music folder {} does not exist", folder.display())),
        None => report.line(Mark::Warn, "no music folder set: clips will have no song. Set one with: clipkit-autopilot config set music_folder <folder>"),
    }

    println!("\nInstagram pages");
    let accounts = store.all_accounts().unwrap_or_default();
    let live: Vec<_> = accounts.iter().filter(|account| account.live).collect();
    if live.is_empty() {
        report.line(Mark::Warn, "no Instagram page is connected: posts are only pretended (practice mode). Connect one with: clipkit-autopilot accounts add");
    }
    for account in live {
        match publisher.who(account) {
            Ok(name) => report.line(Mark::Good, format!("{} ({}): logged in as @{name}", account.name, account.kind)),
            Err(Failure::Login(message)) => report.line(Mark::Bad, format!("{}: {message} Connect it again with: clipkit-autopilot accounts add", account.name)),
            Err(other) => report.line(Mark::Warn, format!("{}: could not check right now ({})", account.name, other.message())),
        }
        if let Some(expires) = account.token_expires_at {
            let days = (expires - crate::store::now()) / 86_400;
            if days < 10 {
                report.line(Mark::Warn, format!("{}: the login expires in {days} days", account.name));
            }
        }
    }
    println!();
    if report.bad == 0 {
        println!("Everything needed is in place.");
    } else {
        println!("{} thing(s) need attention (marked ✗).", report.bad);
    }
    report.bad
}
