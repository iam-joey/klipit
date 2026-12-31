-- "Append only" was held against UPDATE alone: a DELETE, or an INSERT OR REPLACE (which removes the old row without
-- firing a delete trigger), could still rewrite the history. Both are refused. The insert trigger fires before
-- ON CONFLICT is looked at, so a row that must be written once looks for its key first (NOT EXISTS).
CREATE TRIGGER credit_ledger_no_delete
BEFORE DELETE ON credit_ledger
BEGIN
  SELECT RAISE(ABORT, 'ledger_is_append_only');
END;
CREATE TRIGGER credit_ledger_no_replace
BEFORE INSERT ON credit_ledger
WHEN EXISTS (SELECT 1 FROM credit_ledger WHERE key = NEW.key OR id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'ledger_is_append_only');
END;
