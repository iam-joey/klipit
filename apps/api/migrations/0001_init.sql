-- Times are seconds since 1970 (UTC). Ids are random hex strings made by the Worker.

CREATE TABLE users (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL UNIQUE,
  password_hash TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  verified_at INTEGER,
  disabled INTEGER NOT NULL DEFAULT 0,
  invite_code TEXT
);

-- Only the hash of the cookie's value is kept, so a copy of the database signs nobody in.
CREATE TABLE sessions (
  id_hash TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX sessions_user ON sessions(user_id);

CREATE TABLE invites (
  code TEXT PRIMARY KEY,
  max_uses INTEGER NOT NULL DEFAULT 1,
  uses INTEGER NOT NULL DEFAULT 0,
  expires_at INTEGER,
  created_at INTEGER NOT NULL DEFAULT (unixepoch()),
  note TEXT
);

-- The links sent by email: single use, short life, stored as a hash.
CREATE TABLE email_tokens (
  token_hash TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  kind TEXT NOT NULL CHECK (kind IN ('verify', 'reset')),
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  used_at INTEGER,
  -- 'verify': the password given at that sign-up; it counts only once typed again with a link.
  password_hash TEXT
);
CREATE INDEX email_tokens_user ON email_tokens(user_id, kind, created_at);

-- One row per attempt, counted in a sliding window (sign-in, sign-up, forgot...).
CREATE TABLE rate_events (
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL,
  at INTEGER NOT NULL
);
CREATE INDEX rate_events_key ON rate_events(key, at);

-- 1 credit = 1 US cent of what the person is charged. What can be spent = SUM(delta).
-- A job writes: hold (-the most it may cost) when it is made; as each clip is delivered, release and charge of what it has
-- cost so far; when it ends, release of the rest (and, ending well, the last charge first). `key`: each at most once.
CREATE TABLE credit_ledger (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  -- No reference to users: the rows stay (without any address) after an account is deleted, for the accounts' books.
  user_id TEXT NOT NULL,
  delta INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('signup', 'grant', 'hold', 'release', 'charge')),
  job_id TEXT,
  key TEXT NOT NULL UNIQUE,
  detail_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL
);
CREATE INDEX credit_ledger_user ON credit_ledger(user_id, id);
CREATE INDEX credit_ledger_job ON credit_ledger(job_id, kind);

-- The balance can never go below zero, whatever the code does.
CREATE TRIGGER credit_ledger_never_negative
BEFORE INSERT ON credit_ledger
WHEN NEW.delta < 0 AND (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE user_id = NEW.user_id) + NEW.delta < 0
BEGIN
  SELECT RAISE(ABORT, 'insufficient_credits');
END;

-- Append only: a mistake is corrected with a new row.
CREATE TRIGGER credit_ledger_no_update
BEFORE UPDATE ON credit_ledger
BEGIN
  SELECT RAISE(ABORT, 'ledger_is_append_only');
END;

CREATE TABLE uploads (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  key TEXT NOT NULL UNIQUE,
  r2_upload_id TEXT NOT NULL,
  name TEXT NOT NULL,
  size INTEGER NOT NULL,
  type TEXT NOT NULL,
  part_size INTEGER NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('pending', 'complete')),
  created_at INTEGER NOT NULL
);
CREATE INDEX uploads_user ON uploads(user_id, status);

CREATE TABLE jobs (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  kind TEXT NOT NULL DEFAULT 'clips',
  source_json TEXT NOT NULL,
  options_json TEXT NOT NULL,
  -- 'starting': admitted, start_job not answered yet.
  status TEXT NOT NULL CHECK (status IN ('queued', 'starting', 'running', 'done', 'failed', 'cancelled')),
  -- Fair share: how many of the same person's jobs are in front of this one. Lower lanes are admitted first.
  lane INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  admitted_at INTEGER,
  started_at INTEGER,
  finished_at INTEGER,
  updated_at INTEGER NOT NULL,
  retry_at INTEGER,
  start_attempts INTEGER NOT NULL DEFAULT 0,
  estimate_credits INTEGER NOT NULL,
  estimate_seconds INTEGER NOT NULL,
  -- A random mark written by the one statement that ends the job; the money statements of the same batch look for it.
  finished_by TEXT,
  -- Cancelled while on a machine: it keeps its place among the running until the engine has heard, or until this time.
  stopping_until INTEGER,
  -- When the files of an ended job were thrown away (they are kept 30 days).
  purged_at INTEGER,
  error_json TEXT
);
CREATE INDEX jobs_queue ON jobs(status, lane, created_at);
CREATE INDEX jobs_user ON jobs(user_id, status);
CREATE INDEX jobs_stopping ON jobs(stopping_until) WHERE stopping_until IS NOT NULL;

-- Every event of the engine, once: (job_id, seq) makes a repeat harmless. The job's steps and usage are read from here.
-- No reference to jobs: what was spent stays counted (ids and amounts only) after an account is deleted.
CREATE TABLE job_events (
  job_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  type TEXT NOT NULL,
  step TEXT,
  clip INTEGER,
  usage_json TEXT,
  cost_microusd INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (job_id, seq)
);

CREATE TABLE clips (
  job_id TEXT NOT NULL REFERENCES jobs(id),
  user_id TEXT NOT NULL REFERENCES users(id),
  n INTEGER NOT NULL,
  title TEXT NOT NULL,
  seconds REAL NOT NULL,
  video_key TEXT NOT NULL,
  thumb_key TEXT NOT NULL,
  PRIMARY KEY (job_id, n)
);

-- Folders of deleted accounts, swept again for a day: a job that was running may still write into them.
CREATE TABLE purges (
  prefix TEXT PRIMARY KEY,
  until INTEGER NOT NULL
);

-- Who did what, without addresses or secrets. Kept after an account is deleted.
CREATE TABLE audit (
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  action TEXT NOT NULL,
  user_id TEXT
);
CREATE INDEX audit_user ON audit(user_id, id);

-- When each alert to the founder was last raised.
CREATE TABLE alerts (
  name TEXT PRIMARY KEY,
  at INTEGER NOT NULL
);

-- Written only when the local test hooks are on (TEST_HOOKS=1 and a request to localhost); empty everywhere else.
CREATE TABLE test_outbox (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL,
  kind TEXT NOT NULL,
  token TEXT NOT NULL
);
