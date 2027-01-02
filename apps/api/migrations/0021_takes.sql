-- "Edit my video" of several files, joined into one (docs/phase2-editing.md). `take`: uploaded as one of several, or where
-- more can be added, so one with no sound is kept. `silent`: it has none (its stretch of the joined video is silent; by
-- itself it cannot be used). `width`, `height` and `hdr`: the picture as the probe saw it, for how much work joining is.
ALTER TABLE uploads ADD COLUMN take INTEGER NOT NULL DEFAULT 0;
ALTER TABLE uploads ADD COLUMN silent INTEGER NOT NULL DEFAULT 0;
ALTER TABLE uploads ADD COLUMN width INTEGER;
ALTER TABLE uploads ADD COLUMN height INTEGER;
ALTER TABLE uploads ADD COLUMN hdr INTEGER NOT NULL DEFAULT 0;
