//! The autopilot's memory: one SQLite file in its home folder that holds the pairing, the pages, the links being worked on, their clips
//! and the posting queue, so that a restart (or the Mac's) loses nothing.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};

/// Seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or_default()
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS accounts (
    name TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    live INTEGER NOT NULL DEFAULT 0,
    ig_user_id TEXT,
    page_id TEXT,
    token_expires_at INTEGER,
    enabled INTEGER NOT NULL DEFAULT 1,
    added_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS batches (
    id INTEGER PRIMARY KEY,
    chat_id INTEGER NOT NULL,
    url TEXT NOT NULL,
    kind TEXT NOT NULL,
    lengths TEXT NOT NULL DEFAULT 'both',
    count INTEGER,
    language TEXT,
    account TEXT,
    account_explicit INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    engine_job_id INTEGER,
    export_job_id INTEGER,
    video_key TEXT,
    title TEXT,
    confirm_msg_id INTEGER,
    progress_msg_id INTEGER,
    progress_text TEXT,
    error TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS clips (
    id INTEGER PRIMARY KEY,
    batch_id INTEGER NOT NULL,
    video_key TEXT NOT NULL,
    clip_id TEXT NOT NULL,
    title TEXT NOT NULL,
    score REAL NOT NULL DEFAULT 0,
    label TEXT NOT NULL DEFAULT '',
    seconds REAL NOT NULL DEFAULT 0,
    caption TEXT NOT NULL DEFAULT '',
    file TEXT NOT NULL,
    cover TEXT,
    video_msg_id INTEGER,
    msg_id INTEGER,
    state TEXT NOT NULL DEFAULT 'new',
    account TEXT,
    UNIQUE (batch_id, clip_id)
);
CREATE TABLE IF NOT EXISTS outbox (
    id INTEGER PRIMARY KEY,
    chat_id INTEGER NOT NULL,
    text TEXT NOT NULL,
    buttons TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS posts (
    id INTEGER PRIMARY KEY,
    clip_row INTEGER NOT NULL,
    account TEXT NOT NULL,
    scheduled_at INTEGER NOT NULL,
    state TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL DEFAULT 0,
    phase TEXT NOT NULL DEFAULT 'start',
    container_id TEXT,
    media_id TEXT,
    permalink TEXT,
    error TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (clip_row, account)
);
CREATE INDEX IF NOT EXISTS batches_by_state ON batches (state);
CREATE INDEX IF NOT EXISTS clips_by_state ON clips (state);
CREATE INDEX IF NOT EXISTS posts_by_state ON posts (state, scheduled_at);
";

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub name: String,
    /// `podcast` or `gaming`.
    pub kind: String,
    /// False for the practice page: posts to it are only pretended.
    pub live: bool,
    pub ig_user_id: Option<String>,
    pub page_id: Option<String>,
    pub token_expires_at: Option<i64>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub id: i64,
    pub chat_id: i64,
    pub url: String,
    pub kind: String,
    pub lengths: String,
    pub count: Option<i64>,
    pub language: Option<String>,
    pub account: Option<String>,
    pub account_explicit: bool,
    pub state: String,
    pub engine_job_id: Option<i64>,
    pub export_job_id: Option<i64>,
    pub video_key: Option<String>,
    pub title: Option<String>,
    pub confirm_msg_id: Option<i64>,
    pub progress_msg_id: Option<i64>,
    pub progress_text: Option<String>,
    pub error: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub id: i64,
    pub batch_id: i64,
    pub video_key: String,
    pub clip_id: String,
    pub title: String,
    pub score: f64,
    pub label: String,
    pub seconds: f64,
    pub caption: String,
    pub file: String,
    pub cover: Option<String>,
    pub video_msg_id: Option<i64>,
    pub msg_id: Option<i64>,
    /// `new`, `approved` (liked, no time yet), `scheduled`, `posted`, `skipped`.
    pub state: String,
    pub account: Option<String>,
}

/// What a post is doing. `Scheduled` waits for its time (and for its next try after a failure); `Publishing` is in flight; `Posted`, `Failed`
/// (the bot said why) and `Cancelled` are ends; `NeedsDecision` waits for the founder (it was too late, or it cannot be known whether it went out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostState {
    Scheduled,
    Publishing,
    Posted,
    Failed,
    Cancelled,
    NeedsDecision,
}

impl PostState {
    pub fn name(self) -> &'static str {
        match self {
            PostState::Scheduled => "scheduled",
            PostState::Publishing => "publishing",
            PostState::Posted => "posted",
            PostState::Failed => "failed",
            PostState::Cancelled => "cancelled",
            PostState::NeedsDecision => "needs_decision",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "scheduled" => PostState::Scheduled,
            "publishing" => PostState::Publishing,
            "posted" => PostState::Posted,
            "failed" => PostState::Failed,
            "needs_decision" => PostState::NeedsDecision,
            _ => PostState::Cancelled,
        }
    }
}

/// How far a post got, so that a restart in the middle can tell what is safe to do again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing was sent to Instagram yet.
    Start,
    /// The video was handed to Instagram (a container exists); it was not published.
    Container,
    /// "Publish" was asked for. From here on, whether it went out is not known unless Instagram says.
    Publish,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Start => "start",
            Phase::Container => "container",
            Phase::Publish => "publish",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "container" => Phase::Container,
            "publish" => Phase::Publish,
            _ => Phase::Start,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    pub id: i64,
    pub clip_row: i64,
    pub account: String,
    pub scheduled_at: i64,
    pub state: PostState,
    pub attempts: i64,
    pub next_attempt_at: i64,
    pub phase: Phase,
    pub container_id: Option<String>,
    pub media_id: Option<String>,
    pub permalink: Option<String>,
    pub error: Option<String>,
}

pub struct Store {
    conn: Mutex<Connection>,
}

fn account_of(row: &Row) -> rusqlite::Result<Account> {
    Ok(Account {
        name: row.get("name")?,
        kind: row.get("kind")?,
        live: row.get::<_, i64>("live")? != 0,
        ig_user_id: row.get("ig_user_id")?,
        page_id: row.get("page_id")?,
        token_expires_at: row.get("token_expires_at")?,
        enabled: row.get::<_, i64>("enabled")? != 0,
    })
}

fn batch_of(row: &Row) -> rusqlite::Result<Batch> {
    Ok(Batch {
        id: row.get("id")?,
        chat_id: row.get("chat_id")?,
        url: row.get("url")?,
        kind: row.get("kind")?,
        lengths: row.get("lengths")?,
        count: row.get("count")?,
        language: row.get("language")?,
        account: row.get("account")?,
        account_explicit: row.get::<_, i64>("account_explicit")? != 0,
        state: row.get("state")?,
        engine_job_id: row.get("engine_job_id")?,
        export_job_id: row.get("export_job_id")?,
        video_key: row.get("video_key")?,
        title: row.get("title")?,
        confirm_msg_id: row.get("confirm_msg_id")?,
        progress_msg_id: row.get("progress_msg_id")?,
        progress_text: row.get("progress_text")?,
        error: row.get("error")?,
        created_at: row.get("created_at")?,
    })
}

fn clip_of(row: &Row) -> rusqlite::Result<Clip> {
    Ok(Clip {
        id: row.get("id")?,
        batch_id: row.get("batch_id")?,
        video_key: row.get("video_key")?,
        clip_id: row.get("clip_id")?,
        title: row.get("title")?,
        score: row.get("score")?,
        label: row.get("label")?,
        seconds: row.get("seconds")?,
        caption: row.get("caption")?,
        file: row.get("file")?,
        cover: row.get("cover")?,
        video_msg_id: row.get("video_msg_id")?,
        msg_id: row.get("msg_id")?,
        state: row.get("state")?,
        account: row.get("account")?,
    })
}

fn post_of(row: &Row) -> rusqlite::Result<Post> {
    Ok(Post {
        id: row.get("id")?,
        clip_row: row.get("clip_row")?,
        account: row.get("account")?,
        scheduled_at: row.get("scheduled_at")?,
        state: PostState::parse(&row.get::<_, String>("state")?),
        attempts: row.get("attempts")?,
        next_attempt_at: row.get("next_attempt_at")?,
        phase: Phase::parse(&row.get::<_, String>("phase")?),
        container_id: row.get("container_id")?,
        media_id: row.get("media_id")?,
        permalink: row.get("permalink")?,
        error: row.get("error")?,
    })
}

impl Store {
    pub fn open(file: &Path) -> Result<Self> {
        let conn = Connection::open(file).with_context(|| format!("could not open {}", file.display()))?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        // `journal_mode` answers with a row, so it is read, not executed.
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        // Safe against the program stopping (a power cut can lose the last moment, which a restart then redoes or asks about).
        conn.execute_batch("PRAGMA synchronous = NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // ---- small values

    pub fn get(&self, key: &str) -> Option<String> {
        self.lock()
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |row| row.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.lock().execute("INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2", params![key, value])?;
        Ok(())
    }

    pub fn remove(&self, key: &str) -> Result<()> {
        self.lock().execute("DELETE FROM kv WHERE key = ?1", [key])?;
        Ok(())
    }

    // ---- accounts

    pub fn add_account(&self, account: &Account) -> Result<()> {
        self.lock().execute(
            "INSERT INTO accounts (name, kind, live, ig_user_id, page_id, token_expires_at, enabled, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(name) DO UPDATE SET kind = ?2, live = ?3, ig_user_id = ?4, page_id = ?5, token_expires_at = ?6, enabled = ?7",
            params![
                account.name,
                account.kind,
                account.live,
                account.ig_user_id,
                account.page_id,
                account.token_expires_at,
                account.enabled,
                now()
            ],
        )?;
        Ok(())
    }

    pub fn account(&self, name: &str) -> Result<Option<Account>> {
        Ok(self
            .lock()
            .query_row("SELECT * FROM accounts WHERE lower(name) = lower(?1)", [name], account_of)
            .optional()?)
    }

    /// The pages that can be posted to, in the order they were added.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        let conn = self.lock();
        let mut statement = conn.prepare("SELECT * FROM accounts WHERE enabled = 1 ORDER BY rowid")?;
        let rows = statement.query_map([], account_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn all_accounts(&self) -> Result<Vec<Account>> {
        let conn = self.lock();
        let mut statement = conn.prepare("SELECT * FROM accounts ORDER BY rowid")?;
        let rows = statement.query_map([], account_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn remove_account(&self, name: &str) -> Result<bool> {
        Ok(self.lock().execute("DELETE FROM accounts WHERE lower(name) = lower(?1)", [name])? > 0)
    }

    /// Turns a page on or off (the practice page is turned off once a real page is added).
    pub fn set_enabled(&self, name: &str, enabled: bool) -> Result<()> {
        self.lock().execute("UPDATE accounts SET enabled = ?2 WHERE name = ?1", params![name, enabled])?;
        Ok(())
    }

    // ---- batches

    pub fn add_batch(&self, chat_id: i64, url: &str, kind: &str, account: Option<&str>) -> Result<i64> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO batches (chat_id, url, kind, account, state, created_at) VALUES (?1, ?2, ?3, ?4, 'asking', ?5)",
            params![chat_id, url, kind, account, now()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn batch(&self, id: i64) -> Result<Option<Batch>> {
        Ok(self.lock().query_row("SELECT * FROM batches WHERE id = ?1", [id], batch_of).optional()?)
    }

    pub fn batches_in(&self, states: &[&str]) -> Result<Vec<Batch>> {
        let conn = self.lock();
        let marks = vec!["?"; states.len()].join(",");
        let mut statement = conn.prepare(&format!("SELECT * FROM batches WHERE state IN ({marks}) ORDER BY id"))?;
        let rows = statement.query_map(rusqlite::params_from_iter(states), batch_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Changes one column of a batch. `column` is always one of this program's own names, never text from outside.
    pub fn update_batch(&self, id: i64, column: &str, value: impl rusqlite::ToSql) -> Result<()> {
        const COLUMNS: [&str; 15] = [
            "kind", "lengths", "count", "language", "account", "account_explicit", "state", "engine_job_id", "export_job_id", "video_key", "title",
            "confirm_msg_id", "progress_msg_id", "progress_text", "error",
        ];
        assert!(COLUMNS.contains(&column), "unknown batch column {column}");
        self.lock().execute(&format!("UPDATE batches SET {column} = ?2 WHERE id = ?1"), params![id, value])?;
        Ok(())
    }

    // ---- clips

    pub fn add_clip(&self, clip: &Clip) -> Result<i64> {
        let conn = self.lock();
        conn.execute(
            "INSERT OR IGNORE INTO clips (batch_id, video_key, clip_id, title, score, label, seconds, caption, file, cover, account)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                clip.batch_id,
                clip.video_key,
                clip.clip_id,
                clip.title,
                clip.score,
                clip.label,
                clip.seconds,
                clip.caption,
                clip.file,
                clip.cover,
                clip.account
            ],
        )?;
        Ok(conn.query_row("SELECT id FROM clips WHERE batch_id = ?1 AND clip_id = ?2", params![clip.batch_id, clip.clip_id], |row| row.get(0))?)
    }

    pub fn clip(&self, id: i64) -> Result<Option<Clip>> {
        Ok(self.lock().query_row("SELECT * FROM clips WHERE id = ?1", [id], clip_of).optional()?)
    }

    pub fn clips_of(&self, batch_id: i64) -> Result<Vec<Clip>> {
        let conn = self.lock();
        let mut statement = conn.prepare("SELECT * FROM clips WHERE batch_id = ?1 ORDER BY score DESC, id")?;
        let rows = statement.query_map([batch_id], clip_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn clips_in_state(&self, state: &str) -> Result<Vec<Clip>> {
        let conn = self.lock();
        let mut statement = conn.prepare("SELECT * FROM clips WHERE state = ?1 ORDER BY batch_id, score DESC, id")?;
        let rows = statement.query_map([state], clip_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn update_clip(&self, id: i64, column: &str, value: impl rusqlite::ToSql) -> Result<()> {
        const COLUMNS: [&str; 6] = ["state", "account", "caption", "video_msg_id", "msg_id", "cover"];
        assert!(COLUMNS.contains(&column), "unknown clip column {column}");
        self.lock().execute(&format!("UPDATE clips SET {column} = ?2 WHERE id = ?1"), params![id, value])?;
        Ok(())
    }

    // ---- posts

    pub fn post(&self, id: i64) -> Result<Option<Post>> {
        Ok(self.lock().query_row("SELECT * FROM posts WHERE id = ?1", [id], post_of).optional()?)
    }

    pub fn post_for(&self, clip_row: i64, account: &str) -> Result<Option<Post>> {
        Ok(self
            .lock()
            .query_row("SELECT * FROM posts WHERE clip_row = ?1 AND account = ?2", params![clip_row, account], post_of)
            .optional()?)
    }

    pub fn posts_in(&self, state: PostState) -> Result<Vec<Post>> {
        let conn = self.lock();
        let mut statement = conn.prepare("SELECT * FROM posts WHERE state = ?1 ORDER BY scheduled_at, id")?;
        let rows = statement.query_map([state.name()], post_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Puts a clip in the queue for a page at a time, as one row per clip and page: asking again for one that is waiting changes its time, and
    /// one that was cancelled or failed is queued afresh. A post that went out, or is going out, is left alone (`None`): that is what keeps a
    /// clip from being posted twice to a page.
    pub fn schedule(&self, clip_row: i64, account: &str, at: i64) -> Result<Option<Post>> {
        let conn = self.lock();
        let t = now();
        conn.execute(
            "INSERT INTO posts (clip_row, account, scheduled_at, state, created_at, updated_at) VALUES (?1, ?2, ?3, 'scheduled', ?4, ?4)
             ON CONFLICT(clip_row, account) DO UPDATE SET scheduled_at = ?3, state = 'scheduled', attempts = 0, next_attempt_at = 0, phase = 'start',
                 container_id = NULL, error = NULL, updated_at = ?4
             WHERE posts.state IN ('scheduled', 'cancelled', 'failed', 'needs_decision')",
            params![clip_row, account, at, t],
        )?;
        let post = conn.query_row("SELECT * FROM posts WHERE clip_row = ?1 AND account = ?2", params![clip_row, account], post_of)?;
        Ok(matches!(post.state, PostState::Scheduled).then_some(post))
    }

    /// Posts whose time has come and that are not waiting for a retry.
    pub fn due(&self, at: i64) -> Result<Vec<Post>> {
        let conn = self.lock();
        let mut statement =
            conn.prepare("SELECT * FROM posts WHERE state = 'scheduled' AND scheduled_at <= ?1 AND next_attempt_at <= ?1 ORDER BY scheduled_at, id")?;
        let rows = statement.query_map([at], post_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes a due post to work on it: true for exactly one caller, however many ask.
    pub fn claim(&self, id: i64) -> Result<bool> {
        Ok(self.lock().execute(
            "UPDATE posts SET state = 'publishing', attempts = attempts + 1, updated_at = ?2 WHERE id = ?1 AND state = 'scheduled'",
            params![id, now()],
        )? == 1)
    }

    pub fn set_phase(&self, id: i64, phase: Phase, container: Option<&str>) -> Result<()> {
        self.lock().execute(
            "UPDATE posts SET phase = ?2, container_id = COALESCE(?3, container_id), updated_at = ?4 WHERE id = ?1",
            params![id, phase.name(), container, now()],
        )?;
        Ok(())
    }

    pub fn finish_post(&self, id: i64, state: PostState, media_id: Option<&str>, permalink: Option<&str>, error: Option<&str>) -> Result<()> {
        self.lock().execute(
            "UPDATE posts SET state = ?2, media_id = COALESCE(?3, media_id), permalink = COALESCE(?4, permalink), error = ?5, updated_at = ?6 WHERE id = ?1",
            params![id, state.name(), media_id, permalink, error, now()],
        )?;
        Ok(())
    }

    /// Drops the container of a post (Instagram forgot it), so that the next try makes a new one.
    pub fn finish_post_forget_container(&self, id: i64) -> Result<()> {
        self.lock().execute("UPDATE posts SET container_id = NULL, phase = 'start' WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Puts an in-flight post back to wait for its next try.
    pub fn retry_later(&self, id: i64, at: i64, error: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE posts SET state = 'scheduled', next_attempt_at = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, at, error, now()],
        )?;
        Ok(())
    }

    /// Cancels a post that has not gone out. Returns whether it was cancelled.
    pub fn cancel_post(&self, id: i64) -> Result<bool> {
        Ok(self.lock().execute(
            "UPDATE posts SET state = 'cancelled', updated_at = ?2 WHERE id = ?1 AND state IN ('scheduled', 'needs_decision', 'failed')",
            params![id, now()],
        )? == 1)
    }

    /// Sends a post that waited for a decision (or failed) to be posted at `at`, as a fresh try. Keeps the container when there is one.
    pub fn reschedule(&self, id: i64, at: i64) -> Result<bool> {
        Ok(self.lock().execute(
            "UPDATE posts SET state = 'scheduled', scheduled_at = ?2, attempts = 0, next_attempt_at = 0, error = NULL, updated_at = ?3
             WHERE id = ?1 AND state IN ('needs_decision', 'failed', 'scheduled')",
            params![id, at, now()],
        )? == 1)
    }

    // ---- messages that still have to be sent

    pub fn queue_message(&self, chat_id: i64, text: &str, buttons: Option<&str>) -> Result<i64> {
        let conn = self.lock();
        conn.execute("INSERT INTO outbox (chat_id, text, buttons, created_at) VALUES (?1, ?2, ?3, ?4)", params![chat_id, text, buttons, now()])?;
        Ok(conn.last_insert_rowid())
    }

    /// The messages still to be sent (or just the one with this number), oldest first.
    pub fn unsent(&self, only: Option<i64>) -> Result<Vec<(i64, i64, String, Option<String>)>> {
        let conn = self.lock();
        let mut statement = conn.prepare("SELECT id, chat_id, text, buttons FROM outbox WHERE ?1 IS NULL OR id = ?1 ORDER BY id")?;
        let rows = statement.query_map([only], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn sent(&self, id: i64) -> Result<()> {
        self.lock().execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Waiting posts with their clip and time, soonest first, for `/queue`.
    pub fn queue(&self) -> Result<Vec<(Post, Clip)>> {
        let waiting: Vec<Post> = {
            let conn = self.lock();
            let mut statement =
                conn.prepare("SELECT * FROM posts WHERE state IN ('scheduled', 'publishing', 'needs_decision') ORDER BY scheduled_at, id")?;
            let rows = statement.query_map([], post_of)?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut out = Vec::new();
        for post in waiting {
            if let Some(clip) = self.clip(post.clip_row)? {
                out.push((post, clip));
            }
        }
        Ok(out)
    }
}
