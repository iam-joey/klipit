// The daily cost cap: what the engine reports it spent in the last 24 hours, everybody together. At the cap no new job is
// taken; before that the founder is told, so that the product does not stop without anybody knowing.
import { raise } from "./alerts";
import { costAlertEmail } from "./emails";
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

/** Raises `daily_cost` once a day for each level. */
export async function alertOnCost(env: Env): Promise<void> {
  const capUsd = limits(env).dailyCostCapUsd;
  const usd = await spentToday(env);
  const percent = ALERT_AT.find((level) => usd >= (capUsd * level) / 100);
  if (percent === undefined) return;
  await raise(env, `daily_cost_${percent}`, now() - DAY, { percent, usd, capUsd }, () => costAlertEmail(env.APP_URL, percent, usd, capUsd));
}
