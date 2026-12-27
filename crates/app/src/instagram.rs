//! Posting to Instagram: what the screen asks (log in, the connected accounts, a post), and the worker that carries the posts out.
//!
//! The work is `clipkit_instagram`'s. This file connects it to the screen (events, commands) and to the engine's runner, which exports the clip
//! that is about to be posted: the same export as the Export button, at full quality with the clip's current settings.
//!
//! `CLIPKIT_IG_PRACTICE` turns on the practice mode: a stand-in for Meta runs inside the app, the keys are kept in memory, and the whole flow
//! (login, accounts, cover, upload, publish) can be walked with nothing posted anywhere. A word after it (`cover`, `post`) makes the stand-in
//! fail in that way, to see what the window says.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::results;
use clipkit_engine::runner::{JobView, Request, Runner, StepId, StepState};
use clipkit_engine::library::JobState;
use clipkit_instagram::boost::Boosts;
use clipkit_instagram::boost_pick::{self, BoostPicks, Input as PickInput};
use clipkit_instagram::fake::{FakeMeta, Trouble};
use clipkit_instagram::lessons::{self, Input, Lessons};
use clipkit_instagram::queue::{ClipFacts, ExportIssue, Exported, Exporter, NewPost, Post, Queue, State as PostState, Worker};
use clipkit_instagram::secrets::{Keychain, Memory, SecretStore};
use clipkit_instagram::service::{Account, Instagram, LoginPage, Status, WebLogin};
use clipkit_instagram::stats::{PostStats, Round, Stats, StatsWorker};

use crate::events::{Event, Host};
use crate::{blocking, guard, problem, Core, Reply};

/// Everything the commands need.
pub(crate) struct Posting {
    pub(crate) instagram: Arc<Instagram>,
    pub(crate) queue: Arc<Queue>,
    worker: Arc<Worker>,
    /// How each posted Reel is doing, and the background asking that keeps it up to date.
    pub(crate) stats: Arc<Stats>,
    stats_worker: Arc<StatsWorker>,
    /// Running posted reels as paid ads (see `boost.rs`), only after the person sets Boost up.
    pub(crate) boosts: Arc<Boosts>,
    /// The practice mode's stand-in for Meta, kept alive for as long as the app runs.
    _fake: Option<FakeMeta>,
    /// The background threads: the posts, the readings (and boosts' one-time recovery), by name.
    threads: Vec<(&'static str, std::thread::JoinHandle<()>)>,
}

pub(crate) const CONNECT_JOB: &str = "instagram-connect";

/// Exports a clip through the runner, as the Export button does, and says where its files are.
struct RunnerExporter(Runner);

impl Exporter for RunnerExporter {
    fn export(&self, video_key: &str, clip_id: &str, progress: &dyn Fn(f64)) -> Result<Exported, ExportIssue> {
        let failed = |problem: &Problem| ExportIssue::Failed(match &problem.fix {
            Some(fix) => format!("{} {fix}", problem.message),
            None => problem.message.clone(),
        });
        let size = results::post_size(video_key).map_err(|error| failed(&problem(error)))?;
        let job = match self.0.submit(Request::Export { video: video_key.to_string(), ids: vec![clip_id.to_string()], size }) {
            Ok(job) => job,
            Err(error) => {
                let problem = Problem::of(&error);
                return Err(if problem.message.contains("already being worked on") {
                    ExportIssue::Busy("This video is being worked on; the post waits for that to finish.".into())
                } else {
                    failed(&problem)
                });
            }
        };
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let view = self.0.job(job.id);
            if let Some(fraction) = view.as_ref().and_then(export_fraction) {
                progress(fraction);
            }
            match view {
                Some(view) if view.state == JobState::Done => break,
                Some(view) if view.state == JobState::Failed => {
                    return Err(view.problem.as_ref().map_or_else(|| ExportIssue::Failed("The clip could not be exported.".into()), failed));
                }
                Some(view) if view.state == JobState::Cancelled => return Err(ExportIssue::Failed("The export was stopped, so the clip was not posted.".into())),
                None => return Err(ExportIssue::Failed("The export was lost.".into())),
                _ => {}
            }
        }
        let files = results::post_files(video_key, clip_id).map_err(|error| failed(&problem(error)))?;
        Ok(Exported { file: files.file, cover: files.cover, cover_frame_ms: (files.cover_second * 1000.0).round() as u64 })
    }

    fn recipe(&self, video_key: &str, clip_id: &str) -> Option<ClipFacts> {
        results::clip_facts(video_key, clip_id).ok()
    }
}

/// How far an export job is, from 0 to 1: the bar of its rendering step, which is the one the Export button shows. None before it has begun.
fn export_fraction(view: &JobView) -> Option<f64> {
    let step = view.steps.iter().find(|step| step.id == StepId::Rendering)?;
    match step.state {
        StepState::Done => Some(1.0),
        StepState::Running => step.fraction,
        StepState::Waiting => None,
    }
}

/// Starts the posting worker. Called once, when the app opens: what a closed app left half done is sorted out first.
pub(crate) fn start(host: &Host, runner: Runner, web: Option<WebLogin>) -> Posting {
    let practice = std::env::var("CLIPKIT_IG_PRACTICE").ok().filter(|word| !word.trim().is_empty());
    let (instagram, fake): (Instagram, Option<FakeMeta>) = match &practice {
        Some(word) => {
            let fake = FakeMeta::start_with(Trouble::from_word(word.trim()));
            // Slow enough that the progress bar can be watched: Instagram "processes" for a few polls and "publish" takes a moment.
            fake.slow_processing(5);
            fake.slow_publish(Duration::from_millis(1500));
            // Meta's review of a boosted ad ends after a few looks, so that "in review" turns into "running".
            fake.approve_ads_after(1);
            let secrets: Arc<dyn SecretStore> = Arc::new(Memory::default());
            tracing::warn!("instagram: PRACTICE MODE, nothing is posted");
            (Instagram::practice(&fake.base, secrets), Some(fake))
        }
        None => (Instagram::new(Arc::new(Keychain)), None),
    };
    // The web app: Facebook sends the browser back to `/instagram/callback` of the server, which answers it in this process.
    let instagram = match web {
        Some(web) => instagram.with_web(web),
        None => instagram,
    };
    let instagram = Arc::new(instagram);
    let queue = Arc::new(Queue::open(practice.is_some()));
    let handle = host.clone();
    queue.on_change(move |post| handle.send(crate::events::CHANNEL, &Event::Instagram { post: post.clone() }));
    let worker = Arc::new(Worker::new(queue.clone(), instagram.clone(), Arc::new(RunnerExporter(runner))));
    let running = worker.clone();
    let posts_thread = std::thread::Builder::new().name("instagram-posts".into()).spawn(move || running.run()).expect("a thread");
    let stats = Arc::new(Stats::open(practice.is_some()));
    let boosts = Arc::new(Boosts::open(instagram.clone(), queue.clone(), practice.is_some()));
    let recovering = boosts.clone();
    let recover_thread = std::thread::Builder::new().name("instagram-boost-recover".into()).spawn(move || recovering.recover()).expect("a thread");
    let stats_worker = Arc::new(StatsWorker::new(stats.clone(), queue.clone(), instagram.clone()).with_boosts(boosts.clone()));
    let asking = stats_worker.clone();
    let stats_thread = std::thread::Builder::new().name("instagram-stats".into()).spawn(move || asking.run()).expect("a thread");
    let threads = vec![("instagram-posts", posts_thread), ("instagram-boost-recover", recover_thread), ("instagram-stats", stats_thread)];
    Posting { instagram, queue, worker, stats, stats_worker, boosts, _fake: fake, threads }
}

impl Posting {
    /// The names of the background threads that are still going (the posts and the readings run for as long as the app does).
    pub(crate) fn running(&self) -> Vec<&'static str> {
        self.threads.iter().filter(|(_, thread)| !thread.is_finished()).map(|(name, _)| *name).collect()
    }

    pub(crate) fn stop(&self) {
        self.worker.stop();
        self.stats_worker.stop();
    }
}

/// A post's clip facts: written down at posting, or looked up in the clip for an older post (and kept from then on).
fn recipe_of(queue: &Queue, post: &Post) -> Option<ClipFacts> {
    post.recipe.clone().or_else(|| {
        if post.state != PostState::Posted {
            return None;
        }
        let found = results::clip_facts(&post.video_key, &post.clip_id).ok()?;
        queue.keep_recipe(&post.id, found.clone());
        Some(found)
    })
}

#[derive(serde::Serialize)]
pub struct RefreshedStats {
    pub stats: Vec<PostStats>,
    pub round: Round,
}

/// What the screen sends to post a clip.
#[derive(serde::Deserialize)]
pub struct PostRequest {
    pub video_key: String,
    pub clip_id: String,
    pub title: String,
    pub accounts: Vec<String>,
    pub caption: String,
    pub cover: Option<PathBuf>,
    pub share_to_feed: bool,
    /// When to post, in seconds since 1970; none is now.
    pub post_at: Option<i64>,
}

impl Core {
    /// The Instagram background threads that are running: the post worker and the stats refresher (which also refreshes boosts).
    pub fn instagram_workers(&self) -> Vec<&'static str> {
        self.posting.running()
    }

    /// The web server says how the request it is answering reached it, so that the login's way back can be that address (see
    /// `Instagram::note_origin`).
    pub fn instagram_note_origin(&self, url: &str, trusted: bool) {
        self.posting.instagram.note_origin(url, trusted);
    }

    /// Facebook's answer to the login, as the server's `/instagram/callback` gets it. Waits for the login to end; call it off the async threads.
    pub fn instagram_login_callback(&self, query: &std::collections::HashMap<String, String>) -> LoginPage {
        self.posting.instagram.complete_login(query)
    }

    /// The Instagram part of Settings: the address to paste into the Meta app, the keys saved, the connected accounts.
    pub async fn instagram_status(&self) -> Reply<Status> {
        let instagram = self.posting.instagram.clone();
        // Asking the Keychain starts a program, so not on the caller's thread.
        blocking(move || Ok(instagram.status())).await
    }

    /// Keeps the App ID and App Secret in the Keychain. An empty secret keeps the one saved. Neither is logged.
    pub async fn instagram_save_app(&self, app_id: String, app_secret: String) -> Reply<Status> {
        let instagram = self.posting.instagram.clone();
        blocking(move || {
            instagram.save_app(&app_id, &app_secret).map_err(problem)?;
            Ok(instagram.status())
        })
        .await
    }

    /// Logs in with Facebook: opens the person's browser, waits for the answer on the redirect address (up to five minutes, or until stopped), and
    /// finds every Page with an Instagram account. Returns the accounts as they are now.
    pub async fn instagram_connect(&self) -> Reply<Status> {
        let Some(cancel) = self.jobs.start(CONNECT_JOB) else {
            return Err(Problem::new(Code::BadInput, "A login is already waiting for Facebook.").fix("Finish it in the browser, or press Stop."));
        };
        let instagram = self.posting.instagram.clone();
        let browser = self.host.browser.clone();
        let result = blocking(move || {
            let open = |url: &str| -> anyhow::Result<()> {
                guard::check_web_address(url)?;
                tracing::info!("opening the Facebook login in the browser");
                Ok(browser.open(url)?)
            };
            instagram.connect(&cancel, &open).map_err(problem)?;
            Ok(instagram.status())
        })
        .await;
        self.jobs.finish(CONNECT_JOB);
        result
    }

    /// Stops a login that is waiting for Facebook.
    pub async fn instagram_cancel_connect(&self) -> Reply<bool> {
        Ok(self.jobs.cancel(CONNECT_JOB))
    }

    pub async fn instagram_remove_account(&self, id: String) -> Reply<Status> {
        let instagram = self.posting.instagram.clone();
        blocking(move || {
            instagram.remove_account(&id).map_err(problem)?;
            Ok(instagram.status())
        })
        .await
    }

    /// Asks Instagram about each connected account: a login that no longer works is marked for reconnecting.
    pub async fn instagram_check_accounts(&self) -> Reply<Vec<Account>> {
        let instagram = self.posting.instagram.clone();
        blocking(move || Ok(instagram.check_accounts())).await
    }

    /// The posts, of one video when `video_key` is given.
    pub async fn instagram_posts(&self, video_key: Option<String>) -> Reply<Vec<Post>> {
        Ok(self.posting.queue.list(video_key.as_deref()))
    }

    /// How each posted Reel is doing: the readings kept so far, one entry per post (the screen matches them to the posts by id).
    pub async fn instagram_stats(&self) -> Reply<Vec<PostStats>> {
        Ok(self.posting.stats.list())
    }

    /// The Refresh button: asks Instagram about every posted Reel now (not one asked about a few minutes ago), then gives the readings and which
    /// accounts cannot read them until they are connected again.
    pub async fn instagram_refresh_stats(&self) -> Reply<RefreshedStats> {
        let (stats, queue, instagram) = (self.posting.stats.clone(), self.posting.queue.clone(), self.posting.instagram.clone());
        blocking(move || {
            let round = stats.refresh(&queue, &instagram, true);
            Ok(RefreshedStats { stats: stats.list(), round })
        })
        .await
    }

    /// What works: which kinds of clips did best, learned from the posted Reels' numbers. A post made before the clip's facts were kept with it gets them
    /// from its clip, when that is still there (and keeps them from then on).
    pub async fn instagram_lessons(&self) -> Reply<Lessons> {
        let (stats, queue) = (self.posting.stats.clone(), self.posting.queue.clone());
        blocking(move || {
            let posts = queue.list(None);
            let readings = stats.list();
            let inputs: Vec<Input> = posts.iter().map(|post| Input { post, stats: readings.iter().find(|item| item.post_id == post.id), recipe: recipe_of(&queue, post) }).collect();
            Ok(lessons::lessons(&inputs, clipkit_engine::library::now(), &lessons::local_offset))
        })
        .await
    }

    /// Boost pick: for each posted Reel, whether it is worth boosting (see `clipkit_instagram::boost_pick`).
    pub async fn instagram_boost_picks(&self) -> Reply<BoostPicks> {
        let (stats, queue, boosts) = (self.posting.stats.clone(), self.posting.queue.clone(), self.posting.boosts.clone());
        blocking(move || {
            let posts = queue.list(None);
            let readings = stats.list();
            let made = boosts.list();
            let inputs: Vec<PickInput> = posts
                .iter()
                .map(|post| PickInput {
                    post,
                    stats: readings.iter().find(|item| item.post_id == post.id),
                    seconds: recipe_of(&queue, post).map(|recipe| recipe.seconds).filter(|seconds| *seconds > 0.0),
                    boosts: made.iter().filter(|boost| boost.post_id == post.id).map(|boost| boost.stage).collect(),
                })
                .collect();
            Ok(boost_pick::pick(&inputs, clipkit_engine::library::now()))
        })
        .await
    }

    /// Queues a post for each chosen account. The worker takes them up from here: the clip is exported, then sent.
    pub async fn instagram_post(&self, mut request: PostRequest) -> Reply<Vec<Post>> {
        if let Some(cover) = request.cover.take() {
            request.cover = Some(crate::cloud::confine_path(cover)?);
        }
        let (queue, instagram) = (self.posting.queue.clone(), self.posting.instagram.clone());
        blocking(move || {
            let new = NewPost {
                video_key: request.video_key,
                clip_id: request.clip_id,
                title: request.title,
                accounts: request.accounts,
                caption: request.caption,
                cover: request.cover,
                share_to_feed: request.share_to_feed,
                post_at: request.post_at,
            };
            queue.add(new, &instagram.accounts(), instagram.is_practice()).map_err(problem)
        })
        .await
    }

    pub async fn instagram_retry(&self, id: String) -> Reply<Post> {
        self.posting.queue.retry(&id).map_err(problem)
    }

    /// Takes a post off the list: cancels one that waits for its time, or clears one that is over.
    pub async fn instagram_remove_post(&self, id: String) -> Reply<bool> {
        self.posting.queue.remove(&id).map_err(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipkit_engine::runner::{JobKind, StepView};

    fn view(rendering: StepState, fraction: Option<f64>) -> JobView {
        let step = |id, label, state, fraction| StepView { id, label, state, fraction, minutes_left: None, note: None };
        JobView {
            id: 1,
            kind: JobKind::Export,
            video_key: Some("yt-abc".into()),
            title: None,
            state: JobState::Running,
            steps: vec![
                step(StepId::Download, "Download", StepState::Done, None),
                step(StepId::Transcript, "Transcript", StepState::Done, None),
                step(StepId::Picking, "Picking clips", StepState::Done, None),
                step(StepId::Rendering, "Rendering", rendering, fraction),
            ],
            note: None,
            problem: None,
            clips_done: 0,
            clips_total: Some(1),
            results_ready: true,
            started_at: 0,
            finished_at: None,
            waiting: None,
            slot_wait: None,
        }
    }

    #[test]
    fn the_exports_progress_is_the_bar_of_its_rendering_step() {
        assert_eq!(export_fraction(&view(StepState::Waiting, None)), None, "not begun");
        assert_eq!(export_fraction(&view(StepState::Running, None)), None, "begun, no bar yet");
        assert_eq!(export_fraction(&view(StepState::Running, Some(0.42))), Some(0.42));
        assert_eq!(export_fraction(&view(StepState::Done, Some(0.97))), Some(1.0));
    }
}
