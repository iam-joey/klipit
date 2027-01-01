-- Posting finished clips to YouTube, TikTok and Facebook (docs/phase6-posting.md).

-- An account or Page the person connected. `sealed` is its tokens, encrypted (AES-256-GCM with POSTING_TOKEN_KEY); they
-- are nowhere else. `broken`: the platform no longer takes them.
CREATE TABLE social_accounts (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  platform TEXT NOT NULL,
  external_id TEXT NOT NULL,
  name TEXT NOT NULL,
  sealed TEXT NOT NULL,
  broken INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  checked_at INTEGER NOT NULL,
  UNIQUE (user_id, platform, external_id)
);

-- A login under way: the hash of its `state`, for ten minutes.
CREATE TABLE social_states (
  hash TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  platform TEXT NOT NULL,
  verifier TEXT NOT NULL,
  expires_at INTEGER NOT NULL
);

-- One clip going to one account. `progress` (sealed) is what was sent so far, written before anything that cannot be
-- taken back. `lease`: the one worker on it.
CREATE TABLE social_posts (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  account_id TEXT NOT NULL,
  platform TEXT NOT NULL,
  job_id TEXT NOT NULL,
  clip INTEGER NOT NULL,
  title TEXT NOT NULL,
  text TEXT NOT NULL,
  options_json TEXT NOT NULL,
  state TEXT NOT NULL,
  post_at INTEGER NOT NULL,
  next_at INTEGER NOT NULL,
  lease TEXT,
  lease_until INTEGER NOT NULL DEFAULT 0,
  attempts INTEGER NOT NULL DEFAULT 0,
  progress TEXT,
  note TEXT,
  url TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  finished_at INTEGER
);
CREATE INDEX social_posts_user ON social_posts(user_id, created_at);
CREATE INDEX social_posts_due ON social_posts(state, next_at);
CREATE INDEX social_posts_lease ON social_posts(account_id, lease_until);
-- A clip is on an account's way at most once: only a post that surely failed may be followed by another.
CREATE UNIQUE INDEX social_posts_once ON social_posts(account_id, job_id, clip) WHERE state <> 'failed';

-- Every upload begun, for the day's limit: removing a post or disconnecting an account does not empty it. Kept one day.
CREATE TABLE social_uploads (
  platform TEXT NOT NULL,
  external_id TEXT NOT NULL,
  user_id TEXT NOT NULL REFERENCES users(id),
  at INTEGER NOT NULL
);
CREATE INDEX social_uploads_user ON social_uploads(user_id, platform, at);
