# Security review: "your video is ready" email and browser note (p2-readymail)

**Verdict: PASS.** No finding. Reviewed `git diff main...74d6249`.

## Checked

- Unsubscribe link: HMAC-SHA256 over `unsubscribe-ready:<userId>`, compared in constant time. The other value signed with that
  secret is a mailbox (always holds `@`), so neither can stand in for the other. The link never runs out and can only switch
  that one account's ready emails off. It is after `#`, and takes a button press, so a mail scanner changes nothing.
  Rate-limited by address. No `List-Unsubscribe` header is sent, so RFC 8058 does not apply (a mail client's one-press POST
  would be refused by the same-site check if the header were added without an exception).
- `PATCH /api/me` needs the session, is under the same-site check and changes only the caller's row.
- Subject and body: fixed words, counts and credits. No title, file name or other text from a person or a model.
- Links: `APP_URL` plus the job's own page and the unsubscribe page; HTML is escaped.
- Bombing: only confirmed accounts, jobs over 2 minutes, one email a job (claimed before sending), 20 an account a day, and
  none once 80% of the daily cap is used, which leaves the rest for confirming and password emails.
- Refund sum: the closing release of the job, which is what goes back after what was charged.
- Migration: three added columns with safe defaults; ended jobs are marked told, so nothing old is mailed. It runs before the
  Worker in the deploy script.

## Tests run

API 473 passed and web 914 passed, typechecks clean.
