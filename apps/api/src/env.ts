export interface AdmitMessage {
  type: "admit";
}

/** The bindings, variables (wrangler.toml) and secrets (`wrangler secret put`, or `.dev.vars` locally). */
export interface Env {
  DB: D1Database;
  FILES: R2Bucket;
  ADMIT_QUEUE: Queue<AdmitMessage>;

  APP_URL: string;
  API_URL: string;
  SIGNUPS: string;
  MAIL_FROM: string;
  /** "log": emails are written to the log instead of sent. Local development only. */
  MAIL_MODE?: string;
  MODAL_START_URL: string;
  /** The engine's `probe`; it takes the same token as `start_job`. Without it no link is priced. */
  MODAL_PROBE_URL?: string;
  R2_BUCKET_NAME: string;
  R2_S3_ENDPOINT: string;
  RESEND_API_URL?: string;
  TURNSTILE_VERIFY_URL?: string;
  SIGNUP_CREDITS?: string;
  CREDIT_MARGIN?: string;
  DAILY_CREDIT_CAP?: string;
  MAX_RUNNING_GLOBAL?: string;
  MAX_RUNNING_PER_USER?: string;
  MAX_QUEUED_PER_USER?: string;
  MAX_UPLOAD_BYTES?: string;
  UPLOAD_URL_SECONDS?: string;
  /** "1": no new jobs are taken. */
  ADMISSION_PAUSED?: string;
  DAILY_COST_CAP_USD?: string;
  /** Who gets the alerts and the daily summary (docs/monitoring.md). */
  ALERT_EMAIL?: string;
  /** Errors are sent to this Sentry project; without it nothing is sent. */
  SENTRY_DSN?: string;
  STUCK_JOB_MINUTES?: string;
  QUEUE_ALERT_MINUTES?: string;
  /** How often the engine's address is called to see that it answers; "0": never. */
  ENGINE_CHECK_MINUTES?: string;
  /** The hour (UTC) after which the daily summary is sent. */
  SUMMARY_HOUR_UTC?: string;
  /** "1" and a request to localhost: /__test/* and no real mail. Only ever in .dev.vars. */
  TEST_HOOKS?: string;

  // secrets
  R2_ACCESS_KEY_ID: string;
  R2_SECRET_ACCESS_KEY: string;
  MODAL_START_TOKEN: string;
  /** Signs the engine's job events (at least 32 characters). */
  ENGINE_EVENTS_SECRET: string;
  /** The one before, accepted while a new one is being rolled out. */
  ENGINE_EVENTS_SECRET_PREVIOUS?: string;
  /** Keys the hash under which an address's welcome credits are remembered. Set it once and never change it. */
  SIGNUP_HASH_SECRET: string;
  TURNSTILE_SECRET_KEY: string;
  RESEND_API_KEY?: string;
  /** Opens `GET /api/admin/metrics` (at least 32 characters). Without it there is no such path. */
  ADMIN_SECRET?: string;
  /** Comma-separated addresses that may use it; empty: any address with the secret. */
  ADMIN_ALLOWED_IPS?: string;
}

function number(text: string | undefined, fallback: number): number {
  const value = Number(text);
  return text !== undefined && text !== "" && Number.isFinite(value) && value >= 0 ? value : fallback;
}

export function limits(env: Env) {
  return {
    signupCredits: Math.floor(number(env.SIGNUP_CREDITS, 100)),
    margin: number(env.CREDIT_MARGIN, 3),
    dailyCap: env.DAILY_CREDIT_CAP ? Math.floor(number(env.DAILY_CREDIT_CAP, 0)) : null,
    maxRunningGlobal: number(env.MAX_RUNNING_GLOBAL, 200),
    maxRunningPerUser: number(env.MAX_RUNNING_PER_USER, 2),
    maxQueuedPerUser: number(env.MAX_QUEUED_PER_USER, 5),
    maxUploadBytes: number(env.MAX_UPLOAD_BYTES, 5 * 1024 ** 3),
    uploadUrlSeconds: number(env.UPLOAD_URL_SECONDS, 3600),
    dailyCostCapUsd: number(env.DAILY_COST_CAP_USD, 100),
  };
}

/** When the watchdog speaks up (docs/monitoring.md). */
export function watchLimits(env: Env) {
  return {
    stuckMinutes: Math.max(5, number(env.STUCK_JOB_MINUTES, 30)),
    queueMinutes: number(env.QUEUE_ALERT_MINUTES, 10),
    // Every 15 minutes keeps the calls to Modal within its free credits.
    engineCheckMinutes: number(env.ENGINE_CHECK_MINUTES, 15),
    // 08:30 in India.
    summaryHourUtc: Math.min(23, Math.floor(number(env.SUMMARY_HOUR_UTC, 3))),
  };
}

export const now = (): number => Math.floor(Date.now() / 1000);

/** Secrets that are missing or too short stop the work instead of running unprotected. */
export const secretIsGood = (secret: string | undefined): secret is string => typeof secret === "string" && secret.length >= 32;

/** Settings that are only fit for this machine; a request to any other host is refused while one is on. */
export function localOnlySettings(env: Env): string[] {
  const found: string[] = [];
  // Cloudflare's test secrets (1x, 2x, 3x) do not check anything.
  if (/^[123]x0{20}/.test(env.TURNSTILE_SECRET_KEY ?? "")) found.push("TURNSTILE_SECRET_KEY is a test secret");
  if (env.MAIL_MODE === "log") found.push("MAIL_MODE=log writes links into the log");
  if (!env.APP_URL.startsWith("https://")) found.push("APP_URL is not https");
  return found;
}
