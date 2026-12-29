//! The gateway's own SQLite file (`<data>/cloud.db`): users and sessions. Migrations are in code.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

/// One account.
#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub password_hash: String,
    pub disabled: bool,
}

pub struct Db {
    conn: Mutex<Connection>,
}

/// Each entry is run once, in order; `PRAGMA user_version` says how many have run.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE users (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        email TEXT NOT NULL UNIQUE,
        password_hash TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        disabled INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE sessions (
        id_hash TEXT PRIMARY KEY,
        user_id INTEGER NOT NULL REFERENCES users(id),
        created_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL
    );
    CREATE INDEX sessions_user ON sessions(user_id);
", "
    -- 1 credit = 1 US cent of what the user is charged. Balance = sum of delta.
    CREATE TABLE credit_ledger (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        user_id INTEGER NOT NULL REFERENCES users(id),
        delta INTEGER NOT NULL,
        kind TEXT NOT NULL,
        job_id TEXT,
        detail_json TEXT NOT NULL DEFAULT '{}',
        created_at INTEGER NOT NULL
    );
    CREATE INDEX credit_ledger_user ON credit_ledger(user_id, id);
    -- One row per job that holds or is charged: what is held, what the job has used (US dollars at cost) and how many credits that has been charged so far.
    CREATE TABLE credit_holds (
        user_id INTEGER NOT NULL REFERENCES users(id),
        job_id TEXT NOT NULL,
        amount INTEGER NOT NULL,
        used_usd REAL NOT NULL DEFAULT 0,
        charged INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (user_id, job_id)
    );
"];

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Db> {
        Db::from_connection(Connection::open(path)?)
    }

    pub fn in_memory() -> rusqlite::Result<Db> {
        Db::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> rusqlite::Result<Db> {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
        let done = conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? as usize;
        for (at, sql) in MIGRATIONS.iter().enumerate().skip(done) {
            conn.execute_batch(sql)?;
            conn.execute_batch(&format!("PRAGMA user_version = {}", at + 1))?;
        }
        Ok(Db { conn: Mutex::new(conn) })
    }

    pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Adds an account; `Ok(None)` when the email is taken.
    pub fn create_user(&self, email: &str, password_hash: &str, now: i64) -> rusqlite::Result<Option<i64>> {
        let conn = self.conn();
        match conn.execute("INSERT INTO users (email, password_hash, created_at) VALUES (?1, ?2, ?3)", params![email, password_hash, now]) {
            Ok(_) => Ok(Some(conn.last_insert_rowid())),
            Err(rusqlite::Error::SqliteFailure(error, _)) if error.code == rusqlite::ErrorCode::ConstraintViolation => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn user_by_email(&self, email: &str) -> rusqlite::Result<Option<User>> {
        self.conn()
            .query_row("SELECT id, email, password_hash, disabled FROM users WHERE email = ?1", params![email], user_row)
            .optional()
    }

    pub fn add_session(&self, id_hash: &str, user_id: i64, now: i64, expires_at: i64) -> rusqlite::Result<()> {
        self.conn().execute("INSERT INTO sessions (id_hash, user_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)", params![id_hash, user_id, now, expires_at])?;
        Ok(())
    }

    /// The account a session belongs to, unless it ran out or the account is disabled. Expired sessions found are deleted.
    pub fn user_of_session(&self, id_hash: &str, now: i64) -> rusqlite::Result<Option<User>> {
        let conn = self.conn();
        let found = conn
            .query_row(
                "SELECT u.id, u.email, u.password_hash, u.disabled, s.expires_at FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.id_hash = ?1",
                params![id_hash],
                |row| Ok((user_row(row)?, row.get::<_, i64>(4)?)),
            )
            .optional()?;
        match found {
            Some((_, expires_at)) if expires_at <= now => {
                conn.execute("DELETE FROM sessions WHERE id_hash = ?1", params![id_hash])?;
                Ok(None)
            }
            Some((user, _)) if !user.disabled => Ok(Some(user)),
            _ => Ok(None),
        }
    }

    pub fn delete_session(&self, id_hash: &str) -> rusqlite::Result<()> {
        self.conn().execute("DELETE FROM sessions WHERE id_hash = ?1", params![id_hash])?;
        Ok(())
    }

    pub fn delete_expired_sessions(&self, now: i64) -> rusqlite::Result<usize> {
        self.conn().execute("DELETE FROM sessions WHERE expires_at <= ?1", params![now])
    }

    pub fn set_disabled(&self, email: &str, disabled: bool) -> rusqlite::Result<()> {
        self.conn().execute("UPDATE users SET disabled = ?2 WHERE email = ?1", params![email, disabled])?;
        Ok(())
    }
}

fn user_row(row: &rusqlite::Row) -> rusqlite::Result<User> {
    Ok(User { id: row.get(0)?, email: row.get(1)?, password_hash: row.get(2)?, disabled: row.get::<_, i64>(3)? != 0 })
}
