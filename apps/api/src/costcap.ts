// The daily cost cap: what the engine reports it spent in the last 24 hours, everybody together. At the cap no new job is
// taken; before that the founder is told, so that the product does not stop without anybody knowing.
import { sendMail } from "./email";
import { limits, now, type Env } from "./env";
import { MAX_JOB_MICRO_USD } from "./pricing";

const DAY = 24 * 60 * 60;
/** Percentages of the cap at which the alert is raised, the highest first. */
const ALERT_AT = [100, 80];

export async function spentToday(env: Env): Promise<number> {
  const row = await env.DB.prepare(
    `SELECT COALESCE(SUM(micro), 0) AS micro FROM
     (SELECT MIN(SUM(cost_microusd), ${MAX_JOB_MICRO_USD}) AS micro FROM job_events WHERE created_at > ?1 GROUP BY job_id)`,
  )
    .bind(now() - DAY)
    .first<{ micro: number }>();
  return row!.micro / 1_000_000;
}

/** Raises `daily_cost` once a day for each level: a line in the log, and an email when `ALERT_EMAIL` is set. */
export async function alertOnCost(env: Env): Promise<void> {
  const capUsd = limits(env).dailyCostCapUsd;
  const usd = await spentToday(env);
  const level = ALERT_AT.find((percent) => usd >= (capUsd * percent) / 100);
  if (level === undefined) return;
  const at = now();
  const raised = await env.DB.prepare(
    `INSERT INTO alerts (name, at) VALUES (?1, ?2)
     ON CONFLICT(name) DO UPDATE SET at = excluded.at WHERE alerts.at <= excluded.at - ${DAY}`,
  )
    .bind(`daily_cost_${level}`, at)
    .run();
  if (!raised.meta.changes) return;
  console.error("alert", JSON.stringify({ alert: "daily_cost", percent: level, usd, capUsd }));
  if (!env.ALERT_EMAIL) return;
  await sendMail(env, {
    to: env.ALERT_EMAIL,
    subject: `Clipkit: ${level}% of the daily cost cap is used`,
    text: `Spent in the last 24 hours: ${usd.toFixed(2)} USD of ${capUsd} USD.\n\nAt 100% no new videos are taken. To raise the cap, set DAILY_COST_CAP_USD.`,
    key: `daily-cost-${level}-${Math.floor(at / DAY)}`,
  });
}
