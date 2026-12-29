//! What the window can ask of the engine. Each command is a few lines: the work is the engine's.
//!
//! A command that fails answers with the engine's [`Problem`] as it is (code, message, fix, subject, detail), which the
//! front end shows in its one way of showing errors.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clipkit_engine::adjust::Restyle;
use clipkit_engine::clips::{self, Rect};
use clipkit_engine::guess;
use clipkit_engine::library::{Library, VideoSummary};
use clipkit_engine::paths;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::results::{self, Results};
use clipkit_engine::runner::{FindOptions, JobView, Request};
use clipkit_engine::settings::{self, Settings};
use clipkit_engine::storage::{self, Freed, Usage};
use clipkit_engine::studio::{self, StyleChoice};
use clipkit_engine::setup::{self, ApiPreset, LocalModel, Thinking};
use clipkit_engine::speech::models;
use clipkit_engine::speech::sources::{self, Source};
use serde::Serialize;

use crate::cloud;
use crate::events::Event;
use crate::{blocking, problem, Core, Reply};

/// With object storage (Clipkit Cloud): brings back the video's files from the bucket when a screen is about to read them. Nothing otherwise.
fn restored(key: &str) -> Reply<()> {
    clipkit_engine::objects::before_job(Some(key)).map_err(problem)
}

/// The name a speech model's download goes by while it runs.
fn download_job(id: &str) -> String {
    format!("download:{id}")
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

impl Core {
    pub async fn app_info(&self) -> Reply<AppInfo> {
        Ok(AppInfo {
            home: paths::home(),
            models_folder: paths::speech_models_dir(),
            videos_folder: paths::videos_dir(),
            default_export_folder: clipkit_engine::export::batch::movies_folder(),
        })
    }

    pub async fn get_settings(&self) -> Reply<Settings> {
        Ok(settings::load())
    }

    pub async fn save_settings(&self, mut settings: Settings) -> Reply<Settings> {
        // Cloud: the export and music folders must be inside the person's own space.
        cloud::confine_folders(&mut settings)?;
        settings::save(&settings).map_err(problem)?;
        Ok(settings::load())
    }

    /// The music folder in use and how many songs it holds, in all and for each mood.
    pub async fn music_folder_status(&self) -> Reply<clipkit_engine::music::FolderStatus> {
        // Counting the songs reads the folder, so not on the caller's thread.
        blocking(|| clipkit_engine::music::folder_status(&paths::home()).map_err(problem)).await
    }

    /// The checklist's disk room and whether each program inside the app starts (a few seconds the first time).
    pub async fn health_check(&self) -> Reply<clipkit_engine::health::Health> {
        blocking(|| Ok(clipkit_engine::health::check())).await
    }

    /// Every way to turn speech into words, and whether each is ready (no internet needed).
    pub async fn speech_sources(&self) -> Reply<Vec<Source>> {
        // Asking the Keychain starts a program, so not on the caller's thread.
        blocking(|| Ok(sources::list())).await
    }

    /// Which thinking model works. With `live`, it is also asked one tiny question, which takes a few seconds.
    pub async fn check_thinking(&self, live: bool) -> Reply<Thinking> {
        blocking(move || Ok(setup::check_thinking(live))).await
    }

    /// Keeps a cloud speech key in the Keychain and asks the service whether it accepts it.
    pub async fn save_speech_key(&self, service: String, key: String) -> Reply<()> {
        cloud::operator_only("The speech service")?;
        // The key itself is never logged: only that one was saved, and for which service.
        blocking(move || {
            let saved = setup::save_speech_key(&service, &key).map_err(problem);
            tracing::info!(service, saved = saved.is_ok(), "speech key saved");
            saved
        })
        .await
    }

    pub async fn remove_speech_key(&self, service: String) -> Reply<bool> {
        cloud::operator_only("The speech service")?;
        blocking(move || {
            tracing::info!(service, "speech key removed");
            setup::remove_speech_key(&service).map_err(problem)
        })
        .await
    }

    /// Keeps an API key for one of the built-in AI services (Anthropic, Gemini, OpenRouter) and asks it whether it works.
    pub async fn save_ai_key(&self, service: String, key: String) -> Reply<()> {
        cloud::operator_only("The AI service")?;
        blocking(move || {
            // The key itself is never logged.
            let saved = setup::save_ai_key(&service, &key).map_err(problem);
            tracing::info!(service, saved = saved.is_ok(), "AI key saved");
            saved
        })
        .await
    }

    pub async fn remove_ai_key(&self, service: String) -> Reply<bool> {
        cloud::operator_only("The AI service")?;
        blocking(move || {
            tracing::info!(service, "AI key removed");
            setup::remove_ai_key(&service).map_err(problem)
        })
        .await
    }

    pub async fn api_presets(&self) -> Reply<Vec<&'static ApiPreset>> {
        Ok(setup::API_PRESETS.iter().collect())
    }

    pub async fn add_api_provider(&self, preset: String, model: Option<String>, key: String) -> Reply<()> {
        cloud::operator_only("The thinking service")?;
        blocking(move || {
            tracing::info!(preset, model, "thinking service added");
            setup::add_api_provider(&preset, model.as_deref(), &key).map_err(problem)
        })
        .await
    }

    pub async fn library(&self) -> Reply<Vec<LocalModel>> {
        Ok(setup::library())
    }

    /// Starts downloading a speech model, carrying on from a partial download. Returns at once; the download reports with
    /// `download` events.
    pub async fn download_model(&self, id: String) -> Reply<()> {
        cloud::operator_only("Speech models")?;
        let spec = models::find(&id).ok_or_else(|| Problem::new(Code::BadInput, "That speech model is not one the app knows."))?;
        let name = download_job(&id);
        let Some(cancel) = self.jobs.start(&name) else {
            return Ok(());
        };
        tracing::info!(model = spec.id, resume_from = spec.partial_bytes(), "model download started");
        let (host, jobs) = (self.host.clone(), self.jobs.clone());
        std::thread::spawn(move || {
            let download = |state, done, total, problem| {
                host.send(crate::events::CHANNEL, &Event::Download { id: spec.id.to_string(), state, done, total, problem })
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
            jobs.finish(&name);
        });
        Ok(())
    }

    /// Pauses a download, keeping what has arrived.
    pub async fn pause_download(&self, id: String) -> Reply<bool> {
        Ok(self.jobs.cancel(&download_job(&id)))
    }

    /// Deletes a speech model and any unfinished download of it.
    pub async fn remove_model(&self, id: String) -> Reply<bool> {
        cloud::operator_only("Speech models")?;
        let spec = models::find(&id).ok_or_else(|| Problem::new(Code::BadInput, "That speech model is not one the app knows."))?;
        self.jobs.cancel(&download_job(&id));
        spec.remove().map_err(problem)
    }

    /// The layouts, caption styles and categories for the menus.
    pub async fn choices(&self) -> Reply<results::Choices> {
        Ok(results::choices())
    }

    /// The Style Studio list: sections, groups and options with their status, reference reels and ready-made styles. The same file the engine reads.
    pub async fn style_catalog(&self, kind: Option<String>) -> Reply<studio::Served<'static>> {
        Ok(studio::served(kind.as_deref().unwrap_or("podcast")))
    }

    /// The options that cannot be picked with what is chosen now (a card with another frame...), each with why in plain words: the screen switches them off.
    pub async fn style_blocked(&self, choice: StyleChoice, kind: String) -> Reply<Vec<studio::Blocked>> {
        Ok(choice.blocked(&kind))
    }

    /// A clip of a video as the Style Studio screen draws it: the clip file, where its picture is, and how the frames of the list would place it: the plans the
    /// screen needs first, or, with `keys`, the plans it asks for (a frame picked later).
    /// Writes nothing; made from the clip's saved scan, so it takes a moment and no picture is cut.
    pub async fn studio_look(&self, key: String, clip: String, keys: Option<Vec<String>>) -> Reply<studio::Look> {
        blocking(move || {
            restored(&key)?;
            // The look is for the kind of video the library says this one is.
            let kind = Library::open().ok().and_then(|library| library.video(&key).ok().flatten()).and_then(|video| video.content_type).unwrap_or_else(|| "podcast".into());
            studio::look_for_video(&key, &clip, &kind, keys.as_deref()).map_err(problem)
        })
        .await
    }

    /// Where a clip's picture is and whether the screen can play it: what `studio_look` says of the picture, but at once, so that the copy of a picture the screen
    /// cannot play is started at the same time as the look is made.
    pub async fn studio_picture(&self, key: String, clip: String) -> Reply<studio::PictureFound> {
        blocking(move || {
            restored(&key)?;
            studio::picture_for_video(&key, &clip).map_err(problem)
        })
        .await
    }

    /// A small copy of a clip's picture that the screen can play, made now when it is not there (a few seconds): for a clip whose `studio_look` picture is not
    /// `playable` (AV1, a video file outside Clipkit's folder). Returns the same kind of picture, with the copy's file.
    pub async fn studio_preview_copy(&self, key: String, clip: String) -> Reply<studio::Picture> {
        blocking(move || {
            restored(&key)?;
            studio::preview_copy_for_video(&key, &clip).map_err(problem)
        })
        .await
    }

    /// One frame of a clip's picture as a small picture file, the one shown `at` seconds of the whole video, made now when it is not there (a fraction of a
    /// second): what the small stills of the Style Studio are drawn from. The file is in the video's work folder, which the screen may open.
    pub async fn studio_frame(&self, key: String, clip: String, at: f64) -> Reply<studio::Frame> {
        blocking(move || {
            restored(&key)?;
            studio::frame_for_video(&key, &clip, at).map_err(problem)
        })
        .await
    }

    /// Checks that `path` is a picture the screen may show (a logo or a background for the Style Studio preview): only a picture file.
    /// The desktop then lets its window open that one file; the web app shows only pictures inside its folders (see `GET /api/file`).
    pub fn check_picture(&self, path: &std::path::Path) -> Reply<()> {
        let path = &cloud::confine_path(path.to_path_buf())?;
        if !path.to_str().is_some_and(clips::is_picture_path) || !path.is_file() {
            return Err(Problem::new(Code::BadInput, "That is not a picture Clipkit can show.").fix("Pick a PNG, JPEG or WebP file."));
        }
        Ok(())
    }

    /// The style the person saved as their own for new videos, if any.
    pub async fn my_style(&self) -> Reply<Option<StyleChoice>> {
        Ok(studio::my_style(&paths::home()))
    }

    /// Saves a style choice as the person's own for new videos. Refused when it cannot be made; the earlier one stays.
    pub async fn save_my_style(&self, mut choice: StyleChoice) -> Reply<StyleChoice> {
        cloud::confine_choice(&mut choice)?;
        studio::save_my_style(&paths::home(), &choice).map_err(problem)
    }

    /// Forgets the saved style: new videos get the usual one again.
    pub async fn clear_my_style(&self) -> Reply<()> {
        studio::clear_my_style(&paths::home()).map_err(problem)
    }

    /// The app's guess for the Podcast / Gaming switch. Asks the site about a link, so not on the caller's thread.
    pub async fn guess_type(&self, input: String) -> Reply<String> {
        blocking(move || Ok(guess::content_type(&input).to_string())).await
    }

    /// What "Find clips" would cost in credits (Clipkit Cloud; `credits` is 0 everywhere else), shown on the button. Looks the video's length up,
    /// so not on the caller's thread.
    pub async fn estimate_job(&self, options: FindOptions) -> Reply<clipkit_engine::credits::Estimate> {
        blocking(move || Ok(clipkit_engine::credits::estimate(&Request::Find(options)))).await
    }

    /// "Find clips". Returns at once; the job reports with events.
    pub async fn find_clips(&self, mut options: FindOptions) -> Reply<JobView> {
        if let Some(subtitles) = options.subtitles.as_deref().filter(|path| !path.trim().is_empty()) {
            options.subtitles = Some(clipkit_engine::mode::confine_text(subtitles)?);
        }
        if let Some(choice) = options.studio.as_mut() {
            cloud::confine_choice(choice)?;
        }
        let runner = self.runner.clone();
        blocking(move || {
            // Cloud: a link must be a public website (this looks the name up, so it is done here, not on the caller's thread).
            clipkit_engine::mode::check_link(&options.input)?;
            // Cloud: a file must be one of the person's own (an upload).
            options.input = cloud::confine_input(&options.input)?;
            // "Auto": the kind is told from what the site says about the video (its title, channel, category and tags) or the file's name,
            // the same guess the Home screen shows. Settled here, off the caller's thread, so the job and its saved request have a real kind.
            if options.content_type == "auto" {
                options.content_type = guess::content_type(&options.input).to_string();
            }
            runner.submit(Request::Find(options)).map_err(problem)
        })
        .await
    }

    pub async fn list_videos(&self) -> Reply<Vec<VideoSummary>> {
        blocking(|| Library::open().and_then(|library| library.videos()).map_err(problem)).await
    }

    /// Every clip of every video, for the "My clips" page: read from the library alone, so it is quick.
    pub async fn list_clips(&self) -> Reply<Vec<clipkit_engine::results::ClipListing>> {
        blocking(|| clipkit_engine::results::all_clips().map_err(problem)).await
    }

    /// A past (or running) video with its clips, from the library, with no new transcript.
    pub async fn open_video(&self, key: String) -> Reply<Results> {
        let runner = self.runner.clone();
        blocking(move || runner.results(&key).map_err(problem)).await
    }

    /// The job running now, or waiting: asked when the app opens, to carry on showing it.
    pub async fn current_job(&self) -> Reply<Option<JobView>> {
        Ok(self.runner.current())
    }

    /// Whether any video job is running or waiting in a line (a server uses it to tell a gateway not to stop it).
    pub fn busy(&self) -> bool {
        !self.runner.line().is_empty()
    }

    /// Every job that has not ended, being worked on or waiting in a line, oldest first: the list on Home.
    pub async fn job_line(&self) -> Reply<Vec<JobView>> {
        Ok(self.runner.line())
    }

    /// This computer in a line, and what "Videos made at the same time: Auto" means on it.
    pub async fn this_mac(&self) -> Reply<clipkit_engine::machine::ThisMac> {
        // The first asking looks the machine up, which takes a moment: not on the caller's thread.
        blocking(|| Ok(clipkit_engine::machine::describe())).await
    }

    /// How each phase of a video's last job went (time, memory, heat), as lines of plain text; none when it was not measured.
    pub async fn run_details(&self, key: String) -> Reply<Vec<String>> {
        Ok(clipkit_engine::stats::run_details(&key))
    }

    pub async fn get_job(&self, id: i64) -> Reply<Option<JobView>> {
        Ok(self.runner.job(id))
    }

    pub async fn cancel_job(&self, id: i64) -> Reply<bool> {
        Ok(self.runner.cancel(id))
    }

    pub async fn set_ticks(&self, key: String, ids: Vec<String>) -> Reply<()> {
        blocking(move || Library::open().and_then(|library| library.set_ticks(&key, &ids)).map_err(problem)).await
    }

    pub async fn restyle(&self, key: String, mut options: Restyle) -> Reply<JobView> {
        if let Some(choice) = options.studio.as_mut() {
            cloud::confine_choice(choice)?;
        }
        self.runner.submit(Request::Restyle { video: key, change: options }).map_err(problem)
    }

    pub async fn show_more(&self, key: String) -> Reply<JobView> {
        self.runner.submit(Request::More { video: key }).map_err(problem)
    }

    /// The facecam box (pixels of the video), or none for "use the full frame on blur".
    pub async fn set_camera(&self, key: String, rect: Option<Rect>) -> Reply<JobView> {
        self.runner.submit(Request::Camera { video: key, rect }).map_err(problem)
    }

    pub async fn export_clips(&self, key: String, ids: Vec<String>, size: String) -> Reply<JobView> {
        self.runner.submit(Request::Export { video: key, ids, size }).map_err(problem)
    }

    /// Where an export of this video's clips would go, and why it cannot when the folder cannot be saved in.
    pub async fn export_place(&self, key: String) -> Reply<results::ExportPlace> {
        // Trying the folder touches the disk, which can be a slow outside one.
        blocking(move || results::export_place(&key).map_err(problem)).await
    }

    pub async fn transcript_text(&self, key: String) -> Reply<String> {
        blocking(move || results::transcript_text(&key).map_err(problem)).await
    }

    /// The Instagram cover of one clip, made now when it is not yet (a few seconds) or the clip changed since. Returns where the picture is.
    /// One at a time: a screen of clips asks for all of theirs together, and each looks at twenty frames of the video.
    pub async fn make_cover(&self, key: String, clip: String) -> Reply<PathBuf> {
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        blocking(move || {
            let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|taken| taken.into_inner());
            restored(&key)?;
            results::make_cover(&key, &clip).map_err(problem)
        })
        .await
    }

    /// Saves the cover of one clip as the file `dest`, which the person chose in the save dialog (desktop only).
    pub async fn save_cover(&self, key: String, clip: String, dest: PathBuf) -> Reply<()> {
        // Cloud: the picture is downloaded from the page, never written to a place of the server's disk.
        clipkit_engine::mode::not_in_cloud("Saving a cover to a folder")?;
        blocking(move || results::save_cover(&key, &clip, &dest).map_err(problem)).await
    }

    /// A quick look at one clip as it is now (a small video made in a second or two, from the clip file; see the engine's `preview`):
    /// for the editing loop. Asked for again after every edit, it makes again only what the edit touched. `size` is 540, 720 or 1080.
    pub async fn render_preview(&self, key: String, clip: String, size: Option<u32>) -> Reply<clipkit_engine::preview::Preview> {
        blocking(move || {
            restored(&key)?;
            clipkit_engine::preview::render_for_video(&key, &clip, size.map(|size| size.to_string()).as_deref(), &clipkit_engine::export::Cancel::default()).map_err(problem)
        })
        .await
    }

    /// The room Clipkit takes on this computer: all of it, and each video's, the biggest first, with what freeing each one up would give back.
    pub async fn storage_usage(&self) -> Reply<Usage> {
        blocking(|| storage::usage().map_err(problem)).await
    }

    /// Deletes a video: its downloaded picture and sound, transcript, clips and previews inside Clipkit. Finished clips in the export
    /// folder stay. Refused while a job is working on the video, so the screen offers to stop it first.
    pub async fn delete_video(&self, key: String) -> Reply<Freed> {
        self.chats.close_for(&key)?;
        let runner = self.runner.clone();
        blocking(move || runner.delete_video(&key).map_err(problem)).await
    }

    /// Frees the big downloaded picture and the temporary pieces of a video and keeps its clips and previews.
    pub async fn free_up_video(&self, key: String) -> Reply<Freed> {
        self.chats.close_for(&key)?;
        let runner = self.runner.clone();
        blocking(move || runner.free_up_video(&key).map_err(problem)).await
    }

    /// Deletes every video last worked on more than `days` days ago, except any being worked on now.
    pub async fn delete_old_videos(&self, days: u32) -> Reply<Freed> {
        if let Some(open) = self.chats.open_key() {
            let old = storage::older_than(days, clipkit_engine::library::now()).map_err(problem)?;
            if old.iter().any(|video| video.key == open) {
                self.chats.close_for(&open)?;
            }
        }
        let runner = self.runner.clone();
        blocking(move || runner.delete_videos_older_than(days).map_err(problem)).await
    }
}
