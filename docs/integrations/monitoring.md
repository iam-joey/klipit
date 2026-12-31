# Monitoring services: what is free, and what we use

Read on 2027-01-01 from the official pages linked below. Prices and limits change: read them again before launch.
What the alerts mean and what to do about them is `../monitoring.md`.

## The choice

| Need | Used | Cost |
|---|---|---|
| Errors in the website and the Worker | Sentry, Developer plan | free |
| What happened to one request | Workers Logs (part of the $5 plan) | included |
| Stuck jobs, long waits, failures, spend, daily numbers | our own cron, from D1, by email | included |
| The alert emails | Resend (already used) | free |
| "Is it up" from outside | UptimeRobot, free plan | free |
| The engine | Modal dashboard and spend budget; job failures seen by our cron | included |

Not used: Logpush, Tail Workers, Workers Analytics Engine, Better Stack (below).

## Sentry

- **Developer (free):** 1 user, 5,000 errors, 5 GB of logs, 1 cron monitor, 1 uptime monitor, 30 days of history, email
  alerts (no Slack or other tools). Over the quota, further errors are not kept.
- Website: `@sentry/react`, described in `sentry.md`.
- **Worker: no SDK.** `apps/api/src/sentry.ts` posts the event itself, to `POST /api/<project>/envelope/` with the
  `X-Sentry-Auth` header. The reason is privacy: `@sentry/cloudflare` 11 collects IP addresses, headers, cookies, bodies,
  query strings and console lines unless each is switched off, and a new version can add more. Ours sends only the fields
  it builds: the error's name, its message with personal data taken out, function names with line numbers, the request id,
  the route's pattern, the method and the status. `toucan-js` (4.1.1, February 2025, still on Sentry 8) was also passed
  over. The price: no breadcrumbs, no tracing, and stack lines point into the bundled Worker (not minified, so readable).
- Off unless the Worker has `SENTRY_DSN`.
- https://sentry.io/pricing/
- https://develop.sentry.dev/sdk/foundations/envelopes/
- https://develop.sentry.dev/sdk/foundations/transport/authentication/
- https://docs.sentry.io/platforms/javascript/guides/cloudflare/
- https://docs.sentry.io/platforms/javascript/guides/cloudflare/configuration/options/

## Cloudflare

### Workers Logs

- Observability pricing from 2026-12-01. **Paid plan:** 50 GB taken in and 10 GB-month stored each billing cycle, then
  $0.25 a GB and $0.10 a GB-month; kept 7 days. (Free plan: 0.5 GB a day, 7 days.) Some Workers pages still show the older
  count of 20 million events. Our line is about 200 bytes a request, far inside either.
- One log line is at most 256 KB; `head_sampling_rate` can thin logs out (we keep all).
- **Invocation logs are switched off** (`[observability.logs] invocation_logs = false`): Cloudflare's own line for each
  request holds the full URL and headers, `cf-connecting-ip` among them, which the logging rule (L1) does not allow. The
  Worker writes its own line instead.
- https://developers.cloudflare.com/observability/pricing/
- https://developers.cloudflare.com/workers/observability/logs/workers-logs/

### Not used

- **Logpush** (Workers trace events): Paid plan, 10 million requests included, then $0.05 a million. Only for keeping logs
  longer than 7 days, in R2 or elsewhere. https://developers.cloudflare.com/workers/observability/logs/logpush/
- **Tail Workers:** Paid plan, billed by CPU time. Sentry is reached from the Worker itself, so there is no need.
  https://developers.cloudflare.com/workers/observability/logs/tail-workers/
- **Workers Analytics Engine:** Paid: 10 million points written and 1 million queries a month included ($0.25 and $1.00 a
  million over); free plan: 100,000 and 10,000 a day; not billed yet at all. D1 already holds what the alerts count.
  https://developers.cloudflare.com/analytics/analytics-engine/pricing/
- **Cloudflare's own notifications:** its list has no free alert for a Worker's error rate. Usage-based billing alerts are
  listed for Professional plans or higher; look under Notifications in the dashboard for what this account is offered.
  https://developers.cloudflare.com/notifications/notification-available/

## Modal

- **Starter:** $30 of compute a month free; **logs are kept 1 day** (Team: 30 days).
- A workspace budget is a hard cap on a billing cycle's usage; a spend limit stops workloads that would cost money beyond
  the credits. Set one.
- Slack notifications (beta): failed scheduled runs, crash-looping containers, budget nearly or fully used, and others.
  The page does not say which plan. No alerts by email are documented.
- An OpenTelemetry integration exports function logs and container metrics; the page does not say which plan.
- https://modal.com/pricing · https://modal.com/docs/guide/budgets
- https://modal.com/docs/guide/slack-notifications · https://modal.com/docs/guide/otel-integration

## Uptime checks

- **UptimeRobot, free:** 50 monitors, every 5 minutes, keyword monitors, "available for any use, including commercial and
  business use" (terms, subject to a fair use policy). Used.
- **Better Stack, free:** 10 monitors and heartbeats, email and Slack alerts, but offered "for personal projects".
- Sentry's one free uptime monitor can be a second check.
- https://uptimerobot.com/pricing/ · https://uptimerobot.com/terms/ · https://betterstack.com/pricing

## Resend (the alert emails)

Free: 3,000 emails a month and **100 a day**, shared with sign-up and reset mail (`resend.md`). Alerts therefore go at
most once an hour each (the cost cap once a day a level), plus one summary a day.
https://resend.com/pricing
