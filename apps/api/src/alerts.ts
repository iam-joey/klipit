// Telling the founders (docs/monitoring.md): a line in the log, and an email when `ALERT_EMAIL` is set. Each alert has a
// name and is raised once in its window, however often the thing is seen.
import { sendMail } from "./email";
import type { Email } from "./emails";
import { now, type Env } from "./env";
import { scrub } from "./scrub";
import { report } from "./sentry";

/**
 * Raises `name` if it was not raised after `since`. `details` goes to the log: counts and money only. An email that could
 * not be sent leaves the alert unraised, so that the next run tries again.
 */
export async function raise(env: Env, name: string, since: number, details: object, email: () => Email): Promise<void> {
  const at = now();
  const raised = await env.DB.prepare(
    `INSERT INTO alerts (name, at) VALUES (?1, ?2)
     ON CONFLICT(name) DO UPDATE SET at = excluded.at WHERE alerts.at <= ?3`,
  )
    .bind(name, at, since)
    .run();
  if (!raised.meta.changes) return;
  console.error("alert", JSON.stringify({ alert: name, ...details }));
  if (!env.ALERT_EMAIL) return;
  try {
    await sendMail(env, { to: env.ALERT_EMAIL, key: `${name}-${at}`, ...email() });
  } catch (error) {
    await env.DB.prepare("DELETE FROM alerts WHERE name = ?1 AND at = ?2").bind(name, at).run();
    console.error("alert email not sent", name, scrub(error, env));
    await report(env, error, { where: "cron" });
  }
}
