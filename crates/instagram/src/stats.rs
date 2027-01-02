//! How each posted Reel is doing: views, reach, likes, comments, shares, saves and watch time, asked of Instagram again and again for a
//! while after the post, and kept as a list of readings (a snapshot with its time) per post, so that a later step can see how a Reel grew.
//!
//! * A post under two days old is asked about every hour, an older one once a day, and after 30 days no more.
//! * A reading is kept in `instagram-stats.json` next to the posts file; at most [`MOST_SNAPSHOTS`] per post.
//! * One account's trouble (its login, a missing permission, "slow down") stops the asking for that account for this round and nothing else.
//! * A login made before Clipkit asked for `instagram_manage_insights` cannot read the numbers: the account is marked
//!   ([`crate::service::Account::needs_stats_reconnect`]) so that the window can say "Reconnect Instagram to see stats". Posting is not touched.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clipkit_engine::paths;
use serde::{Deserialize, Serialize};

pub use crate::graph::Numbers;
use crate::boost::Boosts;
use crate::graph::{Failure, InsightsError};
use crate::queue::{Post, Queue, State};
use crate::service::Instagram;

const FILE: &str = "instagram-stats.json";
const PRACTICE_FILE: &str = "instagram-practice-stats.json";
/// A post this young is asked about every hour; an older one every day.
pub const YOUNG_FOR: i64 = 48 * 3600;
pub const HOURLY: i64 = 3600;
pub const DAILY: i64 = 24 * 3600;
/// After this long a post is not asked about any more (the Refresh button still can).
pub const GIVE_UP_AFTER: i64 = 30 * 24 * 3600;
/// The Refresh button does not ask about a post that was asked about less than this long ago.
pub const MANUAL_GAP: i64 = 5 * 60;
/// The most posts asked about in one round, the longest-waiting first.
const MOST_PER_ROUND: usize = 40;
/// Readings kept per post: an hour apart for two days and a day apart for four weeks is about 80, so this leaves room for Refresh presses.
pub const MOST_SNAPSHOTS: usize = 200;
/// How often the background worker looks for a post that is due.
const LOOK_EVERY: Duration = Duration::from_secs(5 * 60);
/// A little after the app opens, so that starting up is not slowed.
const FIRST_LOOK: Duration = Duration::from_secs(20);

/// One reading: the numbers at a moment (seconds since 1970).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub taken_at: i64,
    #[serde(flatten)]
    pub numbers: Numbers,
}

/// What is kept for one post.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostStats {
    pub post_id: String,
    pub media_id: String,
    /// When Instagram was last asked, whether or not it answered, in seconds since 1970. The schedule counts from here.
    pub last_try: i64,
    /// The Reel's cover picture, at the address Instagram gave last time (such addresses stop working after a while, so it is renewed).
    pub thumbnail_url: Option<String>,
    /// Why the last ask did not work, in plain words; none when it did.
    pub note: Option<String>,
    /// Oldest first.
    pub snapshots: Vec<Snapshot>,
}

/// What a round did, for the window and the tests.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Round {
    /// Posts whose numbers were read.
    pub read: usize,
    /// Posts asked about where Instagram did not answer well.
    pub failed: usize,
    /// Accounts that cannot read stats until they are connected again.
    pub needs_reconnect: Vec<String>,
}

type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Stats {
    file: PathBuf,
    items: Mutex<Vec<PostStats>>,
    now: Now,
    /// One round at a time: the Refresh button waits for a round that is running.
    round: Mutex<()>,
}

/// Whether a post that went out `age` seconds ago, last asked about `since_try` seconds ago (`None`: never), is due.
pub fn is_due(age: i64, since_try: Option<i64>, manual: bool) -> bool {
    match since_try {
        _ if manual => since_try.map_or(true, |since| since >= MANUAL_GAP),
        None => age <= GIVE_UP_AFTER,
        Some(since) => age <= GIVE_UP_AFTER && since >= if age < YOUNG_FOR { HOURLY } else { DAILY },
    }
}

impl Stats {
    pub fn open(practice: bool) -> Self {
        Self::open_at(&paths::home().join(if practice { PRACTICE_FILE } else { FILE }), Arc::new(clipkit_engine::library::now))
    }

    pub fn open_at(file: &Path, now: Now) -> Self {
        Self { file: file.to_path_buf(), items: Mutex::new(paths::read_json(file).unwrap_or_default()), now, round: Mutex::new(()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<PostStats>> {
        self.items.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self, items: &[PostStats]) {
        let written = serde_json::to_string_pretty(items).map_err(anyhow::Error::from).and_then(|text| paths::write_atomic(&self.file, &text));
        if let Err(error) = written {
            tracing::error!("instagram: the stats could not be saved: {error}");
        }
    }

    /// Everything kept, one entry per post that was asked about.
    pub fn list(&self) -> Vec<PostStats> {
        self.lock().clone()
    }

    pub fn get(&self, post_id: &str) -> Option<PostStats> {
        self.lock().iter().find(|item| item.post_id == post_id).cloned()
    }

    fn record(&self, post_id: &str, media: &str, now: i64, outcome: Result<(Option<String>, Numbers), String>) {
        let mut items = self.lock();
        let at = match items.iter().position(|item| item.post_id == post_id) {
            Some(at) => at,
            None => {
                items.push(PostStats { post_id: post_id.to_string(), media_id: media.to_string(), ..PostStats::default() });
                items.len() - 1
            }
        };
        let item = &mut items[at];
        item.last_try = now;
        match outcome {
            Ok((thumbnail, numbers)) => {
                item.note = None;
                if thumbnail.is_some() {
                    item.thumbnail_url = thumbnail;
                }
                // Instagram answers with nothing at all for a Reel it has no numbers for yet: that is not a reading.
                if !numbers.is_empty() {
                    item.snapshots.push(Snapshot { taken_at: now, numbers });
                    let extra = item.snapshots.len().saturating_sub(MOST_SNAPSHOTS);
                    item.snapshots.drain(..extra);
                }
            }
            Err(note) => item.note = Some(note),
        }
        self.save(&items);
    }

    /// Asks Instagram about every post that is due (all of them, but not twice within [`MANUAL_GAP`], when `manual`). Never panics on one
    /// account's trouble and never asks a stopped account again in the same round.
    pub fn refresh(&self, queue: &Queue, instagram: &Instagram, manual: bool) -> Round {
        let _round = self.round.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = (self.now)();
        let accounts = instagram.accounts();
        let mut due: Vec<(i64, Post)> = Vec::new();
        for post in queue.list(None) {
            if post.state != State::Posted || post.media_id.is_none() {
                continue;
            }
            let Some(account) = accounts.iter().find(|account| account.ig_user_id == post.account) else { continue };
            // A login that cannot post cannot read either; one that only lacks the stats permission is left alone until connected again,
            // except when the person presses Refresh (maybe they just did).
            if account.needs_reconnect || (account.needs_stats_reconnect && !manual) {
                continue;
            }
            let age = now - post.posted_at.unwrap_or(post.updated_at);
            let tried = self.get(&post.id).map(|item| item.last_try).filter(|at| *at > 0);
            if is_due(age, tried.map(|at| now - at), manual) {
                due.push((tried.unwrap_or(0), post));
            }
        }
        // The one that has waited longest first.
        due.sort_by_key(|(tried, _)| *tried);
        let mut round = Round::default();
        let mut stopped: HashSet<String> = HashSet::new();
        for (_, post) in due.into_iter().take(MOST_PER_ROUND) {
            if stopped.contains(&post.account) {
                continue;
            }
            let (Some(media), Some(token)) = (post.media_id.clone(), instagram.token(&post.account)) else { continue };
            match instagram.client.media_stats(&media, &token) {
                Ok(found) => {
                    instagram.set_needs_stats_reconnect(&post.account, false);
                    self.record(&post.id, &media, now, Ok((found.thumbnail_url, found.numbers)));
                    round.read += 1;
                }
                Err(InsightsError::NeedsPermission(said)) => {
                    tracing::warn!(account = %post.username, "instagram: the stats cannot be read, the login lacks a permission ({said})");
                    instagram.set_needs_stats_reconnect(&post.account, true);
                    self.record(&post.id, &media, now, Err("Reconnect Instagram to see stats.".into()));
                    stopped.insert(post.account.clone());
                    round.failed += 1;
                    if !round.needs_reconnect.contains(&post.account) {
                        round.needs_reconnect.push(post.account.clone());
                    }
                }
                Err(InsightsError::Failed(failure)) => {
                    tracing::info!(account = %post.username, "instagram: stats not read: {}", failure.message());
                    round.failed += 1;
                    match &failure {
                        Failure::Login(_) => {
                            instagram.set_needs_reconnect(&post.account, true);
                            stopped.insert(post.account.clone());
                        }
                        // "Slow down", or no connection: the rest of this account's posts wait for the next round.
                        Failure::Temporary { .. } | Failure::Unsure(_) => {
                            stopped.insert(post.account.clone());
                        }
                        Failure::Permanent(_) | Failure::ContainerGone(_) => {}
                    }
                    self.record(&post.id, &media, now, Err(failure.message().to_string()));
                }
            }
        }
        round
    }
}

/// Carries out the asking in the background: a round every few minutes, which asks only about the posts that are due.
pub struct StatsWorker {
    pub stats: Arc<Stats>,
    pub queue: Arc<Queue>,
    pub instagram: Arc<Instagram>,
    /// Boosts' results, asked for in the same rounds (each at most every 30 minutes, see [`crate::boost::REFRESH_GAP`]).
    boosts: Option<Arc<Boosts>>,
    stop: AtomicBool,
}

impl StatsWorker {
    pub fn new(stats: Arc<Stats>, queue: Arc<Queue>, instagram: Arc<Instagram>) -> Self {
        Self { stats, queue, instagram, boosts: None, stop: AtomicBool::new(false) }
    }

    /// Also asks about the boosts' results in every round.
    pub fn with_boosts(mut self, boosts: Arc<Boosts>) -> Self {
        self.boosts = Some(boosts);
        self
    }

    pub fn run(&self) {
        self.sleep(FIRST_LOOK);
        while !self.stop.load(Ordering::Relaxed) {
            self.stats.refresh(&self.queue, &self.instagram, false);
            if let Some(boosts) = &self.boosts {
                boosts.refresh();
            }
            self.sleep(LOOK_EVERY);
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Sleeps in short steps so that stopping is not waited for.
    fn sleep(&self, total: Duration) {
        let mut slept = Duration::ZERO;
        while slept < total && !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            slept += Duration::from_millis(500);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_from_instagram_is_no_reading_but_the_try_is_noted() {
        let file = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-stats-unit-{}.json", std::process::id())));
        let _ = std::fs::remove_file(&file);
        let stats = Stats::open_at(&file, Arc::new(|| 0));
        stats.record("post-1", "MEDIA1", 500, Ok((None, Numbers::default())));
        let item = stats.get("post-1").unwrap();
        assert!(item.snapshots.is_empty());
        assert_eq!(item.last_try, 500);
        stats.record("post-1", "MEDIA1", 600, Ok((Some("https://x/y.jpg".into()), Numbers { views: Some(3), ..Numbers::default() })));
        stats.record("post-1", "MEDIA1", 700, Err("Instagram had a problem on its side.".into()));
        let item = stats.get("post-1").unwrap();
        assert_eq!((item.snapshots.len(), item.last_try), (1, 700));
        assert_eq!(item.note.as_deref(), Some("Instagram had a problem on its side."));
        assert_eq!(item.thumbnail_url.as_deref(), Some("https://x/y.jpg"), "a failed try keeps the last picture");
        let _ = std::fs::remove_file(&file);
    }
}
