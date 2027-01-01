-- "Edit my video": how much of the recording its video is of, where the engine had to end it early (its picture stops),
-- so that the person is told. NULL for every other clip.
ALTER TABLE clips ADD COLUMN recording_seconds REAL;
