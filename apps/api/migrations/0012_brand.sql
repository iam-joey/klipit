-- The brand kit and the saved templates of a person (docs/phase2-editing.md, "Templates and brand kit").
CREATE TABLE brand_kits (
  user_id TEXT PRIMARY KEY REFERENCES users(id),
  colours_json TEXT NOT NULL DEFAULT '[]',
  font TEXT,
  -- A picture that was looked at (picture.ts), under the person's own folder.
  logo_key TEXT,
  logo_type TEXT,
  logo_width INTEGER,
  logo_height INTEGER,
  logo_bytes INTEGER,
  -- What was announced for an upload not yet looked at; `pending_at` stays until the sweep has emptied its place.
  pending_type TEXT,
  pending_size INTEGER,
  pending_at INTEGER,
  updated_at INTEGER NOT NULL
);

CREATE TABLE templates (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  name TEXT NOT NULL,
  -- A TemplateStyle (packages/editdoc/src/style.ts).
  style_json TEXT NOT NULL,
  is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX templates_user ON templates(user_id, created_at);
-- One at most is put on new videos.
CREATE UNIQUE INDEX templates_default ON templates(user_id) WHERE is_default = 1;
