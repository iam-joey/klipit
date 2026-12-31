# PostHog (website analytics)

Read on 2026-12-31. Used only by the new Cloud website (`apps/web/src/cloud/analytics.ts`). Off unless `VITE_POSTHOG_KEY` is set when the site is built.

## What it is

Product analytics: the site sends named events, PostHog shows funnels and counts. Package: `posthog-js` (Apache-2.0 AND MIT), installed from npm, loaded with a
dynamic `import()` so a build without a key never downloads it. The other way in is a `<script>` snippet that loads from PostHog's servers; we do not use it
(it would need a wider Content-Security-Policy).

## Hosts

US and EU clouds are separate; the region is chosen when the account is made and cannot be mixed up: `api_host` is `https://us.i.posthog.com` or
`https://eu.i.posthog.com`. Ours comes from `VITE_POSTHOG_HOST` (default: US).

## Free tier and price

| Product | Free each month | Then |
|---|---|---|
| Product analytics | 1,000,000 events | from $0.00005 an event |
| Session replay | 5,000 recordings | $0.005 a recording |
| Error tracking | 100,000 exceptions | $0.00037 each |

No per-seat price. Free plan keeps data 1 year. Five events per video is far inside the free tier.

## Privacy choices we make (all set in code)

| Option | Value | Why |
|---|---|---|
| `autocapture` | `false` | only our named events; no clicks, no text from the page |
| `capture_pageview`, `capture_pageleave` | `false` | addresses of the verify and reset pages hold one-time tokens |
| `disable_session_recording` | `true` | videos and emails are on screen |
| `disable_surveys`, `advanced_disable_flags` | `true` | nothing we use |
| `disable_external_dependency_loading` | `true` | no extra scripts from PostHog's servers |
| `persistence` | `localStorage` | no cookie |
| `person_profiles` | `identified_only` | |
| `before_send` | strips query and fragment from every URL property | tokens never leave the page |

`identify` is not called. `reset` is called on sign out and account deletion.

PostHog is not loaded until the person allows it (the question at the foot of the page, `AnalyticsBanner.tsx`; the answer is
kept in `localStorage`, can be changed on `/privacy`, and Global Privacy Control or Do Not Track counts as no).
If the founder later wants no storage at all: `cookieless_mode: "always"` (has to be enabled in the project's settings first). IP discarding is a project setting.

## Events

| Event | When | Properties |
|---|---|---|
| `signed_up` | the sign-up form was accepted | none |
| `verified` | an email link was accepted | none |
| `job_started` | a job was created | `source` (`youtube` or `upload`), `maxClips`, `credits` |
| `first_clip_seen` | the first clip of a job appeared (once per job) | `jobId` |
| `clip_downloaded` | a Download button was pressed | `jobId`, `clip` |

Never send: links the person pasted, file names, clip titles, email addresses.

## To switch it on (founder)

Make an account at posthog.com, choose US or EU, copy the project token (`phc_…`, a public value), then build with `VITE_POSTHOG_KEY` and `VITE_POSTHOG_HOST`.
If a Content-Security-Policy is set, `connect-src` needs the host above.

## Links

- https://posthog.com/docs/libraries/js
- https://posthog.com/docs/libraries/js/config
- https://posthog.com/docs/privacy/data-collection
- https://posthog.com/docs/privacy/cookieless-tracking
- https://posthog.com/pricing
