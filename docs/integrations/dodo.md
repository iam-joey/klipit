# Dodo Payments (selling credit packs on the website)

Read on 2027-01-01 from the official docs; nothing was tried against a real or test account. Read the fees and the
acceptance policy again before launch.

## Before anything is sold (founder)

- **Approval.** Dodo reviews "AI content generation" products (no impersonation, scraping or deepfakes) and prohibits
  "unauthorized media downloads" and tools against a site's terms. Fetching a YouTube link may be read that way. "Stored
  value" and "cloud compute credits" are on the prohibited list; prepaid credits for one's own product are not covered
  either way. Ask compliance@dodopayments.com, describing both the link feature and the credits, before building on this.
- **Verification.** India is a supported merchant country (payouts in INR or USD). It needs the PAN, and every director
  or beneficial owner has to verify with an ID from a listed country.
- **Prices.** The packs in `apps/api/src/payments.ts` are placeholders: $5 = 500, $10 = 1,000, $25 = 2,500 credits
  (1 credit = 1 US cent, no bonus). A fixed fee per payment makes very small packs poor value: see
  https://dodopayments.com/pricing.
- **Tax in or on top.** A product is either tax-inclusive or tax is added at checkout. Both pass the amount check.
- **Currency.** Built for USD only. UPI needs a billing address in India and a price in INR (at least 5 rupees and about
  $0.50), so Indian buyers pay by card or Apple Pay until INR packs exist.
- **Refund policy.** The terms say bought credits are not refundable unless clips were not delivered or the law says so.
  Dodo itself lets a customer ask for a refund within 7 days; check the two agree.

## What Dodo does as merchant of record

Dodo is the legal seller: it charges the card (PCI), collects and pays sales tax, VAT and GST, issues the invoices, and
shows as `DODOPAY_...` on a statement. We still owe income or corporate tax on payouts, answer for the product, and bear
refunds and chargebacks. Payouts: threshold $100 by default (at least $50), $5 fee under $1,000.

## The API as used

- Base `https://test.dodopayments.com` or `https://live.dodopayments.com`, `Authorization: Bearer <key>`. Test keys and
  products are separate from live ones.
- `POST /checkouts` with `product_cart [{product_id, quantity}]`, `customer {email}`, `return_url`, `cancel_url`,
  `billing_currency`, `feature_flags {allow_discount_code, allow_currency_selection}` → `{session_id, checkout_url}`.
  The link is used once and expires after 24 h by default; a payment begun before that can still succeed. A live
  `return_url` domain must be approved.
- `GET /payments/{payment_id}` → `status`, `total_amount` (smallest unit, tax included), `tax`, `currency`,
  `product_cart`, `checkout_session_id`, `refunds [{status, amount?}]`, `refund_status` (`partial`, `full`),
  `disputes [{dispute_id, dispute_status}]`.
- Packs are **one-time** products. Subscriptions (with their own events, and in India e-mandate rules) are not used.
- Payment links: a static link lets the buyer set metadata, so it is not used and metadata is never believed. A payment
  is matched by the `checkout_session_id` we stored when we opened the checkout.

## Webhooks

Standard Webhooks. Headers `webhook-id`, `webhook-timestamp` (unix seconds), `webhook-signature` (space-separated
`v1,<base64>`); the signature is HMAC-SHA256 of `id.timestamp.rawbody` with the bytes of `whsec_<base64>`. Dodo states no
time window; we allow 5 minutes, as the standard libraries do. Up to 8 attempts (at once, 5 s, 5 min, 30 min, 2 h, 5 h,
10 h, 10 h); anything but 2xx within 30 s is a failure. Messages can arrive twice and out of order.

Events used: `payment.succeeded`, `refund.succeeded`, `dispute.opened|challenged|accepted|cancelled|expired|won|lost`.
An early chargeback resolution shows as `dispute.lost` or `refund.succeeded`.

## Refunds and disputes

Refunds are made in the dashboard or by API, in full or in part, within 30 days; they are paid from our Dodo balance and
the original fees are not returned. A dispute takes the amount and a fee at once; there are 10 days to answer it, the bank
may take 60 to 75 days, and the fee is kept even when it is won. Being the merchant of record does not take the cost away.

## What the code does (`apps/api/src/payments.ts`)

- Sells only when `PAYMENTS_ENABLED=true` and every `DODO_*` setting is there. Off by default.
- The webhook works whenever its two secrets and the URL are set, also with selling off.
- A message only names a payment. It is read back with `GET /payments/{id}`; credits are added only if it `succeeded`,
  belongs to a checkout we opened, holds that one product once, in USD, at our price (with tax on top or inside).
  Anything else adds nothing and emails the founder.
- **The email is not lost.** What the founder has to hear (no credits, a refund, a dispute) is stored before the message is
  noted as done, and the minute cron emails it until it went. The webhook still answers 200: the books are written, and
  Dodo's retries would not help a mail service that is down.
- What a payment is worth is recomputed each time: its credits, less the refunded share (rounded against the buyer),
  nothing while a dispute is open or lost. The ledger moves to that figure in one statement, so repeats and late messages
  change nothing. A refunded amount only rises; a decided dispute stays decided, and a loss overrides a win.
- Spent credits cannot be taken back: the balance never goes below zero, the rest is **owed**, new jobs are refused
  (402 `payment_reversed`), and the next free credits pay it (`credits grant` can be used to forgive it). Running jobs
  are not cancelled. The founder is emailed; `tools/admin user` shows payments and what is owed.
- Paid credits are `grant` rows, so they lift the account's daily cost cap (to $10) until taken back.
- Back from paying, Dodo adds the buyer's `email` to the return address. The website takes it out of the address before
  anything else runs; the website host's own request log still sees that one request, so check what Cloudflare Pages keeps.
- Kept after an account is deleted, as books: checkouts paid and payments (ids and amounts, no address). Unpaid checkouts
  and message ids go after 30 days. A payment for a deleted account adds nothing and emails the founder.

## Setting it up (test mode first)

- **Abandoned cart recovery off** (Dodo's default; leave it). It opens a new checkout session with a new id, and that
  payment would give no credits.
- **Staging invite-only** (`SIGNUPS=invite` or `closed`; the deploy refuses `open` while staging sells): test cards are
  free, the engine's minutes they buy are real.

1. In Dodo (test mode): three one-time products at the pack prices, adaptive currency off; an API key; a webhook to
   `https://<DOMAIN>/internal/payments/dodo` with the events above, and its signing secret.
2. In `deploy/cloudflare/env/staging.env` fill `PAYMENTS_ENABLED=true` and the `DODO_*` lines, deploy.
3. Try with test cards: a purchase, a partial and a full refund, a dispute, and "resend" of a message. Check two things
   the docs do not spell out: that a retry carries a fresh `webhook-timestamp` (otherwise retries after 5 minutes are
   refused), and what `GET /payments` lists for a partial refund's `amount`. Also: that `GET /payments` already shows what
   a message is about (a read that lags would be noted as done), a business purchase with a tax id on a tax-inclusive price
   (a lower total gives no credits), and what `dispute.expired` means (treated as lost).
4. Production refuses to deploy selling against the test URL. If every retry of a message failed (an outage of more than
   a day), send it again from the dashboard.

## Links

- https://docs.dodopayments.com/developer-resources/integration-guide
- https://docs.dodopayments.com/developer-resources/checkout-session
- https://docs.dodopayments.com/api-reference/checkout-sessions/create
- https://docs.dodopayments.com/api-reference/payments/get-payments-1
- https://docs.dodopayments.com/api-reference/refunds/get-refunds-1
- https://docs.dodopayments.com/developer-resources/webhooks
- https://docs.dodopayments.com/developer-resources/webhooks/intents/webhook-events-guide
- https://docs.dodopayments.com/api-reference/webhooks/intents/dispute
- https://docs.dodopayments.com/api-reference/metadata
- https://docs.dodopayments.com/features/transactions/refunds
- https://docs.dodopayments.com/features/transactions/disputes
- https://docs.dodopayments.com/features/mor-introduction
- https://docs.dodopayments.com/features/one-time-payment-products
- https://docs.dodopayments.com/features/adaptive-currency
- https://docs.dodopayments.com/features/payment-methods/india
- https://docs.dodopayments.com/features/payouts/payout-structure
- https://docs.dodopayments.com/miscellaneous/test-mode-vs-live-mode
- https://docs.dodopayments.com/miscellaneous/accepted-countries-and-territories
- https://docs.dodopayments.com/miscellaneous/merchant-acceptance
- https://github.com/standard-webhooks/standard-webhooks/blob/main/spec/standard-webhooks.md
