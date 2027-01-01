-- What was suggested for an edit's opening line, title and thumbnail words (docs/phase2-editing.md, "Hooks, title and thumbnails"):
-- {jobId, openings, titles, thumbnails}. Kept until they are asked for again, so that picking one loses none of the others. It goes with the edit's row.
ALTER TABLE edits ADD COLUMN hooks_json TEXT;
