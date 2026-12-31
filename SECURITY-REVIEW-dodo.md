# Security review: credit packs through Dodo Payments (branch p3-dodo), 2027-01-01

Reviewed: `git diff db7e019..p3-dodo` (abd477f ledger triggers and restore step, e668e69 payments) at e668e69. It merges
into main f8f6121 without conflicts.

**Merge gate: passed.** No critical, high or medium. 2 low, and notes to settle before `PAYMENTS_ENABLED=true`.

Run here, before the review tests were added: API 203 tests and `npm run check`; website 699 tests; `tools/security-tests`
against `apps/api` in `wrangler dev` 60 pass, 1 skipped (the preview-only check); deploy and review tests 12 pass; the
backup restore drill, with the new triggers. No real or test Dodo account was used; only Dodo's public documentation was read.

Tests, each failing until fixed: `apps/api/test/review/dodo.test.ts` (L1) and `apps/web/src/cloud/dodo.review.test.tsx`
(L2). They turn `npm test` red in both until then.

## Low

### L1. The one email about a payment that gave no credits can be lost
- Where: `apps/api/src/payments.ts:206` and `:210` (`tell` then `return`), `:261` (the dispute and refund email);
  `apps/api/src/alerts.ts:36` (a failed send is swallowed and left for "the next run").
- What happens: the webhook has no next run. It answers 200 and notes the message as done, so Dodo does not send it again.
  A buyer has paid and got nothing, or a dispute has 10 days to be answered, and only a log line says so.
- Fix: let a failed alert email make the webhook answer non-2xx (the ledger work is safe to repeat), or keep what is still
  to be told and send it from `maintain`.

### L2. The buyer's email address stays in the website's address after paying
- Where: `apps/web/src/cloud/BuyCredits.tsx:25`; `payments.ts:100` (`return_url`).
- What happens: Dodo appends `payment_id`, `status` and `email` to `return_url`
  (https://docs.dodopayments.com/developer-resources/checkout-session). The address with the email stays in the address bar
  and the browser's history, and the host of the website sees it. PostHog and Sentry strip the query already.
- Fix: on arrival, replace the address with `/account?checkout=returned`. The host's own request record is not reached by
  this; check what the website's host keeps.

## Notes, before selling

- **Abandoned cart recovery** (off by default in Dodo) opens a new checkout session with a new id, so that payment would give
  no credits. Leave it off, and add that to `docs/integrations/dodo.md`.
- **A read that lags.** If `GET /payments` did not yet show what a message is about (not `succeeded`, or no refund yet),
  the message is noted as done and not asked for again. Dodo says a delivery carries the latest state; see in test mode.
- **In test mode, also see:** that a retry has a fresh `webhook-timestamp`; a business purchase with a tax id on a
  tax-inclusive price (a lower total would give no credits); what `dispute.expired` means (it is treated as lost).
- **Debt is per account.** Deleting the account and signing up again drops it. A second address does the same, so tying it
  to the mailbox would not buy much.
- **Waiting jobs** made before a dispute still run; their credits were already held.
- **Staging** with Dodo test mode turns free test cards into credits that spend real engine money: keep sign-up by invite.
- **Terms** still say "You cannot buy credits yet" (`Terms.tsx:71`); change it in the same release that switches selling on.

## Checked and holding

- **Signature** as Dodo documents it (https://docs.dodopayments.com/developer-resources/webhooks): `webhook-id`,
  `webhook-timestamp`, `webhook-signature`; HMAC-SHA256 over `id.timestamp.body` with the base64-decoded `whsec_` secret;
  any `v1` entry may match; 5 minutes either way. Signed over the raw bytes, compared with `crypto.subtle.verify`.
- **Once only.** The ledger is moved to what a payment is worth by one `INSERT ... SELECT`, inside one D1 batch with the
  payment's rows. Repeats, parallel deliveries and the cron compute a difference of zero. Message ids are noted after success.
- **Order.** The payment is read back from Dodo; a refund or dispute heard first gives nothing; a refunded sum only rises;
  a late "opened" does not undo a decision.
- **What is paid for.** Only `succeeded`, one product, quantity 1, no add-ons, USD, our price with tax on top or inside,
  through a checkout session this API stored. Metadata, the message's amounts and the browser's fields are not read.
- **Claw-back** takes no more than the payment added nor than is free, never below zero, and blocks only the payer's new jobs.
  A job made at the same moment cannot spend what is owed: the take and the hold each go through the never-negative trigger.
- **Switch.** Off: no packs offered and checkout is 404 (401 when signed out). The webhook stays while its secrets and URL
  are set, on purpose, for refunds and disputes; without a stored checkout it can add nothing. Production refuses to deploy
  selling against Dodo's test address.
- **Redirects, keys, page.** `return_url` comes from `APP_URL`, the payment address from Dodo and is followed only if it is a
  web address. The key and secret are Worker secrets, in the scrub list, and not logged. The Buy panel renders text only.
- **Ledger triggers.** Every insert into `credit_ledger` in the code avoids an existing key before writing.
