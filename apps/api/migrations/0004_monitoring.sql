-- What the checks last found, one row for each thing looked at (src/watch.ts, src/health.ts).
CREATE TABLE checks (
  name TEXT PRIMARY KEY,
  -- When it was last looked at.
  at INTEGER NOT NULL,
  -- How many times in a row it has failed; 0: it was well.
  fails INTEGER NOT NULL DEFAULT 0
);

-- The checks ask by time every minute: without these they would read every row there has ever been.
CREATE INDEX job_events_at ON job_events(created_at);
CREATE INDEX jobs_finished ON jobs(status, finished_at);
