-- What the founder has to be told about money (a payment that gave no credits, a refund, a dispute). The webhook answers
-- 200 once the books are written, so Dodo does not send it again: the words are kept here until an email of them went.
CREATE TABLE payment_notices (
  name TEXT PRIMARY KEY,
  subject TEXT NOT NULL,
  line TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  sent_at INTEGER
);
CREATE INDEX payment_notices_unsent ON payment_notices(created_at) WHERE sent_at IS NULL;
