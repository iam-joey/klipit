# Resend (the emails: confirm the address, reset the password)

Read on 2026-12-31 from the official docs. Read the prices again before launch.

- `POST https://api.resend.com/emails`, header `Authorization: Bearer <key>`, JSON `{from, to, subject, html, text}`.
  Plain `fetch` is enough; no SDK.
- `Idempotency-Key` header (up to 256 characters, kept 24 h): a repeated request does not send twice.
- **Free:** 3,000 emails a month, **100 a day** (UTC day), 3 domains. **Pro:** $20 a month for 50,000, no daily cap, then
  $0.90 per 1,000. Over the quota: `429` `daily_quota_exceeded` / `monthly_quota_exceeded`; the email is not queued.
  With 100 free sign-ups a day already the ceiling, move to Pro before opening sign-ups.
- Rate limit: 10 requests a second for the whole team, `429` beyond.
- A sending domain must be verified (SPF and DKIM records; add DMARC too). Without it only the account's own address can
  be written to.
- Bounces must stay under 4 % and spam reports under 0.08 %, or sending is paused.
- Resend keeps the emails (and so the links in them) for 30 days: our links are single-use and end after 24 h (confirm)
  or 1 h (reset).

## Links

- https://resend.com/docs/api-reference/emails/send-email
- https://resend.com/docs/dashboard/emails/idempotency-keys
- https://resend.com/docs/knowledge-base/account-quotas-and-limits
- https://resend.com/docs/dashboard/domains/introduction
- https://resend.com/pricing

## In the code and tests

`apps/api/src/email.ts`. `RESEND_API_URL` can point somewhere else (tests and the local fake). `MAIL_MODE=log` writes the
links to the Worker's log instead of sending (local development only).
