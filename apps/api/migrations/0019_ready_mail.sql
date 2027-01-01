-- "Your video is ready" (src/ready.ts).

-- Whether the person wants it.
ALTER TABLE users ADD COLUMN email_ready INTEGER NOT NULL DEFAULT 1;
-- When the job's page last asked about it, from where somebody could learn that it had ended.
ALTER TABLE jobs ADD COLUMN seen_at INTEGER;
-- When its end was written about; NULL: not yet.
ALTER TABLE jobs ADD COLUMN told_at INTEGER;
-- Nothing is written about what ended before this.
UPDATE jobs SET told_at = 0 WHERE finished_at IS NOT NULL;
CREATE INDEX jobs_untold ON jobs(finished_at) WHERE told_at IS NULL;
