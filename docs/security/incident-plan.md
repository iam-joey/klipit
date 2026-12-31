# Incident plan: what to do if there is a break-in

For a company of one founder plus AI helpers. **Print the first page or keep a copy outside the systems it is about.**
An AI helper may investigate and prepare changes; only the founder rotates keys, takes the product down, or writes to users.

## Who

| Role | Who | Backup |
|---|---|---|
| Decides, rotates keys, talks to users, reports to authorities | Founder | name one trusted person with a sealed recovery kit (to fill in) |
| Investigates logs and code, prepares fixes and messages | Claude Code session the founder starts | |
| Outside help | Cloudflare, Modal support; a security person if user data left | |

To fill in before launch: security contact address (`security@<domain>`), also in `/.well-known/security.txt`; where the
recovery codes are; the person above.

## How bad

- **1, act now:** user data seen or copied by someone else, a key leaked or an admin login taken, money draining.
- **2, today:** a hole that could cause 1 but shows no sign of use; one account taken over.
- **3, this week:** weakness with no real path to data or money.

## First hour (severity 1)

1. **Note the time** and start a plain log of everything seen and done. Do not delete logs, rows or objects.
2. **Stop the bleeding**, in this order, only what applies:
   - stop new jobs: set `ADMISSION_PAUSED=1`;
   - stop the whole API: disable the Worker route (the site then shows errors);
   - stop the engine: `modal app stop <app>`;
   - rotate the key that leaked (below);
   - block the attacker in Cloudflare WAF; disable the account in D1.
3. **Save evidence:** Workers logs, Modal logs, Cloudflare audit log, the D1 time-travel bookmark
   (`wrangler d1 time-travel info <db>`), provider usage pages. Logs are kept only days: export them now.
4. **Find the scope:** which accounts, which objects, from when to when.
5. Only then fix, test (run `tools/security-tests`), and bring back step by step.

## Rotating keys

Order when you do not know what leaked: admin logins, then Cloudflare tokens, then R2, then Modal, then the rest.

| Secret | How | What it breaks |
|---|---|---|
| Admin logins | new password, sign out all sessions, re-enrol 2FA, delete unknown API tokens and SSH keys, check members and OAuth apps | nothing |
| Cloudflare API token | dashboard: My Profile > API Tokens > Roll; check the audit log | deploys until updated |
| R2 access key | create new (one bucket, read/write), put in Modal and Workers secrets, deploy, delete old | old presigned URLs stop working at once when the old key is deleted: wanted |
| `MODAL_START_TOKEN` | `wrangler secret put` and `modal secret create` with the new value; deploy both | job starts for a minute |
| Events HMAC secret | set new as current and old as previous on the Worker; update Modal; after running jobs end remove the old. If leaked: replace at once, fail running jobs | running jobs, if leaked |
| Groq, Deepgram, OpenRouter | create new in their dashboard, update Modal secret, delete old, check usage and spend limit | nothing if ordered so |
| Email provider, Turnstile, Dodo webhook secret | roll in their dashboard, `wrangler secret put` | mail or webhooks for a minute |
| All user sessions | `DELETE FROM sessions;` | everyone signs in again |
| User passwords | if hashes may have been read: delete sessions, mark accounts `must_reset`, mail a reset link | sign-in until reset |
| GitHub | rotate tokens and deploy keys; review recent commits and releases | CI until updated |

A secret committed to git counts as leaked even if the commit is removed: rotate it.

## Telling users

- **Who:** everyone whose data was or may have been read. When unsure, tell.
- **When:** as soon as the facts are roughly known, within 72 hours of finding out. If people in the EU or UK are affected
  the law generally requires telling the data protection authority within 72 hours; India's DPDP rules require telling the
  board and the people. Ask a lawyer which apply before launch, not during an incident.
- **How:** email from the security address, plus a notice in the app. Never ask for a password in it; no sign-in links.
- **Say:** what happened and when; what data; what we did; what they should do; how to ask. Only what is known; say when
  the next update comes.

Template:

> Subject: A security problem with your Clipkit account
>
> On <date> we found that <what happened, one sentence>. It affected <what data>, between <from> and <to>.
> It did not affect <what is confirmed safe>.
> We have <what was done>.
> Please <what to do, e.g. reset your password on clipkit's own site; change it elsewhere if you used it there>.
> We will write again by <date> with what we learn. Reply to this address with questions.

## Common cases

| Case | First moves |
|---|---|
| Bill shoots up | pause admission; provider spend limit; find the accounts in the ledger; disable; rotate AI keys if usage is not from our jobs |
| "I can see someone else's clip" | pause the API; find the route; check logs for who else used it; run the isolation suite after the fix |
| Key in a commit or log | rotate first, clean up after |
| Modal container misbehaving | stop the app; rotate every secret that app could reach; check R2 writes since |
| Account takeover | delete sessions, force reset, look at its sign-ins |
| Denial of service | Cloudflare "Under Attack" mode (not on `/internal/*`), rate rules, pause sign-ups |

## Afterwards

Within a week: a short page with the timeline, cause, what failed to warn us, and fixes with owners. Add a test to
`tools/security-tests` that would have caught it. Practise this plan once before launch (rotate the HMAC secret and
restore D1 on a preview) and every 6 months.
