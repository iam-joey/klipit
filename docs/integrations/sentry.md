# Sentry (website error reports)

Read on 2026-12-31. Used only by the new Cloud website (`apps/web/src/cloud/monitoring.ts`). Off unless `VITE_SENTRY_DSN` is set when the site is built.

## What it is

Collects uncaught errors from people's browsers, with the stack. Package: `@sentry/react` 11, loaded with a dynamic `import()` so a build without a DSN never
downloads it. React 19 reports errors through `createRoot`'s `onUncaughtError`, `onCaughtError` and `onRecoverableError`; each is wired to
`Sentry.reactErrorHandler()`. The DSN is a public value (it can only send events in).

## Free tier

Developer plan: 1 user, 5,000 errors, 5 million spans, 50 replays, 30 days of history. Team plan $26 a month billed yearly ($29 monthly).

## What we send

Errors only: no tracing (`tracesSampleRate: 0`), no replay, no feedback widget. `dataCollection` (the v11 replacement for `sendDefaultPii`) has user info,
cookies, headers, request bodies and query strings switched off, and `beforeSend` / `beforeBreadcrumb` clean every URL (`src/cloud/scrub.ts`): the
site's own lose the query, fragment and video and upload ids; another host's is cut to the host, because storage paths name the account and the file.
Error messages lose addresses, links' paths, secrets, file names and quoted text (`cleanText`, the same rules as the
API's `scrub.ts`).
No user is set.

## Source maps (not set up yet)

Without them a stack trace points into minified code. When the Sentry project exists:

1. `npm install -D @sentry/vite-plugin` in `apps/web`.
2. In `vite.config.ts`, for cloud mode only and only when `SENTRY_AUTH_TOKEN` is set, add `sentryVitePlugin({ org, project, authToken })` last in `plugins`.
3. Put `SENTRY_AUTH_TOKEN` (an Organization Token) in the build's secrets, never in the repository.
4. Leave `build.sourcemap` unset: the plugin then makes hidden maps, uploads them and deletes them from the output. If it is set by hand, also set
   `sourcemaps.delete`, or the maps are published with the site.

## To switch it on (founder)

Make a free account at sentry.io, create a React project, build with `VITE_SENTRY_DSN`. If a Content-Security-Policy is set, `connect-src` needs the DSN's
host (`https://…ingest.sentry.io` or `…ingest.de.sentry.io` for the EU region, chosen when the organisation is made).

## Links

- https://docs.sentry.io/platforms/javascript/guides/react/
- https://docs.sentry.io/platforms/javascript/guides/react/sourcemaps/uploading/vite/
- https://sentry.io/pricing/
