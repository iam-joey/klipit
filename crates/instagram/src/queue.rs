//! The posts: each one is a saved record of one clip going to one Instagram account, and a worker that carries them out one at a time.
//!
//! Instagram's API has no "post later", so a post for later waits here, in a file in Clipkit's home folder, and goes out when the worker finds
//! its time has come while Clipkit is running. A post whose time came while Clipkit was closed goes out when it is opened again, and says so.
//!
//! What a post goes through: `Queued` → `Exporting` (the clip is made at full quality, with its current settings) → `Uploading` (the cover is put
//! on the account's Page as an unpublished photo, a container is made, the video goes up from this Mac) → `Processing` (Instagram works on it) →
//! `Publishing` → `Posted`; or `Failed`, with the reason in plain words and a Retry. What was sent is written down as it happens, so that a
//! restart knows what is safe to do again, and "publish" is never asked for twice for one container.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use clipkit_engine::paths;
use clipkit_engine::problem::{Code, Problem};
pub use clipkit_engine::results::ClipFacts;
use serde::{Deserialize, Serialize};

use crate::graph::{check_caption, Cover, Failure, Moved, Reel, Stage};
use crate::service::{Account, Instagram};

/// A post whose time is passed by more than this is "late": it was waiting for the app.
pub const LATE_AFTER: i64 = 120;
/// How many times a post is tried on its own when Instagram has a passing trouble.
const TRIES: u32 = 3;
const FILE: &str = "instagram-posts.json";
const PRACTICE_FILE: &str = "instagram-practice-posts.json";
const MOST_COVER_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Queued,
    Exporting,
    Uploading,
    Processing,
    Publishing,
    Posted,
    Failed,
}

impl State {
    /// Waiting or being worked on: not done either way.
    pub fn is_open(self) -> bool {
        !matches!(self, State::Posted | State::Failed)
    }

    fn is_running(self) -> bool {
        matches!(self, State::Exporting | State::Uploading | State::Processing | State::Publishing)
    }
}

/// How far the step a post is at has got. Only for the progress bar: it is not what a restart relies on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// When the step began, in seconds since 1970 (the time "Instagram is processing it" has taken is counted from here).
    pub since: i64,
    /// From 0 to 1 within the step, when it can be told: the export and the upload. None while Instagram processes and publishes.
    pub fraction: Option<f64>,
    /// While the video goes up: the bytes handed over, and the size of the file.
    pub bytes_sent: u64,
    pub bytes_total: u64,
}

impl Progress {
    fn began(now: i64, fraction: Option<f64>) -> Self {
        Self { since: now, fraction, ..Self::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    pub video_key: String,
    pub clip_id: String,
    pub title: String,
    /// The Instagram account's id and user name.
    pub account: String,
    pub username: String,
    pub caption: String,
    /// A cover picture the person chose; none means the clip's own cover.
    pub cover: Option<PathBuf>,
    pub share_to_feed: bool,
    /// When to post, in seconds since 1970; none is "now".
    pub post_at: Option<i64>,
    pub state: State,
    /// How far the step it is at has got.
    #[serde(default)]
    pub progress: Progress,
    /// The step it was at when it failed, for the progress bar.
    #[serde(default)]
    pub failed_step: Option<State>,
    /// In plain words: what is happening, or why it failed.
    pub detail: Option<String>,
    /// How the cover went, when it did not go as planned (the picture could not be sent, so a frame of the video is the cover).
    pub cover_note: Option<String>,
    /// How many seconds after its time the post was started, when it was late, and whether that was because Clipkit was closed.
    pub late_secs: Option<i64>,
    pub late_closed: bool,
    pub container: Option<String>,
    pub uploaded: bool,
    /// The cover picture put on the Page, to delete once the post is done.
    pub cover_photo: Option<String>,
    pub media_id: Option<String>,
    pub permalink: Option<String>,
    pub attempts: u32,
    /// When the next automatic try is, after a passing trouble.
    pub retry_at: Option<i64>,
    /// "Publish" was asked for and the answer was lost: whether it is on Instagram is not known.
    pub unsure: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub posted_at: Option<i64>,
    /// The practice mode: nothing was really posted.
    pub practice: bool,
    /// What the clip was like when it went out (its length, music, hook, caption look...), written down at export so that it is still known once
    /// the clip is deleted. None for a post made before this was kept, until [`Queue::keep_recipe`] fills it in from the clip, if that is still there.
    #[serde(default)]
    pub recipe: Option<ClipFacts>,
}

/// What the window asks for.
#[derive(Debug, Clone, Deserialize)]
pub struct NewPost {
    pub video_key: String,
    pub clip_id: String,
    pub title: String,
    /// The ids of the Instagram accounts to post to.
    pub accounts: Vec<String>,
    pub caption: String,
    pub cover: Option<PathBuf>,
    pub share_to_feed: bool,
    pub post_at: Option<i64>,
}

/// A clip made at full quality, and what goes with it.
#[derive(Debug, Clone)]
pub struct Exported {
    pub file: PathBuf,
    /// The clip's own cover picture, when it has one.
    pub cover: Option<PathBuf>,
    /// The second of the video that shows the cover, in milliseconds: the frame to use when the picture cannot be.
    pub cover_frame_ms: u64,
}

/// Why a clip could not be made ready, in plain words.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportIssue {
    /// Something else is being done to this video (the person is changing its look): try again in a little while.
    Busy(String),
    /// It cannot be made.
    Failed(String),
}

/// Makes a clip ready to post. The app's one exports it through the engine's runner; the tests' one makes a file.
pub trait Exporter: Send + Sync {
    /// Exports the clip at full quality with its current settings. `progress` is told how far it is, from 0 to 1, as it goes.
    fn export(&self, video_key: &str, clip_id: &str, progress: &dyn Fn(f64)) -> Result<Exported, ExportIssue>;

    /// What the clip is like now, to be written down with the post. None when it cannot be told (the default).
    fn recipe(&self, _video_key: &str, _clip_id: &str) -> Option<ClipFacts> {
        None
    }
}

/// How long a post waits when its video is busy before it asks again.
const BUSY_WAIT: i64 = 20;

type Notify = Box<dyn Fn(&Post) + Send + Sync>;
type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Queue {
    file: PathBuf,
    posts: Mutex<Vec<Post>>,
    next: AtomicU64,
    notify: Mutex<Option<Notify>>,
    now: Now,
    /// When this run began: a post whose time is before it waited for the app to be opened.
    started_at: i64,
}

fn failed(message: impl Into<String>) -> Problem {
    Problem::new(Code::BadInput, message)
}

impl Queue {
    pub fn open(practice: bool) -> Self {
        Self::open_at(&paths::home().join(if practice { PRACTICE_FILE } else { FILE }), Arc::new(clipkit_engine::library::now))
    }

    /// The posts saved in `file`, with `now` as the clock (the tests' own).
    pub fn open_at(file: &Path, now: Now) -> Self {
        let posts: Vec<Post> = paths::read_json(file).unwrap_or_default();
        let next = posts.iter().filter_map(|post| post.id.rsplit('-').next()?.parse::<u64>().ok()).max().unwrap_or(0) + 1;
        let started_at = now();
        Self { file: file.to_path_buf(), posts: Mutex::new(posts), next: AtomicU64::new(next), notify: Mutex::new(None), now, started_at }
    }

    /// What is told of every change to a post (the app sends it to the window).
    pub fn on_change(&self, notify: impl Fn(&Post) + Send + Sync + 'static) {
        *self.notify.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Box::new(notify));
    }

    pub fn now(&self) -> i64 {
        (self.now)()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Post>> {
        self.posts.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self, posts: &[Post]) {
        let written = serde_json::to_string_pretty(posts).map_err(anyhow::Error::from).and_then(|text| paths::write_atomic(&self.file, &text));
        if let Err(error) = written {
            tracing::error!("instagram: the posts could not be saved: {error}");
        }
    }

    fn told(&self, post: &Post) {
        if let Some(notify) = self.notify.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
            notify(post);
        }
    }

    /// Every post, oldest first; only those of one video when `video_key` is given.
    pub fn list(&self, video_key: Option<&str>) -> Vec<Post> {
        self.lock().iter().filter(|post| video_key.map_or(true, |key| post.video_key == key)).cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<Post> {
        self.lock().iter().find(|post| post.id == id).cloned()
    }

    /// Changes one post, saves, and tells the window. Returns the post as it is now.
    fn change(&self, id: &str, edit: impl FnOnce(&mut Post)) -> Option<Post> {
        let post = {
            let mut posts = self.lock();
            let post = posts.iter_mut().find(|post| post.id == id)?;
            edit(post);
            post.updated_at = self.now();
            let post = post.clone();
            self.save(&posts);
            post
        };
        self.told(&post);
        Some(post)
    }

    /// Changes how far a post is and tells the window, without saving: the progress is not worth a write to the disk every moment.
    fn change_live(&self, id: &str, edit: impl FnOnce(&mut Progress)) {
        let post = {
            let mut posts = self.lock();
            let Some(post) = posts.iter_mut().find(|post| post.id == id && post.state.is_running()) else { return };
            let before = post.progress.clone();
            edit(&mut post.progress);
            if post.progress == before {
                return;
            }
            post.clone()
        };
        self.told(&post);
    }

    /// Adds a post for each account asked for. Refused, in plain words, when it cannot go out as asked.
    pub fn add(&self, new: NewPost, accounts: &[Account], practice: bool) -> Result<Vec<Post>> {
        let now = self.now();
        if new.accounts.is_empty() {
            return Err(failed("Pick at least one Instagram account.").into());
        }
        check_caption(&new.caption).map_err(|failure| failed(failure.message()))?;
        if new.post_at.is_some_and(|at| at < now - LATE_AFTER) {
            return Err(failed("That time has passed.").fix("Choose a time that is still ahead, or post now.").into());
        }
        if let Some(cover) = &new.cover {
            check_cover(cover)?;
        }
        let mut chosen = Vec::new();
        for id in &new.accounts {
            let account = accounts.iter().find(|account| &account.ig_user_id == id).ok_or_else(|| failed("That Instagram account is not connected any more.").fix("Connect it again in Settings."))?;
            if account.needs_reconnect {
                return Err(failed(format!("The login of @{} no longer works.", account.username)).fix("Press Reconnect in Settings → Instagram, then post again.").into());
            }
            if self.lock().iter().any(|post| post.video_key == new.video_key && post.clip_id == new.clip_id && post.account == account.ig_user_id && post.state.is_open()) {
                return Err(failed(format!("This clip is already waiting to go to @{}.", account.username)).into());
            }
            chosen.push(account);
        }
        let mut added = Vec::new();
        for account in chosen {
            let id = format!("post-{}-{}", now, self.next.fetch_add(1, Ordering::Relaxed));
            let post = Post {
                id,
                video_key: new.video_key.clone(),
                clip_id: new.clip_id.clone(),
                title: new.title.clone(),
                account: account.ig_user_id.clone(),
                username: account.username.clone(),
                caption: new.caption.clone(),
                cover: new.cover.clone(),
                share_to_feed: new.share_to_feed,
                post_at: new.post_at.filter(|at| *at > now),
                state: State::Queued,
                progress: Progress::default(),
                failed_step: None,
                detail: None,
                cover_note: None,
                late_secs: None,
                late_closed: false,
                container: None,
                uploaded: false,
                cover_photo: None,
                media_id: None,
                permalink: None,
                attempts: 0,
                retry_at: None,
                unsure: false,
                created_at: now,
                updated_at: now,
                posted_at: None,
                practice,
                recipe: None,
            };
            {
                let mut posts = self.lock();
                posts.push(post.clone());
                self.save(&posts);
            }
            self.told(&post);
            added.push(post);
        }
        tracing::info!(posts = added.len(), later = new.post_at.is_some(), "instagram: posts queued");
        Ok(added)
    }

    /// Writes down what a post's clip was like, for a post that has none (one made before recipes were kept). Touches nothing else: not the time of
    /// the last change, and the window is not told. Returns whether it was kept.
    pub fn keep_recipe(&self, id: &str, recipe: ClipFacts) -> bool {
        let mut posts = self.lock();
        let Some(post) = posts.iter_mut().find(|post| post.id == id && post.recipe.is_none()) else { return false };
        post.recipe = Some(recipe);
        self.save(&posts);
        true
    }

    /// Takes a failed post up again, from where it stopped. The person has looked: a post whose outcome was not known is tried too.
    pub fn retry(&self, id: &str) -> Result<Post> {
        let post = self.get(id).ok_or_else(|| failed("That post is not in the list any more."))?;
        if post.state != State::Failed {
            return Err(failed("Only a post that failed can be tried again.").into());
        }
        Ok(self
            .change(id, |post| {
                post.state = State::Queued;
                post.detail = None;
                post.retry_at = None;
                post.attempts = 0;
                post.unsure = false;
                post.late_secs = None;
                post.progress = Progress::default();
                post.failed_step = None;
            })
            .expect("the post is there"))
    }

    /// Takes a post off the list: one that waits (it is not posted), or one that is over. Not one that is being worked on right now.
    pub fn remove(&self, id: &str) -> Result<bool> {
        let post = self.get(id).ok_or_else(|| failed("That post is not in the list any more."))?;
        if post.state.is_running() {
            return Err(failed("This post is being sent right now.").fix("Wait until it is done, or until it fails.").into());
        }
        let mut posts = self.lock();
        posts.retain(|have| have.id != id);
        self.save(&posts);
        Ok(true)
    }

    /// The first post that is due: waiting, its time come, and no pause after a passing trouble.
    fn next_due(&self) -> Option<Post> {
        let now = self.now();
        self.lock()
            .iter()
            .filter(|post| post.state == State::Queued && post.post_at.map_or(true, |at| at <= now) && post.retry_at.map_or(true, |at| at <= now))
            .min_by_key(|post| (post.post_at.unwrap_or(post.created_at), post.created_at))
            .cloned()
    }
}

/// A cover picture the person chose: a JPEG or PNG that is there and not too big.
fn check_cover(file: &Path) -> Result<()> {
    let kind = file.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase);
    if !matches!(kind.as_deref(), Some("jpg" | "jpeg" | "png")) {
        return Err(failed("A cover must be a JPEG or PNG picture.").fix("Pick a .jpg or .png file.").into());
    }
    match file.metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= MOST_COVER_BYTES => Ok(()),
        Ok(meta) if meta.is_file() => Err(failed("That cover picture is bigger than 8 MB.").fix("Pick a smaller picture.").into()),
        _ => Err(failed("That cover picture is not there.").fix("Pick the picture again.").into()),
    }
}

/// Carries the posts out, one at a time.
pub struct Worker {
    pub queue: Arc<Queue>,
    pub instagram: Arc<Instagram>,
    pub exporter: Arc<dyn Exporter>,
    stop: AtomicBool,
}

impl Worker {
    pub fn new(queue: Arc<Queue>, instagram: Arc<Instagram>, exporter: Arc<dyn Exporter>) -> Self {
        Self { queue, instagram, exporter, stop: AtomicBool::new(false) }
    }

    /// Runs until [`Worker::stop`]: sorts out what a closed app left half done, then looks for a due post every few seconds.
    pub fn run(&self) {
        self.recover();
        while !self.stop.load(Ordering::Relaxed) {
            if !self.tick() {
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// What a closed app left in the middle: what was only being prepared starts again (a container that was made is carried on with);
    /// a post that was being published is asked about, and not guessed at.
    pub fn recover(&self) {
        for post in self.queue.list(None) {
            match post.state {
                State::Exporting | State::Uploading | State::Processing => {
                    self.queue.change(&post.id, |post| {
                        post.state = State::Queued;
                        post.progress = Progress::default();
                        post.detail = Some("Clipkit was closed while this was being sent; it starts again.".into());
                    });
                }
                State::Publishing => self.settle_publishing(&post),
                _ => {}
            }
        }
    }

    fn settle_publishing(&self, post: &Post) {
        let published = post
            .container
            .as_deref()
            .zip(self.instagram.token(&post.account))
            .and_then(|(container, token)| self.instagram.client.container_status(container, &token).ok())
            .is_some_and(|status| status == "PUBLISHED");
        let now = self.queue.now();
        self.queue.change(&post.id, |post| {
            post.failed_step = Some(State::Publishing);
            if published {
                post.failed_step = None;
                post.state = State::Posted;
                post.posted_at = Some(now);
                post.detail = Some("Posted. Clipkit was closed before it could read the link: open your Instagram to see it.".into());
            } else {
                post.state = State::Failed;
                post.unsure = true;
                post.detail = Some("Clipkit was closed while this was being published, so it cannot tell whether it went out. Look at the account on Instagram first; if the Reel is not there, press Retry.".into());
            }
        });
    }

    /// Carries out the next due post, if there is one. Says whether there was.
    pub fn tick(&self) -> bool {
        let Some(post) = self.queue.next_due() else { return false };
        self.run_post(post);
        true
    }

    fn run_post(&self, post: Post) {
        let now = self.queue.now();
        let id = post.id.clone();
        let late = post.post_at.map(|at| now - at).filter(|secs| *secs > LATE_AFTER);
        let closed = late.is_some() && post.post_at.is_some_and(|at| at < self.queue.started_at);
        self.queue.change(&id, |post| {
            post.state = State::Exporting;
            post.progress = Progress::began(now, Some(0.0));
            post.failed_step = None;
            post.detail = Some("Making the clip at full quality…".into());
            post.late_secs = late;
            post.late_closed = closed;
        });
        let fail = |failure: &Failure| self.fail(&id, failure);
        let Some(account) = self.instagram.accounts().into_iter().find(|account| account.ig_user_id == post.account) else {
            return self.give_up(&id, "That Instagram account is not connected any more. Connect it again in Settings.");
        };
        let Some(token) = self.instagram.token(&account.ig_user_id) else {
            self.instagram.set_needs_reconnect(&account.ig_user_id, true);
            return self.give_up(&id, &format!("The login of @{} is missing. Press Reconnect in Settings → Instagram.", account.username));
        };
        let exporting = |fraction: f64| self.queue.change_live(&id, |progress| progress.fraction = Some(fraction.clamp(0.0, 1.0)));
        let exported = match self.exporter.export(&post.video_key, &post.clip_id, &exporting) {
            Ok(exported) => exported,
            Err(ExportIssue::Failed(message)) => return self.give_up(&id, &message),
            Err(ExportIssue::Busy(message)) => {
                let retry_at = self.queue.now() + BUSY_WAIT;
                self.queue.change(&id, |post| {
                    post.state = State::Queued;
                    post.progress = Progress::default();
                    post.retry_at = Some(retry_at);
                    post.detail = Some(message.clone());
                });
                return;
            }
        };
        let uploading = self.queue.now();
        let recipe = self.exporter.recipe(&post.video_key, &post.clip_id);
        self.queue.change(&id, |post| {
            if recipe.is_some() {
                post.recipe = recipe.clone();
            }
            post.state = State::Uploading;
            post.progress = Progress::began(uploading, Some(0.0));
            post.detail = Some("Sending the video to Instagram…".into());
        });
        let client = &self.instagram.client;
        // The cover goes up only for a new container: one carried on with has its cover already.
        let mut cover = Cover::Instagram;
        let mut note = None;
        if post.container.is_none() {
            let picture = post.cover.clone().or_else(|| exported.cover.clone());
            let frame = Cover::Frame(exported.cover_frame_ms);
            (cover, note) = match picture {
                None => (frame, Some("The clip has no cover picture, so a frame of the video is its cover.".to_string())),
                Some(picture) => match client.page_photo(&account.page_id, &token, &picture) {
                    Ok(photo) => {
                        self.queue.change(&id, |post| post.cover_photo = Some(photo.id.clone()));
                        (Cover::Url(photo.url), None)
                    }
                    Err(failure @ Failure::Login(_)) => return fail(&failure),
                    Err(failure) => (
                        frame,
                        Some(format!("The cover picture could not be sent to Instagram ({}) so a frame of the video, second {:.0}, is the cover.", failure.message().trim_end_matches('.'), exported.cover_frame_ms as f64 / 1000.0)),
                    ),
                },
            };
        }
        self.queue.change(&id, |post| {
            if note.is_some() {
                post.cover_note = note.clone();
            }
        });
        let before = self.queue.get(&id).expect("the post is there");
        let mut result = self.send(&account, &token, &exported, &before, cover);
        // Instagram can refuse the cover picture itself: the video goes up again with a frame of it.
        if matches!(&result, Err(Failure::Permanent(message)) if message.contains("cover")) && before.container.is_none() {
            self.queue.change(&id, |post| {
                post.cover_note = Some(format!("Instagram did not accept the cover picture, so a frame of the video, second {:.0}, is the cover.", exported.cover_frame_ms as f64 / 1000.0));
                post.container = None;
                post.uploaded = false;
            });
            let retry = self.queue.get(&id).expect("the post is there");
            result = self.send(&account, &token, &exported, &retry, Cover::Frame(exported.cover_frame_ms));
        }
        match result {
            Ok(published) => {
                let done = self.queue.now();
                self.queue.change(&id, |post| {
                    post.state = State::Posted;
                    post.media_id = Some(published.media_id.clone());
                    post.permalink = published.permalink.clone();
                    post.posted_at = Some(done);
                    post.retry_at = None;
                    post.detail = post.late_secs.map(|secs| late_words(secs, post.late_closed));
                });
                self.drop_cover_photo(&id, &token);
                tracing::info!(late = late.is_some(), practice = post.practice, "instagram: a reel was posted");
            }
            Err(failure) => {
                // A passing trouble is tried again on its own a few times; a lost container is made anew.
                let again = match &failure {
                    Failure::Temporary { retry_after, .. } => Some(retry_after.map_or(120 * i64::from(before.attempts + 1), |secs| secs as i64)),
                    Failure::ContainerGone(_) => Some(0),
                    _ => None,
                };
                match again {
                    Some(wait) if before.attempts + 1 < TRIES => {
                        let retry_at = self.queue.now() + wait;
                        self.queue.change(&id, |post| {
                            post.attempts += 1;
                            post.state = State::Queued;
                            post.progress = Progress::default();
                            post.retry_at = Some(retry_at);
                            post.detail = Some(format!("{} Clipkit tries again by itself.", failure.message()));
                            if matches!(failure, Failure::ContainerGone(_)) {
                                post.container = None;
                                post.uploaded = false;
                            }
                        });
                    }
                    _ => fail(&failure),
                }
            }
        }
    }

    /// One go at the Graph API, writing down how far it gets.
    fn send(&self, account: &Account, token: &str, exported: &Exported, post: &Post, cover: Cover) -> Result<crate::graph::Published, Failure> {
        let id = post.id.clone();
        let progress = |stage: Stage, container: Option<&str>| {
            let now = self.queue.now();
            self.queue.change(&id, |post| match stage {
                Stage::Container => {
                    post.container = container.map(str::to_string);
                    post.uploaded = false;
                    post.state = State::Uploading;
                    post.detail = Some("Uploading the video to Instagram…".into());
                }
                Stage::Processing => {
                    post.container = container.map(str::to_string).or(post.container.take());
                    post.uploaded = true;
                    post.state = State::Processing;
                    post.progress = Progress::began(now, None);
                    post.detail = Some("Instagram is processing the video…".into());
                }
                Stage::Publish => {
                    post.state = State::Publishing;
                    post.progress = Progress::began(now, None);
                    post.detail = Some("Publishing…".into());
                }
            });
        };
        let moved = |moved: Moved| match moved {
            Moved::Uploaded { sent, total } => self.queue.change_live(&id, |progress| {
                progress.bytes_sent = sent;
                progress.bytes_total = total;
                progress.fraction = Some(sent as f64 / total.max(1) as f64);
            }),
            Moved::Waiting { checks, waited } => tracing::debug!(checks, waited = waited.as_secs(), "instagram: still processing"),
        };
        self.instagram.client.post_reel(
            &account.ig_user_id,
            token,
            &Reel { file: &exported.file, caption: &post.caption, share_to_feed: post.share_to_feed, cover, container: post.container.clone(), uploaded: post.uploaded, progress: &progress, moved: &moved },
        )
    }

    fn drop_cover_photo(&self, id: &str, token: &str) {
        let Some(photo) = self.queue.get(id).and_then(|post| post.cover_photo) else { return };
        // Deleting is a courtesy: the photo was never published on the Page, and a Page that does not allow it is left as it is.
        let _ = self.instagram.client.delete(&photo, token);
        self.queue.change(id, |post| post.cover_photo = None);
    }

    fn give_up(&self, id: &str, message: &str) {
        self.queue.change(id, |post| {
            post.failed_step = Some(post.state).filter(|state| state.is_running());
            post.state = State::Failed;
            post.detail = Some(message.to_string());
        });
        self.give_up_photo(id);
    }

    fn fail(&self, id: &str, failure: &Failure) {
        let account = self.queue.get(id).map(|post| post.account);
        if let (Failure::Login(_), Some(account)) = (failure, &account) {
            self.instagram.set_needs_reconnect(account, true);
        }
        self.queue.change(id, |post| {
            post.failed_step = Some(post.state).filter(|state| state.is_running());
            post.state = State::Failed;
            post.unsure = matches!(failure, Failure::Unsure(_));
            post.retry_at = None;
            let hint = match failure {
                Failure::Login(_) => " Press Reconnect in Settings → Instagram, then Retry.",
                Failure::Unsure(_) => " Look at the account on Instagram first; if the Reel is not there, press Retry.",
                _ => "",
            };
            post.detail = Some(format!("{}{hint}", failure.message()));
        });
        tracing::warn!(kind = ?std::mem::discriminant(failure), "instagram: a post failed");
        self.give_up_photo(id);
    }

    fn give_up_photo(&self, id: &str) {
        if let Some(token) = self.queue.get(id).and_then(|post| self.instagram.token(&post.account)) {
            self.drop_cover_photo(id, &token);
        }
    }
}

/// "Posted 3 hours late because Clipkit was closed at the time."
pub fn late_words(secs: i64, closed: bool) -> String {
    let how_late = if secs >= 3600 {
        let hours = secs / 3600;
        format!("{hours} hour{}", if hours == 1 { "" } else { "s" })
    } else {
        let minutes = (secs / 60).max(1);
        format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
    };
    if closed {
        format!("Posted {how_late} after the planned time: Clipkit was closed then, and posted as soon as it was opened.")
    } else {
        format!("Posted {how_late} after the planned time: Clipkit was busy with other posts.")
    }
}
