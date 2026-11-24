//! Automatic updates: the app asks the update feed (set in `tauri.conf.json`, `plugins.updater`) whether a newer version
//! exists, downloads it in the background and, when the person says so, swaps itself and starts again.
//!
//! The feed is a small `latest.json` that names the new version and where its archive is; the archive's signature is
//! checked against the public key in the config before anything is installed, so a feed (or a server) that is not ours
//! cannot make the app run something else. The app checks shortly after it opens and every few hours after that, quietly
//! (no feed or no internet is not worth telling anyone); the Settings button asks out loud.
//!
//! The feed's address is only ever the config's. A test build points it at a local server with a config overlay
//! (`scripts/test-update.mjs`), so nothing in the shipped app can be redirected.

use std::sync::Mutex;
use std::time::Duration;

use clipkit_engine::problem::{Code, Problem};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::events::{send, Event};

/// How soon after opening the app first asks, and how often after that.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);

/// Where the update stands, as the window shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
        done: u64,
        total: Option<u64>,
    },
    /// Downloaded and checked: installing it and restarting is one press away.
    Ready {
        version: String,
        notes: Option<String>,
    },
    Failed {
        problem: Problem,
    },
}

#[derive(Default)]
struct Inner {
    status: Status,
    /// The downloaded update, kept until it is installed.
    ready: Option<(Update, Vec<u8>)>,
    /// A check or download is going on.
    busy: bool,
}

#[derive(Default)]
pub struct Updates(Mutex<Inner>);

impl Updates {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    fn set(&self, app: &AppHandle, status: Status) {
        self.lock().status = status.clone();
        send(app, &Event::Update { status });
    }
}

fn failed(what: &str, error: tauri_plugin_updater::Error) -> Problem {
    let code = if matches!(error, tauri_plugin_updater::Error::Reqwest(_)) {
        Code::NoInternet
    } else {
        Code::Unexpected
    };
    Problem::new(code, what)
        .fix("Try again in a little while.")
        .detail(error.to_string())
}

/// Asks the feed; downloads and checks the update when there is one. `quiet`: a failure is not shown.
pub async fn check(app: AppHandle, quiet: bool) {
    let updates = app.state::<Updates>();
    {
        let mut inner = updates.lock();
        if inner.busy || inner.ready.is_some() {
            return;
        }
        inner.busy = true;
    }
    if !quiet {
        updates.set(&app, Status::Checking);
    }
    tracing::info!(quiet, "looking for an update");
    let result = look(&app).await;
    updates.lock().busy = false;
    match &result {
        Ok(Some((update, _))) => {
            tracing::info!(version = update.version, "update downloaded and ready")
        }
        Ok(None) => tracing::info!("the app is up to date"),
        Err(problem) => {
            tracing::warn!(code = ?problem.code, detail = problem.detail, "update check failed: {}", problem.message)
        }
    }
    match result {
        Ok(Some((update, bytes))) => {
            let status = Status::Ready {
                version: update.version.clone(),
                notes: update.body.clone(),
            };
            updates.lock().ready = Some((update, bytes));
            updates.set(&app, status);
        }
        Ok(None) if !quiet => updates.set(&app, Status::UpToDate),
        Err(problem) if !quiet => updates.set(&app, Status::Failed { problem }),
        _ => updates.set(&app, Status::Idle),
    }
}

async fn look(app: &AppHandle) -> Result<Option<(Update, Vec<u8>)>, Problem> {
    let look_failed = |error| failed("The app could not look for updates.", error);
    let Some(update) = app
        .updater()
        .map_err(look_failed)?
        .check()
        .await
        .map_err(look_failed)?
    else {
        return Ok(None);
    };
    let updates = app.state::<Updates>();
    let version = update.version.clone();
    let (mut done, mut shown) = (0u64, 0u64);
    updates.set(
        app,
        Status::Downloading {
            version: version.clone(),
            done,
            total: None,
        },
    );
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                // A few messages a second at most, not one for every chunk.
                if done - shown >= 500_000 || Some(done) == total {
                    shown = done;
                    updates.set(
                        app,
                        Status::Downloading {
                            version: version.clone(),
                            done,
                            total,
                        },
                    );
                }
            },
            || {},
        )
        .await
        .map_err(|error| failed("The new version could not be downloaded.", error))?;
    Ok(Some((update, bytes)))
}

/// Installs the downloaded update and starts the app again.
pub fn install_and_restart(app: &AppHandle) -> Result<(), Problem> {
    let (update, bytes) =
        app.state::<Updates>().lock().ready.take().ok_or_else(|| {
            Problem::new(Code::Unexpected, "There is no update ready to install.")
        })?;
    tracing::info!(version = update.version, "installing the update");
    if let Err(error) = update.install(bytes) {
        tracing::error!("the update could not be installed: {error}");
        return Err(Problem::new(Code::Unexpected, "The new version could not be installed.")
            .fix("Drag the app into your Applications folder, open it from there, and try again.")
            .detail(error.to_string()));
    }
    app.restart()
}

/// Looks for an update soon after the app opens and every few hours after that. Not in a development build, and not
/// when `CLIPKIT_NO_UPDATE_CHECK` is set.
pub fn start(app: &AppHandle) {
    if cfg!(debug_assertions)
        || std::env::var_os("CLIPKIT_NO_UPDATE_CHECK")
            .is_some_and(|value| !value.is_empty() && value != "0")
    {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            tauri::async_runtime::block_on(check(app.clone(), true));
            std::thread::sleep(CHECK_EVERY);
        }
    });
}
