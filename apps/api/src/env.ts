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
  /** "true": the engine fetches YouTube through a proxy paid by the GB (CLIPKIT_PROXY_SECRET at its deploy). */
  YOUTUBE_PROXY?: string;
  /** What a GB through it costs: the same as the engine's CLIPKIT_PROXY_USD_PER_GB. */
  PROXY_USD_PER_GB?: string;
  /** "off": we take the proxy's cost on ourselves: it is in no quote and no charge. Anything else: the person pays it. */
  PROXY_COST_TO_USER?: string;
  DAILY_CREDIT_CAP?: string;
  MAX_RUNNING_GLOBAL?: string;
  MAX_RUNNING_PER_USER?: string;
  MAX_QUEUED_PER_USER?: string;
  MAX_UPLOAD_BYTES?: string;
  UPLOAD_URL_SECONDS?: string;
  /** "1": no new jobs are taken. */
  ADMISSION_PAUSED?: string;
  /** "1": nothing queued is posted (set for a restore, deploy/cloudflare/RESTORE.md). */
  POSTING_PAUSED?: string;
  DAILY_COST_CAP_USD?: string;
  /** The cap of one account that has been given or has bought credits. */
  USER_DAILY_COST_CAP_USD?: string;
  /** The cap of one that has only its welcome credits. */
  NEW_USER_DAILY_COST_CAP_USD?: string;
  /** Emails in 24 hours, everybody together (alerts to the founder aside). */
  MAIL_DAILY_CAP?: string;
  /** Welcome credits handed out in 24 hours, everybody together. */
  SIGNUP_CREDITS_DAILY_CAP?: string;
  /** Who gets the alerts, those on the daily limits among them, and the daily summary (docs/monitoring.md). */
  ALERT_EMAIL?: string;
  /** Errors are sent to this Sentry project; without it nothing is sent. */
  SENTRY_DSN?: string;
  STUCK_JOB_MINUTES?: string;
  QUEUE_ALERT_MINUTES?: string;
  /** The most the D1 database may hold, for the size alert: 10 GB on the paid plan (500 MB on the free one). */
  DATABASE_LIMIT_BYTES?: string;
  /** Alert when a day's jobs cost this many percent more than they were quoted (the difference is ours). */
  OVERRUN_ALERT_PERCENT?: string;
  /** Alert when the uploads of all accounts together pass this. */
  STORAGE_ALERT_BYTES?: string;
  /** What one account may cost and not pay for, ever, before it gets no new jobs (jobs.ts). */
  UNPAID_BUDGET_USD?: string;
  /** How often the engine's address is called to see that it answers; "0": never. */
  ENGINE_CHECK_MINUTES?: string;
  /** The hour (UTC) after which the daily summary is sent. */
  SUMMARY_HOUR_UTC?: string;
  /** "true": an edited clip can be rendered. Only once the engine does docs/phase2-editing.md, "Engine: render an edit". */
  EDIT_RENDERS?: string;
  /** "true": the website offers to edit finished clips, and documents can be made. */
  EDITOR_ENABLED?: string;
  /** "true": the editor offers changes by instruction. Only once the engine does docs/phase2-editing.md, "AI edit". */
  AI_EDIT_ENABLED?: string;
  /** "true": the editor offers b-roll. Only once the engine does docs/phase2-editing.md, "B-roll". */
  BROLL_ENABLED?: string;
  /** "true": videos can be made from an idea. Only once the engine does docs/phase3-faceless.md. */
  FACELESS_ENABLED?: string;
  /** "true": the editor offers hooks, titles and thumbnails. Only once the engine does docs/phase2-editing.md, "Hooks, title and thumbnails". */
  HOOKS_ENABLED?: string;
  /** "true": the editor offers motion graphics (moving text, counting numbers, meters, quote cards, emoji). */
  MOTION_ENABLED?: string;
  /** "true": "Edit my video" offers the clean look (`autoEdit.style`). Only once the engine makes it. */
  CLEAN_ENABLED?: string;
  /** Set only on the test server (scripts/golive.mjs): `/api` then answers its front on the private network alone. */
  FRONT_SECRET?: string;
  /** "true": credit packs are sold (docs/integrations/dodo.md). Anything else: nothing is offered. */
  PAYMENTS_ENABLED?: string;
  /** `https://test.dodopayments.com` or `https://live.dodopayments.com`. */
  DODO_API_URL?: string;
  /** The Dodo product of each pack in payments.ts. */
  DODO_PRODUCT_SMALL?: string;
  DODO_PRODUCT_MEDIUM?: string;
  DODO_PRODUCT_LARGE?: string;
  /** "true": clips can be posted to YouTube, TikTok or Facebook (docs/phase6-posting.md). Each also needs its app's keys and POSTING_TOKEN_KEY. */
  YOUTUBE_POST_ENABLED?: string;
  TIKTOK_POST_ENABLED?: string;
  FACEBOOK_POST_ENABLED?: string;
  /** "true": also ask Meta for the two permissions a custom cover needs, and set it. */
  FACEBOOK_COVER_ENABLED?: string;
  /** The ids of our developer apps. */
  YOUTUBE_CLIENT_ID?: string;
  TIKTOK_CLIENT_KEY?: string;
  FACEBOOK_APP_ID?: string;
  /** "1" and a request to localhost: /__test/* and no real mail. Only ever in .dev.vars. */
  TEST_HOOKS?: string;

  // secrets
  R2_ACCESS_KEY_ID: string;
  R2_SECRET_ACCESS_KEY: string;
  MODAL_START_TOKEN: string;
  /** The one before, tried when the engine does not know the new one yet. Only while changing it. */
  MODAL_START_TOKEN_PREVIOUS?: string;
  /** Signs the engine's job events (at least 32 characters). */
  ENGINE_EVENTS_SECRET: string;
  /** The one before, accepted while a new one is being rolled out. */
  ENGINE_EVENTS_SECRET_PREVIOUS?: string;
  /** Keys the hash under which an address's welcome credits are remembered. Set it once and never change it. */
  SIGNUP_HASH_SECRET: string;
  /** Signs the notes that keep deleted accounts deleted through a restore (tombstones.ts, at least 32 characters). */
  DELETION_NOTE_KEY: string;
  /** What it was before, comma-separated: notes signed with those still count. Never emptied. */
  DELETION_NOTE_KEY_PREVIOUS?: string;
  TURNSTILE_SECRET_KEY: string;
  RESEND_API_KEY?: string;
  /** The stock video services' keys, for searches by hand (the engine has its own). Without them only our gallery is searched. */
  PEXELS_KEY?: string;
  PIXABAY_KEY?: string;
  DODO_API_KEY?: string;
  /** `whsec_...`, of the webhook endpoint in Dodo's dashboard. */
  DODO_WEBHOOK_SECRET?: string;
  /** Opens `GET /api/admin/metrics` (at least 32 characters). Without it there is no such path. */
  ADMIN_SECRET?: string;
  /** The secrets of our developer apps. */
  YOUTUBE_CLIENT_SECRET?: string;
  TIKTOK_CLIENT_SECRET?: string;
  FACEBOOK_APP_SECRET?: string;
  /** Encrypts the posting tokens (at least 32 characters). Changing it makes everyone connect again. */
  POSTING_TOKEN_KEY?: string;
  /** Comma-separated addresses that may use it; empty: any address with the secret. */
  ADMIN_ALLOWED_IPS?: string;
  /** Comma-separated email addresses of the accounts that may open the website's admin page (adminWeb.ts). Empty: nobody. */
  ADMIN_EMAILS?: string;
}

function number(text: string | undefined, fallback: number): number {
  const value = Number(text);
  return text !== undefined && text !== "" && Number.isFinite(value) && value >= 0 ? value : fallback;
}

export function limits(env: Env) {
  return {
    signupCredits: Math.floor(number(env.SIGNUP_CREDITS, 100)),
    margin: number(env.CREDIT_MARGIN, 3),
    youtubeProxy: env.YOUTUBE_PROXY === "true",
    proxyUsdPerGb: number(env.PROXY_USD_PER_GB, 4),
    proxyCostToUser: env.PROXY_COST_TO_USER !== "off",
    dailyCap: env.DAILY_CREDIT_CAP ? Math.floor(number(env.DAILY_CREDIT_CAP, 0)) : null,
    maxRunningGlobal: number(env.MAX_RUNNING_GLOBAL, 200),
    maxRunningPerUser: number(env.MAX_RUNNING_PER_USER, 2),
    maxQueuedPerUser: number(env.MAX_QUEUED_PER_USER, 5),
    maxUploadBytes: number(env.MAX_UPLOAD_BYTES, 5 * 1024 ** 3),
    uploadUrlSeconds: number(env.UPLOAD_URL_SECONDS, 3600),
    dailyCostCapUsd: number(env.DAILY_COST_CAP_USD, 100),
    userDailyCostCapUsd: number(env.USER_DAILY_COST_CAP_USD, 10),
    newUserDailyCostCapUsd: number(env.NEW_USER_DAILY_COST_CAP_USD, 1),
    unpaidBudgetUsd: number(env.UNPAID_BUDGET_USD, 1),
    mailDailyCap: number(env.MAIL_DAILY_CAP, 500),
    signupCreditsDailyCap: Math.floor(number(env.SIGNUP_CREDITS_DAILY_CAP, 5000)),
  };
}

/** When the watchdog speaks up (docs/monitoring.md). */
export function watchLimits(env: Env) {
  return {
    // The longest step (a long fetch or transcript, first try and then the big machine) may say nothing for 60 minutes.
    stuckMinutes: Math.max(5, number(env.STUCK_JOB_MINUTES, 65)),
    queueMinutes: number(env.QUEUE_ALERT_MINUTES, 10),
    databaseLimitBytes: number(env.DATABASE_LIMIT_BYTES, 10_000_000_000),
    // What a day's jobs may cost above their quotes, as a share of the quotes, before the founder is told.
    overrunPercent: number(env.OVERRUN_ALERT_PERCENT, 10),
    storageAlertBytes: number(env.STORAGE_ALERT_BYTES, 500_000_000_000),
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
