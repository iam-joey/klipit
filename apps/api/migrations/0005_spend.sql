-- What the cost caps and the daily cleanup ask every minute, or at every start of a job.
CREATE INDEX job_events_spent ON job_events(created_at, job_id, cost_microusd);
CREATE INDEX credit_ledger_signup ON credit_ledger(created_at, delta) WHERE kind = 'signup';
CREATE INDEX users_unconfirmed ON users(created_at) WHERE verified_at IS NULL;
CREATE INDEX audit_failed_signin ON audit(at) WHERE action = 'signin_failed';
