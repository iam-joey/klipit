-- What the engine's `probe` said about a YouTube video, kept for an hour so that the price and then the job ask once.
-- Public facts about the video only: nothing says who asked.
CREATE TABLE probes (
  video_id TEXT PRIMARY KEY,
  duration_seconds REAL NOT NULL,
  title TEXT NOT NULL,
  width INTEGER NOT NULL,
  height INTEGER NOT NULL,
  at INTEGER NOT NULL
);
CREATE INDEX probes_at ON probes(at);
