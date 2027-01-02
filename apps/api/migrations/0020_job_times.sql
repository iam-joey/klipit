-- The last done jobs of a kind, which time left is worked out from (src/eta.ts) every time a job at work is asked about.
CREATE INDEX jobs_done ON jobs(kind, finished_at) WHERE status = 'done';
