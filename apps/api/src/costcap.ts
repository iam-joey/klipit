// The daily cost caps, in all and per account: what the engine reports it spent in the last 24 hours, plus what the jobs
// now on a machine are still expected to cost, plus the probes. At a cap no job is taken or started; before the one in all
// is reached the founder is told, so that the product does not stop without anybody knowing.
import { raise } from "./alerts";
import { sha256Hex } from "./crypto";
import { costAlertEmail } from "./emails";
import { limits, now, type Env } from "./env";
import { MAX_JOB_MICRO_USD } from "./pricing";

const DAY = 24 * 60 * 60;
/** Percentages of the cap at which the alert is raised, the highest first. */
const ALERT_AT = [100, 80];
/** What one probe is taken to cost: a few seconds of a machine, and the proxy. */
const PROBE_MICRO_USD = 2_000;

/** Running, being started, or cancelled and perhaps not yet stopped. `r` is the job, `now` the time now. */
export const onAMachine = (r: string, now: string) => `(${r}.status IN ('starting', 'running') OR ${r}.stopping_until > ${now})`;

/** The name under which `rate_events` counts every probe. */
export const probeKey = () => sha256Hex("probe:all");

/** Millionths of a dollar one held credit stands for: the hold is the expected cost times the margin, in cents. */
export const microPerCredit = (env: Env) => Math.round(10_000 / (limits(env).margin || 1));

/** What the jobs on a machine may still cost beyond what has been reported for them. */
const stillToComeSql = (now: string, perCredit: string, whose = "") => `(SELECT COALESCE(SUM(MAX(0,
    MIN(r.estimate_credits * ${perCredit}, ${MAX_JOB_MICRO_USD}) - (SELECT COALESCE(SUM(cost_microusd), 0) FROM job_events WHERE job_id = r.id))), 0)
  FROM jobs r WHERE ${onAMachine("r", now)}${whose})`;

/** Everything that counts against the cap in all, in millionths of a dollar. The arguments are the placeholders. */
export const spentSql = (now: string, perCredit: string, probes: string) => `(
  (SELECT COALESCE(SUM(micro), 0) FROM
    (SELECT MIN(SUM(cost_microusd), ${MAX_JOB_MICRO_USD}) AS micro FROM job_events WHERE created_at > ${now} - ${DAY} GROUP BY job_id))
  + ${stillToComeSql(now, perCredit)}
  + (SELECT COUNT(*) * ${PROBE_MICRO_USD} FROM rate_events WHERE key = ${probes} AND at > ${now} - ${DAY}))`;

/**
 * The same for one account, failed and cancelled jobs included: none of them is free to us. Only jobs started in the last
 * two days are looked at: one started before that has long been silent.
 */
export const userSpentSql = (user: string, now: string, perCredit: string) => `(
  (SELECT COALESCE(SUM(MIN(COALESCE((SELECT SUM(cost_microusd) FROM job_events WHERE job_id = o.id AND created_at > ${now} - ${DAY}), 0),
      ${MAX_JOB_MICRO_USD})), 0)
    FROM jobs o WHERE o.user_id = ${user} AND o.admitted_at > ${now} - ${2 * DAY})
  + ${stillToComeSql(now, perCredit, ` AND r.user_id = ${user}`)})`;

/**
 * The account's own cap in millionths of a dollar. One that has only its welcome credits gets the small one; credits
 * added by the founder (or, later, bought) lift it.
 */
export const userCapSql = (user: string, newCap: string, cap: string) =>
  `(CASE WHEN EXISTS (SELECT 1 FROM credit_ledger WHERE user_id = ${user} AND kind = 'grant' AND delta > 0) THEN ${cap} ELSE ${newCap} END)`;

export const userCapsMicro = (env: Env) => {
  const { newUserDailyCostCapUsd, userDailyCostCapUsd } = limits(env);
  return [Math.round(newUserDailyCostCapUsd * 1_000_000), Math.round(userDailyCostCapUsd * 1_000_000)] as const;
};

export async function spentToday(env: Env): Promise<number> {
  const row = await env.DB.prepare(`SELECT ${spentSql("?1", "?2", "?3")} AS micro`)
    .bind(now(), microPerCredit(env), await probeKey())
    .first<{ micro: number }>();
  return row!.micro / 1_000_000;
}

export async function userAtCap(env: Env, userId: string): Promise<boolean> {
  const row = await env.DB.prepare(`SELECT ${userSpentSql("?1", "?2", "?3")} >= ${userCapSql("?1", "?4", "?5")} AS full`)
    .bind(userId, now(), microPerCredit(env), ...userCapsMicro(env))
    .first<{ full: number }>();
  return row!.full === 1;
}

export async function probesToday(env: Env): Promise<number> {
  const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM rate_events WHERE key = ?1 AND at > ?2")
    .bind(await probeKey(), now() - DAY)
    .first<{ n: number }>();
  return row!.n;
}

/** Raises `daily_cost` once a day for each level: a line in the log, and an email when `ALERT_EMAIL` is set. */
export async function alertOnCost(env: Env): Promise<void> {
  const capUsd = limits(env).dailyCostCapUsd;
  const usd = await spentToday(env);
  const level = ALERT_AT.find((percent) => usd >= (capUsd * percent) / 100);
  if (level === undefined) return;
  await raise(env, `daily_cost_${level}`, { alert: "daily_cost", percent: level, usd, capUsd }, costAlertEmail(env.APP_URL, level, usd, capUsd));
}
