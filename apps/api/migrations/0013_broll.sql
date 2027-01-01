-- B-roll (docs/phase2-editing.md, "B-roll"): each person's own videos, our gallery of the stock footage fetched once, and
-- the stock services' answers, which are kept a day.
CREATE TABLE broll_clips (
  user_id TEXT NOT NULL REFERENCES users(id),
  -- The asset of an edit document: broll_<pexels|pixabay>_<number>, or broll_up_<16 hex> for an upload.
  asset TEXT NOT NULL,
  -- 'pending': an upload announced, not yet arrived and looked at.
  status TEXT NOT NULL CHECK (status IN ('pending', 'ready')),
  source TEXT NOT NULL CHECK (source IN ('pexels', 'pixabay', 'upload')),
  page TEXT NOT NULL DEFAULT '',
  author TEXT NOT NULL DEFAULT '',
  words TEXT NOT NULL DEFAULT '',
  -- The announced bytes while pending, then the file's.
  bytes INTEGER NOT NULL,
  width INTEGER,
  height INTEGER,
  duration REAL,
  fps REAL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (user_id, asset)
);
CREATE INDEX broll_clips_age ON broll_clips (created_at);

-- Stock footage only, never a person's upload: the file is `gallery/<hash>.mp4`.
CREATE TABLE gallery (
  hash TEXT PRIMARY KEY,
  source TEXT NOT NULL CHECK (source IN ('pexels', 'pixabay')),
  source_id INTEGER NOT NULL,
  licence TEXT NOT NULL,
  page TEXT NOT NULL,
  author TEXT NOT NULL,
  -- What the service says is in it; never what a person searched for.
  words TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  width INTEGER NOT NULL,
  height INTEGER NOT NULL,
  duration REAL NOT NULL,
  fps REAL NOT NULL,
  created_at INTEGER NOT NULL,
  -- When somebody last took it; the gallery, when full, drops what was taken longest ago.
  used_at INTEGER,
  UNIQUE (source, source_id)
);
CREATE INDEX gallery_new ON gallery (created_at);
CREATE INDEX gallery_used ON gallery (COALESCE(used_at, created_at));

-- Every place an upload may land. A link writes there again for as long as it is good, whether or not its clip is still
-- wanted, so the place is emptied once the link has long run out.
CREATE TABLE upload_links (
  key TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  created_at INTEGER NOT NULL
);
CREATE INDEX upload_links_age ON upload_links (created_at);

CREATE TABLE stock_searches (
  source TEXT NOT NULL,
  query TEXT NOT NULL,
  found_json TEXT NOT NULL,
  at INTEGER NOT NULL,
  PRIMARY KEY (source, query)
);
