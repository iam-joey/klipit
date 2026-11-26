//! The library: a small database on the Mac (`library.db` in Clipkit's home folder) that lists every video, its clips and
//! their state, and the jobs that made them, so that a past video reopens without a new transcript and a job that was
//! running when the app was closed can carry on when it is opened again.
//!
//! It holds only what a list needs (titles, scores, which cards are ticked, where the finished files are). Everything
//! else about a clip is in its clip file in the video's work folder, which stays the one source of truth for it.
//! Each call opens the database afresh (SQLite is built for that), so any thread may use it.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::paths;
use crate::problem::Problem;

const FILE: &str = "library.db";

/// The databases whose tables have been made in this run: every later opening skips that.
static READY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoState {
    Working,
    Ready,
    Failed,
    Cancelled,
}

impl VideoState {
    fn name(self) -> &'static str {
        match self {
            VideoState::Working => "working",
            VideoState::Ready => "ready",
            VideoState::Failed => "failed",
            VideoState::Cancelled => "cancelled",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "ready" => VideoState::Ready,
            "failed" => VideoState::Failed,
            "cancelled" => VideoState::Cancelled,
            _ => VideoState::Working,
        }
    }
}

/// One line of the list of past videos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoSummary {
    pub key: String,
    pub title: String,
    pub origin: String,
    pub channel: Option<String>,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub content_type: Option<String>,
    pub state: VideoState,
    pub clips: usize,
    /// Clips with a finished file in the export folder.
    pub exported: usize,
    pub updated_at: i64,
    pub poster: Option<PathBuf>,
    pub problem: Option<Problem>,
    /// What the thinking model cost for this video, when it was asked anything.
    pub cost: Option<crate::costs::AiCost>,
    /// How long finding the clips took, in seconds, when a find has finished (the time spent on it, not the time the app was shut).
    pub took_secs: Option<u64>,
}

/// What the library keeps of a clip. The scores, the reason and the words are in the clip file.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipRow {
    pub video_key: String,
    pub id: String,
    pub title: String,
    pub total: f64,
    pub category: Option<String>,
    pub ticked: bool,
    pub preview: Option<PathBuf>,
    pub poster: Option<PathBuf>,
    /// (size label, file) for each size the clip has been exported at.
    pub exported: Vec<(String, PathBuf)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn name(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Done => "done",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "running" => JobState::Running,
            "done" => JobState::Done,
            "failed" => JobState::Failed,
            "cancelled" => JobState::Cancelled,
            _ => JobState::Queued,
        }
    }

    pub fn is_finished(self) -> bool {
        matches!(
            self,
            JobState::Done | JobState::Failed | JobState::Cancelled
        )
    }
}

/// A job as it is kept: what was asked, so that it can be run again, and how it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct JobRow {
    pub id: i64,
    pub kind: String,
    pub video_key: Option<String>,
    /// What was asked, as JSON.
    pub request: String,
    pub state: JobState,
    pub problem: Option<Problem>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

pub struct Library {
    db: Connection,
}

impl Library {
    /// Opens the library in Clipkit's home folder, making it if it is not there yet.
    pub fn open() -> Result<Self> {
        let file = paths::home().join(FILE);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let existed = file.exists();
        let db = Connection::open(&file)?;
        // Another thread of the app may be writing at the same moment: wait for it rather than fail.
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut ready = READY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !existed || !ready.contains(&file) {
            db.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS videos (
                     key TEXT PRIMARY KEY, origin TEXT NOT NULL, title TEXT NOT NULL, channel TEXT,
                     duration REAL NOT NULL DEFAULT 0, width INTEGER NOT NULL DEFAULT 0, height INTEGER NOT NULL DEFAULT 0,
                     content_type TEXT, state TEXT NOT NULL DEFAULT 'working', problem TEXT,
                     created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, took_secs INTEGER
                 );
                 CREATE TABLE IF NOT EXISTS clips (
                     video_key TEXT NOT NULL, id TEXT NOT NULL, title TEXT NOT NULL, total REAL NOT NULL DEFAULT 0,
                     category TEXT, ticked INTEGER NOT NULL DEFAULT 0, preview TEXT, poster TEXT, exported TEXT NOT NULL DEFAULT '[]',
                     PRIMARY KEY (video_key, id)
                 );
                 CREATE TABLE IF NOT EXISTS jobs (
                     id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, video_key TEXT, request TEXT NOT NULL,
                     state TEXT NOT NULL, problem TEXT, started_at INTEGER NOT NULL, finished_at INTEGER
                 );",
            )?;
            // A library made before the time was kept has no such column; adding it twice is the one error to ignore.
            let _ = db.execute("ALTER TABLE videos ADD COLUMN took_secs INTEGER", []);
            ready.retain(|made| made != &file);
            ready.push(file);
        }
        Ok(Self { db })
    }

    // ---- videos

    /// Adds a video, or updates what is known of it (its state and clips are left as they are).
    pub fn upsert_video(
        &self,
        key: &str,
        origin: &str,
        title: &str,
        channel: Option<&str>,
        (duration, width, height): (f64, u32, u32),
    ) -> Result<()> {
        let at = now();
        self.db.execute(
            "INSERT INTO videos (key, origin, title, channel, duration, width, height, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
             ON CONFLICT(key) DO UPDATE SET origin = ?2, title = ?3, channel = ?4, duration = ?5, width = ?6, height = ?7, updated_at = ?8",
            params![key, origin, title, channel, duration, width, height, at],
        )?;
        Ok(())
    }

    pub fn set_content_type(&self, key: &str, content_type: &str) -> Result<()> {
        self.db.execute(
            "UPDATE videos SET content_type = ?2, updated_at = ?3 WHERE key = ?1",
            params![key, content_type, now()],
        )?;
        Ok(())
    }

    /// Keeps how long finding the video's clips took.
    pub fn set_took(&self, key: &str, secs: u64) -> Result<()> {
        self.db.execute(
            "UPDATE videos SET took_secs = ?2 WHERE key = ?1",
            params![key, secs as i64],
        )?;
        Ok(())
    }

    pub fn set_video_state(
        &self,
        key: &str,
        state: VideoState,
        problem: Option<&Problem>,
    ) -> Result<()> {
        let problem = problem.map(serde_json::to_string).transpose()?;
        self.db.execute(
            "UPDATE videos SET state = ?2, problem = ?3, updated_at = ?4 WHERE key = ?1",
            params![key, state.name(), problem, now()],
        )?;
        Ok(())
    }

    pub fn video(&self, key: &str) -> Result<Option<VideoSummary>> {
        Ok(self
            .videos_where("WHERE v.key = ?1", &[&key])?
            .into_iter()
            .next())
    }

    /// Every video, the one touched last first.
    pub fn videos(&self) -> Result<Vec<VideoSummary>> {
        self.videos_where("", &[])
    }

    fn videos_where(
        &self,
        filter: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<VideoSummary>> {
        let mut statement = self.db.prepare(&format!(
            "SELECT v.key, v.origin, v.title, v.channel, v.duration, v.width, v.height, v.content_type, v.state, v.problem, v.updated_at,
                    (SELECT COUNT(*) FROM clips c WHERE c.video_key = v.key),
                    (SELECT COUNT(*) FROM clips c WHERE c.video_key = v.key AND c.exported != '[]'),
                    (SELECT c.poster FROM clips c WHERE c.video_key = v.key AND c.poster IS NOT NULL ORDER BY c.total DESC LIMIT 1),
                    v.took_secs
             FROM videos v {filter} ORDER BY v.updated_at DESC, v.rowid DESC"
        ))?;
        let rows = statement.query_map(args, |row| {
            let problem: Option<String> = row.get(9)?;
            let poster: Option<String> = row.get(13)?;
            let key: String = row.get(0)?;
            Ok(VideoSummary {
                cost: crate::costs::ai_of(&paths::videos_dir().join(&key)),
                key,
                origin: row.get(1)?,
                title: row.get(2)?,
                channel: row.get(3)?,
                duration: row.get(4)?,
                width: row.get(5)?,
                height: row.get(6)?,
                content_type: row.get(7)?,
                state: VideoState::parse(&row.get::<_, String>(8)?),
                problem: problem.and_then(|text| serde_json::from_str(&text).ok()),
                updated_at: row.get(10)?,
                clips: row.get::<_, i64>(11)? as usize,
                exported: row.get::<_, i64>(12)? as usize,
                poster: poster.map(PathBuf::from),
                took_secs: row
                    .get::<_, Option<i64>>(14)?
                    .map(|secs| secs.max(0) as u64),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- clips

    /// Adds a clip, or updates its title, score and category. Whether it is ticked is only decided when it is first added,
    /// so a person's own ticking is never undone.
    pub fn upsert_clip(
        &self,
        video_key: &str,
        id: &str,
        title: &str,
        total: f64,
        category: Option<&str>,
        ticked: bool,
    ) -> Result<()> {
        self.db.execute(
            "INSERT INTO clips (video_key, id, title, total, category, ticked) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(video_key, id) DO UPDATE SET title = ?3, total = ?4, category = ?5",
            params![video_key, id, title, total, category, ticked],
        )?;
        Ok(())
    }

    /// Forgets the clips of a video, for one that is found again with other choices.
    pub fn forget_clips(&self, video_key: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM clips WHERE video_key = ?1", params![video_key])?;
        Ok(())
    }

    /// Forgets one clip of a video.
    pub fn forget_clip(&self, video_key: &str, id: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM clips WHERE video_key = ?1 AND id = ?2",
            params![video_key, id],
        )?;
        Ok(())
    }

    /// Forgets a video altogether: its clips, the jobs that were run for it and the video itself. What is on the disk is not
    /// touched here (see [`crate::storage`]).
    pub fn forget_video(&self, key: &str) -> Result<()> {
        let all = self.db.unchecked_transaction()?;
        all.execute("DELETE FROM clips WHERE video_key = ?1", params![key])?;
        all.execute("DELETE FROM jobs WHERE video_key = ?1", params![key])?;
        all.execute("DELETE FROM videos WHERE key = ?1", params![key])?;
        all.commit()?;
        Ok(())
    }

    pub fn set_preview(
        &self,
        video_key: &str,
        id: &str,
        preview: &std::path::Path,
        poster: Option<&std::path::Path>,
    ) -> Result<()> {
        self.db.execute(
            "UPDATE clips SET preview = ?3, poster = COALESCE(?4, poster) WHERE video_key = ?1 AND id = ?2",
            params![video_key, id, preview.display().to_string(), poster.map(|file| file.display().to_string())],
        )?;
        Ok(())
    }

    /// Records the finished file of a clip at a size ("720p", "1080p", "4K"), in place of one made at that size before.
    pub fn set_exported(
        &self,
        video_key: &str,
        id: &str,
        size: &str,
        file: &std::path::Path,
    ) -> Result<()> {
        let Some(mut kept) = self.clip(video_key, id)?.map(|clip| clip.exported) else {
            return Ok(());
        };
        kept.retain(|(had, _)| had != size);
        kept.push((size.to_string(), file.to_path_buf()));
        self.db.execute(
            "UPDATE clips SET exported = ?3 WHERE video_key = ?1 AND id = ?2",
            params![video_key, id, serde_json::to_string(&kept)?],
        )?;
        Ok(())
    }

    /// Ticks exactly these clips of a video, among the ones that have a card on screen (a preview). A clip that is still being
    /// made is not on screen, so what a person ticks there says nothing of it: it keeps its own start.
    pub fn set_ticks(&self, video_key: &str, ids: &[String]) -> Result<()> {
        let ids = serde_json::to_string(ids)?;
        self.db.execute("UPDATE clips SET ticked = EXISTS (SELECT 1 FROM json_each(?2) WHERE value = clips.id) WHERE video_key = ?1 AND preview IS NOT NULL", params![video_key, ids])?;
        Ok(())
    }

    pub fn clip(&self, video_key: &str, id: &str) -> Result<Option<ClipRow>> {
        Ok(self
            .clips_where("AND id = ?2", params![video_key, id])?
            .into_iter()
            .next())
    }

    /// The clips of a video, best first.
    pub fn clips(&self, video_key: &str) -> Result<Vec<ClipRow>> {
        self.clips_where("", params![video_key])
    }

    fn clips_where(&self, filter: &str, args: impl rusqlite::Params) -> Result<Vec<ClipRow>> {
        let mut statement = self.db.prepare(&format!("SELECT video_key, id, title, total, category, ticked, preview, poster, exported FROM clips WHERE video_key = ?1 {filter} ORDER BY total DESC, id"))?;
        let rows = statement.query_map(args, |row| {
            let (preview, poster, exported): (Option<String>, Option<String>, String) =
                (row.get(6)?, row.get(7)?, row.get(8)?);
            Ok(ClipRow {
                video_key: row.get(0)?,
                id: row.get(1)?,
                title: row.get(2)?,
                total: row.get(3)?,
                category: row.get(4)?,
                ticked: row.get(5)?,
                preview: preview.map(PathBuf::from),
                poster: poster.map(PathBuf::from),
                exported: serde_json::from_str(&exported).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- jobs

    pub fn add_job(&self, kind: &str, video_key: Option<&str>, request: &str) -> Result<i64> {
        self.db.execute("INSERT INTO jobs (kind, video_key, request, state, started_at) VALUES (?1, ?2, ?3, 'queued', ?4)", params![kind, video_key, request, now()])?;
        Ok(self.db.last_insert_rowid())
    }

    /// Records how a job stands. The video it is about is set once it is known.
    pub fn set_job(
        &self,
        id: i64,
        state: JobState,
        video_key: Option<&str>,
        problem: Option<&Problem>,
    ) -> Result<()> {
        let problem = problem.map(serde_json::to_string).transpose()?;
        let finished = state.is_finished().then(now);
        self.db.execute(
            "UPDATE jobs SET state = ?2, video_key = COALESCE(?3, video_key), problem = ?4, finished_at = ?5 WHERE id = ?1",
            params![id, state.name(), video_key, problem, finished],
        )?;
        Ok(())
    }

    pub fn job(&self, id: i64) -> Result<Option<JobRow>> {
        Ok(self
            .jobs_where("WHERE id = ?1", params![id])?
            .into_iter()
            .next())
    }

    /// The job last started for a video.
    pub fn last_job_of(&self, video_key: &str) -> Result<Option<JobRow>> {
        Ok(self
            .jobs_where(
                "WHERE video_key = ?1 ORDER BY id DESC LIMIT 1",
                params![video_key],
            )?
            .into_iter()
            .next())
    }

    /// The last `count` jobs started, newest first.
    pub fn recent_jobs(&self, count: usize) -> Result<Vec<JobRow>> {
        self.jobs_where("ORDER BY id DESC LIMIT ?1", params![count as i64])
    }

    /// Jobs that were queued or running when the app last stopped, oldest first.
    pub fn unfinished_jobs(&self) -> Result<Vec<JobRow>> {
        self.jobs_where("WHERE state IN ('queued', 'running') ORDER BY id", [])
    }

    fn jobs_where(&self, filter: &str, args: impl rusqlite::Params) -> Result<Vec<JobRow>> {
        let mut statement = self.db.prepare(&format!("SELECT id, kind, video_key, request, state, problem, started_at, finished_at FROM jobs {filter}"))?;
        let rows = statement.query_map(args, |row| {
            let problem: Option<String> = row.get(5)?;
            Ok(JobRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                video_key: row.get(2)?,
                request: row.get(3)?,
                state: JobState::parse(&row.get::<_, String>(4)?),
                problem: problem.and_then(|text| serde_json::from_str(&text).ok()),
                started_at: row.get(6)?,
                finished_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::problem::Code;
    use crate::process::with_home;

    #[test]
    fn titles_and_keys_full_of_sql_are_only_text() {
        with_home("library-sql", || {
            let library = Library::open().unwrap();
            let evil = "'); DROP TABLE videos; DELETE FROM clips; --";
            library
                .upsert_video(
                    "youtube-abc",
                    "https://youtu.be/abc",
                    evil,
                    Some("\"; DROP TABLE jobs; --"),
                    (60.0, 1920, 1080),
                )
                .unwrap();
            library
                .upsert_clip("youtube-abc", "1-x", evil, 8.0, Some("funny"), true)
                .unwrap();
            library
                .set_ticks("youtube-abc", &[format!("1-x{evil}"), "1-x".into()])
                .unwrap();
            let video = library
                .video("youtube-abc")
                .unwrap()
                .expect("the table is still there");
            assert_eq!(video.title, evil);
            assert_eq!(library.clips("youtube-abc").unwrap()[0].title, evil);
            assert!(library.clips("x' OR '1'='1").unwrap().is_empty());
            assert!(library.video("' OR 1=1 --").unwrap().is_none());
            assert_eq!(library.videos().unwrap().len(), 1);
        });
    }

    #[test]
    fn a_video_with_its_clips_is_listed_and_its_ticks_and_files_are_kept() {
        with_home("library-videos", || {
            let library = Library::open().unwrap();
            assert!(library.videos().unwrap().is_empty());
            library
                .upsert_video(
                    "youtube-abc",
                    "https://youtu.be/abc",
                    "A talk",
                    Some("A channel"),
                    (600.0, 1920, 1080),
                )
                .unwrap();
            library.set_content_type("youtube-abc", "podcast").unwrap();
            for (id, total) in [("1-a", 8.5), ("2-b", 6.0), ("3-c", 7.0)] {
                library
                    .upsert_clip("youtube-abc", id, id, total, Some("funny"), total >= 7.0)
                    .unwrap();
            }
            let clips = library.clips("youtube-abc").unwrap();
            assert_eq!(
                clips
                    .iter()
                    .map(|clip| (clip.id.as_str(), clip.ticked))
                    .collect::<Vec<_>>(),
                [("1-a", true), ("3-c", true), ("2-b", false)]
            );

            // A person's own choice survives the clips being listed again, and a file is kept per size. Ticking says nothing of a
            // clip that has no card yet (it is still being made): that one keeps the start it had.
            for id in ["1-a", "2-b"] {
                library
                    .set_preview("youtube-abc", id, std::path::Path::new("/p/x.mp4"), None)
                    .unwrap();
            }
            library
                .set_ticks("youtube-abc", &["2-b".to_string()])
                .unwrap();
            assert!(
                library.clip("youtube-abc", "3-c").unwrap().unwrap().ticked,
                "3-c has no preview: ticking the cards on screen leaves it ticked"
            );
            library
                .set_preview("youtube-abc", "3-c", std::path::Path::new("/p/3.mp4"), None)
                .unwrap();
            library
                .set_ticks("youtube-abc", &["2-b".to_string()])
                .unwrap();
            library
                .upsert_clip("youtube-abc", "1-a", "1-a", 8.5, Some("funny"), true)
                .unwrap();
            let ticked: Vec<String> = library
                .clips("youtube-abc")
                .unwrap()
                .into_iter()
                .filter(|clip| clip.ticked)
                .map(|clip| clip.id)
                .collect();
            assert_eq!(ticked, ["2-b"]);
            library
                .set_preview(
                    "youtube-abc",
                    "1-a",
                    std::path::Path::new("/p/1.mp4"),
                    Some(std::path::Path::new("/p/1.jpg")),
                )
                .unwrap();
            library
                .set_exported(
                    "youtube-abc",
                    "1-a",
                    "1080p",
                    std::path::Path::new("/e/a.mp4"),
                )
                .unwrap();
            library
                .set_exported(
                    "youtube-abc",
                    "1-a",
                    "4K",
                    std::path::Path::new("/e/a (4K).mp4"),
                )
                .unwrap();
            library
                .set_exported(
                    "youtube-abc",
                    "1-a",
                    "1080p",
                    std::path::Path::new("/e/a2.mp4"),
                )
                .unwrap();

            let video = library.video("youtube-abc").unwrap().unwrap();
            assert_eq!(
                (video.clips, video.exported, video.state),
                (3, 1, VideoState::Working)
            );
            assert_eq!(video.poster, Some(PathBuf::from("/p/1.jpg")));
            assert_eq!(video.content_type.as_deref(), Some("podcast"));
            assert_eq!(
                library
                    .clip("youtube-abc", "1-a")
                    .unwrap()
                    .unwrap()
                    .exported
                    .len(),
                2
            );

            library
                .set_video_state(
                    "youtube-abc",
                    VideoState::Failed,
                    Some(&Problem::new(
                        Code::Blocked,
                        "YouTube blocked this download.",
                    )),
                )
                .unwrap();
            let failed = library.video("youtube-abc").unwrap().unwrap();
            assert_eq!(failed.state, VideoState::Failed);
            assert_eq!(failed.problem.unwrap().code, Code::Blocked);
        });
    }

    #[test]
    fn an_unfinished_job_is_found_again_and_a_finished_one_is_not() {
        with_home("library-jobs", || {
            let library = Library::open().unwrap();
            let first = library.add_job("find", None, r#"{"input":"a"}"#).unwrap();
            let second = library
                .add_job("export", Some("youtube-abc"), "{}")
                .unwrap();
            library
                .set_job(first, JobState::Running, Some("youtube-abc"), None)
                .unwrap();
            assert_eq!(
                library
                    .unfinished_jobs()
                    .unwrap()
                    .iter()
                    .map(|job| job.id)
                    .collect::<Vec<_>>(),
                [first, second]
            );
            library.set_job(first, JobState::Done, None, None).unwrap();
            let done = library.job(first).unwrap().unwrap();
            assert_eq!(
                (done.state, done.video_key.as_deref()),
                (JobState::Done, Some("youtube-abc"))
            );
            assert!(done.finished_at.is_some());
            assert_eq!(
                library
                    .unfinished_jobs()
                    .unwrap()
                    .iter()
                    .map(|job| job.id)
                    .collect::<Vec<_>>(),
                [second]
            );
            assert_eq!(
                library.last_job_of("youtube-abc").unwrap().unwrap().id,
                second
            );
        });
    }
}
