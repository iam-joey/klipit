-- The web editor's documents (docs/phase2-editing.md): one per finished clip, with the steps that undo and redo it. Both
-- go with the job's files (30 days) and with the account.
CREATE TABLE edits (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  job_id TEXT NOT NULL REFERENCES jobs(id),
  clip INTEGER NOT NULL,
  -- The version a change must name; it is also the document's own `rev`.
  rev INTEGER NOT NULL,
  doc_json TEXT NOT NULL,
  -- A random mark written by the change that took this rev; the rows of its history are only written where it is found.
  mark TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE (job_id, clip)
);
-- What one account keeps is summed on every write (edits.ts): in bytes, and read from these indexes alone.
CREATE INDEX edits_size ON edits (user_id, length(CAST(doc_json AS BLOB)));

CREATE TABLE edit_steps (
  edit_id TEXT NOT NULL REFERENCES edits(id),
  seq INTEGER NOT NULL,
  user_id TEXT NOT NULL,
  by TEXT NOT NULL CHECK (by IN ('person', 'ai')),
  label TEXT NOT NULL,
  patch_json TEXT NOT NULL,
  inverse_json TEXT NOT NULL,
  undone INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (edit_id, seq)
);
CREATE INDEX edit_steps_size ON edit_steps (user_id, length(CAST(patch_json AS BLOB)) + length(CAST(inverse_json AS BLOB)));
