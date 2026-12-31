// Telling the founders (docs/monitoring.md): a line in the log, and an email when `ALERT_EMAIL` is set. Each alert has a
// name and is raised once in its window, however often the thing is seen.
import { sendMail } from "./email";
import type { Email } from "./emails";
import { now, type Env } from "./env";
import { scrub } from "./scrub";
import { report } from "./sentry";

/**
 * Raises `name` once in `every` seconds, or, with `from`, once since then. `details` goes to the log: counts and money
 * only. An email that could not be sent leaves the alert unraised, so that the next run tries again, under the same key:
 * if the first did arrive, Resend does not send it twice.
 */
export async function raise(env: Env, name: string, every: number, details: object, email: () => Email, from?: number): Promise<void> {
  const at = now();
  const raised = await env.DB.prepare(
    `INSERT INTO alerts (name, at) VALUES (?1, ?2)
     ON CONFLICT(name) DO UPDATE SET at = excluded.at WHERE alerts.at <= ?3`,
  )
    .bind(name, at, from === undefined ? at - every : from - 1)
    .run();
  if (!raised.meta.changes) return;
  console.error("alert", JSON.stringify({ alert: name, ...details }));
  if (!env.ALERT_EMAIL) return;
  try {
    await sendMail(env, { to: env.ALERT_EMAIL, key: `${name}-${Math.floor((from ?? at) / every)}`, alert: true, ...email() });
  } catch (error) {
    // 409: this key was taken already, with the counts as they then were. It went.
    if ((error as Error).message === "Resend answered 409") return;
    await env.DB.prepare("DELETE FROM alerts WHERE name = ?1 AND at = ?2").bind(name, at).run();
    console.error("alert email not sent", name, scrub(error, env));
    await report(env, error, { where: "cron" });
  }
}
