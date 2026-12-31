// Telling the founder: a line in the log, and an email when `ALERT_EMAIL` is set. Each at most once a day.
import { sendMail } from "./email";
import type { Email } from "./emails";
import { now, type Env } from "./env";

const DAY = 24 * 60 * 60;

/** Written down only once the email has gone, so that one that fails is tried again the next minute. */
export async function raise(env: Env, name: string, line: object, email: Email): Promise<void> {
  const at = now();
  if (await env.DB.prepare("SELECT 1 FROM alerts WHERE name = ?1 AND at > ?2").bind(name, at - DAY).first()) return;
  console.error("alert", JSON.stringify(line));
  if (env.ALERT_EMAIL) {
    await sendMail(env, { to: env.ALERT_EMAIL, key: `${name.replaceAll("_", "-")}-${Math.floor(at / DAY)}`, alert: true, ...email });
  }
  await env.DB.prepare("INSERT INTO alerts (name, at) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET at = excluded.at").bind(name, at).run();
}
