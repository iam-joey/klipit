-- What the AI suggests for an edit until it is applied, discarded or the edit changes (docs/phase2-editing.md, "AI
-- edit"): {jobId, rev, patch, summary}, at most one per account. It goes with the edit's row.
ALTER TABLE edits ADD COLUMN suggestion_json TEXT;
