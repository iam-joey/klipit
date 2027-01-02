-- Footage kept only for the inserts of a one-shot edit (jobs.ts): not in the person's b-roll library, and it takes no room
-- there.
ALTER TABLE broll_clips ADD COLUMN unlisted INTEGER NOT NULL DEFAULT 0;
-- How many b-roll inserts a whole recording's video was made with, as the engine said; null where it said nothing.
ALTER TABLE clips ADD COLUMN broll INTEGER;
