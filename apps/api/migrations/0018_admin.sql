-- The website's admin page (src/adminWeb.ts).

-- Which admin did or looked at it: an account id, for what was done from the website.
ALTER TABLE audit ADD COLUMN by_account TEXT;

-- What admins did cannot be rewritten or removed. Only failed sign-ins are ever deleted (maintenance.ts).
CREATE TRIGGER audit_no_update
BEFORE UPDATE ON audit
BEGIN
  SELECT RAISE(ABORT, 'audit_is_append_only');
END;
CREATE TRIGGER audit_admin_no_delete
BEFORE DELETE ON audit
WHEN OLD.action LIKE 'admin%'
BEGIN
  SELECT RAISE(ABORT, 'audit_is_append_only');
END;
CREATE TRIGGER audit_no_replace
BEFORE INSERT ON audit
WHEN EXISTS (SELECT 1 FROM audit WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'audit_is_append_only');
END;

-- The one row: a hash of ADMIN_EMAILS and since when it has been that. A session older than that is not the admin page's.
CREATE TABLE admin_list (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  hash TEXT NOT NULL,
  since INTEGER NOT NULL
);
