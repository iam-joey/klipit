//! What the home folder knows about its objects: which files are in the bucket, how big and when they were last used.
//! A small SQLite file (`objects.db`) in the home folder; a row exists only after the object was stored in full.

use std::path::Path;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

/// What a stored file is for: a source (the original upload, the downloaded picture and sound; deleted after a while) or an output
/// (a clip, a cover; kept).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Source,
    Output,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Source => "source",
            Kind::Output => "output",
        }
    }

    fn of(word: &str) -> Kind {
        if word == "source" {
            Kind::Source
        } else {
            Kind::Output
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The path inside the home folder, with `/`.
    pub path: String,
    pub size: u64,
    /// The file's modified time (Unix seconds) when it was stored or fetched: a local file that differs has changed since.
    pub mtime: i64,
    pub kind: Kind,
    pub stored_at: i64,
    pub last_access: i64,
}

pub struct Index {
    db: Connection,
}

impl Index {
    pub fn open(home: &Path) -> Result<Index> {
        let db = Connection::open(home.join("objects.db"))?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS objects (path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL, kind TEXT NOT NULL,
               stored_at INTEGER NOT NULL, last_access INTEGER NOT NULL);",
        )?;
        Ok(Index { db })
    }

    pub fn put(&self, row: &Row) -> Result<()> {
        self.db.execute(
            "INSERT INTO objects (path, size, mtime, kind, stored_at, last_access) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(path) DO UPDATE SET size = ?2, mtime = ?3, kind = ?4, stored_at = ?5, last_access = ?6",
            params![row.path, row.size as i64, row.mtime, row.kind.word(), row.stored_at, row.last_access],
        )?;
        Ok(())
    }

    fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
        Ok(Row { path: r.get(0)?, size: r.get::<_, i64>(1)? as u64, mtime: r.get(2)?, kind: Kind::of(&r.get::<_, String>(3)?), stored_at: r.get(4)?, last_access: r.get(5)? })
    }

    pub fn get(&self, path: &str) -> Result<Option<Row>> {
        Ok(self.db.query_row("SELECT path, size, mtime, kind, stored_at, last_access FROM objects WHERE path = ?1", [path], Self::row).optional()?)
    }

    /// Every row whose path starts with `prefix`.
    pub fn under(&self, prefix: &str) -> Result<Vec<Row>> {
        let like = format!("{}%", prefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let mut query = self.db.prepare("SELECT path, size, mtime, kind, stored_at, last_access FROM objects WHERE path LIKE ?1 ESCAPE '\\' ORDER BY path")?;
        let rows = query.query_map([like], Self::row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn all(&self) -> Result<Vec<Row>> {
        self.under("")
    }

    pub fn touch(&self, path: &str, now: i64) -> Result<()> {
        self.db.execute("UPDATE objects SET last_access = ?2 WHERE path = ?1", params![path, now])?;
        Ok(())
    }

    /// After a file was fetched again: its new modified time.
    pub fn fetched(&self, path: &str, mtime: i64, now: i64) -> Result<()> {
        self.db.execute("UPDATE objects SET mtime = ?2, last_access = ?3 WHERE path = ?1", params![path, mtime, now])?;
        Ok(())
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        self.db.execute("DELETE FROM objects WHERE path = ?1", [path])?;
        Ok(())
    }
}
