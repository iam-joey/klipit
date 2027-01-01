import { sha256Hex } from "./crypto";
import type { Email } from "./emails";
import { limits, now, type Env } from "./env";
import { attempt, unattempt } from "./ratelimit";

interface Mail extends Email {
  to: string;
  /** Resend sends a repeat of the same key only once. */
  key: string;
  /** To the founder: neither counted nor held back by the daily total. */
  alert?: boolean;
}

/** The name under which `rate_events` counts every email. */
const ALL_MAIL = "mail:all";
const DAY = 24 * 60 * 60;

export async function mailsToday(env: Env): Promise<number> {
  const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM rate_events WHERE key = ?1 AND at > ?2")
    .bind(await sha256Hex(ALL_MAIL), now() - DAY)
    .first<{ n: number }>();
  return row!.n;
}

export async function sendMail(env: Env, mail: Mail): Promise<void> {
  if (env.TEST_HOOKS === "1") return;
  if (env.MAIL_MODE === "log") {
    console.log(`MAIL to ${mail.to}: ${mail.subject}\n${mail.text}`);
    return;
  }
  if (!env.RESEND_API_KEY) throw new Error("RESEND_API_KEY is not set");
  // The provider's allowance is everybody's: many addresses together cannot use it up past this.
  const counted = mail.alert ? null : await attempt(env.DB, ALL_MAIL, limits(env).mailDailyCap, DAY);
  if (!mail.alert && !counted) throw new Error("the daily limit of emails is reached");
  try {
    await deliver(env, mail);
  } catch (error) {
    // What did not go is not counted against the day.
    if (counted) await unattempt(env.DB, counted.id);
    throw error;
  }
}

async function deliver(env: Env, mail: Mail): Promise<void> {
  const response = await fetch(`${env.RESEND_API_URL ?? "https://api.resend.com"}/emails`, {
    method: "POST",
    headers: {
      authorization: `Bearer ${env.RESEND_API_KEY}`,
      "content-type": "application/json",
      "idempotency-key": mail.key,
    },
    body: JSON.stringify({ from: env.MAIL_FROM, to: [mail.to], subject: mail.subject, text: mail.text, html: mail.html }),
    signal: AbortSignal.timeout(10_000),
  });
  // Only the status: the body can name the address.
  if (!response.ok) throw new Error(`Resend answered ${response.status}`);
}
