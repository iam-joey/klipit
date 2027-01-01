-- In a line, why the moment of a clip was picked, as the engine said it; the website shows it under the clip. NULL for a clip that
-- was not picked from a longer video, and for those made before this.
ALTER TABLE clips ADD COLUMN reason TEXT;
