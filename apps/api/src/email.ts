import type { Email } from "./emails";
import type { Env } from "./env";

interface Mail extends Email {
  to: string;
  /** Resend sends a repeat of the same key only once. */
  key: string;
}

export async function sendMail(env: Env, mail: Mail): Promise<void> {
  if (env.TEST_HOOKS === "1") return;
  if (env.MAIL_MODE === "log") {
    console.log(`MAIL to ${mail.to}: ${mail.subject}\n${mail.text}`);
    return;
  }
  if (!env.RESEND_API_KEY) throw new Error("RESEND_API_KEY is not set");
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
