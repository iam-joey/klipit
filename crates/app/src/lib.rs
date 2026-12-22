//! The app core: what the screens ask of Clipkit, with no window in it.
//!
//! The desktop shell (`apps/desktop/src-tauri`) and the web server (`crates/server`) are both thin wrappers around [`Core`]: each
//! command is a method of it (`commands.rs`, `instagram.rs`, `boost.rs`, `chat.rs`, `about.rs`, `logs.rs`), and the list of
//! them, with their arguments and answers, is written once in [`command_table`]. Everything that takes time reports back through
//! the [`Events`] the shell gives: the desktop emits them to its window, the server sends them to every browser.
//!
//! All the work is the engine's (`clipkit_engine`), which knows nothing about windows or servers.

mod about;
mod boost;
mod chat;
mod commands;
pub mod events;
pub mod guard;
mod instagram;
mod jobs;
mod logs;
mod table;

use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::runner::{Event as RunnerEvent, Runner};
use serde::Serialize;

pub use clipkit_engine as engine;
pub use clipkit_instagram as instagram_api;

pub use commands::AppInfo;
pub use events::{Browser, Events, Host, CHANNEL as ENGINE_CHANNEL, CHAT_CHANNEL};
pub use instagram::PostRequest;
pub use table::{ty, DESKTOP_ONLY};

/// What every command answers with when it fails: the engine's [`Problem`], as it is.
pub type Reply<T> = Result<T, Problem>;

/// What a shell tells the core about itself.
pub struct Config {
    /// The version shown in About and written to the logs.
    pub version: String,
    /// The address the Facebook login comes back to, when the person's browser is not on the same machine as the app
    /// (`https://clipkit.example.com`). None: `http://localhost:47813/...`, which only works on the same machine.
    pub public_url: Option<String>,
}

/// The state of a running app. Cheap to share: the shell keeps one for as long as it runs.
pub struct Core {
    pub(crate) version: String,
    pub(crate) host: Host,
    pub(crate) runner: Runner,
    pub(crate) jobs: jobs::Jobs,
    pub(crate) chats: chat::Chats,
    pub(crate) posting: instagram::Posting,
}

impl Core {
    /// Makes the app's folders, starts the runner (taking up what was running when the app was last closed) and the Instagram
    /// worker. The shell has started the log (`clipkit_engine::logging::init`) before.
    pub fn start(config: Config, host: Host) -> anyhow::Result<Self> {
        clipkit_engine::paths::ensure_folders()?;
        let stats = clipkit_engine::stats::Collector::new(&config.version);
        let to_screen = host.clone();
        let runner = Runner::start(move |event| {
            // First: a finished job's numbers (and the Run details of its video) are written before the screen hears that it is
            // done, so that it finds them. It is a few lines of text.
            stats.observe(&event);
            // The phases are only for the stats: the screen has the job's steps.
            if !matches!(event, RunnerEvent::Phase { .. }) {
                to_screen.send(events::CHANNEL, &event);
                to_screen.events.runner_event(&event);
            }
        })?;
        // Posts to Instagram wait in a saved list and are carried out one at a time; a post whose time came while the app was
        // closed goes now.
        let posting = instagram::start(&host, runner.clone(), config.public_url.as_deref());
        Ok(Self { version: config.version, host, runner, jobs: jobs::Jobs::default(), chats: chat::Chats::default(), posting })
    }

    /// What is waiting to be written goes to the file; any chat program ends. Called when the app closes.
    pub fn shut_down(&self) {
        self.chats.close_all();
        self.posting.stop();
        clipkit_engine::logging::flush();
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn runner(&self) -> &Runner {
        &self.runner
    }
}

/// Runs slow work off the caller's thread.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Reply<T> + Send + 'static) -> Reply<T> {
    tokio::task::spawn_blocking(work).await.map_err(|error| Problem::new(Code::Unexpected, "Something went wrong inside the app.").detail(error.to_string()))?
}

pub(crate) fn problem(error: anyhow::Error) -> Problem {
    Problem::of(&error)
}

/// A shell has nothing to say to a screen that is gone: sending never fails.
pub(crate) fn json(value: &impl Serialize) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

/// Where videos and pictures uploaded from a browser are kept (`POST /api/upload` of the web server).
pub fn uploads_dir() -> std::path::PathBuf {
    clipkit_engine::paths::home().join("uploads")
}
