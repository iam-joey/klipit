//! What the window can ask of the engine. Each command is a few lines: the work is the engine's.
//!
//! A command that fails answers with the engine's [`Problem`] as it is (code, message, fix, subject, detail), which the
//! front end shows in its one way of showing errors.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::settings::{self, Settings};
use clipkit_engine::setup::{self, ApiPreset, LocalModel, Thinking};
use clipkit_engine::speech::sources::{self, Source};
use clipkit_engine::speech::models;
use clipkit_engine::{make, paths};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::events::{send, Event};
use crate::jobs::Jobs;

pub type Reply<T> = Result<T, Problem>;

fn problem(error: anyhow::Error) -> Problem {
    Problem::of(&error)
}

/// The name a speech model's download goes by while it runs.
fn download_job(id: &str) -> String {
    format!("download:{id}")
}

/// Runs slow work off the window's thread.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Reply<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| Problem::new(Code::Unexpected, "Something went wrong inside the app.").detail(error.to_string()))?
}

#[derive(Serialize)]
pub struct AppInfo {
    /// Where the settings and everything the app downloads are kept.
    pub home: PathBuf,
    pub models_folder: PathBuf,
    pub videos_folder: PathBuf,
    /// Where finished videos go when no other folder is chosen.
    pub default_export_folder: PathBuf,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        home: paths::home(),
        models_folder: paths::speech_models_dir(),
        videos_folder: paths::videos_dir(),
        default_export_folder: clipkit_engine::export::batch::movies_folder(),
    }
}

#[tauri::command]
pub fn get_settings() -> Settings {
    settings::load()
}

#[tauri::command]
pub fn save_settings(settings: Settings) -> Reply<Settings> {
    settings::save(&settings).map_err(problem)?;
    Ok(settings::load())
}

/// Every way to turn speech into words, and whether each is ready (no internet needed).
#[tauri::command]
pub async fn speech_sources() -> Reply<Vec<Source>> {
    // Asking the Keychain starts a program, so not on the window's thread.
    blocking(|| Ok(sources::list())).await
}

/// Which thinking model works. With `live`, it is also asked one tiny question, which takes a few seconds.
#[tauri::command]
pub async fn check_thinking(live: bool) -> Reply<Thinking> {
    blocking(move || Ok(setup::check_thinking(live))).await
}

/// Keeps a cloud speech key in the Keychain and asks the service whether it accepts it.
#[tauri::command]
pub async fn save_speech_key(service: String, key: String) -> Reply<()> {
    blocking(move || setup::save_speech_key(&service, &key).map_err(problem)).await
}

#[tauri::command]
pub async fn remove_speech_key(service: String) -> Reply<bool> {
    blocking(move || setup::remove_speech_key(&service).map_err(problem)).await
}

#[tauri::command]
pub fn api_presets() -> Vec<&'static ApiPreset> {
    setup::API_PRESETS.iter().collect()
}

#[tauri::command]
pub async fn add_api_provider(preset: String, model: Option<String>, key: String) -> Reply<()> {
    blocking(move || setup::add_api_provider(&preset, model.as_deref(), &key).map_err(problem)).await
}

#[tauri::command]
pub fn library() -> Vec<LocalModel> {
    setup::library()
}

/// Starts downloading a speech model, carrying on from a partial download. Returns at once; the download reports with
/// `download` events.
#[tauri::command]
pub fn download_model(app: AppHandle, jobs: State<Jobs>, id: String) -> Reply<()> {
    let spec = models::find(&id).ok_or_else(|| Problem::new(Code::BadInput, "That speech model is not one the app knows."))?;
    let name = download_job(&id);
    let Some(cancel) = jobs.start(&name) else { return Ok(()) };
    std::thread::spawn(move || {
        let download = |state, done, total, problem| send(&app, &Event::Download { id: spec.id.to_string(), state, done, total, problem });
        // The size the server gave once it has, the catalogue's rough one until then.
        let mut size = u64::from(spec.approx_mb) * 1_000_000;
        download("running", spec.partial_bytes(), size, None);
        let mut sent = Instant::now();
        let result = spec.download_until(&cancel, &mut |done, total| {
            size = total;
            // The bar needs a few messages a second, not one for every chunk.
            if sent.elapsed() >= Duration::from_millis(200) || done == total {
                sent = Instant::now();
                download("running", done, total, None);
            }
        });
        let kept = spec.partial_bytes();
        match result {
            Ok(_) => download("done", size, size, None),
            Err(error) => match problem(error) {
                stopped if stopped.code == Code::Cancelled => download("paused", kept, size, None),
                failed => download("failed", kept, size, Some(failed)),
            },
        }
        app.state::<Jobs>().finish(&name);
    });
    Ok(())
}

/// Pauses a download, keeping what has arrived.
#[tauri::command]
pub fn pause_download(jobs: State<Jobs>, id: String) -> bool {
    jobs.cancel(&download_job(&id))
}

/// Deletes a speech model and any unfinished download of it.
#[tauri::command]
pub fn remove_model(jobs: State<Jobs>, id: String) -> Reply<bool> {
    let spec = models::find(&id).ok_or_else(|| Problem::new(Code::BadInput, "That speech model is not one the app knows."))?;
    jobs.cancel(&download_job(&id));
    spec.remove().map_err(problem)
}

/// Opens Terminal with the sign-in for a thinking model typed in and running.
#[tauri::command]
pub async fn open_sign_in(id: String) -> Reply<()> {
    blocking(move || setup::open_sign_in(&id).map_err(problem)).await
}

/// Opens a web page in the person's browser. Only web addresses.
#[tauri::command]
pub fn open_url(url: String) -> Reply<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(Problem::new(Code::BadInput, "Only web addresses can be opened.").detail(url));
    }
    open_with_mac(&[url.as_ref()])
}

/// Shows a folder or file in Finder.
#[tauri::command]
pub fn show_in_finder(path: PathBuf) -> Reply<()> {
    // A folder that is not there yet is made first, so that Finder has something to show.
    if path.extension().is_none() {
        let _ = std::fs::create_dir_all(&path);
    }
    open_with_mac(&[path.as_os_str()])
}

/// Hands `args` to the Mac's `open` program.
fn open_with_mac(args: &[&OsStr]) -> Reply<()> {
    let output = std::process::Command::new("/usr/bin/open").args(args).output().map_err(|error| Problem::new(Code::Unexpected, "Could not open that.").detail(error.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Problem::new(Code::Unexpected, "Could not open that.").detail(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

/// Starts making clips from a video link or file, with what the settings say. Returns at once and reports with `video`
/// events; `cancel_job` with the returned name stops it.
#[tauri::command]
pub fn start_video(app: AppHandle, jobs: State<Jobs>, input: String) -> Reply<String> {
    let input = input.trim().to_string();
    if input.is_empty() {
        return Err(Problem::new(Code::BadInput, "There is no video link yet.").fix("Paste a video link, or choose a video file."));
    }
    let name = format!("video:{input}");
    let Some(cancel) = jobs.start(&name) else {
        return Err(Problem::new(Code::BadInput, "That video is already being made."));
    };
    let job = name.clone();
    std::thread::spawn(move || {
        let video = Video { app, job };
        // The speech and thinking models chosen in the settings are followed by the engine itself.
        let options = make::Options { sounds_on: settings::load().sounds_on, ..Default::default() };
        let phase = |number: usize| make::PHASES.get(number.wrapping_sub(1)).copied();
        let mut shown = 0;
        let result = make::run(&input, &options, &cancel, &mut |event| match event {
            make::Event::Starting { number } => video.say("starting", Some(number), phase(number), None),
            make::Event::Finished { number, note, .. } => video.say("finished", Some(number), phase(number), Some(note)),
            make::Event::Working(note) => video.say("working", None, None, Some(note)),
            make::Event::Export(event) => video.export(event, &mut shown),
        });
        match result {
            Ok(made) => video.say("done", None, None, Some(made.folder.display().to_string())),
            Err(error) => match problem(error) {
                stopped if stopped.code == Code::Cancelled => video.say("cancelled", None, None, None),
                failed => video.failed(failed),
            },
        }
        video.app.state::<Jobs>().finish(&video.job);
    });
    Ok(name)
}

/// Tells the window how one video is going.
struct Video {
    app: AppHandle,
    job: String,
}

impl Video {
    fn send(&self, state: &'static str, number: Option<usize>, phase: Option<&'static str>, note: Option<String>, fraction: Option<f64>, problem: Option<Problem>) {
        send(&self.app, &Event::Video { job: self.job.clone(), state, number, phase, note, fraction, problem });
    }

    fn say(&self, state: &'static str, number: Option<usize>, phase: Option<&'static str>, note: Option<String>) {
        self.send(state, number, phase, note, None, None);
    }

    fn failed(&self, problem: Problem) {
        self.send("failed", None, None, None, None, Some(problem));
    }

    /// `shown` is the last whole percent of a render that was sent, so the bar gets a message for each percent, not for each frame.
    fn export(&self, event: clipkit_engine::export::batch::Event, shown: &mut u32) {
        use clipkit_engine::export::batch::Event::*;
        let note = match event {
            Starting { number, of, id, .. } => format!("video {number} of {of}: {id}"),
            Mixing => "mixing the sound".into(),
            Finished(done) => format!("finished {}", done.id),
            Fetching(_) => "downloading a bigger picture".into(),
            Rendering(progress) => {
                let percent = (progress.fraction() * 100.0) as u32;
                if percent != *shown {
                    *shown = percent;
                    self.send("working", None, None, None, Some(progress.fraction()), None);
                }
                return;
            }
        };
        *shown = 0;
        self.say("working", None, None, Some(note));
    }
}

/// Stops a download or a video by the name it was started under.
#[tauri::command]
pub fn cancel_job(jobs: State<Jobs>, name: String) -> bool {
    jobs.cancel(&name)
}
