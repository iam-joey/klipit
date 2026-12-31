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
  MAX_ACTIVE_PER_USER?: string;
  MAX_UPLOAD_BYTES?: string;

  // secrets
  R2_ACCESS_KEY_ID: string;
  R2_SECRET_ACCESS_KEY: string;
  MODAL_START_TOKEN: string;
  CALLBACK_HMAC_SECRET: string;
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
    maxRunningPerUser: number(env.MAX_RUNNING_PER_USER, 1),
    maxActivePerUser: number(env.MAX_ACTIVE_PER_USER, 5),
    maxUploadBytes: number(env.MAX_UPLOAD_BYTES, 5 * 1024 ** 3),
  };
}

export const now = (): number => Math.floor(Date.now() / 1000);
