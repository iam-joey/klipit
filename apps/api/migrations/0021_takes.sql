-- "Edit my video" of several files, joined into one (docs/phase2-editing.md). `take`: uploaded as one of several, so one with
-- no sound is kept. `silent`: it has none (its stretch of the joined video is silent; by itself it cannot be used).
ALTER TABLE uploads ADD COLUMN take INTEGER NOT NULL DEFAULT 0;
ALTER TABLE uploads ADD COLUMN silent INTEGER NOT NULL DEFAULT 0;
