-- How long an uploaded video runs, as the engine's probe says; null until it has been asked.
ALTER TABLE uploads ADD COLUMN duration_seconds REAL;
