-- Buying credits (docs/integrations/dodo.md). A payment is matched by the checkout session this API opened, never by what
-- it says about itself. Like the ledger these rows are the books: ids and amounts, no address, kept when an account goes.
CREATE TABLE checkouts (
  session_id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  product_id TEXT NOT NULL,
  -- What was offered when it was opened, from our own price table.
  credits INTEGER NOT NULL,
  price_cents INTEGER NOT NULL,
  currency TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX checkouts_user ON checkouts(user_id);

-- Only payments that were confirmed and matched. What it is worth to the account now follows from this row and its
-- disputes; the ledger rows `pay:<id>:<n>` are what was actually added and taken back.
CREATE TABLE payments (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  user_id TEXT NOT NULL,
  credits INTEGER NOT NULL,
  total_cents INTEGER NOT NULL CHECK (total_cents > 0),
  -- Only ever rises, so that news arriving out of order cannot give credits back.
  refunded_cents INTEGER NOT NULL DEFAULT 0,
  currency TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX payments_user ON payments(user_id);

CREATE TABLE payment_disputes (
  id TEXT PRIMARY KEY,
  payment_id TEXT NOT NULL,
  status TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX payment_disputes_payment ON payment_disputes(payment_id);

-- The `webhook-id` of every message dealt with, written after it was.
CREATE TABLE payment_events (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL
);
