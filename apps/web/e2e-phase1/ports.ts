/** PHASE1_API=local starts apps/api here (local-api.ts). */
export const LOCAL_API = process.env.PHASE1_API === "local";
/** A real apps/api to test against, or "" for the mock. */
export const API = process.env.PHASE1_API_URL ?? (LOCAL_API ? "http://127.0.0.1:8787" : "");
// A real API only lets its APP_URL's origin change things: localhost:5173 unless it was set otherwise.
export const HOST = API ? "localhost" : "127.0.0.1";
export const WEB_PORT = Number(process.env.PHASE1_PORT ?? (API && !LOCAL_API ? 5173 : 47891));
export const ANALYTICS_PORT = 47892;
export const FILES_PORT = 47893;
/** Hosts that do not exist: the tests catch what is sent to them. */
export const POSTHOG = "https://posthog.test";
export const SENTRY_DSN = "https://publickey@sentry.test/1";
