-- Gives back what ended jobs still hold (a job that ended while the backup was being read). Safe to run again.
INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
  SELECT j.user_id, -SUM(l.delta), 'release', j.id, 'job:' || j.id || ':release:restore', unixepoch()
  FROM jobs j JOIN credit_ledger l ON l.job_id = j.id AND l.kind IN ('hold', 'release')
  WHERE j.status IN ('done', 'failed', 'cancelled') GROUP BY j.id HAVING SUM(l.delta) < 0;
