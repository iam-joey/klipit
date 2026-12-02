//! What the window can ask of the engine. Each command is a few lines: the work is the engine's.
//!
//! A command that fails answers with the engine's [`Problem`] as it is (code, message, fix, subject, detail), which the
//! front end shows in its one way of showing errors.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clipkit_engine::adjust::Restyle;
use clipkit_engine::clips::{self, Rect};
use clipkit_engine::guess;
use clipkit_engine::library::{Library, VideoSummary};
use clipkit_engine::paths;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::results::{self, Results};
use clipkit_engine::runner::{FindOptions, JobView, Request, Runner};
use clipkit_engine::settings::{self, Settings};
use clipkit_engine::storage::{self, Freed, Usage};
use clipkit_engine::studio::{self, StyleChoice};
use clipkit_engine::setup::{self, ApiPreset, LocalModel, Thinking};
use clipkit_engine::speech::models;
use clipkit_engine::speech::sources::{self, Source};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::chat::Chats;
use crate::events::{send, Event};
use crate::guard;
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
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Reply<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| {
            Problem::new(Code::Unexpected, "Something went wrong inside the app.")
                .detail(error.to_string())
        })?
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

/// The music folder in use and how many songs it holds, in all and for each mood.
#[tauri::command]
pub async fn music_folder_status() -> Reply<clipkit_engine::music::FolderStatus> {
    // Counting the songs reads the folder, so not on the window's thread.
    blocking(|| clipkit_engine::music::folder_status(&paths::home()).map_err(problem)).await
}

/// The checklist's disk room and whether each program inside the app starts (a few seconds the first time).
#[tauri::command]
pub async fn health_check() -> Reply<clipkit_engine::health::Health> {
    blocking(|| Ok(clipkit_engine::health::check())).await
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
    // The key itself is never logged: only that one was saved, and for which service.
    blocking(move || {
        let saved = setup::save_speech_key(&service, &key).map_err(problem);
        tracing::info!(service, saved = saved.is_ok(), "speech key saved");
        saved
    })
    .await
}

#[tauri::command]
pub async fn remove_speech_key(service: String) -> Reply<bool> {
    blocking(move || {
        tracing::info!(service, "speech key removed");
        setup::remove_speech_key(&service).map_err(problem)
    })
    .await
}

#[tauri::command]
pub fn api_presets() -> Vec<&'static ApiPreset> {
    setup::API_PRESETS.iter().collect()
}

#[tauri::command]
pub async fn add_api_provider(preset: String, model: Option<String>, key: String) -> Reply<()> {
    blocking(move || {
        tracing::info!(preset, model, "thinking service added");
        setup::add_api_provider(&preset, model.as_deref(), &key).map_err(problem)
    })
    .await
}

#[tauri::command]
pub fn library() -> Vec<LocalModel> {
    setup::library()
}

/// Starts downloading a speech model, carrying on from a partial download. Returns at once; the download reports with
/// `download` events.
#[tauri::command]
pub fn download_model(app: AppHandle, jobs: State<Jobs>, id: String) -> Reply<()> {
    let spec = models::find(&id).ok_or_else(|| {
        Problem::new(
            Code::BadInput,
            "That speech model is not one the app knows.",
        )
    })?;
    let name = download_job(&id);
    let Some(cancel) = jobs.start(&name) else {
        return Ok(());
    };
    tracing::info!(
        model = spec.id,
        resume_from = spec.partial_bytes(),
        "model download started"
    );
    std::thread::spawn(move || {
        let download = |state, done, total, problem| {
            send(
                &app,
                &Event::Download {
                    id: spec.id.to_string(),
                    state,
                    done,
                    total,
                    problem,
                },
            )
        };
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
            Ok(_) => {
                tracing::info!(model = spec.id, bytes = size, "model download done");
                download("done", size, size, None)
            }
            Err(error) => match problem(error) {
                stopped if stopped.code == Code::Cancelled => {
                    tracing::info!(model = spec.id, bytes = kept, "model download paused");
                    download("paused", kept, size, None)
                }
                failed => {
                    tracing::error!(model = spec.id, bytes = kept, code = ?failed.code, "model download failed: {}", failed.message);
                    download("failed", kept, size, Some(failed))
                }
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
    let spec = models::find(&id).ok_or_else(|| {
        Problem::new(
            Code::BadInput,
            "That speech model is not one the app knows.",
        )
    })?;
    jobs.cancel(&download_job(&id));
    spec.remove().map_err(problem)
}

/// Opens Terminal with the sign-in for a thinking model typed in and running.
#[tauri::command]
pub async fn open_sign_in(id: String) -> Reply<()> {
    blocking(move || setup::open_sign_in(&id).map_err(problem)).await
}

/// Opens a web page in the person's browser. Only secure web addresses (see `guard`).
#[tauri::command]
pub fn open_url(url: String) -> Reply<()> {
    guard::check_web_address(&url)?;
    tracing::info!(
        host = clipkit_engine::logging::host_of(&url),
        "opening a web page"
    );
    open_with_mac(&[url.as_ref()])
}

/// Shows a folder or file in Finder. A folder is opened; a file is only revealed, never opened (`open` runs a script and starts an
/// app), and only the app's own folders are ever made (see `guard::finder_plan`).
#[tauri::command]
pub fn show_in_finder(path: PathBuf) -> Reply<()> {
    let roots = [
        paths::home(),
        settings::load().export_folder(),
        clipkit_engine::export::batch::movies_folder(),
    ];
    let plan = guard::finder_plan(&path, &roots)?;
    // A folder that is not there yet is made first, so that Finder has something to show.
    if plan.create {
        let _ = std::fs::create_dir_all(&path);
    }
    if plan.reveal {
        open_with_mac(&["-R".as_ref(), path.as_os_str()])
    } else {
        open_with_mac(&[path.as_os_str()])
    }
}

/// Hands `args` to the Mac's `open` program.
pub(crate) fn open_with_mac(args: &[&OsStr]) -> Reply<()> {
    let output = std::process::Command::new("/usr/bin/open")
        .args(args)
        .output()
        .map_err(|error| {
            Problem::new(Code::Unexpected, "Could not open that.").detail(error.to_string())
        })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Problem::new(Code::Unexpected, "Could not open that.")
            .detail(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

/// Every question the window asks about videos and their clips goes to the engine's runner and library; each answer is a
/// few lines. The runner reports back with `job`, `clip`, `transcript` and `camera` events (clipkit_engine::runner::Event).

/// The layouts, caption styles and categories for the menus.
#[tauri::command]
pub fn choices() -> results::Choices {
    results::choices()
}

/// The Style Studio list: sections, groups and options with their status, reference reels and ready-made styles. The same file the engine reads.
#[tauri::command]
pub fn style_catalog(kind: Option<String>) -> studio::Served<'static> {
    studio::served(kind.as_deref().unwrap_or("podcast"))
}

/// The options that cannot be picked with what is chosen now (a card with another frame...), each with why in plain words: the window switches them off.
#[tauri::command]
pub fn style_blocked(choice: StyleChoice, kind: String) -> Vec<studio::Blocked> {
    choice.blocked(&kind)
}

/// A clip of a video as the Style Studio screen draws it: the clip file, where its picture is, and how the frames of the list would place it: the plans the
/// window needs first, or, with `keys`, the plans it asks for (a frame picked later).
/// Writes nothing; made from the clip's saved scan, so it takes a moment and no picture is cut.
#[tauri::command]
pub async fn studio_look(key: String, clip: String, keys: Option<Vec<String>>) -> Reply<studio::Look> {
    blocking(move || {
        // The look is for the kind of video the library says this one is.
        let kind = clipkit_engine::library::Library::open().ok().and_then(|library| library.video(&key).ok().flatten()).and_then(|video| video.content_type).unwrap_or_else(|| "podcast".into());
        studio::look_for_video(&key, &clip, &kind, keys.as_deref()).map_err(problem)
    })
    .await
}

/// Where a clip's picture is and whether the window can play it: what `studio_look` says of the picture, but at once, so that the copy of a picture the window
/// cannot play is started at the same time as the look is made.
#[tauri::command]
pub async fn studio_picture(key: String, clip: String) -> Reply<studio::PictureFound> {
    blocking(move || studio::picture_for_video(&key, &clip).map_err(problem)).await
}

/// A small copy of a clip's picture that the window can play, made now when it is not there (a few seconds): for a clip whose `studio_look` picture is not
/// `playable` (AV1, a video file outside Clipkit's folder). Returns the same kind of picture, with the copy's file.
#[tauri::command]
pub async fn studio_preview_copy(key: String, clip: String) -> Reply<studio::Picture> {
    blocking(move || studio::preview_copy_for_video(&key, &clip).map_err(problem)).await
}

/// One frame of a clip's picture as a small picture file, the one shown `at` seconds of the whole video, made now when it is not there (a fraction of a
/// second): what the small stills of the Style Studio are drawn from. The file is in the video's work folder, which the window may open.
#[tauri::command]
pub async fn studio_frame(key: String, clip: String, at: f64) -> Reply<studio::Frame> {
    blocking(move || studio::frame_for_video(&key, &clip, at).map_err(problem)).await
}

/// Lets the window show a picture the person chose (a logo or a background for the Style Studio preview): only a picture file, only that file.
#[tauri::command]
pub fn allow_picture(app: AppHandle, path: PathBuf) -> Reply<()> {
    if !path.to_str().is_some_and(clips::is_picture_path) || !path.is_file() {
        return Err(Problem::new(Code::BadInput, "That is not a picture Clipkit can show.").fix("Pick a PNG, JPEG or WebP file."));
    }
    app.asset_protocol_scope().allow_file(&path).map_err(|error| Problem::new(Code::Unexpected, "The picture could not be opened.").detail(error.to_string()))
}

/// The style the person saved as their own for new videos, if any.
#[tauri::command]
pub fn my_style() -> Option<StyleChoice> {
    studio::my_style(&paths::home())
}

/// Saves a style choice as the person's own for new videos. Refused when it cannot be made; the earlier one stays.
#[tauri::command]
pub fn save_my_style(choice: StyleChoice) -> Reply<StyleChoice> {
    studio::save_my_style(&paths::home(), &choice).map_err(problem)
}

/// Forgets the saved style: new videos get the usual one again.
#[tauri::command]
pub fn clear_my_style() -> Reply<()> {
    studio::clear_my_style(&paths::home()).map_err(problem)
}

/// The app's guess for the Podcast / Gaming switch. Asks the site about a link, so not on the window's thread.
#[tauri::command]
pub async fn guess_type(input: String) -> Reply<String> {
    blocking(move || Ok(guess::content_type(&input).to_string())).await
}

/// "Find clips". Returns at once; the job reports with events.
#[tauri::command]
pub async fn find_clips(runner: State<'_, Runner>, mut options: FindOptions) -> Reply<JobView> {
    let runner = runner.inner().clone();
    blocking(move || {
        // "Auto": the kind is told from what the site says about the video (its title, channel, category and tags) or the file's name,
        // the same guess the Home screen shows. Settled here, off the window's thread, so the job and its saved request have a real kind.
        if options.content_type == "auto" {
            options.content_type = guess::content_type(&options.input).to_string();
        }
        runner.submit(Request::Find(options)).map_err(problem)
    })
    .await
}

#[tauri::command]
pub async fn list_videos() -> Reply<Vec<VideoSummary>> {
    blocking(|| {
        Library::open()
            .and_then(|library| library.videos())
            .map_err(problem)
    })
    .await
}

/// A past (or running) video with its clips, from the library, with no new transcript.
#[tauri::command]
pub async fn open_video(runner: State<'_, Runner>, key: String) -> Reply<Results> {
    let runner = runner.inner().clone();
    blocking(move || runner.results(&key).map_err(problem)).await
}

/// The job running now, or waiting: asked when the app opens, to carry on showing it.
#[tauri::command]
pub fn current_job(runner: State<Runner>) -> Option<JobView> {
    runner.current()
}

/// Every job that has not ended, being worked on or waiting in a line, oldest first: the list on Home.
#[tauri::command]
pub fn job_line(runner: State<Runner>) -> Vec<JobView> {
    runner.line()
}

/// This Mac in a line, and what "Videos made at the same time: Auto" means on it.
#[tauri::command]
pub async fn this_mac() -> clipkit_engine::machine::ThisMac {
    // The first asking looks the Mac up, which takes a moment: not on the window's thread.
    tauri::async_runtime::spawn_blocking(clipkit_engine::machine::describe)
        .await
        .expect("the Mac can be described")
}

/// How each phase of a video's last job went (time, memory, heat), as lines of plain text; none when it was not measured.
#[tauri::command]
pub fn run_details(key: String) -> Vec<String> {
    clipkit_engine::stats::run_details(&key)
}

#[tauri::command]
pub fn get_job(runner: State<Runner>, id: i64) -> Option<JobView> {
    runner.job(id)
}

#[tauri::command]
pub fn cancel_job(runner: State<Runner>, id: i64) -> bool {
    runner.cancel(id)
}

#[tauri::command]
pub async fn set_ticks(key: String, ids: Vec<String>) -> Reply<()> {
    blocking(move || {
        Library::open()
            .and_then(|library| library.set_ticks(&key, &ids))
            .map_err(problem)
    })
    .await
}

#[tauri::command]
pub fn restyle(runner: State<Runner>, key: String, options: Restyle) -> Reply<JobView> {
    runner
        .submit(Request::Restyle {
            video: key,
            change: options,
        })
        .map_err(problem)
}

#[tauri::command]
pub fn show_more(runner: State<Runner>, key: String) -> Reply<JobView> {
    runner.submit(Request::More { video: key }).map_err(problem)
}

/// The facecam box (pixels of the video), or none for "use the full frame on blur".
#[tauri::command]
pub fn set_camera(runner: State<Runner>, key: String, rect: Option<Rect>) -> Reply<JobView> {
    runner
        .submit(Request::Camera { video: key, rect })
        .map_err(problem)
}

#[tauri::command]
pub fn export_clips(
    runner: State<Runner>,
    key: String,
    ids: Vec<String>,
    size: String,
) -> Reply<JobView> {
    runner
        .submit(Request::Export {
            video: key,
            ids,
            size,
        })
        .map_err(problem)
}

/// Where an export of this video's clips would go, and why it cannot when the folder cannot be saved in.
#[tauri::command]
pub async fn export_place(key: String) -> Reply<results::ExportPlace> {
    // Trying the folder touches the disk, which can be a slow outside one.
    blocking(move || results::export_place(&key).map_err(problem)).await
}

#[tauri::command]
pub async fn transcript_text(key: String) -> Reply<String> {
    blocking(move || results::transcript_text(&key).map_err(problem)).await
}

/// The Instagram cover of one clip, made now when it is not yet (a few seconds) or the clip changed since. Returns where the picture is.
/// One at a time: a screen of clips asks for all of theirs together, and each looks at twenty frames of the video.
#[tauri::command]
pub async fn make_cover(key: String, clip: String) -> Reply<PathBuf> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    blocking(move || {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|taken| taken.into_inner());
        results::make_cover(&key, &clip).map_err(problem)
    })
    .await
}

/// Saves the cover of one clip as the file `dest`, which the person chose in the save dialog.
#[tauri::command]
pub async fn save_cover(key: String, clip: String, dest: PathBuf) -> Reply<()> {
    blocking(move || results::save_cover(&key, &clip, &dest).map_err(problem)).await
}

/// A quick look at one clip as it is now (a small video made in a second or two, from the clip file; see the engine's `preview`):
/// for the editing loop. Asked for again after every edit, it makes again only what the edit touched. `size` is 540, 720 or 1080.
#[tauri::command]
pub async fn render_preview(
    key: String,
    clip: String,
    size: Option<u32>,
) -> Reply<clipkit_engine::preview::Preview> {
    blocking(move || {
        clipkit_engine::preview::render_for_video(
            &key,
            &clip,
            size.map(|size| size.to_string()).as_deref(),
            &clipkit_engine::export::Cancel::default(),
        )
        .map_err(problem)
    })
    .await
}

/// The room Clipkit takes on this Mac: all of it, and each video's, the biggest first, with what freeing each one up would give back.
#[tauri::command]
pub async fn storage_usage() -> Reply<Usage> {
    blocking(|| storage::usage().map_err(problem)).await
}

/// Deletes a video: its downloaded picture and sound, transcript, clips and previews inside Clipkit. Finished clips in the export
/// folder stay. Refused while a job is working on the video, so the window offers to stop it first.
#[tauri::command]
pub async fn delete_video(runner: State<'_, Runner>, chats: State<'_, Chats>, key: String) -> Reply<Freed> {
    chats.close_for(&key)?;
    let runner = runner.inner().clone();
    blocking(move || runner.delete_video(&key).map_err(problem)).await
}

/// Frees the big downloaded picture and the temporary pieces of a video and keeps its clips and previews.
#[tauri::command]
pub async fn free_up_video(runner: State<'_, Runner>, chats: State<'_, Chats>, key: String) -> Reply<Freed> {
    chats.close_for(&key)?;
    let runner = runner.inner().clone();
    blocking(move || runner.free_up_video(&key).map_err(problem)).await
}

/// Deletes every video last worked on more than `days` days ago, except any being worked on now.
#[tauri::command]
pub async fn delete_old_videos(runner: State<'_, Runner>, chats: State<'_, Chats>, days: u32) -> Reply<Freed> {
    if let Some(open) = chats.open_key() {
        let old = storage::older_than(days, clipkit_engine::library::now()).map_err(problem)?;
        if old.iter().any(|video| video.key == open) {
            chats.close_for(&open)?;
        }
    }
    let runner = runner.inner().clone();
    blocking(move || runner.delete_videos_older_than(days).map_err(problem)).await
}
