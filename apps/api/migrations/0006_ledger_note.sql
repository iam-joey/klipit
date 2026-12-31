-- What staff wrote when giving or correcting credits can name a person, so it goes when their account is deleted. That is
-- the one change the ledger now takes: the `reason` leaves `detail_json`; no amount, owner or date can be touched.
DROP TRIGGER credit_ledger_no_update;
CREATE TRIGGER credit_ledger_no_update
BEFORE UPDATE ON credit_ledger
WHEN NEW.id IS NOT OLD.id OR NEW.user_id IS NOT OLD.user_id OR NEW.delta IS NOT OLD.delta OR NEW.kind IS NOT OLD.kind
  OR NEW.job_id IS NOT OLD.job_id OR NEW.key IS NOT OLD.key OR NEW.created_at IS NOT OLD.created_at
  OR NEW.detail_json IS NOT json_remove(OLD.detail_json, '$.reason')
BEGIN
  SELECT RAISE(ABORT, 'ledger_is_append_only');
END;
