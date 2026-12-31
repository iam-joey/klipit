-- After a restore, each of these must give no rows.
-- A balance below zero.
SELECT user_id, SUM(delta) AS balance FROM credit_ledger GROUP BY user_id HAVING SUM(delta) < 0;
-- A job that has ended and still holds credits.
SELECT j.id AS job_still_holding, -SUM(l.delta) AS held FROM jobs j JOIN credit_ledger l ON l.job_id = j.id AND l.kind IN ('hold', 'release')
  WHERE j.status IN ('done', 'failed', 'cancelled') GROUP BY j.id HAVING SUM(l.delta) <> 0;
-- A session of an account that is gone.
SELECT s.user_id FROM sessions s LEFT JOIN users u ON u.id = s.user_id WHERE u.id IS NULL;
