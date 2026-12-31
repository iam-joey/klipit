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
  /** "1": a job that is cancelled or fails after a clip was delivered pays for what it used (see README). */
  CHARGE_DELIVERED_ON_FAILURE?: string;
  /** "1": `forgot` also needs a Turnstile token (the website must send one). */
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
  SIGNUP_HASH_SECRET?: string;
  TURNSTILE_SECRET_KEY: string;
  RESEND_API_KEY?: string;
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
    maxRunningGlobal: number(env.MAX_RUNNING_GLOBAL, 10),
    maxRunningPerUser: number(env.MAX_RUNNING_PER_USER, 2),
    maxQueuedPerUser: number(env.MAX_QUEUED_PER_USER, 5),
    maxUploadBytes: number(env.MAX_UPLOAD_BYTES, 5 * 1024 ** 3),
    uploadUrlSeconds: number(env.UPLOAD_URL_SECONDS, 3600),
    dailyCostCapUsd: number(env.DAILY_COST_CAP_USD, 25),
  };
}

export const now = (): number => Math.floor(Date.now() / 1000);
